use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

use chrono::{Local, Utc};
use tracing::{info, warn};

use crate::core::associative::{AssociativeMemory, SensoryContextInput};
use crate::core::energy::EnergyMeter;
use crate::core::insula::Insula;
use crate::core::monologue::InternalMonologue;
use crate::core::sandbox::exec_in_sandbox;
use crate::core::self_model::HarnessSelfModel;
use crate::core::studio_context::StudioPromptContextTracker;
use crate::core::studio_distill::{
    StudioRunDistillInput, StudioStepObservation, distill_and_record_run_lessons,
    execution_log_has_failure,
};
use crate::core::studio_origin::StudioOrigin;
use crate::cortex::agy::{
    cleanup_agy_conversation,
    generate_with_agy_session_with_progress,
};
use crate::db::EpisodicDb;
use crate::schemas::{
    BrainActivationEvent,
    StudioLoopStatus, StudioStepLog,
};

use crate::{
    AppState, StudioWorkingNote,
    INSULA_STATE_KV_KEY,
};

use super::tags::*;
use super::studio_tags::*;

/// Strip/collapse giant raw code blocks, file dumps, or unified diffs from a Studio/Backchannel
/// completion message so chat stays clean human prose instead of dumping entire files into DM.
pub(crate) fn sanitize_studio_chat_message(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw.trim();
    while let Some(open) = rest.find("```") {
        out.push_str(&rest[..open]);
        let after_open = &rest[open + 3..];
        if let Some(close) = after_open.find("```") {
            let block = &after_open[..close];
            let line_count = block.lines().count();
            let looks_like_diff = block.contains("diff --git")
                || block.contains("\n@@ ")
                || block.starts_with("diff\n")
                || block.starts_with("+++ ");
            if line_count > 10 || block.len() > 550 || looks_like_diff {
                // Drop giant code/diff dump completely; keep prose clean
                out.push(' ');
            } else {
                out.push_str("```");
                out.push_str(block);
                out.push_str("```");
            }
            rest = &after_open[close + 3..];
        } else {
            // Unclosed fenced code block at end of message: drop it
            rest = "";
            break;
        }
    }
    out.push_str(rest);

    // Strip any unfenced raw unified diff tail (`diff --git ...` or `--- a/...`)
    let mut clean_lines: Vec<&str> = Vec::new();
    let mut in_raw_diff = false;
    for line in out.lines() {
        let t = line.trim_start();
        if t.starts_with("diff --git ") || t.starts_with("--- a/") || t.starts_with("+++ b/") {
            in_raw_diff = true;
            continue;
        }
        if in_raw_diff {
            if t.starts_with("@@ ")
                || t.starts_with('+')
                || t.starts_with('-')
                || t.starts_with("index ")
                || t.is_empty()
            {
                continue;
            }
            in_raw_diff = false;
        }
        clean_lines.push(line);
    }
    let joined = clean_lines.join("\n");
    let collapsed = crate::core::voice::strip_internal_tool_tags(&joined)
        .trim()
        .to_string();
    if collapsed.chars().count() > 1400 {
        format!("{}…", collapsed.chars().take(1399).collect::<String>())
    } else {
        collapsed
    }
}

/// Panic-safe RAII guard ensuring an agent's Studio slot can NEVER remain stuck `active = true`
/// if startup, task linking, or a background step panics or exits unexpectedly.
struct StudioActiveGuard {
    armed: bool,
    agent_id: String,
    studio_status: Arc<tokio::sync::Mutex<StudioLoopStatus>>,
}

impl StudioActiveGuard {
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for StudioActiveGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        crate::core::backchannel_tasks::register_live_studio(&self.agent_id, false);
        if let Ok(mut st) = self.studio_status.try_lock() {
            if st.active {
                st.active = false;
                st.phase = Some("Interrupted".to_string());
                st.last_note = Some("Studio stopped unexpectedly — ready for next run.".to_string());
            }
        } else {
            let status = Arc::clone(&self.studio_status);
            let _ = tokio::runtime::Handle::try_current().map(|h| {
                h.spawn(async move {
                    let mut st = status.lock().await;
                    if st.active {
                        st.active = false;
                        st.phase = Some("Interrupted".to_string());
                        st.last_note = Some("Studio stopped unexpectedly — ready for next run.".to_string());
                    }
                });
            });
        }
    }
}

impl AppState {
    pub async fn stop_creative_studio_loop(&self) -> bool {
        let mut st = self.studio_status.lock().await;
        let was_active = st.active;
        if was_active {
            self.studio_cancel.store(true, Ordering::SeqCst);
            self.studio_cancel_notify.notify_waiters();
            st.phase = Some("Stopping studio…".to_string());
            st.last_note = Some("Stopping studio…".to_string());
            crate::core::backchannel_tasks::publish_studio_loop_status(
                &self.settings.agent_id,
                "",
                &st,
                None,
            );
        }
        was_active
    }

    /// Launches an autonomous, high-effort multi-step Creative Studio Loop in the background.
    /// The agent updates the rich Live Studio Card via `<studio_status title="..." phase="..." progress="0.5" />`
    /// and keeps iterating until it explicitly calls `<studio_finish summary="...">final message</studio_finish>`.
    pub async fn spawn_creative_studio_loop(
        &self,
        goal: String,
        initial_title: Option<String>,
        initial_phase: String,
        initial_progress: Option<f32>,
        initial_exec_log: String,
        initial_artifacts: Vec<String>,
    ) -> bool {
        self.spawn_creative_studio_loop_with_origin(
            goal,
            initial_title,
            initial_phase,
            initial_progress,
            initial_exec_log,
            initial_artifacts,
            StudioOrigin::Dm,
            None,
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn spawn_creative_studio_loop_with_origin(
        &self,
        goal: String,
        initial_title: Option<String>,
        initial_phase: String,
        initial_progress: Option<f32>,
        initial_exec_log: String,
        initial_artifacts: Vec<String>,
        origin: StudioOrigin,
        explicit_task_id: Option<u64>,
        initial_prompt_context: Option<String>,
    ) -> bool {
        {
            let mut st = self.studio_status.lock().await;
            if st.active {
                warn!("Creative studio loop already active; skipping duplicate spawn.");
                return false;
            }
            self.studio_cancel.store(false, Ordering::SeqCst);
            self.studio_paused_for_rebuild.store(false, Ordering::SeqCst);
            self.studio_inbox.lock().await.clear();
            self.studio_notes.lock().await.clear();
            *st = StudioLoopStatus {
                active: true,
                title: initial_title.clone().or_else(|| Some("Creative Studio".to_string())),
                phase: Some(initial_phase.clone()),
                progress: initial_progress,
                goal: Some(goal.clone()),
                step: 1,
                max_steps: self.settings.creative_max_steps,
                effort: self.settings.creative_effort.clone(),
                last_note: Some(initial_phase.clone()),
                started_at: Some(Utc::now()),
                recent_steps: vec![StudioStepLog {
                    step: 0,
                    phase: initial_phase.clone(),
                    summary: "Session started".to_string(),
                    timestamp: Utc::now(),
                }],
                artifacts: initial_artifacts,
                origin: Some(origin.clone()),
            };
        }

        let active_guard = StudioActiveGuard {
            armed: true,
            agent_id: self.settings.agent_id.clone(),
            studio_status: Arc::clone(&self.studio_status),
        };
        crate::core::backchannel_tasks::register_live_studio(&self.settings.agent_id, true);

        let bc_root_for_tasks =
            crate::core::backchannel::resolve_root_data_dir(&self.settings.config_path);
        let task_agent_name = load_agent_identity(&self.db).name;
        let linked_task_id = crate::core::backchannel_tasks::link_studio_run_to_task(
            &bc_root_for_tasks,
            explicit_task_id,
            &self.settings.agent_id,
            &task_agent_name,
            initial_title.as_deref(),
            &goal,
        );
        {
            let st_snap = self.studio_status.lock().await.clone();
            crate::core::backchannel_tasks::publish_studio_loop_status(
                &self.settings.agent_id,
                &task_agent_name,
                &st_snap,
                linked_task_id,
            );
        }

        // Immediately record persisted creation start & relieve initial maker tension
        // so hub restarts never cause back-to-back autonomous coding runs.
        {
            let mut ins = self.insula.lock().await;
            ins.on_studio_started(Utc::now());
            if let Ok(json) = serde_json::to_string(&ins.state) {
                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
            }
        }

        let settings = self.settings.clone();
        let studio_status = Arc::clone(&self.studio_status);
        let studio_cancel = Arc::clone(&self.studio_cancel);
        let studio_paused_for_rebuild = Arc::clone(&self.studio_paused_for_rebuild);
        let studio_cancel_notify = Arc::clone(&self.studio_cancel_notify);
        let studio_inbox = Arc::clone(&self.studio_inbox);
        let studio_notes = Arc::clone(&self.studio_notes);
        let permission_requests = Arc::clone(&self.permission_requests);
        let insula_arc = Arc::clone(&self.insula);
        let fabric_arc = Arc::clone(&self.fabric);
        let agency_wake = Arc::clone(&self.agency_wake);
        let brain_tx = self.brain_tx.clone();

        let mut halted_by_user = false;
        let mut paused_for_rebuild = false;
        let mut fatigue_aborted = false;
        let mut completed_cleanly = false;
        let mut checkpointed_cleanly = false;
        let mut checkpoint_novelty: Option<(f64, bool)> = None;
        let mut finished_arc_slug: Option<String> = None;
        let mut final_summary: Option<String> = None;
        tokio::spawn(async move {
            let mut _active_guard = active_guard;
            let Ok(db) = EpisodicDb::open(&settings.db_path) else {
                warn!("Creative studio loop failed to open SQLite DB");
                studio_status.lock().await.active = false;
                crate::core::backchannel_tasks::register_live_studio(&settings.agent_id, false);
                _active_guard.disarm();
                return;
            };

            let launch_policy_features = insula_arc.lock().await.policy_features();
            let max_steps = settings.creative_max_steps;
            let effort = settings.creative_effort.clone();
            let timeout_sec = settings.creative_timeout_sec;
            let mut history_log = Vec::<String>::new();
            let mut step_ledger = Vec::<String>::new();
            let mut step_observations = Vec::<StudioStepObservation>::new();
            let mut fatal_error: Option<String> = None;
            let mut pinned_steers = Vec::<String>::new();
            let mut studio_conv_id: Option<String> = None;
            let mut recent_cmd_sigs: VecDeque<String> = VecDeque::with_capacity(8);
            let mut repeated_cmd_spin = false;
            let mut context_tracker = StudioPromptContextTracker::new(
                &settings,
                &db,
                origin.clone(),
                linked_task_id,
                initial_prompt_context,
            );
            if !initial_exec_log.trim().is_empty() {
                if execution_log_has_failure(&initial_exec_log) {
                    step_observations.push(StudioStepObservation {
                        step: 0,
                        execution_log: initial_exec_log.chars().take(12_000).collect(),
                        ..Default::default()
                    });
                }
                history_log.push(format!("=== STEP 0 (INITIAL TURN) OUTPUT ===\n{initial_exec_log}"));
            }
            let mut next_note = initial_phase;
            let mut final_message: Option<String> = None;
            let mut idle_steps = 0usize;
            let mut consecutive_timeouts = 0usize;
            let mut consecutive_readonly_steps = 0usize;
            let mut wrote_any_files = false;
            let mut last_touched_dir: Option<String> = None;
            let mut pending_screenshots: Vec<std::path::PathBuf> = Vec::new();
            let mut session_screenshots: Vec<std::path::PathBuf> = Vec::new();
            let mut last_studio_brain_cue = String::new();

            for step in 1..=max_steps {
                if studio_cancel.load(Ordering::SeqCst) {
                    if studio_paused_for_rebuild.load(Ordering::SeqCst) {
                        info!("Creative studio loop paused for clean rebuild before step {step}");
                        paused_for_rebuild = true;
                    } else {
                        info!("Creative studio loop cancelled before step {step}");
                        halted_by_user = true;
                    }
                    break;
                }

                // Drain any mid-flight steering notes sent from the main chat without interrupting this worker
                let pending_steers: Vec<String> = {
                    let mut inbox = studio_inbox.lock().await;
                    std::mem::take(&mut *inbox)
                };
                let fresh_steer_block = if !pending_steers.is_empty() {
                    for s in &pending_steers {
                        pinned_steers.push(s.clone());
                    }
                    if pinned_steers.len() > 8 {
                        let excess = pinned_steers.len() - 8;
                        pinned_steers.drain(0..excess);
                    }
                    let joined = pending_steers
                        .iter()
                        .map(|s| format!("- {s}"))
                        .collect::<Vec<_>>()
                        .join("\n");
                    let uname_upper = settings.effective_user_name().to_ascii_uppercase();
                    let block = format!(
                        "\n=== LIVE STEERING NOTES FROM {uname_upper} / MAIN CHAT (FOLLOW IMMEDIATELY) ===\n{joined}\n"
                    );
                    history_log.push(block.trim().to_string());
                    block
                } else {
                    String::new()
                };

                // Pull any live messages posted in the originating channel (Backchannel room or
                // Peer DM) or 1-on-1 DM while this studio session was running so the agent stays
                // synced with live conversation updates.
                let live_chat_delta_block = context_tracker.poll_live_deltas(&db);

                {
                    let mut st = studio_status.lock().await;
                    st.step = step;
                    st.last_note = Some(next_note.clone());
                    if st.phase.is_none() {
                        st.phase = Some(next_note.clone());
                    }
                }

                let identity = load_agent_identity(&db);
                let studio_snap = studio_status.lock().await.clone();
                crate::core::backchannel_tasks::publish_studio_loop_status(
                    &settings.agent_id,
                    &identity.name,
                    &studio_snap,
                    linked_task_id,
                );
                // Each heavy Studio step burns domain-scaled energy (gets easier as studio muscle strengthens!)
                let (insula_snap, energy_after_step) = {
                    let mut ins = insula_arc.lock().await;
                    let e = ins.on_studio_step(Utc::now());
                    if let Ok(json) = serde_json::to_string(&ins.state) {
                        let _ = db.set_kv(INSULA_STATE_KV_KEY, &json);
                    }
                    (ins.snapshot(Utc::now()), e)
                };
                // Natural metabolic fatigue: if energy is completely depleted mid-run, wrap up cleanly!
                if energy_after_step <= 0.04 && step >= 6 {
                    fatigue_aborted = true;
                    final_message = Some(format!(
                        "Running on empty at step {step} ({:.0}% energy left) — saved everything in `/workspace` and stepping back to recharge.",
                        energy_after_step * 100.0
                    ));
                    break;
                }
                let fatigue_nudge = if energy_after_step <= 0.18 {
                    format!(
                        "\nMETABOLIC FATIGUE ({:.0}% energy left): Your reserve is running low from this build. Wrap up cleanly, commit/verify what you have, and call `<studio_finish>` soon so you can rest.\n",
                        energy_after_step * 100.0
                    )
                } else {
                    String::new()
                };
                let studio_self_model = HarnessSelfModel::build(
                    &settings,
                    &db,
                    identity.clone(),
                    &studio_snap,
                    Some(&insula_snap),
                    None,
                    None,
                    None,
                    None,
                    None,
                );
                let studio_self_block = studio_self_model.to_studio_prompt_block();
                let atelier_block =
                    crate::core::atelier::Atelier::build_studio_context(&db, &settings, Some(&goal));
                let fabric_mind_block = {
                    let fab = fabric_arc.lock().await;
                    let txt = fab.build_unified_mind_context(None, false);
                    if txt.is_empty() {
                        String::new()
                    } else {
                        format!("\n=== SHARED MIND STATE (ACTIVE ACROSS CHAT & STUDIO) ===\n{txt}\n")
                    }
                };

                // Fallback rolling trace (used on step 1 or if a provider lacks persistent --resume sessions):
                // keep last 6 concrete step outputs + compact ledger of earlier steps + all pinned steers
                // so the worker NEVER loses working memory of files it just read!
                let recent_trace = history_log
                    .iter()
                    .rev()
                    .take(6)
                    .rev()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n\n");
                let ledger_block = if step_ledger.is_empty() {
                    String::new()
                } else {
                    format!(
                        "\nPRIOR STEPS THIS SESSION:\n{}\n",
                        step_ledger.join("\n")
                    )
                };
                let pinned_steers_block = if pinned_steers.is_empty() {
                    String::new()
                } else {
                    let uname_upper = settings.effective_user_name().to_ascii_uppercase();
                    let list = pinned_steers
                        .iter()
                        .map(|s| format!("- {s}"))
                        .collect::<Vec<_>>()
                        .join("\n");
                    format!(
                        "\nACTIVE STEERING DIRECTIVES FROM {uname_upper} / MAIN CHAT:\n{list}\n"
                    )
                };
                let brain_feedback_block = if last_studio_brain_cue.is_empty() {
                    String::new()
                } else {
                    format!("\n=== BRAIN-IN-THE-LOOP STUDIO FEEDBACK ===\n{last_studio_brain_cue}\n")
                };

                // Automatically snapshot `/workspace/site` git state so the agent never wastes steps re-checking git
                let live_git_status = if settings.sandbox_github_repo.is_some() {
                    exec_in_sandbox(
                        &settings.sandbox_dir,
                        "if [ -d /workspace/site/.git ]; then cd /workspace/site && git status -sb && git log -n 1 --oneline; fi",
                        "git_probe",
                        "sh",
                        6,
                    )
                    .await
                    .ok()
                    .map(|r| r.stdout.trim().to_string())
                    .filter(|s| !s.is_empty())
                } else {
                    None
                };
                let git_block = live_git_status
                    .map(|g| format!("\nLIVE `/workspace/site` GIT STATE:\n{g}\n"))
                    .unwrap_or_default();

                // Live snapshot of all user-registered interactive sandboxes (zero hardcoded repos!)
                let sandboxes_block = {
                    let eff_sandboxes = settings.effective().sandboxes;
                    if eff_sandboxes.is_empty() {
                        String::new()
                    } else {
                        let mut blocks = Vec::new();
                        for sb in &eff_sandboxes {
                            let base_dir = sb.resolve_dir(&settings.sandbox_dir);
                            let wt_info = if sb.is_contribution_mode() {
                                crate::core::contrib_worktree::ensure_agent_contrib_worktree(
                                    sb,
                                    &settings.sandbox_dir,
                                    &settings.agent_id,
                                )
                                .ok()
                            } else {
                                None
                            };
                            let sb_dir = wt_info
                                .as_ref()
                                .map(|w| w.worktree_dir.clone())
                                .unwrap_or_else(|| base_dir.clone());
                            let kv_key = format!("sandbox_telemetry_{}_v1", sb.id);
                            let tel_line = db
                                .get_kv(&kv_key)
                                .ok()
                                .flatten()
                                .unwrap_or_else(|| "(no live telemetry yet)".to_string());
                            let bench_line = std::fs::read_to_string(sb_dir.join("last_bench.json"))
                                .ok()
                                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                                .map(|v| {
                                    let ok = v.get("passed").and_then(|p| p.as_bool()).unwrap_or(false);
                                    format!("passed={ok}")
                                })
                                .unwrap_or_else(|| "not run".to_string());
                            let repo_str = sb
                                .repo
                                .as_deref()
                                .map(|r| format!(" · `{r}`"))
                                .unwrap_or_default();
                            let bench_note = sb
                                .bench_cmd
                                .as_deref()
                                .map(|c| format!("\n - Gate command (`{c}`): {bench_line} (must pass before committing/pushing changes)."))
                                .unwrap_or_default();
                            let instr_note = sb
                                .instructions
                                .as_deref()
                                .map(|i| format!("\n - Protocol: {i}"))
                                .unwrap_or_default();
                            let path_label = if let Some(ref wt) = wt_info {
                                if wt.isolated {
                                    format!(
                                        "isolated worktree `{}` (shared base `{}`, shared build cache `{}`)",
                                        wt.worktree_dir.display(),
                                        wt.base_dir.display(),
                                        wt.cache_dir.display()
                                    )
                                } else {
                                    match sb.shared_path.as_deref() {
                                        Some(sp) => format!("shared `{sp}` — full read/write co-working"),
                                        None => format!("`/workspace/{}` (host `{}`)", sb.dir, sb_dir.display()),
                                    }
                                }
                            } else {
                                match sb.shared_path.as_deref() {
                                    Some(sp) => format!("shared `{sp}` — full read/write co-working"),
                                    None => format!("`/workspace/{}` (host `{}`)", sb.dir, sb_dir.display()),
                                }
                            };
                            let contrib_note = if sb.is_contribution_mode() {
                                format!(
                                    "\n{}\n",
                                    crate::core::contribution_guard::format_contribution_protocol(
                                        sb,
                                        &sb_dir,
                                        &settings.agent_id,
                                    )
                                )
                            } else {
                                String::new()
                            };
                            blocks.push(format!(
                                "\nREGISTERED SANDBOX — {} ({path_label}{repo_str}, UI `{}`):{instr_note}{bench_note}{contrib_note}\n - Latest telemetry: {}\n",
                                sb.name,
                                sb.entry_url,
                                tel_line.chars().take(360).collect::<String>()
                            ));
                        }
                        blocks.join("")
                    }
                };

                let vision_block = if pending_screenshots.is_empty() {
                    String::new()
                } else {
                    let paths = pending_screenshots
                        .iter()
                        .map(|p| format!("  - `{}`", p.display()))
                        .collect::<Vec<_>>()
                        .join("\n");
                    format!(
                        "\nFRESH DEPLOY SCREENSHOTS READY FOR VISUAL INSPECTION (call `read_file` on these PNGs right now and critique what you actually see!):\n{paths}\n"
                    )
                };

                let anti_spin_nudge = if consecutive_readonly_steps >= 5 {
                    "\nHARD STOP ON RE-READING: You have gone 5+ consecutive steps without editing or writing any file. All files you inspected earlier are ALREADY in your conversation history above. On THIS step you MUST write/patch code or run a concrete gate/benchmark after editing, OR call `<studio_checkpoint>` / `<studio_finish>` now.\n"
                } else if consecutive_readonly_steps >= 3 || repeated_cmd_spin {
                    "\nANTI-SPIN WARNING: You have been reading/re-running inspection commands without modifying any files (or repeating a command you already ran). Stop re-auditing files already in your context — write the experiment/patch, run the verification gate, or checkpoint now.\n"
                } else {
                    ""
                };

                let studio_user = settings.effective_user_name();
                let origin_label = origin.describe_for_prompt(&studio_user);
                let full_spec_block = context_tracker.render_full_spec_block(&goal);
                let initial_channel_block = context_tracker.initial_channel_block();
                let studio_root_dir =
                    crate::core::backchannel::resolve_root_data_dir(&settings.config_path);
                let studio_visible = [
                    goal.as_str(),
                    atelier_block.as_str(),
                    full_spec_block.as_str(),
                    initial_channel_block,
                ];
                let studio_visible_tasks: Vec<u64> = linked_task_id.into_iter().collect();
                let continuity_block =
                    crate::core::cross_room_continuity::build_cross_room_continuity_block(
                        &crate::core::cross_room_continuity::CrossRoomContinuityInput {
                            root_data_dir: &studio_root_dir,
                            db: &db,
                            agent_id: &settings.agent_id,
                            surface: crate::core::cross_room_continuity::ContinuitySurface::Studio {
                                origin_channel: origin.channel(),
                                origin_room_id: origin.room_id(),
                                active_title: studio_snap.title.as_deref(),
                                linked_task_id,
                            },
                            active_studio_title: studio_snap.title.as_deref(),
                            already_visible_texts: &studio_visible,
                            already_visible_task_ids: &studio_visible_tasks,
                            now: Utc::now(),
                            max_chars: None,
                        },
                    )
                    .map(|b| format!("\n{b}\n"))
                    .unwrap_or_default();
                let full_step_prompt = format!(
                    "{studio_self_block}\n\n\
                     {atelier_block}{fabric_mind_block}\n\n\
                     STEP: {step}/{max_steps} (effort={effort})\n\
                     ORIGINATING CHANNEL: {origin_label} (`<studio_finish>` delivers back here)\n\
                     GOAL: {goal}\n\
                     CURRENT PHASE: {next_note}\n\
                     {full_spec_block}{initial_channel_block}{continuity_block}{live_chat_delta_block}{pinned_steers_block}{brain_feedback_block}{git_block}{sandboxes_block}{vision_block}{anti_spin_nudge}{fatigue_nudge}{ledger_block}\n\
                     STUDIO TOOLS (persistent Linux container `subcore-playground` at `/workspace`):\n\
                     - `<studio_status title=\"Short Project Title\" phase=\"Short human status (<= 8 words)\" progress=\"0.45\" />` — updates the live Studio UI card shown to {studio_user} (never dump shell output into chat!).\n\
                     - `<sandbox_write path=\"...\">...</sandbox_write>` — write multi-file code/assets (keep inline files <= 7 KB and close the tag; for larger files write via python/node in `<sandbox_exec>`).\n\
                     - `<sandbox_run lang=\"node|python|bash\" filename=\"...\">...</sandbox_run>` — run a script.\n\
                     - `<sandbox_exec>shell command</sandbox_exec>` — run builds, tests, npm/pip installs, inspect files, `git add/commit/push` (stdout up to 8000 chars).\n\
                     - `<sandbox_bg>command</sandbox_bg>` — launch detached daemon/server on `0.0.0.0:9000..9009`.\n\
                     - `<sandbox_screenshot url=\"https://...\" viewport=\"both|desktop|mobile\" />` — capture real headless-Chrome desktop/mobile PNG screenshots of your live deploy or local preview (`http://127.0.0.1:9000`) so you can visually inspect your own pixels with `read_file` on the next step!\n\
                     - `<craft_note>Reusable architectural insight, technique, or discovery worth remembering in future sessions</craft_note>` — crystallize a lasting lesson onto your Atelier bench.\n\
                     - `<promote_skill name=\"slug\" path=\"/workspace/tools/slug.py\" desc=\"1-line description\" />` — graduate a verified reusable script into a 1-step myelinated tool you can invoke directly from Chat with `<run_skill>`!\n\
                     - `<studio_checkpoint arc=\"slug\" title=\"Arc Title\" vision=\"Big-picture ambition\" dir=\"/workspace/...\" next=\"Exact next frontier for future self\" summary=\"1-line milestone\" draws_from=\"prior-piece-1,prior-piece-2\">Optional note to {studio_user} (or leave empty to pause quietly without spamming chat!)</studio_checkpoint>` — PAUSE an ambitious multi-session arc cleanly so future Studio runs pick up right where you left off!\n\
                     - `<studio_finish arc=\"optional-slug\" summary=\"1-line summary\">Your clean, natural final message to {studio_user}</studio_finish>` — TERMINAL TOOL CALL: invoke this ONLY when the build/arc is genuinely finished & verified (build + push + visual check if deploying) to close the Studio Card, post your final message, and push-notify {studio_user}'s iPhone.\n\n\
                     RECENT STUDIO OUTPUT LOG:\n\
                     {trace}\n\n\
                     LOOP CONTRACT:\n\
                     - This session keeps full multi-turn memory across steps — do NOT re-read files or re-run inspections whose outputs you already saw earlier in this session.\n\
                     - This workbench supports BOTH heavy research (reading code/data, designing falsifiable experiments, running ablations/benchmarks, logging findings) AND engineering/building. Never rush out superficial code just to look busy, and never spin in endless read-only audits.\n\
                     - Keep each step concrete and falsifiable: inspect once -> hypothesize -> write & run experiment/patch -> measure against gates -> keep what improves metrics, revert what doesn't.\n\
                     - On every intermediate step, emit `<studio_status .../>` + your sandbox tools. You will stay in the loop automatically until you call `<studio_checkpoint>` or `<studio_finish>`.\n\
                     - Do NOT shrink hard research problems into throwaway toys to finish in one sitting — use `<studio_checkpoint>` to hand concrete numbers, dead ends, and the next experiment to your future self, and log reusable findings with `<craft_note>`.\n\
                     - NEVER claim you pushed to `origin main` unless you actually ran `git push origin main` and saw exit code 0 in the output.\n\
                     - When a milestone is genuinely complete & verified (tests/benchmarks green), call `<studio_finish summary=\"...\">...</studio_finish>` with a concise 1-3 sentence human summary of what changed and real numbers (NEVER paste full code blocks, file contents, raw diffs, or terminal dumps into chat).",
                    trace = if recent_trace.is_empty() {
                        "(first studio step — inspect `/workspace` or start building)".to_string()
                    } else {
                        recent_trace
                    },
                );

                // When resuming a live `agy` session, send only the concise step delta so the model
                // keeps 100% continuous working memory of all prior reads/edits with fast prompt caching.
                let last_output_only = history_log
                    .last()
                    .cloned()
                    .unwrap_or_else(|| "(no previous output)".to_string());
                let live_body_line = Insula::format_compact_line(&insula_snap);
                let pinned_delta_spec = context_tracker.render_pinned_delta_spec(&goal);
                let delta_step_prompt = format!(
                    "STEP: {step}/{max_steps}\n\
                     {pinned_delta_spec}\n\
                     CURRENT PHASE: {next_note}\n\
                     BODY STATE: {live_body_line}\n\
                     {live_chat_delta_block}{fresh_steer_block}{vision_block}{anti_spin_nudge}{fatigue_nudge}{brain_feedback_block}\n\
                     PREVIOUS STEP OUTPUT:\n\
                     {last_output_only}\n\n\
                     Continue directly from your working memory above (do NOT re-read files you already have in this conversation). Emit `<studio_status .../>` + your sandbox tool tags, or `<studio_checkpoint>` / `<studio_finish>` when ready."
                );

                // Headless Studio sessions cannot answer interactive CLI permission prompts, so
                // always allow tool execution (file/shell/vision) rather than gating it on
                // pending screenshots and triggering auto-deny failures on normal steps.
                let allow_studio_tools = true;
                pending_screenshots.clear();

                let llm_start = Instant::now();
                let mut used_prompt_len = if studio_conv_id.is_some() {
                    delta_step_prompt.len()
                } else {
                    full_step_prompt.len()
                };
                let mut last_progress_emit = Instant::now() - std::time::Duration::from_secs(5);
                let mut last_progress_label = String::new();
                let progress_status = Arc::clone(&studio_status);
                let progress_agent_id = settings.agent_id.clone();
                let progress_agent_name = identity.name.clone();
                let mut on_step_progress = move |ev: crate::cortex::agy::AgentProgressEvent| {
                    if !matches!(ev.kind.as_str(), "tool" | "thinking" | "delta") {
                        return;
                    }
                    let label = ev.label.trim();
                    if label.is_empty()
                        || (label == last_progress_label && last_progress_emit.elapsed().as_secs() < 5)
                        || (ev.kind == "delta" && last_progress_emit.elapsed().as_millis() < 1500)
                    {
                        return;
                    }
                    last_progress_emit = Instant::now();
                    last_progress_label = label.to_string();
                    if let Ok(mut st) = progress_status.try_lock() {
                        if st.active {
                            st.phase = Some(label.to_string());
                            crate::core::backchannel_tasks::publish_studio_loop_status(
                                &progress_agent_id,
                                &progress_agent_name,
                                &st,
                                linked_task_id,
                            );
                        }
                    }
                };
                let step_fut = async {
                    if let Some(ref cid) = studio_conv_id {
                        match generate_with_agy_session_with_progress(
                            &delta_step_prompt,
                            &settings,
                            allow_studio_tools,
                            Some(&effort),
                            Some(timeout_sec),
                            Some(cid),
                            false,
                            &mut on_step_progress,
                        )
                        .await
                        {
                            Ok(res) => Ok(res),
                            Err(err) => {
                                if is_studio_timeout_error(&err) {
                                    Err(err)
                                } else {
                                    warn!(
                                        "Creative studio --resume failed on step {step} ({err}); falling back to fresh session with full rolling trace"
                                    );
                                    cleanup_agy_conversation(&settings, cid);
                                    studio_conv_id = None;
                                    used_prompt_len = full_step_prompt.len();
                                    generate_with_agy_session_with_progress(
                                        &full_step_prompt,
                                        &settings,
                                        allow_studio_tools,
                                        Some(&effort),
                                        Some(timeout_sec),
                                        None,
                                        false,
                                        &mut on_step_progress,
                                    )
                                    .await
                                }
                            }
                        }
                    } else {
                        generate_with_agy_session_with_progress(
                            &full_step_prompt,
                            &settings,
                            allow_studio_tools,
                            Some(&effort),
                            Some(timeout_sec),
                            None,
                            false,
                            &mut on_step_progress,
                        )
                        .await
                    }
                };

                let step_call_res = tokio::select! {
                    biased;
                    _ = async {
                        loop {
                            let notified = studio_cancel_notify.notified();
                            tokio::pin!(notified);
                            notified.as_mut().enable();
                            if studio_cancel.load(Ordering::SeqCst) {
                                break;
                            }
                            notified.await;
                        }
                    } => {
                        if studio_paused_for_rebuild.load(Ordering::SeqCst) {
                            info!("Creative studio loop paused for clean rebuild mid-step {step}");
                            paused_for_rebuild = true;
                        } else {
                            info!("Creative studio loop cancelled mid-step {step}");
                            halted_by_user = true;
                        }
                        break;
                    }
                    res = step_fut => res,
                };

                let raw_step = match step_call_res {
                    Ok((out, returned_cid)) => {
                        if studio_conv_id.is_none() {
                            if let Some(cid) = returned_cid {
                                info!("Creative studio opened persistent agy session {cid}");
                                studio_conv_id = Some(cid);
                            }
                        }
                        consecutive_timeouts = 0;
                        EnergyMeter::record_cortical_call(
                            &db,
                            &settings,
                            "creative_studio",
                            "tier3_full_cortex",
                            llm_start.elapsed().as_micros() as u64,
                            used_prompt_len,
                            out.len(),
                            &effort,
                        );
                        out
                    }
                    Err(err) => {
                        let is_timeout = is_studio_timeout_error(&err);
                        warn!("Creative studio step {step} failed (timeout={is_timeout}): {err}");
                        step_observations.push(StudioStepObservation {
                            step,
                            step_error: Some(err.chars().take(400).collect()),
                            timed_out: is_timeout,
                            ..Default::default()
                        });
                        if is_timeout && consecutive_timeouts < 2 && step < max_steps {
                            consecutive_timeouts += 1;
                            if let Some(cid) = studio_conv_id.take() {
                                warn!(
                                    "Resetting timed-out Creative studio agy session {cid} before retrying after step {step}"
                                );
                                cleanup_agy_conversation(&settings, &cid);
                            }
                            let brief_err: String = err.chars().take(180).collect();
                            history_log.push(format!(
                                "=== STEP {step} TIMED OUT ===\n\
                                 Reason: {brief_err}\n\
                                 That step hit the turn limit or stalled. Break the next step into a smaller, faster single-file edit or command and continue cleanly."
                            ));
                            next_note = format!("Retrying step {step} in smaller chunks…");
                            continue;
                        }
                        fatal_error = Some(err.clone());
                        final_message = Some(format!(
                            "Hit a snag in the studio on step {step} ({err}) — everything up to step {} is saved in `/workspace`.",
                            step.saturating_sub(1)
                        ));
                        break;
                    }
                };

                let parsed_studio = extract_studio_tags(&raw_step);
                let after_ident = extract_and_apply_identity_tags_with_sync(
                    &parsed_studio.cleaned_reply,
                    &db,
                    &settings,
                );
                let after_priv =
                    extract_and_apply_private_notes(&after_ident, &settings.inner_notebook_path);
                let after_pl = extract_and_apply_playlist_tags(&after_priv, &settings, &db).await;
                let (after_perm, perm_reqs) = crate::core::permissions::extract_permission_request_tags(&after_pl);
                let mut perm_notes = Vec::new();
                if !perm_reqs.is_empty() {
                    let file_cfg = crate::config::load_file_config(&crate::core::permissions::host_permissions_config_path(&settings.config_path));
                    if let Ok(mut q) = permission_requests.lock() {
                        for req in perm_reqs {
                            let outcome = q.process_request(
                                &settings.agent_id, Some(&identity.name), req.scope, &req.target,
                                &req.reason, Some("studio"), &file_cfg.permission_approvals,
                            );
                            if let crate::core::permissions::PermissionCheckOutcome::Queued(ref queued) = outcome {
                                let _ = brain_tx.send(BrainActivationEvent {
                                    timestamp: Utc::now(), organ: "permissions".into(), intensity: 0.85, valence: 0.0,
                                    label: format!("Permission requested: {}", queued.scope.as_str()), detail: queued.target.clone(),
                                });
                            }
                            perm_notes.push(crate::core::permissions::format_outcome_log_line(&req, &outcome));
                        }
                    }
                }
                let eff_now = settings.effective();
                let mut sb_res = extract_and_apply_sandbox_tags_with_log(
                    &after_perm, &settings.sandbox_dir, &settings.gallery_dir, &eff_now.sandboxes, &settings.agent_id,
                ).await;
                if !perm_notes.is_empty() {
                    let prefix = perm_notes.join("\n");
                    sb_res.execution_log = if sb_res.execution_log.trim().is_empty() { prefix } else { format!("{prefix}\n{}", sb_res.execution_log) };
                }

                repeated_cmd_spin = false;
                if !sb_res.wrote_files && !sb_res.executed_commands.is_empty() {
                    let sig = sb_res.executed_commands.join(" && ");
                    if recent_cmd_sigs.iter().any(|prev| prev == &sig) {
                        repeated_cmd_spin = true;
                    }
                    if recent_cmd_sigs.len() >= 6 {
                        recent_cmd_sigs.pop_front();
                    }
                    recent_cmd_sigs.push_back(sig);
                }
                if sb_res.wrote_files {
                    wrote_any_files = true;
                    consecutive_readonly_steps = 0;
                } else if sb_res.had_actions {
                    consecutive_readonly_steps += 1;
                }
                let step_failed = execution_log_has_failure(&sb_res.execution_log);
                if step_failed {
                    step_observations.push(StudioStepObservation {
                        step,
                        execution_log: sb_res.execution_log.chars().take(12_000).collect(),
                        step_error: None,
                        timed_out: sb_res.execution_log.contains("timed_out=true"),
                    });
                }
                let step_outcome_kind = if step_failed {
                    "error"
                } else if sb_res.wrote_files && !sb_res.captured_screenshots.is_empty() {
                    "breakthrough"
                } else if sb_res.wrote_files {
                    "progress"
                } else if consecutive_readonly_steps >= 2 || !sb_res.had_actions {
                    "stagnant"
                } else {
                    "progress"
                };

                // Feed every Studio step's concrete outcome straight into PatternFabric + EndocrineField
                // so the whole brain learns craft patterns, feels build frustration/breakthroughs, and
                // builds receptor fatigue against repetitive polishing!
                {
                    let step_phase_txt = parsed_studio
                        .status_update
                        .as_ref()
                        .and_then(|u| u.phase.as_deref())
                        .or(parsed_studio.continue_note.as_deref())
                        .unwrap_or(&next_note);
                    let step_gist: String = format!("{goal} — {step_phase_txt} ({step_outcome_kind})")
                        .chars()
                        .take(160)
                        .collect();
                    let step_ctx = SensoryContextInput {
                        text: format!(
                            "{step_gist} {}",
                            sb_res.execution_log.chars().take(180).collect::<String>()
                        ),
                        valence: match step_outcome_kind {
                            "breakthrough" => 0.48,
                            "progress" => 0.20,
                            "error" => -0.42,
                            _ => -0.05,
                        },
                        arousal: if step_failed { 0.68 } else { 0.52 },
                        ..Default::default()
                    };
                    let step_vec = AssociativeMemory::encode_sensory_context(&step_ctx, Local::now());
                    let fb = {
                        let mut fab = fabric_arc.lock().await;
                        let f = fab.step_studio_feedback(
                            &step_vec,
                            &step_gist,
                            step_outcome_kind,
                            Local::now(),
                            Utc::now(),
                            false,
                        );
                        fab.save(&db);
                        f
                    };
                    {
                        let mut ins = insula_arc.lock().await;
                        if step_failed {
                            ins.on_friction_event(0.08);
                        }
                        let end = &mut ins.state.endocrine;
                        let bounded_strain_delta = (fb.strain_delta as f64).clamp(-0.10, 0.08);
                        end.levels[crate::core::substrate::dynamics::EndocrineField::STRAIN] =
                            (end.levels[crate::core::substrate::dynamics::EndocrineField::STRAIN]
                                + bounded_strain_delta)
                                .clamp(0.0, 0.58);
                        end.levels[crate::core::substrate::dynamics::EndocrineField::DRIVE] =
                            (end.levels[crate::core::substrate::dynamics::EndocrineField::DRIVE]
                                + fb.drive_delta as f64)
                                .clamp(0.0, 1.0);
                        if let Ok(json) = serde_json::to_string(&ins.state) {
                            let _ = db.set_kv(INSULA_STATE_KV_KEY, &json);
                        }
                    }
                    let lessons_str = if fb.active_lessons.is_empty() {
                        String::new()
                    } else {
                        format!(
                            "\nResonating craft memory: {}",
                            fb.active_lessons.join(" | ")
                        )
                    };
                    last_studio_brain_cue = format!("{}{lessons_str}", fb.felt_cue);
                }
                if !sb_res.captured_screenshots.is_empty() {
                    pending_screenshots.extend(sb_res.captured_screenshots.clone());
                    super::studio_handoff::record_session_screenshots(
                        &mut session_screenshots,
                        &sb_res.captured_screenshots,
                    );
                }

                // Update live Studio UI card state cleanly
                {
                    let mut st = studio_status.lock().await;
                    if let Some(ref upd) = parsed_studio.status_update {
                        if let Some(ref t) = upd.title {
                            st.title = Some(t.clone());
                        }
                        if let Some(ref p) = upd.phase {
                            st.phase = Some(p.clone());
                            st.last_note = Some(p.clone());
                        }
                        if let Some(pr) = upd.progress {
                            st.progress = Some(pr);
                        }
                    }
                    for url in &sb_res.playable_urls {
                        if !st.artifacts.contains(url) {
                            st.artifacts.push(url.clone());
                        }
                    }
                    let phase_label = parsed_studio
                        .status_update
                        .as_ref()
                        .and_then(|u| u.phase.clone())
                        .or_else(|| parsed_studio.continue_note.clone())
                        .or_else(|| parsed_studio.finish.as_ref().and_then(|f| f.summary.clone()))
                        .unwrap_or_else(|| format!("Step {step}"));
                    let step_action_kind = if sb_res.wrote_files {
                        "Edited / wrote files"
                    } else if sb_res.ran_scripts {
                        "Ran script / benchmark"
                    } else if sb_res.had_actions {
                        "Read / inspected workspace"
                    } else {
                        "Planning / reviewing"
                    };
                    st.recent_steps.push(StudioStepLog {
                        step,
                        phase: phase_label.clone(),
                        summary: step_action_kind.to_string(),
                        timestamp: Utc::now(),
                    });
                    crate::core::backchannel_tasks::publish_studio_loop_status(
                        &settings.agent_id,
                        &identity.name,
                        &st,
                        linked_task_id,
                    );
                    if st.recent_steps.len() > 8 {
                        let excess = st.recent_steps.len() - 8;
                        st.recent_steps.drain(0..excess);
                    }
                    step_ledger.push(format!("- step {step}: {phase_label} [{step_action_kind}]"));
                    if step_ledger.len() > 24 {
                        step_ledger.remove(0);
                    }

                    // Publish concrete working-memory note so Main Chat the agent knows exact findings,
                    // numbers, and files touched in first person (never just a 5-word phase label).
                    let thought_clean: String = sb_res
                        .cleaned_reply
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .chars()
                        .take(260)
                        .collect();
                    let out_tail: String = {
                        let raw = sb_res.execution_log.trim();
                        let len = raw.chars().count();
                        if len <= 380 {
                            raw.to_string()
                        } else {
                            let head: String = raw.chars().take(160).collect();
                            let tail: String = raw.chars().skip(len.saturating_sub(200)).collect();
                            format!("{head} … {tail}")
                        }
                    };
                    {
                        let mut notes = studio_notes.lock().await;
                        if notes.len() >= 6 {
                            notes.pop_front();
                        }
                        notes.push_back(StudioWorkingNote {
                            step,
                            phase: phase_label.clone(),
                            action_kind: step_action_kind.to_string(),
                            thought: thought_clean.clone(),
                            output_excerpt: out_tail.clone(),
                            timestamp: Utc::now(),
                        });
                    }
                    if sb_res.wrote_files || sb_res.ran_scripts {
                        let _ = db.insert_episodic_event(
                            "studio_step",
                            &serde_json::json!({
                                "step": step,
                                "phase": phase_label,
                                "action": step_action_kind,
                                "note": thought_clean,
                                "output": out_tail,
                            })
                            .to_string(),
                        );
                    }
                }

                let step_summary = format!(
                    "=== STEP {step} RESULT ===\nAGENT NOTE: {}\nSANDBOX OUTPUT:\n{}",
                    sb_res.cleaned_reply.chars().take(500).collect::<String>(),
                    if sb_res.execution_log.is_empty() {
                        "(no sandbox commands executed)".to_string()
                    } else {
                        sb_res.execution_log.clone()
                    }
                );
                history_log.push(step_summary);

                let (after_promote_clean, promoted_skills) =
                    extract_promote_skill_tags(&parsed_studio.cleaned_reply);
                if !promoted_skills.is_empty() {
                    let now_p = Utc::now();
                    let now_loc = Local::now();
                    for (slug, script_path, desc) in &promoted_skills {
                        {
                            let mut fab = fabric_arc.lock().await;
                            fab.register_myelinated_skill(slug, desc, script_path, now_loc, now_p);
                            fab.save(&db);
                        }
                        let _ = brain_tx.send(BrainActivationEvent {
                            timestamp: now_p,
                            organ: "fabric".to_string(),
                            intensity: 0.90,
                            valence: 0.60,
                            label: format!("Myelinated tool graduated: {slug}"),
                            detail: desc.clone(),
                        });
                    }
                }
                let _ = after_promote_clean;

                if !parsed_studio.craft_notes.is_empty() {
                    let cur_title = studio_status.lock().await.title.clone();
                    for note in &parsed_studio.craft_notes {
                        crate::core::atelier::Atelier::record_craft_lesson(
                            &db,
                            note,
                            cur_title.as_deref(),
                            Utc::now(),
                        );
                        let _ = db.insert_episodic_event(
                            "craft_lesson",
                            &serde_json::json!({ "lesson": note, "arc": cur_title }).to_string(),
                        );
                    }
                }
                if let Some(first_url) = sb_res.playable_urls.last() {
                    if let Some(rest) = first_url.strip_prefix("/sandbox/") {
                        if let Some(dir) = rest.split('/').next() {
                            if !dir.is_empty() {
                                last_touched_dir = Some(format!("/workspace/{dir}"));
                            }
                        }
                    }
                }

                // Multi-session checkpoint: pause an ambitious arc cleanly for future sittings!
                if let Some(cp) = parsed_studio.checkpoint {
                    checkpointed_cleanly = true;
                    let fallback_title = studio_status.lock().await.title.clone();
                    let cur_title = cp
                        .title
                        .clone()
                        .or(fallback_title)
                        .unwrap_or_else(|| "Ongoing Arc".to_string());
                    let arc_slug = cp.arc.clone().unwrap_or_else(|| cur_title.clone());
                    let milestone = cp
                        .summary
                        .clone()
                        .unwrap_or_else(|| next_note.clone());
                    let next_frontier = cp
                        .next
                        .clone()
                        .unwrap_or_else(|| "Continue pushing the arc forward.".to_string());
                    let dir = cp.dir.clone().or_else(|| last_touched_dir.clone());
                    let (saved_arc, nov) = crate::core::atelier::Atelier::checkpoint_arc(
                        &db,
                        &arc_slug,
                        &cur_title,
                        cp.vision.as_deref(),
                        dir.as_deref(),
                        &milestone,
                        &next_frontier,
                        cp.draws_from.clone(),
                        Utc::now(),
                    );
                    let (handoff_steps, handoff_files) = {
                        let st = studio_status.lock().await;
                        let steps = st
                            .recent_steps
                            .iter()
                            .map(|s| format!("step {}: {} — {}", s.step, s.phase, s.summary))
                            .collect::<Vec<_>>();
                        (steps, st.artifacts.clone())
                    };
                    let handoff_prose = if !cp.message.trim().is_empty() {
                        Some(cp.message.clone())
                    } else {
                        Some(format!("Cleared: {milestone}. Next: {next_frontier}"))
                    };
                    crate::core::atelier::Atelier::record_handoff_state(
                        &db,
                        &saved_arc.slug,
                        handoff_files,
                        handoff_steps,
                        handoff_prose,
                    );
                    checkpoint_novelty = Some((nov, saved_arc.sessions > 1 || !saved_arc.draws_from.is_empty()));
                    final_summary = Some(format!(
                        "Checkpointed session #{} — next: {}",
                        saved_arc.sessions,
                        saved_arc.current_frontier.chars().take(72).collect::<String>()
                    ));
                    let _ = InternalMonologue::log_impulse(
                        &db,
                        "thought",
                        &format!("Atelier checkpoint · {}", saved_arc.slug),
                        &format!(
                            "Paused \"{}\" after session #{} ({}). Next frontier: {}",
                            saved_arc.title, saved_arc.sessions, milestone, saved_arc.current_frontier
                        ),
                        None,
                        false,
                        Utc::now(),
                    );
                    let _ = db.insert_episodic_event(
                        "atelier_checkpoint",
                        &serde_json::json!({
                            "slug": saved_arc.slug,
                            "title": saved_arc.title,
                            "session": saved_arc.sessions,
                            "milestone": milestone,
                            "next": saved_arc.current_frontier,
                        })
                        .to_string(),
                    );
                    if !cp.message.trim().is_empty() {
                        final_message = Some(cp.message);
                    }
                    break;
                }

                // Explicit terminal tool call ends the studio session cleanly
                if let Some(fin) = parsed_studio.finish {
                    completed_cleanly = true;
                    finished_arc_slug = fin.arc.clone();
                    final_summary = fin.summary.clone();
                    let msg = if !fin.message.trim().is_empty() {
                        fin.message
                    } else if !sb_res.cleaned_reply.trim().is_empty() {
                        sb_res.cleaned_reply
                    } else {
                        fin.summary
                            .unwrap_or_else(|| "Finished the studio session.".to_string())
                    };
                    final_message = Some(msg);
                    break;
                }

                let has_work_signal = sb_res.had_actions
                    || parsed_studio.status_update.is_some()
                    || parsed_studio.continue_note.is_some();
                if has_work_signal {
                    idle_steps = 0;
                    next_note = parsed_studio
                        .status_update
                        .as_ref()
                        .and_then(|u| u.phase.clone())
                        .or(parsed_studio.continue_note)
                        .unwrap_or_else(|| format!("Continuing step {}", step + 1));
                } else {
                    idle_steps += 1;
                    if idle_steps >= 2 {
                        final_message = Some(sb_res.cleaned_reply);
                        break;
                    }
                    next_note = "Call <studio_finish> if done, or continue building.".to_string();
                }

                if step == max_steps {
                    final_message = Some(format!(
                        "Hit the {max_steps}-step studio checkpoint on \"{}\" — tell me if you want me to keep going.",
                        studio_status
                            .lock()
                            .await
                            .title
                            .clone()
                            .unwrap_or_else(|| goal.chars().take(60).collect())
                    ));
                }
            }

            if let Some(ref cid) = studio_conv_id {
                cleanup_agy_conversation(&settings, cid);
            }

            // When paused for a clean local rebuild, exit quietly without penalizing insula,
            // marking active commitments abandoned, or emitting a spurious `studio_halt` card —
            // `hub_rebuild` has snapshotted this session into `restart_handoff.json` for resume.
            if paused_for_rebuild {
                {
                    let mut st = studio_status.lock().await;
                    st.active = false;
                    st.phase = Some("Paused for clean rebuild…".to_string());
                }
                crate::core::backchannel_tasks::register_live_studio(&settings.agent_id, false);
                _active_guard.disarm();
                return;
            }

            let (finished_title, finished_steps, primary_artifact, finished_artifacts) = {
                let mut st = studio_status.lock().await;
                let t = st.title.clone().unwrap_or_else(|| "Creative Studio".to_string());
                let s = st.step;
                let art = st.artifacts.last().cloned();
                let all_arts = st.artifacts.clone();
                st.active = false;
                st.progress = Some(if halted_by_user || checkpointed_cleanly {
                    st.progress.unwrap_or(0.5)
                } else {
                    1.0
                });
                st.phase = Some(
                    if halted_by_user {
                        "Halted"
                    } else if checkpointed_cleanly {
                        "Checkpointed"
                    } else {
                        "Finished"
                    }
                    .to_string(),
                );
                st.last_note = st.phase.clone();
                (t, s, art, all_arts)
            };
            crate::core::backchannel_tasks::register_live_studio(&settings.agent_id, false);
            _active_guard.disarm();

            // If fatigue or max_steps ended a run before `<studio_finish>`, record a stall-aware
            // checkpoint (NEVER overwriting `vision` with recursive goal wrappers, and auto-pausing
            // after 3 consecutive stalled/exhausted retries!).
            let (build_novelty, compounded_arc) = if let Some(pair) = checkpoint_novelty {
                pair
            } else if wrote_any_files && !completed_cleanly && !halted_by_user {
                let (saved_arc, nov) = crate::core::atelier::Atelier::checkpoint_arc_with_stall(
                    &db,
                    &finished_title,
                    &finished_title,
                    None,
                    last_touched_dir.as_deref(),
                    &format!("Progressed through step {finished_steps} ({next_note})"),
                    &format!("Resume from: {next_note}"),
                    Vec::new(),
                    fatigue_aborted,
                    Utc::now(),
                );
                let (handoff_steps, handoff_files) = {
                    let st = studio_status.lock().await;
                    let steps = st
                        .recent_steps
                        .iter()
                        .map(|s| format!("step {}: {} — {}", s.step, s.phase, s.summary))
                        .collect::<Vec<_>>();
                    (steps, st.artifacts.clone())
                };
                crate::core::atelier::Atelier::record_handoff_state(
                    &db,
                    &saved_arc.slug,
                    handoff_files,
                    handoff_steps,
                    Some(format!(
                        "Auto-handoff at step {finished_steps}: {next_note}"
                    )),
                );
                checkpointed_cleanly = true;
                (nov, !fatigue_aborted && saved_arc.sessions > 1)
            } else if wrote_any_files && !fatigue_aborted {
                let summary_str = final_summary
                    .as_deref()
                    .or(final_message.as_deref())
                    .unwrap_or(&finished_title);
                let pair = crate::core::atelier::Atelier::record_finished_build(
                    &db,
                    &finished_title,
                    summary_str,
                    last_touched_dir.as_deref(),
                    finished_arc_slug.as_deref(),
                    Utc::now(),
                );
                let _ = db.insert_episodic_event(
                    "atelier_shipped",
                    &serde_json::json!({
                        "title": finished_title,
                        "summary": summary_str.chars().take(180).collect::<String>(),
                        "novelty": pair.0,
                        "compounded": pair.1,
                    })
                    .to_string(),
                );
                pair
            } else {
                (0.20, false)
            };

            // Pure-Rust post-run distillation: extract concrete toolchain, test, or repo failure
            // patterns into deduplicated, capped Atelier lessons so future runs avoid repeating them.
            let distilled_lessons = distill_and_record_run_lessons(
                &db,
                &StudioRunDistillInput {
                    title: &finished_title,
                    arc_slug: finished_arc_slug.as_deref(),
                    completed_cleanly,
                    checkpointed_cleanly,
                    halted_by_user,
                    fatigue_aborted,
                    final_error: fatal_error.as_deref(),
                    steps: &step_observations,
                },
                Utc::now(),
            );
            if !distilled_lessons.is_empty() {
                let _ = db.insert_episodic_event(
                    "studio_lessons_distilled",
                    &serde_json::json!({
                        "title": finished_title,
                        "completed_cleanly": completed_cleanly,
                        "count": distilled_lessons.len(),
                        "lessons": distilled_lessons.iter().map(|l| &l.summary).collect::<Vec<_>>(),
                    })
                    .to_string(),
                );
            }

            let (studio_outcome_reward, studio_insula_snap) = {
                let mut ins = insula_arc.lock().await;
                let productive_finish = wrote_any_files && !fatigue_aborted && !halted_by_user;
                ins.on_studio_finished_with_novelty(
                    productive_finish,
                    build_novelty,
                    compounded_arc && productive_finish,
                    Utc::now(),
                );
                // Honest metabolic & habituation feedback:
                // - Fatigue crashes or zero-write spins yield NEGATIVE reward + mild frustration
                //   so the agent never learns to launch builds on an empty tank!
                // - Always apply closed-loop satiation after Studio so the agent naturally switches
                //   activities or rests instead of grinding back-to-back all night!
                let outcome_reward = if fatigue_aborted {
                    ins.on_friction_event(0.32);
                    -0.42
                } else if !wrote_any_files || halted_by_user {
                    -0.25
                } else if compounded_arc {
                    (0.65 + 0.30 * build_novelty).clamp(0.55, 0.95)
                } else {
                    (0.15 + 0.72 * build_novelty).clamp(0.15, 0.87)
                };
                ins.observe_action_outcome("build_studio", outcome_reward, false);
                ins.apply_closed_loop_feedback("build_studio", outcome_reward);
                let snap = ins.snapshot(Utc::now());
                if let Ok(json) = serde_json::to_string(&ins.state) {
                    let _ = db.set_kv(INSULA_STATE_KV_KEY, &json);
                }
                (outcome_reward, snap)
            };

            // Bind this Studio session as an action-linked sensory engram so later praise or
            // critique from the user naturally performs delayed Hebbian reconsolidation back onto
            // The agent's learned `build_studio` conjunctive weights!
            {
                let dir_note = last_touched_dir
                    .as_deref()
                    .map(|d| format!(" in {d}"))
                    .unwrap_or_default();
                let desc = final_summary
                    .as_deref()
                    .or(final_message.as_deref())
                    .unwrap_or(&next_note);
                let engram_summary = format!(
                    "Studio build \"{finished_title}\"{dir_note}: {}",
                    desc.chars().take(150).collect::<String>()
                );
                let engram_ctx = SensoryContextInput {
                    text: format!("{finished_title} {dir_note} {desc}"),
                    speaker_key: None,
                    speaker_label: None,
                    music_cue: None,
                    location_vibe: Some("studio".to_string()),
                    insula: Some(studio_insula_snap.clone()),
                    valence: studio_outcome_reward,
                    arousal: if fatigue_aborted { 0.30 } else { 0.65 },
                };
                let _ = AssociativeMemory::record_action_engram(
                    &db,
                    &engram_ctx,
                    &engram_summary,
                    Some("build_studio".to_string()),
                    Some(launch_policy_features.clone()),
                    Local::now(),
                    Utc::now(),
                );
                let studio_vec = AssociativeMemory::encode_sensory_context(&engram_ctx, Local::now());
                {
                    let mut fab = fabric_arc.lock().await;
                    fab.mitosis_or_fold(
                        &studio_vec,
                        &engram_summary,
                        "sensory",
                        None,
                        studio_outcome_reward as f32,
                        if fatigue_aborted { 0.30 } else { 0.65 },
                        Some("build_studio".to_string()),
                        Some(launch_policy_features),
                        None,
                        Utc::now(),
                        false,
                    );
                    // Partial tension relief only: unresolved multi-day obsessions survive sleep cycles!
                    fab.update_tension_after_studio(
                        &studio_vec,
                        wrote_any_files && !fatigue_aborted,
                        fatigue_aborted,
                    );
                    fab.save(&db);
                }
            }

            crate::core::backchannel_tasks::reconcile_studio_run_end(
                &bc_root_for_tasks,
                crate::core::backchannel_tasks::StudioEndContext {
                    linked_task_id,
                    agent_id: &settings.agent_id,
                    finished_title: &finished_title,
                    completed_cleanly,
                    checkpointed_cleanly,
                    halted_by_user,
                    fatigue_aborted,
                    wrote_any_files,
                    final_summary: final_summary.as_deref(),
                    final_message: final_message.as_deref(),
                    step_ledger: &step_ledger,
                },
            );
            super::commitment_loop::reconcile_commitment_after_studio(
                &db,
                &finished_title,
                linked_task_id,
                completed_cleanly,
                checkpointed_cleanly,
                halted_by_user,
                final_summary.as_deref(),
            );

            let studio_sub = super::studio_handoff::resolve_studio_subtitle(
                final_summary,
                halted_by_user,
                checkpointed_cleanly,
                completed_cleanly,
                finished_steps,
            );

            // Run the Studio wrap-up through a mindful voice/context handoff pass (supporting
            // inline screenshot/image attachments and falling back cleanly to the sanitized raw
            // summary on error) before delivering back to the originating chat/channel.
            super::studio_handoff::deliver_studio_handoff(
                super::studio_handoff::StudioHandoffInput {
                    finished_title,
                    goal,
                    finished_steps,
                    halted_by_user,
                    checkpointed_cleanly,
                    completed_cleanly,
                    fatigue_aborted,
                    wrote_any_files,
                    studio_sub,
                    raw_final_message: final_message,
                    primary_artifact,
                    artifacts: finished_artifacts,
                    captured_screenshots: session_screenshots,
                    recent_step_lines: step_ledger,
                    last_touched_dir,
                    insula_snapshot: studio_insula_snap,
                    origin,
                },
                &settings,
                &db,
                &fabric_arc,
                &brain_tx,
            )
            .await;

            super::commitment_loop::wake_agency_if_work_pending(
                &db,
                &bc_root_for_tasks,
                &settings.agent_id,
                &agency_wake,
            );
        });

        true
    }
}

/// Recognizes timeout / idle-stall errors across CLI and API backends (including
/// `agy`'s `[agy] print timeout after ... with turn in progress` exit status 3).
fn is_studio_timeout_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("deadline_exceeded")
        || lower.contains("print_timeout")
        || lower.contains("print timeout")
        || lower.contains("timed out")
        || lower.contains("went idle for")
        || (lower.contains("exceeded ") && lower.contains("total limit"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_agy_print_timeout_and_streaming_stall_errors() {
        assert!(is_studio_timeout_error(
            "agy exited with status exit status: 3: [agy] print timeout after 5m0s with turn in progress; returning partial output"
        ));
        assert!(is_studio_timeout_error(
            "Request went idle for 300s with no output"
        ));
        assert!(is_studio_timeout_error(
            "Request exceeded 600s total limit"
        ));
        assert!(is_studio_timeout_error(
            "Codex CLI went idle for 180s with no output"
        ));
        assert!(is_studio_timeout_error(
            "Claude Code CLI exceeded 600s total limit"
        ));
        assert!(is_studio_timeout_error("DEADLINE_EXCEEDED"));
        assert!(is_studio_timeout_error("print_timeout"));
        assert!(is_studio_timeout_error("Request timed out after 300s"));

        assert!(!is_studio_timeout_error(
            "agy exited with status exit status: 1: unknown flag --print-timeout"
        ));
        assert!(!is_studio_timeout_error(
            "agy exited with status exit status: 1: conversation not found"
        ));
    }

    #[test]
    fn sanitizes_giant_code_blocks_and_raw_diffs_from_chat_summaries() {
        let noisy = "Updated the reservoir damping.\n```js\nline1\nline2\nline3\nline4\nline5\nline6\nline7\nline8\nline9\nline10\nline11\nline12\n```\nAll 5 gates green.\ndiff --git a/engine.js b/engine.js\n--- a/engine.js\n+++ b/engine.js\n@@ -1,2 +1,2 @@\n-old\n+new\n";
        let cleaned = sanitize_studio_chat_message(noisy);
        assert!(cleaned.contains("Updated the reservoir damping."));
        assert!(cleaned.contains("All 5 gates green."));
        assert!(!cleaned.contains("line12"));
        assert!(!cleaned.contains("diff --git"));
    }
}
