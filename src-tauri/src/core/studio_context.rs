//! Origin-aware prompt context & pinned active task spec for Studio sessions.
//!
//! Ensures Studio loops always start with—and stay synced to—the originating conversation
//! (1-on-1 DM, specific shared Backchannel room, or direct Peer DM thread), preserve the
//! full triggering request/commitment brief, and pin the active linked task spec across
//! both full prompts and resumed `--resume` step deltas.

use std::path::{Path, PathBuf};

use crate::config::Settings;
use crate::core::backchannel::{resolve_root_data_dir, BackchannelMessage};
use crate::core::backchannel_tasks::{list_tasks, BackchannelTask};
use crate::core::peer_dms::{load_peer_dm_recent, PeerDmMessage};
use crate::core::rooms::{get_room_meta, load_room_log, DEFAULT_ROOM_ID};
use crate::core::studio_origin::StudioOrigin;
use crate::db::EpisodicDb;

const INITIAL_DM_LIMIT: usize = 8;
const INITIAL_CHANNEL_LIMIT: usize = 10;
const LIVE_DELTA_LIMIT: usize = 8;
const MSG_SNIPPET_CHARS: usize = 420;
const TRIGGER_TEXT_CHARS: usize = 420;
const TRIGGER_REPLY_CHARS: usize = 320;

fn collapse_chars(raw: &str, max_chars: usize) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max_chars)
        .collect()
}

/// Build a compact, bounded trigger brief capturing the exact request (and optional agent
/// commitment reply) that spawned or queued a Studio run.
pub fn format_trigger_brief(
    speaker: Option<&str>,
    trigger_text: &str,
    agent_reply: Option<&str>,
) -> Option<String> {
    let clean_trigger = collapse_chars(trigger_text, TRIGGER_TEXT_CHARS);
    let clean_reply = agent_reply
        .map(|r| collapse_chars(r, TRIGGER_REPLY_CHARS))
        .filter(|s| !s.is_empty());
    let clean_speaker = speaker.map(|s| collapse_chars(s, 48)).filter(|s| !s.is_empty());

    let mut lines = Vec::new();
    if !clean_trigger.is_empty() {
        match clean_speaker {
            Some(who) => lines.push(format!("Request ({who}): {clean_trigger}")),
            None => lines.push(format!("Triggering prompt: {clean_trigger}")),
        }
    }
    if let Some(reply) = clean_reply {
        lines.push(format!("Your commitment: {reply}"));
    }
    if lines.is_empty() {
        None
    } else {
        Some(lines.join("\n"))
    }
}

fn resolve_room_id_and_label(root_data_dir: &Path, requested_room_id: &str) -> (String, String) {
    let trimmed = requested_room_id.trim();
    if !trimmed.is_empty() {
        if let Some(meta) = get_room_meta(root_data_dir, trimmed) {
            let label = if meta.id == DEFAULT_ROOM_ID {
                "#general".to_string()
            } else {
                format!("#{} ({})", meta.id, meta.name)
            };
            return (meta.id, label);
        }
    }
    (DEFAULT_ROOM_ID.to_string(), "#general".to_string())
}

fn format_backchannel_line(msg: &BackchannelMessage, self_agent_id: &str) -> String {
    let who = if msg.sender_id.eq_ignore_ascii_case(self_agent_id) {
        format!("You ({})", msg.sender_name)
    } else {
        msg.sender_name.clone()
    };
    let body = collapse_chars(&msg.content, MSG_SNIPPET_CHARS);
    let reply_prefix = msg
        .reply_preview
        .as_ref()
        .map(|rp| {
            let excerpt = collapse_chars(&rp.snippet, 90);
            format!("[replying to {}: \"{}\"] ", rp.sender, excerpt)
        })
        .unwrap_or_default();
    format!("- [{who}] {reply_prefix}{body}")
}

fn format_peer_dm_line(msg: &PeerDmMessage, self_agent_id: &str) -> String {
    let who = if msg.from_id.eq_ignore_ascii_case(self_agent_id) {
        format!("You ({})", msg.from_name)
    } else {
        msg.from_name.clone()
    };
    let body = collapse_chars(&msg.content, MSG_SNIPPET_CHARS);
    format!("- [{who}] {body}")
}

fn task_spec_digest(task: &BackchannelTask) -> String {
    format!(
        "{}|{}|{}|{}|{}",
        task.status.as_str(),
        task.priority.as_str(),
        task.title.trim(),
        task.note.as_deref().unwrap_or("").trim(),
        task.pr_url.as_deref().unwrap_or("").trim(),
    )
}

/// Tracks originating channel transcripts, live step-to-step channel deltas, and pinned active
/// task specs for a running Studio session.
pub struct StudioPromptContextTracker {
    origin: StudioOrigin,
    root_data_dir: PathBuf,
    agent_id: String,
    user_name: String,
    linked_task_id: Option<u64>,
    trigger_brief: Option<String>,
    last_seen_dm_id: i64,
    last_seen_origin_msg_id: u64,
    initial_channel_block: String,
    last_task_digest: Option<String>,
}

impl StudioPromptContextTracker {
    pub fn new(
        settings: &Settings,
        db: &EpisodicDb,
        origin: StudioOrigin,
        linked_task_id: Option<u64>,
        trigger_brief: Option<String>,
    ) -> Self {
        let root_data_dir = resolve_root_data_dir(&settings.config_path);
        let user_name = settings.effective_user_name();
        let agent_id = settings.agent_id.clone();

        // Always record the latest 1-on-1 DM cursor so pre-existing DM chatter never fires as a
        // false "live delta" during a Backchannel or Peer DM Studio session.
        let dm_fetch_limit = if origin.is_dm() { INITIAL_DM_LIMIT } else { 1 };
        let initial_dm_msgs = db.get_recent_messages(dm_fetch_limit).unwrap_or_default();
        let last_seen_dm_id = initial_dm_msgs
            .last()
            .and_then(|m| m.id)
            .unwrap_or(0);

        let mut last_seen_origin_msg_id = 0u64;
        let initial_channel_block = match &origin {
            StudioOrigin::Dm => {
                if initial_dm_msgs.is_empty() {
                    String::new()
                } else {
                    let formatted = initial_dm_msgs
                        .iter()
                        .map(|m| {
                            let speaker = if m.role == "user" {
                                user_name.as_str()
                            } else {
                                "You"
                            };
                            let snippet = collapse_chars(&m.content, MSG_SNIPPET_CHARS);
                            format!("- {speaker}: {snippet}")
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    format!(
                        "\n=== RECENT CONVERSATION WITH {} (ORIGINATING CHANNEL) ===\n{}\n",
                        user_name.to_ascii_uppercase(),
                        formatted
                    )
                }
            }
            StudioOrigin::Backchannel { room_id } => {
                let (effective_room_id, room_label) =
                    resolve_room_id_and_label(&root_data_dir, room_id);
                let room_log = load_room_log(&root_data_dir, &effective_room_id);
                last_seen_origin_msg_id = room_log.messages.last().map(|m| m.id).unwrap_or(0);
                if room_log.messages.is_empty() {
                    String::new()
                } else {
                    let start = room_log.messages.len().saturating_sub(INITIAL_CHANNEL_LIMIT);
                    let formatted = room_log.messages[start..]
                        .iter()
                        .map(|m| format_backchannel_line(m, &agent_id))
                        .collect::<Vec<_>>()
                        .join("\n");
                    format!(
                        "\n=== RECENT BACKCHANNEL CONVERSATION ({room_label}) (ORIGINATING CHANNEL) ===\n{formatted}\n"
                    )
                }
            }
            StudioOrigin::PeerDm {
                peer_id, peer_name, ..
            } => {
                let recent = load_peer_dm_recent(
                    &root_data_dir,
                    &agent_id,
                    peer_id,
                    INITIAL_CHANNEL_LIMIT,
                );
                last_seen_origin_msg_id = recent.last().map(|m| m.id).unwrap_or(0);
                if recent.is_empty() {
                    String::new()
                } else {
                    let formatted = recent
                        .iter()
                        .map(|m| format_peer_dm_line(m, &agent_id))
                        .collect::<Vec<_>>()
                        .join("\n");
                    format!(
                        "\n=== RECENT PEER DM WITH {} (ORIGINATING CHANNEL) ===\n{formatted}\n",
                        peer_name.to_ascii_uppercase()
                    )
                }
            }
        };

        let clean_brief = trigger_brief
            .map(|b| b.trim().to_string())
            .filter(|b| !b.is_empty());

        let last_task_digest = linked_task_id
            .and_then(|tid| Self::lookup_task(&root_data_dir, tid))
            .map(|t| task_spec_digest(&t));

        Self {
            origin,
            root_data_dir,
            agent_id,
            user_name,
            linked_task_id,
            trigger_brief: clean_brief,
            last_seen_dm_id,
            last_seen_origin_msg_id,
            initial_channel_block,
            last_task_digest,
        }
    }

    fn lookup_task(root_data_dir: &Path, task_id: u64) -> Option<BackchannelTask> {
        list_tasks(root_data_dir)
            .into_iter()
            .find(|t| t.id == task_id)
    }

    pub fn initial_channel_block(&self) -> &str {
        &self.initial_channel_block
    }

    /// Full pinned active task spec + launch trigger context for Step 1 (or fresh fallback turns).
    pub fn render_full_spec_block(&self, goal: &str) -> String {
        let mut out = String::new();
        if let Some(tid) = self.linked_task_id {
            if let Some(task) = Self::lookup_task(&self.root_data_dir, tid) {
                out.push_str("\n=== PINNED ACTIVE TASK SPEC ===\n");
                out.push_str(&format!(
                    "Task #{} [{} · {} · room #{} · created by {}]: {}\n",
                    task.id,
                    task.status.as_str(),
                    task.priority.as_str(),
                    task.effective_room_id(),
                    task.created_by,
                    task.title.trim()
                ));
                if let Some(note) = task.note.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    out.push_str(&format!("Spec note: {note}\n"));
                }
                if let Some(pr) = task.pr_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    out.push_str(&format!("Linked PR: {pr}\n"));
                }
            }
        }
        if let Some(brief) = self.trigger_brief.as_deref() {
            let trimmed_goal = goal.trim();
            if trimmed_goal.is_empty() || !trimmed_goal.contains(brief) {
                out.push_str("\n=== LAUNCH TRIGGER CONTEXT ===\n");
                out.push_str(brief);
                out.push('\n');
            }
        }
        out
    }

    /// Compact pinned active task/goal anchor embedded on every resumed `--resume` step delta
    /// so long multi-step sessions never drift from the task spec or miss mid-run task edits.
    pub fn render_pinned_delta_spec(&mut self, goal: &str) -> String {
        let origin_label = self.origin.describe_for_prompt(&self.user_name);
        let goal_short = collapse_chars(goal, 220);

        if let Some(tid) = self.linked_task_id {
            if let Some(task) = Self::lookup_task(&self.root_data_dir, tid) {
                let new_digest = task_spec_digest(&task);
                let changed = self
                    .last_task_digest
                    .as_deref()
                    .is_some_and(|prev| prev != new_digest);
                self.last_task_digest = Some(new_digest);

                let note_part = task
                    .note
                    .as_deref()
                    .map(|n| collapse_chars(n, 200))
                    .filter(|s| !s.is_empty())
                    .map(|n| format!(" — Note: {n}"))
                    .unwrap_or_default();
                let update_banner = if changed {
                    "TASK SPEC UPDATED MID-RUN (follow latest spec below):\n"
                } else {
                    ""
                };
                return format!(
                    "{update_banner}PINNED ACTIVE TASK SPEC: Task #{} [{} · {}] \"{}\"{note_part} | Goal: {goal_short} | Origin: {origin_label}",
                    task.id,
                    task.status.as_str(),
                    task.priority.as_str(),
                    collapse_chars(&task.title, 140),
                );
            }
        }

        let trigger_suffix = if goal_short.chars().count() < 80 {
            self.trigger_brief
                .as_deref()
                .map(|b| collapse_chars(b, 220))
                .filter(|b| !b.is_empty() && !goal_short.contains(b.as_str()))
                .map(|b| format!("\nPINNED TRIGGER CONTEXT: {b}"))
                .unwrap_or_default()
        } else {
            String::new()
        };

        format!("PINNED GOAL: {goal_short} | Origin: {origin_label}{trigger_suffix}")
    }

    /// Poll for live messages posted while Studio is running — both in the originating channel
    /// (Backchannel room or Peer DM) and in the primary user's 1-on-1 DM.
    pub fn poll_live_deltas(&mut self, db: &EpisodicDb) -> String {
        let mut out = String::new();

        match &self.origin {
            StudioOrigin::Backchannel { room_id } => {
                let (effective_room_id, room_label) =
                    resolve_room_id_and_label(&self.root_data_dir, room_id);
                let room_log = load_room_log(&self.root_data_dir, &effective_room_id);
                let fresh: Vec<&BackchannelMessage> = room_log
                    .messages
                    .iter()
                    .filter(|m| m.id > self.last_seen_origin_msg_id)
                    .collect();
                if let Some(last) = fresh.last() {
                    self.last_seen_origin_msg_id = last.id;
                    let start = fresh.len().saturating_sub(LIVE_DELTA_LIMIT);
                    let lines = fresh[start..]
                        .iter()
                        .map(|m| format_backchannel_line(m, &self.agent_id))
                        .collect::<Vec<_>>()
                        .join("\n");
                    out.push_str(&format!(
                        "\n=== LIVE BACKCHANNEL UPDATES ({room_label} — JUST HAPPENED WHILE YOU WERE WORKING) ===\n{lines}\n"
                    ));
                }
            }
            StudioOrigin::PeerDm {
                peer_id, peer_name, ..
            } => {
                let recent = load_peer_dm_recent(
                    &self.root_data_dir,
                    &self.agent_id,
                    peer_id,
                    LIVE_DELTA_LIMIT + 4,
                );
                let fresh: Vec<&PeerDmMessage> = recent
                    .iter()
                    .filter(|m| m.id > self.last_seen_origin_msg_id)
                    .collect();
                if let Some(last) = fresh.last() {
                    self.last_seen_origin_msg_id = last.id;
                    let start = fresh.len().saturating_sub(LIVE_DELTA_LIMIT);
                    let lines = fresh[start..]
                        .iter()
                        .map(|m| format_peer_dm_line(m, &self.agent_id))
                        .collect::<Vec<_>>()
                        .join("\n");
                    out.push_str(&format!(
                        "\n=== LIVE PEER DM UPDATES WITH {} (JUST HAPPENED WHILE YOU WERE WORKING) ===\n{lines}\n",
                        peer_name.to_ascii_uppercase()
                    ));
                }
            }
            StudioOrigin::Dm => {}
        }

        if let Ok(new_dm_msgs) = db.get_chat_messages_after(self.last_seen_dm_id, LIVE_DELTA_LIMIT) {
            if !new_dm_msgs.is_empty() {
                if let Some(max_id) = new_dm_msgs.iter().filter_map(|m| m.id).max() {
                    self.last_seen_dm_id = max_id;
                }
                let lines = new_dm_msgs
                    .iter()
                    .map(|m| {
                        let speaker = if m.role == "user" {
                            self.user_name.as_str()
                        } else {
                            "You"
                        };
                        let snippet = collapse_chars(&m.content, MSG_SNIPPET_CHARS);
                        format!("- {speaker}: {snippet}")
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                out.push_str(&format!(
                    "\n=== LIVE CONVERSATION WITH {} (JUST HAPPENED WHILE YOU WERE WORKING) ===\n{lines}\n",
                    self.user_name.to_ascii_uppercase()
                ));
            }
        }

        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::core::backchannel_tasks::{
        create_task, update_task, CreateTaskInput, TaskActor, TaskPriority, TaskStatus,
        UpdateTaskInput,
    };
    use crate::core::peer_dms::append_peer_dm_message;
    use crate::core::rooms::{append_room_message, create_room, delete_room};

    fn test_env(tag: &str) -> (PathBuf, Settings, EpisodicDb) {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("subcore_studio_ctx_{tag}_{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        let mut settings = Settings::load();
        settings.agent_id = "alpha".to_string();
        settings.user_name = "Alex".to_string();
        settings.config_path = dir.join("subcore.config.json");
        settings.db_path = dir.join("subcortical.db");
        crate::config::set_runtime_config_for_path(
            &settings.config_path,
            crate::config::SubcoreFileConfig::default(),
        );
        let db = EpisodicDb::open(&settings.db_path).unwrap();
        (dir, settings, db)
    }

    #[test]
    fn backchannel_origin_embeds_room_transcript_and_live_deltas_without_unrelated_dm() {
        let (dir, settings, db) = test_env("backchannel");
        db.insert_chat_message("user", "Old unrelated DM chatter about coffee", None, false).unwrap();

        let room = create_room(&dir, "Audio Lab", vec!["alpha".into(), "beta".into()]).unwrap();
        append_room_message(
            &dir,
            DEFAULT_ROOM_ID,
            "user",
            "Alex",
            "#e4e4e7",
            None,
            "general room chatter",
            None,
        )
        .unwrap();
        append_room_message(
            &dir,
            &room.id,
            "user",
            "Alex",
            "#e4e4e7",
            None,
            "Pin the active task spec in Studio prompts so delta steps stay anchored.",
            None,
        )
        .unwrap();

        let mut tracker = StudioPromptContextTracker::new(
            &settings,
            &db,
            StudioOrigin::backchannel(&room.id),
            None,
            format_trigger_brief(
                Some("Alex"),
                "Pin the active task spec in Studio prompts",
                Some("On it — wiring origin context and pinned specs now."),
            ),
        );

        let initial = tracker.initial_channel_block();
        assert!(initial.contains("RECENT BACKCHANNEL CONVERSATION"));
        assert!(initial.contains("Audio Lab"));
        assert!(initial.contains("Pin the active task spec in Studio prompts"));
        assert!(!initial.contains("Old unrelated DM chatter"));
        assert!(!initial.contains("general room chatter"));

        // No new messages yet -> live delta must be empty (old DM must NOT leak).
        assert!(tracker.poll_live_deltas(&db).is_empty());

        // New message in the originating room + live DM steer both surface on the next poll.
        append_room_message(
            &dir,
            &room.id,
            "beta",
            "Beta",
            "#34d399",
            None,
            "Make sure Peer DM threads get initial context too.",
            None,
        )
        .unwrap();
        db.insert_chat_message("user", "Quick steer from DM: keep diffs small", None, false).unwrap();

        let delta = tracker.poll_live_deltas(&db);
        assert!(delta.contains("LIVE BACKCHANNEL UPDATES"));
        assert!(delta.contains("Make sure Peer DM threads get initial context too."));
        assert!(delta.contains("LIVE CONVERSATION WITH ALEX"));
        assert!(delta.contains("Quick steer from DM: keep diffs small"));

        // Subsequent poll without new messages is empty again.
        assert!(tracker.poll_live_deltas(&db).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn peer_dm_origin_embeds_thread_and_tracks_live_updates() {
        let (dir, settings, db) = test_env("peer_dm");
        append_peer_dm_message(
            &dir,
            "beta",
            "Beta",
            "#34d399",
            None,
            "alpha",
            "Alpha",
            "Can you inspect the parser edge case on empty lines?",
            0,
        )
        .unwrap();

        let mut tracker = StudioPromptContextTracker::new(
            &settings,
            &db,
            StudioOrigin::peer_dm("alpha", "beta", "Beta"),
            None,
            None,
        );
        let initial = tracker.initial_channel_block();
        assert!(initial.contains("RECENT PEER DM WITH BETA"));
        assert!(initial.contains("inspect the parser edge case"));
        assert!(tracker.poll_live_deltas(&db).is_empty());

        append_peer_dm_message(
            &dir,
            "beta",
            "Beta",
            "#34d399",
            None,
            "alpha",
            "Alpha",
            "Also check CRLF line endings.",
            1,
        )
        .unwrap();
        let delta = tracker.poll_live_deltas(&db);
        assert!(delta.contains("LIVE PEER DM UPDATES WITH BETA"));
        assert!(delta.contains("Also check CRLF line endings."));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn pins_linked_task_spec_and_detects_mid_run_updates() {
        let (dir, settings, db) = test_env("task_spec");
        let task = create_task(
            &dir,
            CreateTaskInput {
                title: "Embed prompt context in Studio".into(),
                status: Some(TaskStatus::Active),
                priority: Some(TaskPriority::High),
                assignee_id: Some("alpha".into()),
                assignee_name: Some("Alpha".into()),
                note: Some("Include originating channel and pin active task spec".into()),
                room_id: Some(DEFAULT_ROOM_ID.into()),
                pr_url: None,
                created_by: "Alex".into(),
                actor: TaskActor::Human,
                ..Default::default()
            },
        )
        .unwrap();

        let mut tracker = StudioPromptContextTracker::new(
            &settings,
            &db,
            StudioOrigin::backchannel(DEFAULT_ROOM_ID),
            Some(task.id),
            format_trigger_brief(Some("Alex"), "Embed prompt context in studio", None),
        );

        let full = tracker.render_full_spec_block("Embed prompt context in studio");
        assert!(full.contains("PINNED ACTIVE TASK SPEC"));
        assert!(full.contains(&format!("Task #{}", task.id)));
        assert!(full.contains("Include originating channel and pin active task spec"));
        assert!(full.contains("LAUNCH TRIGGER CONTEXT"));

        let delta1 = tracker.render_pinned_delta_spec("Embed prompt context in studio");
        assert!(delta1.contains("PINNED ACTIVE TASK SPEC"));
        assert!(!delta1.contains("TASK SPEC UPDATED MID-RUN"));

        update_task(
            &dir,
            task.id,
            UpdateTaskInput {
                note: Some(Some("Updated spec: also surface live room deltas".into())),
                actor: TaskActor::Human,
                ..Default::default()
            },
        )
        .unwrap();

        let delta2 = tracker.render_pinned_delta_spec("Embed prompt context in studio");
        assert!(delta2.contains("TASK SPEC UPDATED MID-RUN"));
        assert!(delta2.contains("Updated spec: also surface live room deltas"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn deleted_backchannel_room_falls_back_to_general_context() {
        let (dir, settings, db) = test_env("deleted_room");
        let room = create_room(&dir, "Temp", vec!["alpha".into()]).unwrap();
        delete_room(&dir, &room.id).unwrap();
        append_room_message(
            &dir,
            DEFAULT_ROOM_ID,
            "user",
            "Alex",
            "#e4e4e7",
            None,
            "Fallback general context message",
            None,
        )
        .unwrap();

        let tracker = StudioPromptContextTracker::new(
            &settings,
            &db,
            StudioOrigin::backchannel(&room.id),
            None,
            None,
        );
        assert!(tracker.initial_channel_block().contains("#general"));
        assert!(tracker
            .initial_channel_block()
            .contains("Fallback general context message"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
