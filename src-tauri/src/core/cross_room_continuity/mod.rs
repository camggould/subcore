//! Lightweight, deduplicated cross-room continuity bridge across 1-on-1 DM, Backchannel rooms,
//! Peer DMs, and Studio sessions.
//!
//! Pure-Rust (~0 W idle, 0 extra LLM tokens) projection over existing persistent stores
//! (`CommitmentQueueState`, `AtelierState.recent_builds`, `BackchannelTask`s, and multi-room
//! `RoomLog`s). Carries active commitments, recent Studio completions, and salient Backchannel
//! decisions across channels while strictly deduplicating against what is already visible in
//! the target prompt and staying within a tight character budget so channels never bloat or nag.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use chrono::{DateTime, Duration, Utc};

use crate::config::read_agent_registry;
use crate::core::atelier::Atelier;
use crate::core::backchannel_tasks::{list_tasks, BackchannelTask, TaskStatus};
use crate::core::chronos::TemporalCortex;
use crate::core::commitment::{
    load_commitments, CommitmentChannel, CommitmentStatus, COMMITMENT_TTL_HOURS,
};
use crate::core::rooms::{list_rooms, load_room_log, DEFAULT_ROOM_ID};
use crate::core::short_term_memory::{clip_single_line, score_spec_salience, ThreadEntry};
use crate::db::EpisodicDb;

const HEADER_LINE: &str =
    "=== CROSS-ROOM CONTINUITY (QUIET MEMORY — DO NOT RE-ANNOUNCE OR NAG) ===";
const MAX_COMMITMENT_LINES: usize = 3;
const MAX_STUDIO_COMPLETION_LINES: usize = 3;
const MAX_DECISION_LINES: usize = 3;
const STUDIO_RECENCY_HOURS: i64 = 18;
const DECISION_RECENCY_HOURS: i64 = 24;
const ROOM_SCAN_TAIL: usize = 48;
const MIN_DECISION_SALIENCE: f32 = 2.25;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContinuitySurface<'a> {
    Dm,
    Backchannel { room_id: &'a str },
    PeerDm { peer_id: &'a str },
    Studio {
        origin_channel: CommitmentChannel,
        origin_room_id: Option<&'a str>,
        active_title: Option<&'a str>,
        linked_task_id: Option<u64>,
    },
}

impl ContinuitySurface<'_> {
    fn default_max_chars(self) -> usize {
        match self {
            Self::Dm | Self::Studio { .. } => 880,
            Self::Backchannel { .. } | Self::PeerDm { .. } => 780,
        }
    }
    fn is_shared_or_peer(self) -> bool {
        matches!(self, Self::Backchannel { .. } | Self::PeerDm { .. })
    }
}

pub struct CrossRoomContinuityInput<'a> {
    pub root_data_dir: &'a Path,
    pub db: &'a EpisodicDb,
    pub agent_id: &'a str,
    pub surface: ContinuitySurface<'a>,
    pub active_studio_title: Option<&'a str>,
    pub already_visible_texts: &'a [&'a str],
    pub already_visible_task_ids: &'a [u64],
    pub now: DateTime<Utc>,
    pub max_chars: Option<usize>,
}

/// Strip embedded `[[action_card:...]]`, `[[image:...]]`, `[[peer_dm:...]]`, `[[bluesky_post:...]]`.
fn strip_embedded_markers(raw: &str) -> String {
    let (mut out, mut rest) = (String::with_capacity(raw.len()), raw);
    while let Some(pos) = rest.find("[[") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 2..];
        let is_marker = ["action_card:", "image:", "peer_dm:", "bluesky_post:"]
            .iter()
            .any(|p| after.starts_with(p));
        if is_marker {
            match after.find("]]") {
                Some(end) => { rest = &after[end + 2..]; continue; }
                None => return out,
            }
        }
        out.push_str("[[");
        rest = after;
    }
    out.push_str(rest);
    out
}

fn norm_tokens(text: &str) -> HashSet<String> {
    const STOP: &[&str] = &[
        "the", "and", "for", "with", "this", "that", "from", "into", "have", "just", "about",
        "your", "you", "are", "was", "will", "can", "not", "but", "our", "now", "out", "all",
        "has", "had", "were", "been", "also", "then", "than", "when", "what", "where", "which",
        "their", "there", "they", "them", "some", "more", "only", "still", "back", "step", "steps",
        "studio", "draft", "shipped", "queued", "running", "ago",
    ];
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .map(|w| w.to_ascii_lowercase())
        .filter(|w| w.len() >= 3 && !STOP.contains(&w.as_str()))
        .collect()
}

fn jaccard(a: &HashSet<String>, b: &HashSet<String>) -> f32 {
    if a.is_empty() || b.is_empty() { return 0.0; }
    let union = a.union(b).count() as f32;
    if union <= 0.0 { 0.0 } else { a.intersection(b).count() as f32 / union }
}

fn containment(needle: &HashSet<String>, haystack: &HashSet<String>) -> f32 {
    if needle.is_empty() || haystack.is_empty() { 0.0 }
    else { needle.intersection(haystack).count() as f32 / needle.len() as f32 }
}

fn push_unique_u64(out: &mut Vec<u64>, n: u64) {
    if !out.contains(&n) { out.push(n); }
}

fn extract_prefixed_hash_ids(lower: &str, keyword: &str, out: &mut Vec<u64>) {
    let tokens: Vec<&str> = lower.split_whitespace().collect();
    for (idx, raw) in tokens.iter().enumerate() {
        let clean = raw.trim_matches(|c: char| "()[]<>,;:\"'`.".contains(c));
        if let Some(digits) = clean.strip_prefix('#') {
            if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
                let prev = idx.checked_sub(1).and_then(|i| tokens.get(i))
                    .map(|t| t.trim_matches(|c: char| !c.is_ascii_alphanumeric()));
                if prev == Some(keyword) {
                    if let Ok(n) = digits.parse::<u64>() { push_unique_u64(out, n); }
                }
            }
        }
    }
}

/// Extract canonical PR numbers (`107`) from URLs (`/pull/107`) or text (`PR #107`).
fn extract_pr_numbers(text: &str) -> Vec<u64> {
    let mut out = Vec::new();
    let lower = text.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some(pos) = rest.find("/pull/") {
        let after = &rest[pos + "/pull/".len()..];
        let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(n) = digits.parse::<u64>() { push_unique_u64(&mut out, n); }
        rest = after;
    }
    extract_prefixed_hash_ids(&lower, "pr", &mut out);
    out
}

/// Extract explicit task IDs (`task #42`, `- #42 [...]`) from prompt text.
fn extract_task_ids(text: &str) -> Vec<u64> {
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("- #") {
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if rest[digits.len()..].starts_with(" [") {
                if let Ok(n) = digits.parse::<u64>() { push_unique_u64(&mut out, n); }
            }
        }
        extract_prefixed_hash_ids(&trimmed.to_ascii_lowercase(), "task", &mut out);
    }
    out
}

fn extract_pr_url(text: &str) -> Option<String> {
    text.split_whitespace().find_map(|tok| {
        let clean = tok.trim_matches(|c: char| "()[]<>,;:\"'`.".contains(c));
        ((clean.starts_with("https://") || clean.starts_with("http://")) && clean.contains("/pull/"))
            .then(|| clean.to_string())
    })
}

fn short_pr_badge(pr_url: &str) -> String {
    extract_pr_numbers(pr_url)
        .into_iter()
        .next()
        .map(|n| format!("PR #{n}"))
        .unwrap_or_else(|| "PR".to_string())
}

struct DedupeIndex {
    pr_numbers: HashSet<u64>,
    task_ids: HashSet<u64>,
    lines_lower: Vec<String>,
    line_tokens: Vec<HashSet<String>>,
}

impl DedupeIndex {
    fn new(already_visible_texts: &[&str], already_visible_task_ids: &[u64]) -> Self {
        let mut idx = Self {
            pr_numbers: HashSet::new(),
            task_ids: already_visible_task_ids.iter().copied().collect(),
            lines_lower: Vec::new(),
            line_tokens: Vec::new(),
        };
        for raw in already_visible_texts { idx.ingest(raw); }
        idx
    }

    fn ingest(&mut self, raw: &str) {
        if raw.trim().is_empty() { return; }
        for pr in extract_pr_numbers(raw) { self.pr_numbers.insert(pr); }
        for tid in extract_task_ids(raw) { self.task_ids.insert(tid); }
        for line in strip_embedded_markers(raw).lines() {
            let norm = clip_single_line(line, 400).to_ascii_lowercase();
            if norm.chars().count() < 8 { continue; }
            let toks = norm_tokens(&norm);
            if !toks.is_empty() {
                self.line_tokens.push(toks);
                self.lines_lower.push(norm);
            }
        }
    }

    fn is_duplicate(
        &self,
        title_opt: Option<&str>,
        text: &str,
        pr_nums: &[u64],
        task_id: Option<u64>,
        dedupe_by_task_id: bool,
    ) -> bool {
        if pr_nums.iter().any(|p| self.pr_numbers.contains(p)) { return true; }
        if dedupe_by_task_id && task_id.is_some_and(|tid| self.task_ids.contains(&tid)) {
            return true;
        }
        if let Some(title) = title_opt {
            let t_norm = clip_single_line(title, 120).to_ascii_lowercase();
            if t_norm.chars().count() >= 14 && self.lines_lower.iter().any(|l| l.contains(&t_norm)) {
                return true;
            }
        }
        let cand_toks = norm_tokens(text);
        if cand_toks.is_empty() { return false; }
        self.line_tokens.iter().any(|prev| {
            jaccard(&cand_toks, prev) >= 0.50
                || (cand_toks.len() >= 4 && containment(&cand_toks, prev) >= 0.75)
                || (prev.len() >= 4 && containment(prev, &cand_toks) >= 0.80)
        })
    }
}

fn channel_origin_label(channel: CommitmentChannel, room_id: Option<&str>, peer_name: Option<&str>) -> String {
    match channel {
        CommitmentChannel::Dm => "DM".to_string(),
        CommitmentChannel::Backchannel => format!(
            "#{}",
            room_id.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(DEFAULT_ROOM_ID)
        ),
        CommitmentChannel::PeerDm => match peer_name.map(str::trim).filter(|s| !s.is_empty()) {
            Some(p) => format!("peer {p}"),
            None => "peer DM".to_string(),
        },
    }
}

fn within_recency(ts: DateTime<Utc>, now: DateTime<Utc>, max_hours: i64) -> bool {
    let delta = now - ts;
    delta >= Duration::minutes(-5) && delta <= Duration::hours(max_hours)
}

fn collect_active_commitments(
    input: &CrossRoomContinuityInput<'_>,
    tasks: &[BackchannelTask],
    dedupe: &mut DedupeIndex,
) -> Vec<String> {
    let state = load_commitments(input.db);
    let ttl = Duration::hours(COMMITMENT_TTL_HOURS);
    let (studio_active_title, studio_linked_task_id) = match input.surface {
        ContinuitySurface::Studio { active_title, linked_task_id, .. } => {
            (active_title.or(input.active_studio_title), linked_task_id)
        }
        _ => (input.active_studio_title, None),
    };

    let mut out = Vec::new();
    for item in &state.items {
        if !matches!(item.status, CommitmentStatus::Pending | CommitmentStatus::Dispatched)
            || (input.now - item.created_at) > ttl
        {
            continue;
        }
        if let Some(task) = item.linked_task_id.and_then(|tid| tasks.iter().find(|t| t.id == tid)) {
            if task.status == TaskStatus::Done
                || task.pr_url.is_some()
                || task.assignee_id.as_deref().is_some_and(|o| !o.eq_ignore_ascii_case(input.agent_id))
            {
                continue;
            }
        }
        if item.status == CommitmentStatus::Dispatched {
            let same_task = studio_linked_task_id.is_some() && item.linked_task_id == studio_linked_task_id;
            let same_title = studio_active_title.is_some_and(|st| {
                st.eq_ignore_ascii_case(&item.title)
                    || jaccard(&norm_tokens(st), &norm_tokens(&item.title)) >= 0.50
            });
            if same_task || same_title || matches!(input.surface, ContinuitySurface::Studio { .. }) {
                continue;
            }
        }
        if studio_linked_task_id.is_some() && item.linked_task_id == studio_linked_task_id {
            continue;
        }

        let title = clip_single_line(&item.title, 76);
        let status_lbl = if item.status == CommitmentStatus::Dispatched && studio_active_title.is_some() {
            "running"
        } else {
            "queued"
        };
        let origin_lbl = channel_origin_label(item.channel, item.room_id.as_deref(), item.peer_name.as_deref());
        let task_suffix = item.linked_task_id.map(|id| format!(" (task #{id})")).unwrap_or_default();

        // Privacy boundary: in shared rooms or Peer DMs, never leak DM commitment prose — title only.
        let line = if input.surface.is_shared_or_peer() && item.channel == CommitmentChannel::Dm {
            format!("- [{status_lbl} · {origin_lbl}] {title}{task_suffix}")
        } else {
            let goal_clean = clip_single_line(&item.goal, 90);
            let show_goal = !goal_clean.is_empty()
                && !goal_clean.to_ascii_lowercase().contains(&title.to_ascii_lowercase())
                && jaccard(&norm_tokens(&title), &norm_tokens(&goal_clean)) < 0.55;
            if show_goal {
                format!("- [{status_lbl} · {origin_lbl}] {title}{task_suffix} — {goal_clean}")
            } else {
                format!("- [{status_lbl} · {origin_lbl}] {title}{task_suffix}")
            }
        };

        let prs = extract_pr_numbers(&line);
        let dedupe_by_task = item.status == CommitmentStatus::Dispatched;
        if dedupe.is_duplicate(Some(&title), &line, &prs, item.linked_task_id, dedupe_by_task) {
            continue;
        }
        dedupe.ingest(&line);
        out.push(line);
        if out.len() >= MAX_COMMITMENT_LINES { break; }
    }
    out
}

#[derive(Debug, Clone)]
struct RecentStudioItem {
    title: String,
    summary: String,
    pr_url: Option<String>,
    task_id: Option<u64>,
    checkpointed: bool,
    at: DateTime<Utc>,
}

fn merge_or_push_studio_item(items: &mut Vec<RecentStudioItem>, cand: RecentStudioItem) {
    let cand_prs = cand.pr_url.as_deref().map(extract_pr_numbers).unwrap_or_default();
    let cand_toks = norm_tokens(&format!("{} {}", cand.title, cand.summary));
    for existing in items.iter_mut() {
        let same_task = cand.task_id.is_some() && existing.task_id == cand.task_id;
        let same_pr = !cand_prs.is_empty()
            && existing.pr_url.as_deref().map(extract_pr_numbers)
                .is_some_and(|eprs| cand_prs.iter().any(|p| eprs.contains(p)));
        let same_title = existing.title.eq_ignore_ascii_case(&cand.title);
        let existing_toks = norm_tokens(&format!("{} {}", existing.title, existing.summary));
        if same_task || same_pr || same_title || jaccard(&cand_toks, &existing_toks) >= 0.48 {
            if existing.pr_url.is_none() { existing.pr_url = cand.pr_url; }
            if existing.task_id.is_none() { existing.task_id = cand.task_id; }
            if existing.summary.len() < cand.summary.len() && !cand.summary.is_empty() {
                existing.summary = cand.summary;
            }
            if !cand.checkpointed { existing.checkpointed = false; }
            if cand.at > existing.at { existing.at = cand.at; }
            return;
        }
    }
    items.push(cand);
}

fn collect_recent_studio_completions(
    input: &CrossRoomContinuityInput<'_>,
    tasks: &[BackchannelTask],
    dedupe: &mut DedupeIndex,
) -> Vec<String> {
    let mut merged: Vec<RecentStudioItem> = Vec::new();

    for b in Atelier::load(input.db).recent_builds.iter().rev().take(10) {
        if !within_recency(b.completed_at, input.now, STUDIO_RECENCY_HOURS) { continue; }
        let title = clip_single_line(&b.title, 72);
        if title.is_empty() { continue; }
        merge_or_push_studio_item(&mut merged, RecentStudioItem {
            title,
            summary: clip_single_line(&strip_embedded_markers(&b.summary), 130),
            pr_url: extract_pr_url(&b.summary),
            task_id: extract_task_ids(&format!("{} {}", b.title, b.summary)).into_iter().next(),
            checkpointed: false,
            at: b.completed_at,
        });
    }

    for c in load_commitments(input.db).items.iter().rev() {
        if !matches!(c.status, CommitmentStatus::Completed | CommitmentStatus::Checkpointed)
            || !within_recency(c.updated_at, input.now, STUDIO_RECENCY_HOURS)
        {
            continue;
        }
        let note = c.note.as_deref().unwrap_or("");
        merge_or_push_studio_item(&mut merged, RecentStudioItem {
            title: clip_single_line(&c.title, 72),
            summary: clip_single_line(&strip_embedded_markers(note), 130),
            pr_url: extract_pr_url(note),
            task_id: c.linked_task_id,
            checkpointed: c.status == CommitmentStatus::Checkpointed,
            at: c.updated_at,
        });
    }

    for t in tasks {
        if !t.assignee_id.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(input.agent_id)) {
            continue;
        }
        let exec_state = t.execution.as_ref().map(|e| e.state.as_str());
        if !(t.status == TaskStatus::Done
            || t.pr_url.is_some()
            || matches!(exec_state, Some("completed") | Some("checkpointed")))
        {
            continue;
        }
        let ts_str = t.completed_at.as_deref()
            .or_else(|| t.execution.as_ref().and_then(|e| e.ended_at.as_deref()))
            .unwrap_or(&t.updated_at);
        let Ok(ts) = DateTime::parse_from_rfc3339(ts_str).map(|d| d.with_timezone(&Utc)) else { continue };
        if !within_recency(ts, input.now, STUDIO_RECENCY_HOURS) { continue; }
        merge_or_push_studio_item(&mut merged, RecentStudioItem {
            title: clip_single_line(&t.title, 72),
            summary: clip_single_line(t.note.as_deref().unwrap_or(""), 130),
            pr_url: t.pr_url.clone(),
            task_id: Some(t.id),
            checkpointed: exec_state == Some("checkpointed") && t.status != TaskStatus::Done,
            at: ts,
        });
    }

    merged.sort_by(|a, b| b.at.cmp(&a.at));
    let active_title_check = match input.surface {
        ContinuitySurface::Studio { active_title, .. } => active_title.or(input.active_studio_title),
        _ => input.active_studio_title,
    };

    let mut out = Vec::new();
    for item in merged {
        if active_title_check.is_some_and(|at| at.eq_ignore_ascii_case(&item.title)) { continue; }
        let status_lbl = if item.checkpointed { "checkpointed" } else { "shipped" };
        let age = TemporalCortex::format_relative_ago(item.at, input.now);
        let mut badges = Vec::new();
        if let Some(ref pr) = item.pr_url { badges.push(short_pr_badge(pr)); }
        if let Some(tid) = item.task_id { badges.push(format!("task #{tid}")); }
        let badge_str = if badges.is_empty() { String::new() } else { format!(" ({})", badges.join(", ")) };
        let show_summary = !item.summary.is_empty()
            && !item.summary.eq_ignore_ascii_case(&item.title)
            && jaccard(&norm_tokens(&item.title), &norm_tokens(&item.summary)) < 0.70;
        let line = if show_summary {
            format!("- [{status_lbl} · {age}] {}{badge_str}: {}", item.title, item.summary)
        } else {
            format!("- [{status_lbl} · {age}] {}{badge_str}", item.title)
        };

        let mut pr_nums = extract_pr_numbers(&line);
        if let Some(ref pr) = item.pr_url {
            for n in extract_pr_numbers(pr) { push_unique_u64(&mut pr_nums, n); }
        }
        let sig = format!("{} {}", item.title, item.summary);
        if dedupe.is_duplicate(Some(&item.title), &sig, &pr_nums, item.task_id, false) { continue; }
        dedupe.ingest(&line);
        if let Some(ref pr) = item.pr_url { dedupe.ingest(pr); }
        out.push(line);
        if out.len() >= MAX_STUDIO_COMPLETION_LINES { break; }
    }
    out
}

fn decision_signal_boost(lower: &str) -> f32 {
    const MARKERS: &[&str] = &[
        "decided", "decision", "agreed", "let's ", "let’s ", "priority", "focus on", "focus back",
        "shipped", "landed", "draft pr", "/pull/", "pr #", "blocked", "constraint", "must ", "never ",
    ];
    (MARKERS.iter().filter(|m| lower.contains(*m)).count() as f32 * 0.55).min(1.65)
}

fn collect_backchannel_decisions(
    input: &CrossRoomContinuityInput<'_>,
    dedupe: &mut DedupeIndex,
) -> Vec<String> {
    let display_names: HashMap<String, String> = read_agent_registry(input.root_data_dir)
        .agents.into_iter()
        .filter(|a| !a.name.trim().is_empty())
        .map(|a| (a.id.to_ascii_lowercase(), a.name))
        .collect();
    let exclude_room = match input.surface {
        ContinuitySurface::Backchannel { room_id } => Some(room_id),
        _ => None,
    };

    struct ScoredDecision {
        score: f32,
        ts: DateTime<Utc>,
        room_label: String,
        sender: String,
        text: String,
        pr_nums: Vec<u64>,
    }

    let mut candidates = Vec::new();
    for room in list_rooms(input.root_data_dir) {
        if !room.includes_agent(input.agent_id)
            || exclude_room.is_some_and(|ex| room.id.eq_ignore_ascii_case(ex))
        {
            continue;
        }
        let log = load_room_log(input.root_data_dir, &room.id);
        let slice = &log.messages[log.messages.len().saturating_sub(ROOM_SCAN_TAIL)..];
        for (i, msg) in slice.iter().enumerate() {
            let Ok(ts) = DateTime::parse_from_rfc3339(&msg.timestamp).map(|d| d.with_timezone(&Utc)) else { continue };
            if !within_recency(ts, input.now, DECISION_RECENCY_HOURS) { continue; }
            let pr_nums = extract_pr_numbers(&msg.content);
            let stripped = strip_embedded_markers(&msg.content);
            let clean = clip_single_line(&stripped, 155);
            if clean.chars().count() < 16 { continue; }
            let entry = ThreadEntry {
                id: msg.id, sender: msg.sender_name.clone(), is_human: msg.sender_id == "user",
                content: stripped, reply_to: msg.reply_to,
            };
            let base = score_spec_salience(&entry, slice.len().saturating_sub(i + 1));
            if base <= 0.0 { continue; }
            let score = base + decision_signal_boost(&clean.to_ascii_lowercase());
            if score < MIN_DECISION_SALIENCE { continue; }
            let sender = if msg.sender_id == "user" {
                msg.sender_name.clone()
            } else {
                display_names.get(&msg.sender_id.to_ascii_lowercase()).cloned().unwrap_or_else(|| msg.sender_name.clone())
            };
            candidates.push(ScoredDecision {
                score, ts, room_label: room.id.clone(), sender, text: clean, pr_nums,
            });
        }
    }

    candidates.sort_by(|a, b| {
        b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal).then_with(|| b.ts.cmp(&a.ts))
    });
    let mut chosen = Vec::new();
    for cand in candidates {
        if dedupe.is_duplicate(None, &cand.text, &cand.pr_nums, None, false) { continue; }
        dedupe.ingest(&cand.text);
        chosen.push(cand);
        if chosen.len() >= MAX_DECISION_LINES { break; }
    }
    chosen.sort_by(|a, b| a.ts.cmp(&b.ts));
    chosen.into_iter().map(|d| {
        format!("- [#{} · {} · {}] {}", d.room_label, d.sender, TemporalCortex::format_relative_ago(d.ts, input.now), d.text)
    }).collect()
}

/// Assemble a bounded, deduplicated cross-room continuity prompt block for the target surface.
/// Returns `None` when there is zero non-duplicate signal (adding 0 prompt bytes).
pub fn build_cross_room_continuity_block(input: &CrossRoomContinuityInput<'_>) -> Option<String> {
    let max_chars = input.max_chars.unwrap_or_else(|| input.surface.default_max_chars());
    if max_chars < HEADER_LINE.chars().count() + 40 { return None; }

    let mut dedupe = DedupeIndex::new(input.already_visible_texts, input.already_visible_task_ids);
    let tasks = list_tasks(input.root_data_dir);
    let commitments = collect_active_commitments(input, &tasks, &mut dedupe);
    let completions = collect_recent_studio_completions(input, &tasks, &mut dedupe);
    let decisions = collect_backchannel_decisions(input, &mut dedupe);
    if commitments.is_empty() && completions.is_empty() && decisions.is_empty() { return None; }

    let mut out = HEADER_LINE.to_string();
    let append_section = |buf: &mut String, heading: &str, items: &[String]| {
        let Some(first) = items.first() else { return };
        if buf.chars().count() + 2 + heading.chars().count() + first.chars().count() > max_chars {
            return;
        }
        buf.push('\n');
        buf.push_str(heading);
        for item in items {
            if buf.chars().count() + 1 + item.chars().count() > max_chars { break; }
            buf.push('\n');
            buf.push_str(item);
        }
    };

    append_section(&mut out, "Active commitments:", &commitments);
    append_section(&mut out, "Recent Studio completions:", &completions);
    append_section(&mut out, "Backchannel decisions:", &decisions);
    (out.len() > HEADER_LINE.len()).then_some(out)
}

#[cfg(test)]
mod tests;
