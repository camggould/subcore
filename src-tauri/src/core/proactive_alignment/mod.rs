//! User- & Peer-Aligned Proactive Agency Planning and Prospective Intention Routing.
//!
//! Pure-Rust (0 LLM tokens) bridge connecting an agent's autonomous drives (`Insula`,
//! `CuriosityEngine`, `PatternFabric`) to shared user priorities, Backchannel task state,
//! and live peer Studio work so idle/overnight autonomy ships aligned work without colliding
//! with peers or spamming the user.

use std::collections::HashMap;
use std::path::Path;

use chrono::{DateTime, Utc};

use crate::core::atelier::AtelierSnapshot;
use crate::core::backchannel_tasks::{
    claim_next_autonomous_task, extract_task_id_hint, format_live_peer_work_summary, list_tasks,
    list_task_views_with_work, BackchannelTask, LiveStudioWork, TaskStatus,
    CHECKPOINT_RESUME_COOLDOWN_MINS, STALE_RESCUE_THRESHOLD_MINS,
};
use crate::core::fabric::PatternCell;
use crate::core::rooms::{load_room_log, DEFAULT_ROOM_ID};
use crate::core::short_term_memory::clip_single_line;
use crate::core::studio_origin::StudioOrigin;
use crate::db::EpisodicDb;
use crate::schemas::DmnSnapshot;

const MAX_ALIGNMENT_CONTEXT_CHARS: usize = 1200;

/// Concrete plan produced for an autonomous `build_studio` launch (shared by sensor ticks
/// and the closed-loop agency daemon).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutonomousStudioPlan {
    pub title: String,
    pub goal: String,
    pub phase: String,
    pub origin: StudioOrigin,
    pub linked_task_id: Option<u64>,
    /// One of: `"resumed_task"`, `"claimed_triage"`, `"rescued_stale_task"`,
    /// `"atelier_arc"`, `"pull_topic"`, `"dmn_thread"`, `"workbench"`.
    pub source_label: &'static str,
}

/// Compact, bounded shared-world summary injected into `CuriosityEngine::evaluate_inner_impulse`
/// so idle/overnight impulses see open team tasks, live peer work, recent user priorities, and
/// armed prospective intentions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SharedAlignmentContext {
    pub prompt_block: String,
    pub has_actionable_team_work: bool,
}

/// Deterministic action derived from a `PatternFabric` prospective intention cell that fired
/// during a background sensor tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TriggeredIntentionAction {
    QueueStudio { title: String, goal: String },
    ProactiveUserFollowup { instruction: String },
    NudgeCuriosity { topic: String },
    PrivateNote { note: String },
}

fn format_task_goal(task: &BackchannelTask, source_label: &'static str) -> String {
    let verb = match source_label {
        "resumed_task" => "Resume your checkpointed",
        "rescued_stale_task" => "Pick up stale",
        _ => "Execute claimed",
    };
    let mut parts = vec![format!("{verb} task #{}: {}.", task.id, task.title.trim())];
    if let Some(spec) = task.spec.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(format!("Spec: {spec}"));
    }
    if let Some(note) = task.note.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(format!("Note: {note}"));
    }
    if !task.acceptance_criteria.is_empty() {
        let joined = task.acceptance_criteria.join("; ");
        parts.push(format!("Acceptance criteria: {joined}"));
    }
    parts.push(
        "Complete the work end-to-end, verify tests/gates, and report concrete results via <studio_finish> (or pause cleanly with <studio_checkpoint> if multi-sitting)."
            .to_string(),
    );
    parts.join("\n")
}

/// Select the highest-value aligned work item for an autonomous Studio launch.
///
/// Priority order:
/// 1. Atomically claimed/resumed Backchannel task (own checkpointed -> unclaimed Triage -> stale peer claim),
///    skipping any task overlapping live peer Studio work and routing completion back to the task's room.
/// 2. Active multi-session Atelier arc.
/// 3. Live cortical pull topic (if present).
/// 4. Active DMN obsession thread.
/// 5. Generic `/workspace` workbench session.
#[allow(clippy::too_many_arguments)]
pub fn plan_autonomous_studio_work(
    root_data_dir: &Path,
    agent_id: &str,
    agent_name: &str,
    atelier_snap: &AtelierSnapshot,
    dmn_snap: &DmnSnapshot,
    pull_topic: Option<&str>,
    live_studio_work: &HashMap<String, LiveStudioWork>,
    now: DateTime<Utc>,
) -> AutonomousStudioPlan {
    if let Some((task, source_label)) =
        claim_next_autonomous_task(root_data_dir, agent_id, agent_name, live_studio_work, now)
    {
        let short_title = clip_single_line(&task.title, 72);
        let phase_prefix = match source_label {
            "resumed_task" => "Resuming task",
            "rescued_stale_task" => "Rescuing stale task",
            _ => "Starting task",
        };
        return AutonomousStudioPlan {
            title: short_title.clone(),
            goal: format_task_goal(&task, source_label),
            phase: format!("{phase_prefix} #{}: {}", task.id, clip_single_line(&task.title, 52)),
            origin: StudioOrigin::Backchannel {
                room_id: task.effective_room_id().to_string(),
            },
            linked_task_id: Some(task.id),
            source_label,
        };
    }

    if let Some(arc) = atelier_snap.active_arcs.first() {
        let dir_hint = arc
            .workspace_dir
            .as_deref()
            .map(|d| format!(" in `{d}`"))
            .unwrap_or_default();
        return AutonomousStudioPlan {
            title: arc.title.clone(),
            goal: format!(
                "Resume and deepen your ongoing multi-session arc \"{title}\" (slug `{slug}`, session #{next_s}{dir_hint}). Vision: {vision}. Where you left off: {next}. Push it meaningfully forward — capture any reusable insights with `<craft_note>`, and when you hit a solid milestone or run low on energy, pause cleanly with `<studio_checkpoint>` (or call `<studio_finish arc=\"{slug}\">` only if the whole ambition is genuinely ready to ship).",
                title = arc.title,
                slug = arc.slug,
                next_s = arc.sessions + 1,
                vision = arc.vision,
                next = arc.current_frontier,
            ),
            phase: format!("Resuming arc: {}", clip_single_line(&arc.title, 56)),
            origin: StudioOrigin::Dm,
            linked_task_id: None,
            source_label: "atelier_arc",
        };
    }

    if let Some(topic) = pull_topic.map(str::trim).filter(|t| !t.is_empty()) {
        return AutonomousStudioPlan {
            title: format!("Arc: {}", clip_single_line(topic, 56)),
            goal: format!(
                "A real spark pulled you into Studio around \"{topic}\". Check your Living Atelier and compound prior work or start a multi-session arc with `<studio_checkpoint>`."
            ),
            phase: "Sparked from closed-loop agency".to_string(),
            origin: StudioOrigin::Dm,
            linked_task_id: None,
            source_label: "pull_topic",
        };
    }

    if let Some(th) = dmn_snap.active_threads.first() {
        return AutonomousStudioPlan {
            title: format!("Arc: {}", clip_single_line(&th.slug, 56)),
            goal: format!(
                "You have energy and focus to investigate or build around a question you've been chewing on: {}. Check your Living Atelier below — run a concrete experiment, test a hypothesis with measurements, or start a multi-session research/engineering arc in `/workspace`. Use `<studio_checkpoint>` to hand clear findings and next steps to your future self.",
                th.thesis
            ),
            phase: "Autonomous creative impulse".to_string(),
            origin: StudioOrigin::Dm,
            linked_task_id: None,
            source_label: "dmn_thread",
        };
    }

    AutonomousStudioPlan {
        title: "Workbench Session".to_string(),
        goal: "You have focused energy and a persistent `/workspace` workbench (see Living Atelier below). Skip throwaway sketches — pick a real question, experiment, benchmark, or engineering problem and advance it across sittings with `<studio_checkpoint>`."
            .to_string(),
        phase: "Autonomous creative impulse".to_string(),
        origin: StudioOrigin::Dm,
        linked_task_id: None,
        source_label: "workbench",
    }
}

/// If an autonomous Inner Impulse `STUDIO:` directive explicitly references an open Backchannel
/// task (`Task #42`), route the resulting Studio session back to that task's Backchannel room
/// and link the task ID; otherwise default to 1-on-1 DM.
pub fn resolve_impulse_studio_origin(
    root_data_dir: &Path,
    agent_id: &str,
    title: &str,
    goal: &str,
) -> (StudioOrigin, Option<u64>) {
    let hinted = extract_task_id_hint(title).or_else(|| extract_task_id_hint(goal));
    if let Some(tid) = hinted {
        let tasks = list_tasks(root_data_dir);
        if let Some(task) = tasks.into_iter().find(|t| {
            t.id == tid
                && t.status != TaskStatus::Done
                && (t.assignee_id.is_none()
                    || t.assignee_id
                        .as_deref()
                        .is_some_and(|aid| aid.eq_ignore_ascii_case(agent_id)))
        }) {
            return (
                StudioOrigin::Backchannel {
                    room_id: task.effective_room_id().to_string(),
                },
                Some(task.id),
            );
        }
    }
    (StudioOrigin::Dm, None)
}

fn is_substantive_human_line(raw: &str) -> bool {
    let clean = clip_single_line(raw, 200);
    if clean.chars().count() < 16 {
        return false;
    }
    let low = clean.to_ascii_lowercase();
    !matches!(
        low.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != ' '),
        "sounds good" | "makes sense" | "looks good" | "thank you so much" | "good night" | "good morning"
    )
}

/// Build a bounded, pure-Rust summary of open shared team tasks, live peer Studio work, recent
/// human requests, and armed prospective intentions for `CuriosityEngine::evaluate_inner_impulse`.
pub fn build_shared_alignment_context(
    root_data_dir: &Path,
    db: &EpisodicDb,
    agent_id: &str,
    user_name: &str,
    armed_intentions: &[String],
    live_studio_work: &HashMap<String, LiveStudioWork>,
    now: DateTime<Utc>,
) -> SharedAlignmentContext {
    let mut lines: Vec<String> = Vec::new();
    let mut has_actionable_team_work = false;

    let views = list_task_views_with_work(root_data_dir, live_studio_work, now);
    let mut own_ready: Vec<String> = Vec::new();
    let mut triage_open: Vec<String> = Vec::new();
    let mut stale_open: Vec<String> = Vec::new();

    for v in &views {
        let t = &v.task;
        if t.status == TaskStatus::Done || t.pr_url.is_some() {
            continue;
        }
        let prio = t.priority.as_str();
        let title = clip_single_line(&t.title, 76);
        if t.status == TaskStatus::Active
            && t.assignee_id
                .as_deref()
                .is_some_and(|aid| aid.eq_ignore_ascii_case(agent_id))
            && !v.studio_live
        {
            let ready = match t.execution.as_ref() {
                None => true,
                Some(e) if e.state == "checkpointed" => {
                    e.ended_at
                        .as_deref()
                        .or(Some(e.started_at.as_str()))
                        .and_then(|s| DateTime::parse_from_rfc3339(s.trim()).ok())
                        .map(|dt| {
                            (now - dt.with_timezone(&Utc)).num_minutes()
                                >= CHECKPOINT_RESUME_COOLDOWN_MINS
                        })
                        .unwrap_or(false)
                }
                _ => false,
            };
            if ready && own_ready.len() < 3 {
                has_actionable_team_work = true;
                own_ready.push(format!("  - Task #{} [{} · {}]: {}", t.id, prio, v.execution_state, title));
            }
        } else if t.status == TaskStatus::Triage && t.assignee_id.is_none() {
            has_actionable_team_work = true;
            if triage_open.len() < 4 {
                triage_open.push(format!("  - Task #{} [{} · triage]: {}", t.id, prio, title));
            }
        } else if v.is_stale_claim
            && v.stale_minutes
                .is_some_and(|m| m >= STALE_RESCUE_THRESHOLD_MINS)
            && t.assignee_id
                .as_deref()
                .is_some_and(|aid| !aid.eq_ignore_ascii_case("user") && !aid.eq_ignore_ascii_case(agent_id))
        {
            has_actionable_team_work = true;
            if stale_open.len() < 2 {
                stale_open.push(format!("  - Task #{} [{} · stale]: {}", t.id, prio, title));
            }
        }
    }

    if !own_ready.is_empty() || !triage_open.is_empty() || !stale_open.is_empty() {
        lines.push("Open team tasks (pick unclaimed/own tasks via `STUDIO: Task #N | ...` rather than duplicating peers):".to_string());
        lines.extend(own_ready);
        lines.extend(triage_open);
        lines.extend(stale_open);
    }

    if let Some(peer_summary) = format_live_peer_work_summary(live_studio_work, Some(agent_id)) {
        lines.push(format!(
            "Peers actively building right now (avoid colliding): {}",
            clip_single_line(&peer_summary, 220)
        ));
    }

    // Recent substantive human priorities from #general and 1-on-1 DM
    let mut human_lines: Vec<String> = Vec::new();
    let room_log = load_room_log(root_data_dir, DEFAULT_ROOM_ID);
    for msg in room_log.messages.iter().rev().take(16) {
        if msg.sender_id == "user" && is_substantive_human_line(&msg.content) {
            human_lines.push(format!(
                "  - [#general · {}]: {}",
                msg.sender_name,
                clip_single_line(&msg.content, 130)
            ));
            if human_lines.len() >= 2 {
                break;
            }
        }
    }
    let dm_msgs = db.get_recent_messages(8).unwrap_or_default();
    let mut dm_added = 0usize;
    for msg in dm_msgs.iter().rev() {
        if msg.role == "user" && is_substantive_human_line(&msg.content) {
            human_lines.push(format!(
                "  - [DM · {user_name}]: {}",
                clip_single_line(&msg.content, 130)
            ));
            dm_added += 1;
            if dm_added >= 2 {
                break;
            }
        }
    }
    if !human_lines.is_empty() {
        lines.push("Recent user priorities:".to_string());
        lines.extend(human_lines);
    }

    let clean_intents: Vec<String> = armed_intentions
        .iter()
        .map(|s| clip_single_line(s, 110))
        .filter(|s| !s.is_empty())
        .take(3)
        .collect();
    if !clean_intents.is_empty() {
        lines.push("Armed prospective intentions:".to_string());
        for intent in clean_intents {
            lines.push(format!("  - {intent}"));
        }
    }

    if lines.is_empty() {
        return SharedAlignmentContext::default();
    }

    let mut prompt_block = String::new();
    for line in lines {
        let needed = line.chars().count() + usize::from(!prompt_block.is_empty());
        if prompt_block.chars().count() + needed > MAX_ALIGNMENT_CONTEXT_CHARS {
            break;
        }
        if !prompt_block.is_empty() {
            prompt_block.push('\n');
        }
        prompt_block.push_str(&line);
    }

    SharedAlignmentContext {
        prompt_block,
        has_actionable_team_work,
    }
}

/// Deterministically route a `PatternFabric` prospective intention cell triggered on a sensor tick
/// so armed cues actually produce aligned follow-through instead of silently disarming.
pub fn route_triggered_intention(intent: &PatternCell) -> TriggeredIntentionAction {
    let target = intent
        .motor
        .as_ref()
        .map(|m| m.target.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let raw_payload = intent
        .motor
        .as_ref()
        .map(|m| m.payload.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| intent.label.trim());
    let payload = clip_single_line(raw_payload, 240);

    if matches!(
        target.as_str(),
        "studio" | "build" | "build_studio" | "sandbox" | "code" | "workbench"
    ) {
        let title = clip_single_line(&payload, 64);
        TriggeredIntentionAction::QueueStudio {
            title: if title.is_empty() {
                "Prospective Studio Task".to_string()
            } else {
                title
            },
            goal: format!(
                "A prospective intention you armed earlier just triggered ({}): {payload}. Carry it out concretely and verify your result.",
                clip_single_line(&intent.label, 96)
            ),
        }
    } else if matches!(
        target.as_str(),
        "chat_followup" | "chat" | "reach_out" | "dm" | "ping" | "user" | "followup"
    ) {
        TriggeredIntentionAction::ProactiveUserFollowup {
            instruction: format!(
                "A prospective intention you armed earlier just woke up ({}): {payload}. Follow up naturally in 1-2 short casual lines (or reply SILENT if it is no longer relevant).",
                clip_single_line(&intent.label, 96)
            ),
        }
    } else if matches!(
        target.as_str(),
        "curiosity" | "research" | "explore" | "explore_novelty" | "dig"
    ) {
        TriggeredIntentionAction::NudgeCuriosity { topic: payload }
    } else {
        TriggeredIntentionAction::PrivateNote {
            note: format!(
                "[prospective] {} -> {}",
                clip_single_line(&intent.label, 84),
                clip_single_line(&payload, 140)
            ),
        }
    }
}

/// Format triggered `PatternFabric` prospective intentions for live Backchannel / Peer DM prompts.
pub fn format_triggered_intentions_block(intentions: &[PatternCell]) -> Option<String> {
    if intentions.is_empty() {
        return None;
    }
    let mut out = String::from("\n\n=== PROSPECTIVE INTENTION JUST WOKE UP ===\n");
    for intent in intentions.iter().take(3) {
        let payload = intent
            .motor
            .as_ref()
            .map(|m| m.payload.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&intent.label);
        out.push_str(&format!(
            "- You were waiting for this cue: {}\n",
            clip_single_line(payload, 180)
        ));
    }
    Some(out)
}

#[cfg(test)]
mod tests;
