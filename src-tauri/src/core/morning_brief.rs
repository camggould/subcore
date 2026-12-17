//! Pure domain engine for Subcore's hub-wide Morning Brief / Overnight Digest.
//! Aggregates overnight activity across all agents deterministically in pure Rust (~0W, 0 LLM tokens).

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use chrono::{DateTime, Duration, Local, NaiveDateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};

use crate::core::atelier::AtelierState;
use crate::core::backchannel_tasks::{format_pr_label, BackchannelTaskView, TaskStatus};
use crate::core::commitment::{CommitmentQueueState, CommitmentStatus};
use crate::core::permissions::{PendingPermissionRequest, PermissionRequestStatus};
use crate::schemas::{AgentExperience, MonologueEntry};

pub const DEFAULT_LOOKBACK_HOURS: i64 = 14;
pub const MAX_LOOKBACK_HOURS: i64 = 168;
const MAX_CURSOR_DISMISSED: usize = 128;
const MAX_SHIPPED_ITEMS: usize = 24;
const MAX_NOTE_ITEMS: usize = 16;
const MAX_DISCOVERIES_PER_AGENT: usize = 2;
const MIN_DISCOVERY_SHAREABILITY: f64 = 0.65;

static BRIEF_IO_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
fn brief_io_lock() -> &'static Mutex<()> { BRIEF_IO_LOCK.get_or_init(|| Mutex::new(())) }

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct MorningBriefCursor {
    pub last_acked_at: Option<DateTime<Utc>>,
    pub dismissed_ids: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct AgentBriefSource {
    pub agent_id: String,
    pub agent_name: String,
    pub studio_active: bool,
    pub studio_title: Option<String>,
    pub studio_phase: Option<String>,
    pub studio_step: usize,
    pub studio_max_steps: usize,
    pub atelier: AtelierState,
    pub commitments: CommitmentQueueState,
    pub monologue: Vec<MonologueEntry>,
    pub experiences: Vec<AgentExperience>,
    pub inner_notebook_md: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct BriefDecisionItem {
    pub id: String,
    /// "permission" | "pr_review" | "checkpoint" | "stale_task"
    pub kind: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub agent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub agent_name: Option<String>,
    pub timestamp: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub permission_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub permission_scope: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub permission_target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub task_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub task_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub pr_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub pr_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub room_id: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct BriefShippedItem {
    pub id: String,
    /// "task" | "studio_build"
    pub kind: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub agent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub agent_name: Option<String>,
    pub timestamp: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub task_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub pr_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub pr_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub room_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BriefNoteItem {
    pub id: String,
    /// "held_for_morning" | "rem_bridge" | "discovery"
    pub kind: String,
    pub title: String,
    pub body: String,
    pub agent_id: String,
    pub agent_name: String,
    pub timestamp: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BriefLiveWork {
    pub agent_id: String,
    pub agent_name: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub phase: Option<String>,
    pub step: usize,
    pub max_steps: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct BriefCounts {
    pub decisions: usize,
    pub shipped: usize,
    pub notes: usize,
    pub live: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MorningBriefSnapshot {
    pub generated_at: DateTime<Utc>,
    pub since: DateTime<Utc>,
    pub last_acked_at: Option<DateTime<Utc>>,
    pub window_hours: i64,
    pub unread_count: usize,
    pub counts: BriefCounts,
    pub decisions: Vec<BriefDecisionItem>,
    pub shipped: Vec<BriefShippedItem>,
    pub notes: Vec<BriefNoteItem>,
    pub live_work: Vec<BriefLiveWork>,
}

pub fn cursor_path(root_data_dir: &Path) -> PathBuf { root_data_dir.join("morning_brief_state.json") }

fn read_cursor_unlocked(root_data_dir: &Path) -> MorningBriefCursor {
    fs::read_to_string(cursor_path(root_data_dir))
        .ok()
        .and_then(|raw| serde_json::from_str::<MorningBriefCursor>(&raw).ok())
        .unwrap_or_default()
}

fn save_cursor_unlocked(root_data_dir: &Path, cursor: &MorningBriefCursor) -> Result<(), String> {
    fs::create_dir_all(root_data_dir).map_err(|e| format!("failed to create brief dir: {e}"))?;
    let path = cursor_path(root_data_dir);
    let json = serde_json::to_string_pretty(cursor).map_err(|e| format!("serialize brief cursor: {e}"))?;
    fs::write(&path, json).map_err(|e| format!("write {}: {e}", path.display()))
}

pub fn load_brief_cursor(root_data_dir: &Path) -> MorningBriefCursor {
    let _g = brief_io_lock().lock().ok();
    read_cursor_unlocked(root_data_dir)
}

pub fn ack_brief(root_data_dir: &Path, now: DateTime<Utc>) -> Result<MorningBriefCursor, String> {
    let _g = brief_io_lock().lock().map_err(|e| e.to_string())?;
    let mut cursor = read_cursor_unlocked(root_data_dir);
    cursor.last_acked_at = Some(now);
    if cursor.dismissed_ids.len() > 32 {
        let drop_n = cursor.dismissed_ids.len() - 32;
        cursor.dismissed_ids.drain(0..drop_n);
    }
    save_cursor_unlocked(root_data_dir, &cursor)?;
    Ok(cursor)
}

pub fn dismiss_brief_item(root_data_dir: &Path, raw_id: &str) -> Result<MorningBriefCursor, String> {
    let clean = raw_id.trim();
    if clean.is_empty() || clean.len() > 160 {
        return Err("Invalid brief item id.".into());
    }
    let _g = brief_io_lock().lock().map_err(|e| e.to_string())?;
    let mut cursor = read_cursor_unlocked(root_data_dir);
    if !cursor.dismissed_ids.iter().any(|id| id == clean) {
        cursor.dismissed_ids.push(clean.to_string());
    }
    if cursor.dismissed_ids.len() > MAX_CURSOR_DISMISSED {
        let drop_n = cursor.dismissed_ids.len() - MAX_CURSOR_DISMISSED;
        cursor.dismissed_ids.drain(0..drop_n);
    }
    save_cursor_unlocked(root_data_dir, &cursor)?;
    Ok(cursor)
}

pub fn resolve_since_window(
    now: DateTime<Utc>,
    last_acked_at: Option<DateTime<Utc>>,
    requested_hours: Option<u32>,
) -> (DateTime<Utc>, i64) {
    if let Some(h) = requested_hours {
        let clamped = (h as i64).clamp(1, MAX_LOOKBACK_HOURS);
        return (now - Duration::hours(clamped), clamped);
    }
    if let Some(acked) = last_acked_at {
        let age = now.signed_duration_since(acked);
        if age >= Duration::zero() && age <= Duration::hours(72) {
            return (acked, age.num_hours().max(1));
        }
    }
    (now - Duration::hours(DEFAULT_LOOKBACK_HOURS), DEFAULT_LOOKBACK_HOURS)
}

fn parse_ts(raw: Option<&str>) -> Option<DateTime<Utc>> {
    raw.and_then(|s| DateTime::parse_from_rfc3339(s.trim()).ok()).map(|dt| dt.with_timezone(&Utc))
}

fn clean_excerpt(raw: &str, max_chars: usize) -> String {
    let compact = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = compact.chars().take(max_chars).collect();
    if compact.chars().count() > max_chars { out.push('…'); }
    out
}

fn non_empty_excerpt(raw: Option<&str>, max_chars: usize) -> Option<String> {
    raw.map(str::trim).filter(|s| !s.is_empty()).map(|s| clean_excerpt(s, max_chars))
}

fn titles_overlap(a: &str, b: &str) -> bool {
    if a.eq_ignore_ascii_case(b) { return true; }
    let toks = |s: &str| -> HashSet<String> {
        s.split(|c: char| !c.is_ascii_alphanumeric())
            .map(|w| w.to_ascii_lowercase())
            .filter(|w| w.len() >= 3 && !matches!(w.as_str(), "the" | "and" | "for" | "with" | "task" | "studio" | "fix"))
            .collect()
    };
    let (sa, sb) = (toks(a), toks(b));
    let min_len = sa.len().min(sb.len());
    min_len > 0 && sa.intersection(&sb).count() >= 2 && (sa.intersection(&sb).count() * 100 / min_len) >= 60
}

fn stable_short_hash(s: &str) -> u64 {
    s.as_bytes().iter().fold(0xcbf29ce484222325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

/// Extract `- [YYYY-MM-DD HH:MM] (held for morning) ...` entries from `inner_notebook.md`.
pub fn extract_held_for_morning_notes(
    markdown: &str, since: DateTime<Utc>, agent_id: &str, agent_name: &str,
) -> Vec<BriefNoteItem> {
    let mut out = Vec::new();
    for line in markdown.lines() {
        let Some(rest) = line.trim().strip_prefix("- [") else { continue };
        let Some((stamp, body_raw)) = rest.split_once("] ") else { continue };
        let body_trim = body_raw.trim();
        let Some(held_body) = body_trim
            .strip_prefix("(held for morning)")
            .or_else(|| body_trim.strip_prefix("(Held for morning)"))
        else { continue };
        let clean_body = clean_excerpt(held_body, 220);
        if clean_body.is_empty() { continue; }
        let Some(naive) = NaiveDateTime::parse_from_str(stamp.trim(), "%Y-%m-%d %H:%M").ok() else { continue };
        let Some(ts) = Local.from_local_datetime(&naive).earliest().map(|dt| dt.with_timezone(&Utc)) else { continue };
        if ts < since { continue; }
        out.push(BriefNoteItem {
            id: format!("held:{agent_id}:{:012x}", stable_short_hash(&format!("{stamp}:{clean_body}"))),
            kind: "held_for_morning".into(),
            title: "Held for morning".into(),
            body: clean_body,
            agent_id: agent_id.to_string(),
            agent_name: agent_name.to_string(),
            timestamp: ts,
            url: None,
        });
    }
    out
}

pub fn build_morning_brief(
    now: DateTime<Utc>,
    cursor: &MorningBriefCursor,
    requested_hours: Option<u32>,
    agents: &[AgentBriefSource],
    tasks: &[BackchannelTaskView],
    pending_permissions: &[PendingPermissionRequest],
) -> MorningBriefSnapshot {
    let (since, window_hours) = resolve_since_window(now, cursor.last_acked_at, requested_hours);
    let dismissed: HashSet<&str> = cursor.dismissed_ids.iter().map(String::as_str).collect();

    let mut decisions = Vec::new();
    let mut shipped = Vec::new();
    let mut notes = Vec::new();
    let mut live_work = Vec::new();

    for req in pending_permissions.iter().filter(|r| r.status == PermissionRequestStatus::Pending) {
        decisions.push(BriefDecisionItem {
            id: format!("perm:{}", req.id),
            kind: "permission".into(),
            title: format!("Allow {} {}", req.scope.as_str(), clean_excerpt(&req.target, 72)),
            summary: non_empty_excerpt(Some(&req.reason), 180),
            agent_id: Some(req.agent_id.clone()),
            agent_name: req.agent_name.clone(),
            timestamp: parse_ts(Some(&req.created_at)).unwrap_or(now),
            permission_id: Some(req.id.clone()),
            permission_scope: Some(req.scope.as_str().to_string()),
            permission_target: Some(req.target.clone()),
            ..Default::default()
        });
    }

    let mut shipped_task_titles = Vec::new();
    for view in tasks {
        let t = &view.task;
        let ts = parse_ts(t.completed_at.as_deref()).or_else(|| parse_ts(Some(&t.updated_at))).unwrap_or(now);
        let room_id = Some(t.effective_room_id().to_string());
        let pr_label = t.pr_url.as_deref().map(format_pr_label);
        let summary = non_empty_excerpt(t.note.as_deref(), 180);

        if t.pr_url.is_some() && (ts >= since || t.status != TaskStatus::Done) {
            let id = format!("pr:{}", t.id);
            if !dismissed.contains(id.as_str()) {
                decisions.push(BriefDecisionItem {
                    id, kind: "pr_review".into(), title: clean_excerpt(&t.title, 110),
                    summary: summary.clone(), agent_id: t.assignee_id.clone(), agent_name: t.assignee_name.clone(),
                    timestamp: ts, task_id: Some(t.id), task_status: Some(t.status.as_str().into()),
                    pr_url: t.pr_url.clone(), pr_label: pr_label.clone(), room_id: room_id.clone(),
                    ..Default::default()
                });
            }
        } else if t.status == TaskStatus::Active && view.is_stale_claim && ts >= now - Duration::hours(72) {
            let id = format!("stale:{}", t.id);
            if !dismissed.contains(id.as_str()) {
                let hint = view.stale_minutes.map(|m| format!("Claimed {m}m ago with no active studio run"))
                    .unwrap_or_else(|| "Claimed with no active studio run".into());
                decisions.push(BriefDecisionItem {
                    id, kind: "stale_task".into(), title: clean_excerpt(&t.title, 110),
                    summary: Some(summary.clone().unwrap_or(hint)),
                    agent_id: t.assignee_id.clone(), agent_name: t.assignee_name.clone(),
                    timestamp: ts, task_id: Some(t.id), task_status: Some(t.status.as_str().into()),
                    room_id: room_id.clone(), ..Default::default()
                });
            }
        }

        if t.status == TaskStatus::Done && ts >= since {
            shipped_task_titles.push(t.title.clone());
            let id = format!("task:{}", t.id);
            if !dismissed.contains(id.as_str()) {
                shipped.push(BriefShippedItem {
                    id, kind: "task".into(), title: clean_excerpt(&t.title, 110), summary,
                    agent_id: t.assignee_id.clone(), agent_name: t.assignee_name.clone(),
                    timestamp: ts, task_id: Some(t.id), pr_url: t.pr_url.clone(), pr_label, room_id,
                });
            }
        }
    }

    for agent in agents {
        if agent.studio_active {
            live_work.push(BriefLiveWork {
                agent_id: agent.agent_id.clone(),
                agent_name: agent.agent_name.clone(),
                title: non_empty_excerpt(agent.studio_title.as_deref(), 88).unwrap_or_else(|| "Working in studio".into()),
                phase: non_empty_excerpt(agent.studio_phase.as_deref(), 96),
                step: agent.studio_step,
                max_steps: agent.studio_max_steps,
            });
        }

        let mut cp_titles = Vec::new();
        for arc in agent.atelier.arcs.iter().filter(|a| a.status == "active" && a.updated_at >= since) {
            let id = format!("arc:{}:{}", agent.agent_id, arc.slug);
            let frontier = arc.handoff_note.as_deref().filter(|s| !s.trim().is_empty()).unwrap_or(&arc.current_frontier);
            if dismissed.contains(id.as_str()) || frontier.trim().is_empty() { continue; }
            cp_titles.push(arc.title.clone());
            decisions.push(BriefDecisionItem {
                id, kind: "checkpoint".into(), title: clean_excerpt(&arc.title, 100),
                summary: Some(clean_excerpt(frontier, 180)),
                agent_id: Some(agent.agent_id.clone()), agent_name: Some(agent.agent_name.clone()),
                timestamp: arc.updated_at, ..Default::default()
            });
        }

        for item in agent.commitments.items.iter().filter(|c| c.status == CommitmentStatus::Checkpointed && c.updated_at >= since) {
            let id = format!("commit:{}:{}", agent.agent_id, item.id);
            if dismissed.contains(id.as_str()) || cp_titles.iter().any(|t| titles_overlap(t, &item.title)) { continue; }
            decisions.push(BriefDecisionItem {
                id, kind: "checkpoint".into(), title: clean_excerpt(&item.title, 100),
                summary: non_empty_excerpt(item.note.as_deref(), 180).or_else(|| Some(clean_excerpt(&item.goal, 180))),
                agent_id: Some(agent.agent_id.clone()), agent_name: Some(agent.agent_name.clone()),
                timestamp: item.updated_at, task_id: item.linked_task_id, room_id: item.room_id.clone(),
                ..Default::default()
            });
        }

        for build in agent.atelier.recent_builds.iter().filter(|b| b.completed_at >= since) {
            if shipped_task_titles.iter().any(|t| titles_overlap(t, &build.title)) { continue; }
            let id = format!("build:{}:{:010x}", agent.agent_id, stable_short_hash(&format!("{}:{}", build.title, build.completed_at.timestamp())));
            if dismissed.contains(id.as_str()) { continue; }
            shipped.push(BriefShippedItem {
                id, kind: "studio_build".into(), title: clean_excerpt(&build.title, 110),
                summary: non_empty_excerpt(Some(&build.summary), 180),
                agent_id: Some(agent.agent_id.clone()), agent_name: Some(agent.agent_name.clone()),
                timestamp: build.completed_at, ..Default::default()
            });
        }

        for note in extract_held_for_morning_notes(&agent.inner_notebook_md, since, &agent.agent_id, &agent.agent_name) {
            if !dismissed.contains(note.id.as_str()) { notes.push(note); }
        }

        for entry in agent.monologue.iter().filter(|m| m.kind == "rem_bridge" && m.timestamp >= since) {
            let body = clean_excerpt(&entry.content, 200);
            let id = format!("rem:{}:{}", agent.agent_id, entry.id.map(|i| i.to_string()).unwrap_or_else(|| entry.timestamp.timestamp().to_string()));
            if body.is_empty() || dismissed.contains(id.as_str()) { continue; }
            notes.push(BriefNoteItem {
                id, kind: "rem_bridge".into(), title: "Overnight connection".into(), body,
                agent_id: agent.agent_id.clone(), agent_name: agent.agent_name.clone(), timestamp: entry.timestamp, url: None,
            });
        }

        let mut discs: Vec<&AgentExperience> = agent.experiences.iter()
            .filter(|e| e.shared_at.is_none() && e.created_at >= since && e.shareability >= MIN_DISCOVERY_SHAREABILITY && !e.title.trim().is_empty())
            .collect();
        discs.sort_by(|a, b| b.shareability.partial_cmp(&a.shareability).unwrap_or(std::cmp::Ordering::Equal).then_with(|| b.created_at.cmp(&a.created_at)));
        for exp in discs.into_iter().take(MAX_DISCOVERIES_PER_AGENT) {
            let id = format!("exp:{}:{}", agent.agent_id, exp.id.map(|i| i.to_string()).unwrap_or_else(|| exp.created_at.timestamp().to_string()));
            if dismissed.contains(id.as_str()) { continue; }
            let body = non_empty_excerpt(Some(&exp.reflection), 190).unwrap_or_else(|| clean_excerpt(&exp.excerpt, 190));
            notes.push(BriefNoteItem {
                id, kind: "discovery".into(), title: clean_excerpt(&exp.title, 96), body,
                agent_id: agent.agent_id.clone(), agent_name: agent.agent_name.clone(), timestamp: exp.created_at,
                url: exp.url.clone().filter(|u| u.starts_with("http://") || u.starts_with("https://")),
            });
        }
    }

    let dec_rank = |k: &str| match k { "permission" => 0u8, "pr_review" => 1, "stale_task" => 2, _ => 3 };
    decisions.sort_by(|a, b| dec_rank(&a.kind).cmp(&dec_rank(&b.kind)).then_with(|| b.timestamp.cmp(&a.timestamp)));
    shipped.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
    shipped.truncate(MAX_SHIPPED_ITEMS);

    let note_rank = |k: &str| match k { "held_for_morning" => 0u8, "rem_bridge" => 1, _ => 2 };
    notes.sort_by(|a, b| note_rank(&a.kind).cmp(&note_rank(&b.kind)).then_with(|| b.timestamp.cmp(&a.timestamp)));
    notes.truncate(MAX_NOTE_ITEMS);

    let is_unread = |ts: DateTime<Utc>| cursor.last_acked_at.map_or(ts >= since, |a| ts > a);
    let unread_count = decisions.iter().filter(|d| d.kind == "permission" || is_unread(d.timestamp)).count()
        + shipped.iter().filter(|s| is_unread(s.timestamp)).count()
        + notes.iter().filter(|n| is_unread(n.timestamp)).count();

    let counts = BriefCounts {
        decisions: decisions.len(), shipped: shipped.len(), notes: notes.len(),
        live: live_work.len(), total: decisions.len() + shipped.len() + notes.len(),
    };
    MorningBriefSnapshot {
        generated_at: now, since, last_acked_at: cursor.last_acked_at, window_hours,
        unread_count, counts, decisions, shipped, notes, live_work,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::atelier::{BuildRecord, CreativeArc};
    use crate::core::backchannel_tasks::{BackchannelTask, TaskPriority};
    use crate::core::permissions::PermissionScope;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn sample_agent(now: DateTime<Utc>) -> AgentBriefSource {
        let stamp = (now - Duration::hours(2)).with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string();
        AgentBriefSource {
            agent_id: "alpha".into(), agent_name: "Alpha".into(),
            studio_active: false, studio_title: None, studio_phase: None, studio_step: 0, studio_max_steps: 40,
            atelier: AtelierState {
                arcs: vec![CreativeArc {
                    slug: "latency-pass".into(), title: "Voice pipeline latency pass".into(),
                    vision: "Cut turn-around latency".into(), workspace_dir: None, status: "active".into(),
                    sessions: 2, stalled_sessions: 0, current_frontier: "Benchmark VAD".into(),
                    milestones: vec![], draws_from: vec![], handoff_files: vec![], handoff_steps: vec![],
                    handoff_note: Some("Ready to pick between silero and energy gate".into()),
                    created_at: now - Duration::hours(8), updated_at: now - Duration::hours(1),
                }],
                craft_lessons: vec![],
                recent_builds: vec![
                    BuildRecord { title: "Add morning brief API".into(), summary: "Shipped".into(), workspace_dir: None, arc_slug: None, is_continuation: false, novelty_score: 0.9, completed_at: now - Duration::hours(2) },
                    BuildRecord { title: "Audio waveform visualizer prototype".into(), summary: "Canvas experiment".into(), workspace_dir: None, arc_slug: None, is_continuation: false, novelty_score: 0.85, completed_at: now - Duration::hours(3) },
                ],
            },
            commitments: CommitmentQueueState::default(),
            monologue: vec![MonologueEntry {
                id: Some(7), timestamp: now - Duration::hours(4), kind: "rem_bridge".into(),
                drive_context: "Overnight REM bridge".into(), content: "Sync lag and UI stutter share a lock".into(),
                impulse_action: None, acted_on: false,
            }],
            experiences: vec![AgentExperience {
                id: Some(11), created_at: now - Duration::hours(3), topic_slug: "rust-async".into(),
                source: "web".into(), mode: "essay_critique".into(), title: "Structured concurrency patterns".into(),
                url: Some("https://example.org/structured".into()), image_url: None, excerpt: "Excerpt".into(),
                reflection: "Clean cancellation hierarchy prevents orphaned tasks.".into(), shareability: 0.82, shared_at: None,
            }],
            inner_notebook_md: format!("- [{stamp}] (held for morning) Revisit cache eviction policy\n- [{stamp}] ordinary note\n"),
        }
    }

    #[test]
    fn builds_prioritized_deduped_morning_brief() {
        let now = Utc::now();
        let agent = sample_agent(now);
        let task_view = BackchannelTaskView {
            task: BackchannelTask {
                id: 42, title: "Add morning brief API".into(), status: TaskStatus::Done, priority: TaskPriority::High,
                assignee_id: Some("alpha".into()), assignee_name: Some("Alpha".into()), note: Some("All tests green".into()),
                spec: None, acceptance_criteria: vec![], context_refs: vec![], room_id: Some("general".into()),
                claimed_at: None, completed_at: Some((now - Duration::hours(2)).to_rfc3339()),
                pr_url: Some("https://github.com/org/repo/pull/99".into()), execution: None,
                created_by: "user".into(), created_at: (now - Duration::hours(6)).to_rfc3339(), updated_at: (now - Duration::hours(2)).to_rfc3339(),
            },
            execution_state: "completed".into(), is_stale_claim: false, stale_minutes: None, studio_live: false, live_work: None,
        };
        let perm = PendingPermissionRequest {
            id: "perm-1".into(), agent_id: "alpha".into(), agent_name: Some("Alpha".into()),
            scope: PermissionScope::Network, target: "crates.io".into(), reason: "Fetch crate metadata".into(),
            status: PermissionRequestStatus::Pending, created_at: (now - Duration::hours(5)).to_rfc3339(),
            resolved_at: None, source: Some("studio".into()),
        };

        let snap = build_morning_brief(now, &MorningBriefCursor::default(), None, &[agent], &[task_view], &[perm]);
        assert_eq!((snap.decisions.len(), snap.decisions[0].kind.as_str(), snap.decisions[1].kind.as_str(), snap.decisions[2].kind.as_str()), (3, "permission", "pr_review", "checkpoint"));
        assert_eq!(snap.decisions[1].pr_label.as_deref(), Some("PR #99"));
        assert_eq!((snap.shipped.len(), snap.shipped[0].kind.as_str(), snap.shipped[1].kind.as_str()), (2, "task", "studio_build"));
        assert_eq!((snap.notes.len(), snap.notes[0].kind.as_str(), snap.notes[1].kind.as_str(), snap.notes[2].kind.as_str()), (3, "held_for_morning", "rem_bridge", "discovery"));
        assert!(!snap.notes[0].body.contains("(held for morning)"));
        assert_eq!(snap.unread_count, 8);
    }

    #[test]
    fn ack_and_dismiss_cursor_persist_and_filter() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("subcore_brief_cursor_{nanos}"));
        let now = Utc::now();
        let after_dismiss = dismiss_brief_item(&dir, "arc:alpha:latency-pass").unwrap();
        let agent = sample_agent(now);
        let snap1 = build_morning_brief(now, &after_dismiss, None, &[agent.clone()], &[], &[]);
        assert!(snap1.decisions.iter().all(|d| d.id != "arc:alpha:latency-pass"));
        let after_ack = ack_brief(&dir, now).unwrap();
        let snap2 = build_morning_brief(now + Duration::seconds(5), &after_ack, None, &[agent], &[], &[]);
        assert_eq!((snap2.unread_count, snap2.counts.total), (0, 0));
        let _ = fs::remove_dir_all(dir);
    }
}
