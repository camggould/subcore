//! Subcortex Commitment Queue & Local Small-Model Commitment Classifier.
//!
//! Replaces brittle hardcoded English phrase-matching heuristics with a unified Bitter Lesson loop:
//! 1. Deterministic commitments: claimed `<task>` items, externally assigned `Active` tasks, and
//!    `<studio_delegate>` requests queued while Studio is busy.
//! 2. Semantic commitments: 0-cloud-token local `SmallModel` classifier over `(trigger, reply,
//!    execution_evidence)` across DM, Backchannel, and Peer DM.
//! 3. Persistent subcortex queue: survives busy Studio slots and restarts, feeds `agency.rs`, and
//!    reconciles on Studio end.

use std::collections::HashSet;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::core::backchannel_tasks::{BackchannelTask, TaskPriority, TaskStatus};
use crate::db::EpisodicDb;

pub const COMMITMENTS_KV_KEY: &str = "subcortex_commitments_v1";
pub const MAX_COMMITMENTS: usize = 16;
pub const COMMITMENT_TTL_HOURS: i64 = 6;
pub const MAX_COMMITMENT_ATTEMPTS: u8 = 2;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CommitmentSource { TaskClaim, StudioDelegate, SubcortexClassified, ProspectiveIntention }

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CommitmentChannel { Dm, Backchannel, PeerDm }

impl CommitmentChannel {
    pub fn as_str(self) -> &'static str {
        match self { Self::Dm => "dm", Self::Backchannel => "backchannel", Self::PeerDm => "peer_dm" }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CommitmentStatus { Pending, Dispatched, Completed, Checkpointed, Abandoned }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SubcortexCommitment {
    pub id: u64,
    pub title: String,
    pub goal: String,
    pub phase: String,
    pub channel: CommitmentChannel,
    #[serde(default)] pub room_id: Option<String>,
    #[serde(default)] pub peer_id: Option<String>,
    #[serde(default)] pub peer_name: Option<String>,
    pub source: CommitmentSource,
    #[serde(default)] pub linked_task_id: Option<u64>,
    pub status: CommitmentStatus,
    #[serde(default)] pub attempts: u8,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default)] pub last_attempt_at: Option<DateTime<Utc>>,
    #[serde(default)] pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub prompt_context: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CommitmentQueueState { pub next_id: u64, pub items: Vec<SubcortexCommitment> }
impl Default for CommitmentQueueState {
    fn default() -> Self { Self { next_id: 1, items: Vec::new() } }
}

#[derive(Debug, Clone)]
pub struct EnqueueCommitmentRequest {
    pub title: String, pub goal: String, pub phase: String,
    pub channel: CommitmentChannel, pub room_id: Option<String>,
    pub peer_id: Option<String>, pub peer_name: Option<String>,
    pub source: CommitmentSource, pub linked_task_id: Option<u64>,
    pub prompt_context: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchCandidate {
    pub commitment_id: Option<u64>, pub task_id: Option<u64>,
    pub title: String, pub goal: String, pub phase: String,
    pub channel: CommitmentChannel, pub room_id: Option<String>,
    pub peer_id: Option<String>, pub peer_name: Option<String>,
    pub source: CommitmentSource,
    pub prompt_context: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TurnClassifierInput<'a> {
    pub channel: CommitmentChannel, pub trigger_speaker: &'a str, pub trigger_text: &'a str,
    pub reply_text: &'a str, pub pre_reply_stance: &'a str, pub evidence_summary: &'a str,
    pub already_committed_or_spawned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubcortexTurnClassification {
    CommitStudio { title: String, goal: String },
    Adopted { summary: String, domain: Option<String> },
    HeldBoundary,
    Softened,
    None,
}

fn clean_text(raw: &str, max_chars: usize) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max_chars).collect()
}

fn norm_tokens(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .map(|w| w.to_ascii_lowercase())
        .filter(|w| {
            w.len() >= 3
                && !matches!(
                    w.as_str(),
                    "the" | "and" | "for" | "with" | "this" | "that" | "from" | "into" | "studio" | "task" | "work" | "will" | "now"
                )
        })
        .collect()
}

fn token_jaccard(a: &str, b: &str) -> f32 {
    let (sa, sb) = (norm_tokens(a), norm_tokens(b));
    let union = sa.union(&sb).count() as f32;
    if sa.is_empty() || sb.is_empty() || union <= 0.0 { 0.0 } else { sa.intersection(&sb).count() as f32 / union }
}

pub fn load_commitments(db: &EpisodicDb) -> CommitmentQueueState {
    db.get_kv(COMMITMENTS_KV_KEY).ok().flatten()
        .and_then(|raw| serde_json::from_str::<CommitmentQueueState>(&raw).ok())
        .unwrap_or_default()
}

pub fn save_commitments(db: &EpisodicDb, state: &CommitmentQueueState) {
    if let Ok(json) = serde_json::to_string(state) {
        let _ = db.set_kv(COMMITMENTS_KV_KEY, &json);
    }
}

pub fn recover_orphaned_dispatched(state: &mut CommitmentQueueState, now: DateTime<Utc>) -> bool {
    let ttl = Duration::hours(COMMITMENT_TTL_HOURS);
    let mut changed = false;
    for item in &mut state.items {
        if item.status != CommitmentStatus::Dispatched { continue; }
        if item.attempts < MAX_COMMITMENT_ATTEMPTS && (now - item.created_at) <= ttl {
            item.status = CommitmentStatus::Pending;
            item.last_attempt_at = None;
            item.note = Some("Recovered orphaned dispatched commitment".into());
        } else {
            item.status = CommitmentStatus::Abandoned;
            item.note = Some("Studio exited without reconciling".into());
        }
        item.updated_at = now;
        changed = true;
    }
    changed
}

pub fn prune_commitments(state: &mut CommitmentQueueState, now: DateTime<Utc>) {
    let ttl = Duration::hours(COMMITMENT_TTL_HOURS);
    for item in &mut state.items {
        if item.status == CommitmentStatus::Pending && (now - item.created_at) > ttl {
            item.status = CommitmentStatus::Abandoned;
            item.updated_at = now;
            if item.note.is_none() { item.note = Some("Expired before dispatch".into()); }
        }
    }
    while state.items.len() > MAX_COMMITMENTS {
        let pos = state.items.iter()
            .position(|c| !matches!(c.status, CommitmentStatus::Pending | CommitmentStatus::Dispatched))
            .unwrap_or(0);
        state.items.remove(pos);
    }
}

/// Enqueue a commitment, deduplicating against active `Pending` / `Dispatched` items.
pub fn enqueue_commitment(
    state: &mut CommitmentQueueState,
    req: EnqueueCommitmentRequest,
    now: DateTime<Utc>,
) -> Option<u64> {
    prune_commitments(state, now);
    let (title, goal) = (clean_text(&req.title, 96), clean_text(&req.goal, 480));
    if title.is_empty() && goal.is_empty() { return None; }
    let eff_title = if title.is_empty() { clean_text(&goal, 64) } else { title };
    let eff_goal = if goal.is_empty() { eff_title.clone() } else { goal };
    let eff_phase = match clean_text(&req.phase, 120) {
        p if p.is_empty() => format!("Starting: {eff_title}"),
        p => p,
    };

    let clean_peer_id = req.peer_id.map(|p| clean_text(&p, 64)).filter(|s| !s.is_empty());
    let clean_peer_name = req.peer_name.map(|p| clean_text(&p, 64)).filter(|s| !s.is_empty());
    let clean_prompt_context = req
        .prompt_context
        .map(|p| p.trim().chars().take(900).collect::<String>())
        .filter(|s| !s.is_empty());

    let candidate_sig = format!("{eff_title} {eff_goal}");
    for existing in &mut state.items {
        if !matches!(existing.status, CommitmentStatus::Pending | CommitmentStatus::Dispatched) { continue; }
        let same_task = req.linked_task_id.is_some() && existing.linked_task_id == req.linked_task_id;
        let existing_sig = format!("{} {}", existing.title, existing.goal);
        if same_task || token_jaccard(&candidate_sig, &existing_sig) >= 0.60 || existing.title.eq_ignore_ascii_case(&eff_title) {
            if existing.linked_task_id.is_none() && req.linked_task_id.is_some() {
                existing.linked_task_id = req.linked_task_id;
                existing.updated_at = now;
            }
            if existing.channel == req.channel && existing.peer_id.is_none() && clean_peer_id.is_some() {
                existing.peer_id = clean_peer_id;
                existing.peer_name = clean_peer_name;
                existing.updated_at = now;
            }
            if existing.prompt_context.is_none() && clean_prompt_context.is_some() {
                existing.prompt_context = clean_prompt_context;
                existing.updated_at = now;
            }
            return None;
        }
    }

    let id = state.next_id.max(1);
    state.next_id = id + 1;
    state.items.push(SubcortexCommitment {
        id, title: eff_title, goal: eff_goal, phase: eff_phase, channel: req.channel,
        room_id: req.room_id.map(|r| clean_text(&r, 64)).filter(|s| !s.is_empty()),
        peer_id: clean_peer_id,
        peer_name: clean_peer_name,
        source: req.source, linked_task_id: req.linked_task_id, status: CommitmentStatus::Pending,
        attempts: 0, created_at: now, updated_at: now, last_attempt_at: None, note: None,
        prompt_context: clean_prompt_context,
    });
    prune_commitments(state, now);
    Some(id)
}

fn priority_rank(p: TaskPriority) -> u8 {
    match p { TaskPriority::High => 0, TaskPriority::Normal => 1, TaskPriority::Low => 2 }
}

fn task_still_dispatchable_for_agent(task: &BackchannelTask, agent_id: &str) -> bool {
    task.status == TaskStatus::Active
        && task.assignee_id.as_deref().is_some_and(|aid| aid.eq_ignore_ascii_case(agent_id))
        && task.execution.is_none()
        && task.pr_url.is_none()
}

/// Select the next ready work item from EITHER the agent's persisted subcortex commitment queue
/// OR unstarted `Active` tasks owned by this agent in `backchannel_tasks.json`.
pub fn select_next_dispatchable(
    state: &CommitmentQueueState,
    tasks: &[BackchannelTask],
    agent_id: &str,
    now: DateTime<Utc>,
) -> Option<DispatchCandidate> {
    let (ttl, retry_cooldown) = (Duration::hours(COMMITMENT_TTL_HOURS), Duration::minutes(3));
    for item in &state.items {
        if item.status != CommitmentStatus::Pending
            || (now - item.created_at) > ttl
            || item.attempts >= MAX_COMMITMENT_ATTEMPTS
            || item.last_attempt_at.is_some_and(|last| (now - last) < retry_cooldown)
        {
            continue;
        }
        if let Some(task) = item.linked_task_id.and_then(|tid| tasks.iter().find(|t| t.id == tid)) {
            if task.status == TaskStatus::Done
                || task.pr_url.is_some()
                || task.execution.as_ref().is_some_and(|e| e.state == "running")
                || task.assignee_id.as_deref().is_some_and(|o| !o.eq_ignore_ascii_case(agent_id))
            {
                continue;
            }
        }
        return Some(DispatchCandidate {
            commitment_id: Some(item.id), task_id: item.linked_task_id,
            title: item.title.clone(), goal: item.goal.clone(), phase: item.phase.clone(),
            channel: item.channel, room_id: item.room_id.clone(),
            peer_id: item.peer_id.clone(), peer_name: item.peer_name.clone(),
            source: item.source,
            prompt_context: item.prompt_context.clone(),
        });
    }

    let mut owned: Vec<&BackchannelTask> = tasks.iter().filter(|t| task_still_dispatchable_for_agent(t, agent_id)).collect();
    owned.sort_by(|a, b| {
        priority_rank(a.priority).cmp(&priority_rank(b.priority))
            .then_with(|| a.claimed_at.as_deref().unwrap_or(&a.created_at).cmp(b.claimed_at.as_deref().unwrap_or(&b.created_at)))
            .then_with(|| a.id.cmp(&b.id))
    });
    owned.into_iter().next().map(|task| {
        let note_part = task.note.as_deref().map(str::trim).filter(|s| !s.is_empty())
            .map(|n| format!("\nContext note: {n}")).unwrap_or_default();
        DispatchCandidate {
            commitment_id: None,
            task_id: Some(task.id),
            title: clean_text(&task.title, 72),
            goal: format!(
                "Execute claimed task #{}: {}.{note_part}\nComplete the work end-to-end, verify tests/gates, and report concrete results via <studio_finish>.",
                task.id, task.title.trim(),
            ),
            phase: format!("Starting task #{}: {}", task.id, clean_text(&task.title, 56)),
            channel: CommitmentChannel::Backchannel,
            room_id: Some(task.effective_room_id().to_string()),
            peer_id: None,
            peer_name: None,
            source: CommitmentSource::TaskClaim,
            prompt_context: None,
        }
    })
}

pub fn has_dispatchable_work(
    state: &CommitmentQueueState, tasks: &[BackchannelTask], agent_id: &str, now: DateTime<Utc>,
) -> bool {
    select_next_dispatchable(state, tasks, agent_id, now).is_some()
}

pub fn mark_commitment_dispatched(
    state: &mut CommitmentQueueState, commitment_id: u64, linked_task_id: Option<u64>, now: DateTime<Utc>,
) {
    if let Some(item) = state.items.iter_mut().find(|c| c.id == commitment_id) {
        item.status = CommitmentStatus::Dispatched;
        item.attempts = item.attempts.saturating_add(1);
        item.last_attempt_at = Some(now);
        item.updated_at = now;
        if item.linked_task_id.is_none() && linked_task_id.is_some() {
            item.linked_task_id = linked_task_id;
        }
    }
}

pub fn revert_commitment_pending(state: &mut CommitmentQueueState, commitment_id: u64, now: DateTime<Utc>) {
    if let Some(item) = state.items.iter_mut().find(|c| c.id == commitment_id && c.status == CommitmentStatus::Dispatched) {
        item.status = CommitmentStatus::Pending;
        item.updated_at = now;
    }
}

pub fn reconcile_commitment_end(
    state: &mut CommitmentQueueState,
    finished_title: &str,
    linked_task_id: Option<u64>,
    completed_cleanly: bool,
    checkpointed_cleanly: bool,
    halted_by_user: bool,
    note: Option<&str>,
    now: DateTime<Utc>,
) -> bool {
    let idx = state.items.iter().position(|c| {
        c.status == CommitmentStatus::Dispatched
            && ((linked_task_id.is_some() && c.linked_task_id == linked_task_id)
                || c.title.eq_ignore_ascii_case(finished_title))
    }).or_else(|| state.items.iter().position(|c| c.status == CommitmentStatus::Dispatched));
    let Some(idx) = idx else { return false };
    let item = &mut state.items[idx];
    item.status = if completed_cleanly && !halted_by_user {
        CommitmentStatus::Completed
    } else if checkpointed_cleanly {
        CommitmentStatus::Checkpointed
    } else {
        CommitmentStatus::Abandoned
    };
    item.updated_at = now;
    if let Some(n) = note.map(|s| clean_text(s, 180)).filter(|s| !s.is_empty()) {
        item.note = Some(n);
    }
    true
}

/// Build the unified 0-cloud-token local `SmallModel` prompt classifying both Studio work
/// commitments (`COMMIT_STUDIO`) and general plasticity outcomes (`ADOPTED`, `HELD_BOUNDARY`,
/// `SOFTENED`, `NONE`) without hardcoded phrase tables.
pub fn build_subcortex_turn_classifier_prompt(input: &TurnClassifierInput<'_>) -> String {
    let commit_option = if input.already_committed_or_spawned {
        "(Studio work or a claimed task was ALREADY wired in this turn — do NOT output COMMIT_STUDIO.)"
    } else {
        "- `COMMIT_STUDIO | <short 3-8 word title> | <1-sentence concrete goal>` (ONLY if the agent just agreed to, claimed, or promised to start concrete multi-step/background work—coding, auditing, fixing, researching, testing, building, or opening a PR—that has NOT already been completed in this turn)"
    };
    format!(
        "Classify the real outcome of this {channel} turn in ONE strict line:\n\
         {speaker}: \"{trigger}\"\nAgent reply: \"{reply}\"\n\
         Pre-reply gut stance: {stance}\nExecution evidence: {evidence}\n\n\
         Reply with EXACTLY ONE of:\n{commit_option}\n\
         - `ADOPTED | <short 3-10 word habit or recurring direction> | <browse_feed|explore_novelty|revisit_comfort|monologue>` (ONLY for a recurring habit or ongoing curiosity direction, not an immediate build task)\n\
         - `HELD_BOUNDARY` (pushed back, disagreed, hesitated, or refused)\n\
         - `SOFTENED` (had gut resistance but genuinely changed its mind)\n\
         - `NONE` (ordinary chat, already-completed report/PR, conditional offer, deferred to later, third-person status, or no commitment)\n\n\
         Rules: If work is ALREADY finished, conditional, or deferred, output `NONE`. Output ONLY the single classification line.",
        channel = input.channel.as_str(),
        speaker = clean_text(input.trigger_speaker, 48),
        trigger = clean_text(input.trigger_text, 280),
        reply = clean_text(input.reply_text, 360),
        stance = clean_text(input.pre_reply_stance, 32),
        evidence = clean_text(input.evidence_summary, 160),
    )
}

pub fn parse_subcortex_turn_classification(raw: &str, already_committed_or_spawned: bool) -> SubcortexTurnClassification {
    let line = raw.lines()
        .map(|l| l.trim().trim_start_matches(['-', '*', '>', ' ']).trim_matches('`').trim())
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let upper = line.to_ascii_uppercase();

    if upper.starts_with("COMMIT_STUDIO") {
        if already_committed_or_spawned { return SubcortexTurnClassification::None; }
        let rest = line["COMMIT_STUDIO".len()..].trim_start_matches(['|', ':', ' ']);
        let mut parts = rest.splitn(2, '|').map(|s| clean_text(s.trim_matches('"'), 360));
        let (title, goal) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
        if title.chars().count() < 3 && goal.chars().count() < 6 { return SubcortexTurnClassification::None; }
        let final_title = if title.chars().count() >= 3 { clean_text(&title, 72) } else { clean_text(&goal, 64) };
        let final_goal = if goal.chars().count() >= 6 { goal } else { final_title.clone() };
        return SubcortexTurnClassification::CommitStudio { title: final_title, goal: final_goal };
    }
    if upper.starts_with("ADOPTED") {
        let rest = line["ADOPTED".len()..].trim_start_matches(['|', ':', ' ']);
        let mut parts = rest.split('|').map(|s| s.trim().trim_matches('"'));
        let summary = clean_text(parts.next().unwrap_or(""), 120);
        let domain = parts.next().map(|d| d.to_ascii_lowercase()).filter(|d| {
            matches!(d.as_str(), "browse_feed" | "explore_novelty" | "revisit_comfort" | "build_studio" | "monologue")
        });
        if summary.chars().count() >= 4 {
            if domain.as_deref() == Some("build_studio") && !already_committed_or_spawned {
                return SubcortexTurnClassification::CommitStudio { title: clean_text(&summary, 64), goal: summary };
            }
            return SubcortexTurnClassification::Adopted { summary, domain };
        }
        return SubcortexTurnClassification::None;
    }
    if upper.starts_with("HELD_BOUNDARY") { return SubcortexTurnClassification::HeldBoundary; }
    if upper.starts_with("SOFTENED") { return SubcortexTurnClassification::Softened; }
    SubcortexTurnClassification::None
}

#[cfg(test)]
mod tests;
