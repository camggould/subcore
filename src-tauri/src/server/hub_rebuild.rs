use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use tracing::{info, warn};

use crate::AppState;

use super::hub::AgentHub;

/// Panic-safe guard ensuring `restart_recovery_pending` is always cleared and `agency_wake`
/// notified even if post-restart recovery returns early or panics.
struct RestartRecoveryGuard {
    agents: Vec<(String, Arc<AppState>)>,
}

impl RestartRecoveryGuard {
    fn new(agents: Vec<(String, Arc<AppState>)>) -> Self {
        Self { agents }
    }

    fn release_agent(&mut self, agent_id: &str) {
        if let Some(pos) = self.agents.iter().position(|(id, _)| id == agent_id) {
            let (_, st) = self.agents.remove(pos);
            st.restart_recovery_pending.store(false, Ordering::SeqCst);
            st.agency_wake.notify_one();
        }
    }
}

impl Drop for RestartRecoveryGuard {
    fn drop(&mut self) {
        for (_, st) in self.agents.drain(..) {
            st.restart_recovery_pending.store(false, Ordering::SeqCst);
            st.agency_wake.notify_one();
        }
    }
}

/// Fallback when an interrupted Studio session cannot immediately respawn post-rebuild (for
/// example if a user manually launched another Studio session during the startup grace window):
/// revert any matching `Dispatched` commitment back to `Pending` without touching unrelated
/// active commitments, or enqueue a fresh `StudioDelegate` commitment so the work is never lost.
fn requeue_unresumed_studio(
    st: &AppState,
    paused: &crate::core::local_rebuild::InterruptedStudio,
    resume_goal: String,
    running_sha: &str,
    resume_origin: &crate::core::studio_origin::StudioOrigin,
) {
    let now = chrono::Utc::now();
    let mut q = crate::core::commitment::load_commitments(&st.db);
    let mut reverted_existing = false;
    for item in &mut q.items {
        if item.status == crate::core::commitment::CommitmentStatus::Dispatched
            && item.title.eq_ignore_ascii_case(&paused.title)
        {
            item.status = crate::core::commitment::CommitmentStatus::Pending;
            item.last_attempt_at = None;
            item.updated_at = now;
            item.note = Some(format!(
                "Re-queued after rebuild to {running_sha} (Studio slot busy)"
            ));
            reverted_existing = true;
        }
    }
    if reverted_existing {
        crate::core::commitment::save_commitments(&st.db, &q);
        st.agency_wake.notify_one();
        return;
    }
    let _ = st.enqueue_subcortex_commitment(crate::core::commitment::EnqueueCommitmentRequest {
        title: paused.title.clone(),
        goal: resume_goal,
        phase: format!("Queued rebuild recovery on {running_sha}"),
        channel: resume_origin.channel(),
        room_id: resume_origin.room_id().map(str::to_string),
        peer_id: resume_origin.peer_id().map(str::to_string),
        peer_name: resume_origin.peer_name().map(str::to_string),
        source: crate::core::commitment::CommitmentSource::StudioDelegate,
        linked_task_id: None,
        prompt_context: None,
    });
}

impl AgentHub {
    /// Listen for validated agent-triggered `<rebuild_app />` requests dispatched from DM or Backchannel.
    pub(super) fn spawn_rebuild_listener(hub: Arc<Self>) {
        tokio::spawn(async move {
            let mut rx = crate::core::local_rebuild::rebuild_bus().subscribe();
            loop {
                match rx.recv().await {
                    Ok(req) => {
                        if let Err(err) = Arc::clone(&hub).start_local_rebuild(req).await {
                            warn!("Agent-triggered local rebuild declined: {err}");
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }

    /// Gracefully quiesce all running agents, pause active Studio loops with full goal snapshots,
    /// flush SQLite WALs & insula state, stop managed `totemd`, and persist `restart_handoff.json`.
    async fn prepare_graceful_shutdown(
        &self,
        req: &crate::core::local_rebuild::RebuildRequest,
        staged: &crate::core::local_rebuild::StagedRebuild,
    ) -> Result<(), String> {
        let entries: Vec<(crate::config::AgentProfile, Arc<AppState>)> = self
            .entries
            .read()
            .map(|m| {
                m.values()
                    .map(|e| (e.profile.clone(), Arc::clone(&e.state)))
                    .collect()
            })
            .unwrap_or_default();

        let mut interrupted_studios = Vec::new();
        let mut paused_states: Vec<Arc<AppState>> = Vec::new();
        for (prof, st) in &entries {
            // Capture and cleanly pause any active Studio session so it resumes automatically post-boot
            // without marking its commitment abandoned or posting a spurious `studio_halt` card.
            {
                let mut studio = st.studio_status.lock().await;
                if studio.active {
                    st.studio_paused_for_rebuild.store(true, Ordering::SeqCst);
                    st.studio_cancel.store(true, Ordering::SeqCst);
                    st.studio_cancel_notify.notify_waiters();
                    interrupted_studios.push(crate::core::local_rebuild::InterruptedStudio {
                        agent_id: prof.id.clone(),
                        agent_name: crate::load_agent_identity(&st.db).name,
                        title: studio
                            .title
                            .clone()
                            .unwrap_or_else(|| "Active Studio session".to_string()),
                        goal: studio
                            .goal
                            .clone()
                            .unwrap_or_else(|| "Continue active workbench task".to_string()),
                        step: studio.step,
                        max_steps: studio.max_steps,
                        last_note: studio.last_note.clone(),
                        origin: studio.origin.clone(),
                    });
                    studio.phase = Some("Paused for clean rebuild…".to_string());
                    paused_states.push(Arc::clone(st));
                }
            }
        }

        // Wait briefly for paused Studio loops to unwind cleanly before flushing insula & WALs.
        if !paused_states.is_empty() {
            let deadline = tokio::time::Instant::now() + Duration::from_millis(500);
            loop {
                let mut any_active = false;
                for st in &paused_states {
                    if st.studio_status.lock().await.active {
                        any_active = true;
                        break;
                    }
                }
                if !any_active || tokio::time::Instant::now() >= deadline {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        }

        for (_prof, st) in &entries {
            // Persist latest insula state & checkpoint SQLite WAL so zero state is lost.
            {
                let ins = st.insula.lock().await;
                if let Ok(json) = serde_json::to_string(&ins.state) {
                    let _ = st.db.set_kv(crate::INSULA_STATE_KV_KEY, &json);
                }
            }
            st.db.checkpoint_wal();
        }

        crate::actuators::totem::stop_managed_totemd().await;

        let handoff = crate::core::local_rebuild::RestartHandoff {
            triggered_by: req.triggered_by.clone(),
            triggered_by_agent_id: req.triggered_by_agent_id.clone(),
            channel: req.channel.clone(),
            reason: req.reason.clone(),
            from_sha: crate::core::local_rebuild::RUNNING_GIT_SHA.to_string(),
            target_sha: staged.target_sha.clone(),
            commits_summary: staged.commits_summary.clone(),
            interrupted_studios,
            ios_changed: staged.ios_changed,
            initiated_at: chrono::Utc::now().to_rfc3339(),
        };
        crate::core::local_rebuild::write_restart_handoff(&self.root_data_dir, &handoff)
    }

    /// Validate and launch the background Pull -> Test -> Release Build -> Sign -> Quiesce -> Swap pipeline.
    pub async fn start_local_rebuild(
        self: Arc<Self>,
        req: crate::core::local_rebuild::RebuildRequest,
    ) -> Result<serde_json::Value, String> {
        if crate::core::local_rebuild::is_rebuild_in_progress() {
            let p = crate::core::local_rebuild::current_progress();
            return Ok(serde_json::json!({
                "ok": true,
                "already_running": true,
                "progress": p,
            }));
        }

        let cfg_path = self.primary_state.settings.config_path.clone();
        let req_check = req.clone();
        let validated = tokio::task::spawn_blocking(move || {
            crate::core::local_rebuild::validate_rebuild_request(&cfg_path, &req_check)
        })
        .await
        .map_err(|e| format!("Rebuild validation task failed: {e}"))??;

        let target_sha = validated.target_sha.clone();
        crate::core::local_rebuild::set_progress(
            "checking",
            4,
            format!("Starting local rebuild to {target_sha}…"),
            Some(req.triggered_by.clone()),
            Some(target_sha.clone()),
        );

        let hub_bg = Arc::clone(&self);
        tokio::spawn(async move {
            let who = req.triggered_by.clone();
            match crate::core::local_rebuild::build_and_stage_local_app(validated, who.clone())
                .await
            {
                Ok(staged) => {
                    crate::core::local_rebuild::set_progress(
                        "restarting",
                        96,
                        format!(
                            "Verified {}. Quiescing agents & relaunching…",
                            staged.target_sha
                        ),
                        Some(who.clone()),
                        Some(staged.target_sha.clone()),
                    );
                    if let Err(err) = hub_bg.prepare_graceful_shutdown(&req, &staged).await {
                        crate::core::local_rebuild::set_progress(
                            "error",
                            0,
                            format!("Graceful shutdown prep failed: {err}"),
                            Some(who),
                            Some(staged.target_sha),
                        );
                        return;
                    }
                    // Give the UI one beat to observe "restarting" before exiting.
                    tokio::time::sleep(Duration::from_millis(650)).await;
                    if let Err(err) =
                        crate::core::local_rebuild::spawn_atomic_swap_and_exit(&staged)
                    {
                        crate::core::local_rebuild::set_progress(
                            "error",
                            0,
                            err,
                            Some(who),
                            Some(staged.target_sha),
                        );
                    }
                }
                Err(err) => {
                    warn!("Local rebuild failed: {err}");
                    crate::core::local_rebuild::set_progress(
                        "error",
                        0,
                        err,
                        Some(who),
                        None,
                    );
                }
            }
        });

        Ok(serde_json::json!({
            "ok": true,
            "started": true,
            "target_sha": target_sha,
            "progress": crate::core::local_rebuild::current_progress(),
        }))
    }

    /// Runs once on startup: restores continuity across all agents, resumes any Studio sessions
    /// paused by the rebuild, and posts a concise check-in. The caller has already consumed
    /// `restart_handoff.json` and gated affected agents via `restart_recovery_pending`.
    pub(super) fn spawn_post_restart_recovery(
        hub: Arc<Self>,
        handoff: crate::core::local_rebuild::RestartHandoff,
    ) {
        let guarded_agents: Vec<(String, Arc<AppState>)> = hub
            .entries
            .read()
            .map(|m| {
                handoff
                    .interrupted_studios
                    .iter()
                    .filter_map(|p| {
                        m.get(&p.agent_id)
                            .map(|e| (p.agent_id.clone(), Arc::clone(&e.state)))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut recovery_guard = RestartRecoveryGuard::new(guarded_agents);

        tokio::spawn(async move {
            // Let HTTP listener, totemd auto-start, and background loops finish booting cleanly.
            tokio::time::sleep(Duration::from_secs(4)).await;

            let running_sha = crate::core::local_rebuild::RUNNING_GIT_SHA.to_string();
            let upgraded = running_sha != handoff.from_sha;
            let commits_brief = if handoff.commits_summary.is_empty() {
                String::new()
            } else {
                format!(
                    " ({})",
                    handoff
                        .commits_summary
                        .iter()
                        .take(3)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join("; ")
                )
            };

            let all_entries: Vec<(crate::config::AgentProfile, Arc<AppState>)> = hub
                .entries
                .read()
                .map(|m| {
                    m.values()
                        .map(|e| (e.profile.clone(), Arc::clone(&e.state)))
                        .collect()
                })
                .unwrap_or_default();

            // Resume any Studio sessions that were cleanly paused right before the rebuild BEFORE
            // releasing `restart_recovery_pending`, so queued commitments cannot steal their slot.
            let mut resumed_titles: Vec<String> = Vec::new();
            let mut resumed_paused: Vec<&crate::core::local_rebuild::InterruptedStudio> = Vec::new();
            let mut requeued_studios: usize = 0;
            for paused in &handoff.interrupted_studios {
                if let Some((_prof, st)) =
                    all_entries.iter().find(|(p, _)| p.id == paused.agent_id)
                {
                    let resume_goal = format!(
                        "{}\n\n[Restart recovery: Subcore rebuilt cleanly from {} to {}. Your previous Studio session '{}' paused at step {}/{} (last note: {}). Verify state and continue cleanly without duplicating completed work.]",
                        paused.goal,
                        handoff.from_sha,
                        running_sha,
                        paused.title,
                        paused.step,
                        paused.max_steps,
                        paused.last_note.as_deref().unwrap_or("none"),
                    );
                    let resume_origin = paused
                        .origin
                        .clone()
                        .unwrap_or(crate::core::studio_origin::StudioOrigin::Dm);
                    if st
                        .spawn_creative_studio_loop_with_origin(
                            resume_goal.clone(),
                            Some(paused.title.clone()),
                            format!("Recovered on {running_sha} — resuming…"),
                            None,
                            format!(
                                "Recovered automatically after Subcore rebuild ({} -> {}).",
                                handoff.from_sha, running_sha
                            ),
                            Vec::new(),
                            resume_origin.clone(),
                            None,
                            None,
                        )
                        .await
                    {
                        let _ = std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(&st.settings.inner_notebook_path)
                            .and_then(|mut f| {
                                use std::io::Write;
                                writeln!(
                                    f,
                                    "\n- [{}] Restart recovery ({} -> {}): resuming Studio '{}' from step {}/{}.",
                                    chrono::Local::now().format("%Y-%m-%d %H:%M"),
                                    handoff.from_sha,
                                    running_sha,
                                    paused.title,
                                    paused.step,
                                    paused.max_steps
                                )
                            });
                        resumed_titles.push(format!("{}: {}", paused.agent_name, paused.title));
                        resumed_paused.push(paused);
                    } else {
                        warn!(
                            "Post-restart recovery could not immediately resume Studio '{}' for agent '{}' (slot busy); re-queueing commitment.",
                            paused.title, paused.agent_id
                        );
                        requeue_unresumed_studio(
                            st,
                            paused,
                            resume_goal,
                            &running_sha,
                            &resume_origin,
                        );
                        requeued_studios += 1;
                    }
                    recovery_guard.release_agent(&paused.agent_id);
                }
            }
            drop(recovery_guard);

            let payload_json = serde_json::json!({
                "from_sha": handoff.from_sha,
                "running_sha": running_sha,
                "target_sha": handoff.target_sha,
                "upgraded": upgraded,
                "triggered_by": handoff.triggered_by,
                "channel": handoff.channel,
                "reason": handoff.reason,
                "commits": handoff.commits_summary,
                "resumed_studios": resumed_titles.len(),
                "requeued_studios": requeued_studios,
            })
            .to_string();

            for (_prof, st) in &all_entries {
                let _ = st
                    .db
                    .insert_episodic_event("app_restarted_after_rebuild", &payload_json);
                let _ = st
                    .emit_activation(
                        "chat_sync",
                        0.85,
                        0.2,
                        "rebuild_recovered",
                        format!("Back online on {running_sha}"),
                    )
                    .await;
            }

            let resumed_suffix = if resumed_titles.is_empty() {
                String::new()
            } else {
                format!(" Resuming paused Studio: {}.", resumed_titles.join(", "))
            };
            let push_status_line = if upgraded {
                format!(
                    "Back online on {running_sha} (from {}{commits_brief}). Systems recovered.{resumed_suffix}",
                    handoff.from_sha
                )
            } else {
                format!(
                    "Back online on {running_sha} after rebuild. Systems recovered.{resumed_suffix}"
                )
            };
            let chat_card = format_rebuild_recovery_chat_report(
                &running_sha,
                &handoff,
                &resumed_titles,
            );

            match handoff.channel.as_str() {
                "backchannel" => {
                    let (sender_id, sender_name, sender_accent, sender_avatar) = handoff
                        .triggered_by_agent_id
                        .as_deref()
                        .and_then(|aid| all_entries.iter().find(|(p, _)| p.id == aid))
                        .map(|(p, st)| {
                            let ident = crate::load_agent_identity(&st.db);
                            (p.id.clone(), ident.name, p.accent.clone(), ident.avatar_url)
                        })
                        .unwrap_or_else(|| {
                            (
                                "primary".to_string(),
                                handoff.triggered_by.clone(),
                                "#38bdf8".to_string(),
                                None,
                            )
                        });
                    let _ = crate::core::backchannel::append_backchannel_message(
                        &hub.root_data_dir,
                        &sender_id,
                        &sender_name,
                        &sender_accent,
                        sender_avatar,
                        &chat_card,
                        None,
                    );
                    let _ = hub
                        .primary_state
                        .emit_activation(
                            "chat_sync",
                            0.9,
                            0.2,
                            "backchannel_sync",
                            "post_rebuild_recovery",
                        )
                        .await;
                }
                "dm" => {
                    let target_state = handoff
                        .triggered_by_agent_id
                        .as_deref()
                        .and_then(|aid| all_entries.iter().find(|(p, _)| p.id == aid))
                        .map(|(_, st)| Arc::clone(st))
                        .unwrap_or_else(|| Arc::clone(&hub.primary_state));
                    let ident = crate::load_agent_identity(&target_state.db);
                    let _ = target_state.db.insert_chat_message(
                        "assistant",
                        &chat_card,
                        Some("Rebuild recovery"),
                        true,
                    );
                    let _ = target_state
                        .emit_activation(
                            "chat_sync",
                            0.95,
                            0.25,
                            "assistant_reply",
                            "rebuild_recovered",
                        )
                        .await;
                    let _ = crate::actuators::push_apns::try_send_apns_push_with_kind(
                        &target_state.settings,
                        &target_state.db,
                        &ident.name,
                        &push_status_line,
                        Some("chat_reply"),
                    )
                    .await;
                }
                _ => {
                    // Human UI rebuild: notify only agents whose Studio session actually resumed.
                    for paused in &resumed_paused {
                        if let Some((_, st)) =
                            all_entries.iter().find(|(p, _)| p.id == paused.agent_id)
                        {
                            let _ = st.db.insert_chat_message(
                                "assistant",
                                &format!(
                                    "Back online on `{running_sha}` — picking Studio `{}` back up from step {}/{}.",
                                    paused.title, paused.step, paused.max_steps
                                ),
                                Some("Rebuild recovery"),
                                true,
                            );
                        }
                    }
                }
            }

            info!(
                "Subcore post-restart recovery complete: {} -> {} (channel={}, resumed_studios={}, ios_changed={})",
                handoff.from_sha,
                running_sha,
                handoff.channel,
                resumed_titles.len(),
                handoff.ios_changed
            );

            // If merged commits touched `ios/` and auto-deploy is enabled for a paired device,
            // build and wirelessly push the iOS update cleanly in the background.
            if handoff.ios_changed {
                let cfg = crate::config::load_file_config(&hub.primary_state.settings.config_path);
                if cfg.auto_deploy_ios_on_rebuild.unwrap_or(false)
                    && cfg
                        .ios_device_id
                        .as_deref()
                        .is_some_and(|s| !s.trim().is_empty())
                {
                    let ios_req = crate::core::ios_deploy::IosDeployRequest {
                        triggered_by: handoff.triggered_by.clone(),
                        triggered_by_agent_id: handoff.triggered_by_agent_id.clone(),
                        channel: handoff.channel.clone(),
                        reason: format!("Auto-deploying iOS changes from {running_sha}"),
                        force: true,
                    };
                    if let Err(err) = Arc::clone(&hub).start_ios_deploy(ios_req).await {
                        warn!("Post-rebuild iOS auto-deploy skipped: {err}");
                    }
                }
            }
        });
    }
}

pub(crate) fn format_rebuild_recovery_chat_report(
    running_sha: &str,
    handoff: &crate::core::local_rebuild::RestartHandoff,
    resumed_titles: &[String],
) -> String {
    let upgraded = running_sha != handoff.from_sha;
    let title = if upgraded { "App Updated" } else { "App Rebuilt" };
    let subtitle = if upgraded { format!("Running {running_sha} (from {})", handoff.from_sha) } else { format!("Running {running_sha}") };
    let mut details: Vec<String> = handoff.commits_summary.iter().take(5).map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect();
    if !resumed_titles.is_empty() { details.push(format!("Resumed Studio: {}", resumed_titles.join(", "))); }
    if !handoff.triggered_by.trim().is_empty() { details.push(format!("Triggered by {}", handoff.triggered_by.trim())); }
    crate::app::tags::format_rich_action_card("device_deploy", title, Some(&subtitle), None, &[], &details)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::commitment::{
        load_commitments, mark_commitment_dispatched, save_commitments, CommitmentChannel,
        CommitmentSource, CommitmentStatus, EnqueueCommitmentRequest,
    };
    use crate::core::local_rebuild::{InterruptedStudio, RestartHandoff};
    use crate::core::studio_origin::StudioOrigin;

    fn test_app_state(tag: &str) -> (std::path::PathBuf, Arc<AppState>) {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("subcore_rebuild_test_{tag}_{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        let mut settings = crate::config::Settings::load();
        settings.agent_id = "worker".to_string();
        settings.mock_hardware = true;
        settings.config_path = dir.join("subcore.config.json");
        settings.db_path = dir.join("subcortical.db");
        settings.gallery_dir = dir.join("gallery");
        settings.sandbox_dir = dir.join("sandbox");
        settings.inner_notebook_path = dir.join("inner_notebook.md");
        (dir, Arc::new(AppState::new(settings).unwrap()))
    }

    #[test]
    fn formats_rebuild_recovery_as_device_deploy_card() {
        let handoff = RestartHandoff {
            triggered_by: "Agent".into(), triggered_by_agent_id: Some("primary".into()),
            channel: "dm".into(), reason: "Pull latest merged main".into(),
            from_sha: "1111aaa".into(), target_sha: "2222bbb".into(),
            commits_summary: vec!["2222bbb feat: rich deploy cards".into()],
            interrupted_studios: vec![], ios_changed: false, initiated_at: "2026-12-15T12:00:00Z".into(),
        };
        let card = format_rebuild_recovery_chat_report("2222bbb", &handoff, &["Agent: Layout Polish".into()]);
        let v: serde_json::Value = serde_json::from_str(&card["[[action_card:".len()..card.len() - 2]).expect("valid card json");
        assert_eq!(v["kind"], "device_deploy");
        assert_eq!(v["title"], "App Updated");
        assert_eq!(v["subtitle"], "Running 2222bbb (from 1111aaa)");
        assert!(v["details"].as_array().unwrap().iter().any(|d| d == "Resumed Studio: Agent: Layout Polish"));
    }

    #[tokio::test]
    async fn restart_recovery_pending_defers_commitment_dispatch_until_guard_releases() {
        let (dir, st) = test_app_state("defer");
        let cid = st
            .enqueue_subcortex_commitment(EnqueueCommitmentRequest {
                title: "Queued work".into(),
                goal: "Should wait until post-restart recovery clears".into(),
                phase: "Starting".into(),
                channel: CommitmentChannel::Backchannel,
                room_id: Some("general".into()),
                peer_id: None,
                peer_name: None,
                source: CommitmentSource::StudioDelegate,
                linked_task_id: None,
                prompt_context: None,
            })
            .expect("commitment enqueued");

        st.restart_recovery_pending.store(true, Ordering::SeqCst);
        let guard = RestartRecoveryGuard::new(vec![("worker".into(), Arc::clone(&st))]);
        assert!(
            !st.try_dispatch_next_commitment().await,
            "pending commitment must not steal Studio slot while restart recovery is pending"
        );
        let q = load_commitments(&st.db);
        assert_eq!(
            q.items.iter().find(|i| i.id == cid).unwrap().status,
            CommitmentStatus::Pending
        );

        drop(guard);
        assert!(
            !st.restart_recovery_pending.load(Ordering::SeqCst),
            "guard drop must always release restart_recovery_pending"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn requeue_unresumed_studio_reverts_matching_dispatched_and_queues_direct_sessions() {
        let (dir, st) = test_app_state("requeue");
        let paused_id = st
            .enqueue_subcortex_commitment(EnqueueCommitmentRequest {
                title: "Header alignment".into(),
                goal: "Center header and trim overflow menu".into(),
                phase: "Starting".into(),
                channel: CommitmentChannel::Backchannel,
                room_id: Some("general".into()),
                peer_id: None,
                peer_name: None,
                source: CommitmentSource::StudioDelegate,
                linked_task_id: None,
                prompt_context: None,
            })
            .unwrap();
        let active_other_id = st
            .enqueue_subcortex_commitment(EnqueueCommitmentRequest {
                title: "Active manual session".into(),
                goal: "Unrelated live session".into(),
                phase: "Starting".into(),
                channel: CommitmentChannel::Dm,
                room_id: None,
                peer_id: None,
                peer_name: None,
                source: CommitmentSource::StudioDelegate,
                linked_task_id: None,
                prompt_context: None,
            })
            .unwrap();
        let mut q = load_commitments(&st.db);
        let now = chrono::Utc::now();
        mark_commitment_dispatched(&mut q, paused_id, None, now);
        mark_commitment_dispatched(&mut q, active_other_id, None, now);
        save_commitments(&st.db, &q);

        let paused = InterruptedStudio {
            agent_id: "worker".into(),
            agent_name: "Worker".into(),
            title: "Header alignment".into(),
            goal: "Center header and trim overflow menu".into(),
            step: 3,
            max_steps: 40,
            last_note: Some("Editing CSS".into()),
            origin: Some(StudioOrigin::backchannel("general")),
        };
        requeue_unresumed_studio(
            &st,
            &paused,
            paused.goal.clone(),
            "abc1234",
            &StudioOrigin::backchannel("general"),
        );

        let q_after = load_commitments(&st.db);
        let paused_item = q_after.items.iter().find(|i| i.id == paused_id).unwrap();
        assert_eq!(paused_item.status, CommitmentStatus::Pending);
        assert!(paused_item.last_attempt_at.is_none());
        assert_eq!(
            q_after.items.iter().find(|i| i.id == active_other_id).unwrap().status,
            CommitmentStatus::Dispatched,
            "must not disturb an unrelated currently-dispatched commitment"
        );

        // Direct Studio session with no prior commitment entry is enqueued rather than dropped.
        let direct = InterruptedStudio {
            agent_id: "worker".into(),
            agent_name: "Worker".into(),
            title: "Direct DM session".into(),
            goal: "Finish direct build".into(),
            step: 2,
            max_steps: 40,
            last_note: None,
            origin: Some(StudioOrigin::Dm),
        };
        requeue_unresumed_studio(&st, &direct, direct.goal.clone(), "abc1234", &StudioOrigin::Dm);
        let q_final = load_commitments(&st.db);
        assert!(q_final.items.iter().any(|i| {
            i.title == "Direct DM session" && i.status == CommitmentStatus::Pending
        }));
        let _ = std::fs::remove_dir_all(dir);
    }
}
