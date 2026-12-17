//! Pure-domain Studio auto-continuation policy, prospect selection, and loop guardrails.
//!
//! Deterministically decides after a Studio run finishes whether to chain into the next queued
//! prospect (pending commitment, owned unstarted `Active` task, or claimable `Triage` task) or
//! stop under explicit safety guardrails: user halts, fatigue, energy floor, failure circuit
//! breaker, consecutive chain cap, sliding-window budget, duplicate guard, and permissions.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::core::backchannel_tasks::{BackchannelTask, TaskPriority, TaskStatus};
use crate::core::commitment::{select_next_dispatchable, CommitmentQueueState};
use crate::db::EpisodicDb;

pub const STUDIO_CONTINUATION_KV_KEY: &str = "studio_continuation_v1";
pub const DEFAULT_MAX_CONSECUTIVE_CHAINS: u32 = 3;
pub const DEFAULT_MAX_CHAINS_PER_WINDOW: u32 = 6;
pub const DEFAULT_WINDOW_MINUTES: i64 = 120;
pub const DEFAULT_MIN_CONTINUATION_ENERGY: f64 = 0.22;
pub const DEFAULT_MAX_CONSECUTIVE_FAILURES: u32 = 2;
pub const DEFAULT_SETTLE_DELAY_SECS: u64 = 8;
pub const DEFAULT_CHAIN_RESET_IDLE_MINUTES: i64 = 25;

#[derive(Debug, Clone, PartialEq)]
pub struct StudioContinuationPolicy {
    pub max_consecutive_chains: u32,
    pub max_chains_per_window: u32,
    pub window_minutes: i64,
    pub min_energy: f64,
    pub max_consecutive_failures: u32,
    pub settle_delay_secs: u64,
    pub chain_reset_idle_minutes: i64,
}

impl Default for StudioContinuationPolicy {
    fn default() -> Self {
        Self {
            max_consecutive_chains: DEFAULT_MAX_CONSECUTIVE_CHAINS,
            max_chains_per_window: DEFAULT_MAX_CHAINS_PER_WINDOW,
            window_minutes: DEFAULT_WINDOW_MINUTES,
            min_energy: DEFAULT_MIN_CONTINUATION_ENERGY,
            max_consecutive_failures: DEFAULT_MAX_CONSECUTIVE_FAILURES,
            settle_delay_secs: DEFAULT_SETTLE_DELAY_SECS,
            chain_reset_idle_minutes: DEFAULT_CHAIN_RESET_IDLE_MINUTES,
        }
    }
}

impl StudioContinuationPolicy {
    pub fn from_env() -> Self {
        let mut p = Self::default();
        if let Ok(v) = std::env::var("STUDIO_MAX_CONSECUTIVE_CHAINS").and_then(|s| s.trim().parse::<u32>().map_err(|_| std::env::VarError::NotPresent)) {
            p.max_consecutive_chains = v.min(10);
        }
        if let Ok(v) = std::env::var("STUDIO_MAX_CHAINS_PER_WINDOW").and_then(|s| s.trim().parse::<u32>().map_err(|_| std::env::VarError::NotPresent)) {
            p.max_chains_per_window = v.min(24);
        }
        if let Ok(v) = std::env::var("STUDIO_CONTINUATION_COOLDOWN_SEC").and_then(|s| s.trim().parse::<u64>().map_err(|_| std::env::VarError::NotPresent)) {
            p.settle_delay_secs = v.clamp(1, 120);
        }
        p
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct StudioContinuationState {
    pub consecutive_chains: u32,
    pub chains_in_window: u32,
    pub window_started_at: Option<DateTime<Utc>>,
    pub last_run_ended_at: Option<DateTime<Utc>>,
    pub last_continued_at: Option<DateTime<Utc>>,
    pub last_finished_task_id: Option<u64>,
    pub last_finished_sig: Option<String>,
    pub consecutive_failures: u32,
}

#[derive(Debug, Clone)]
pub struct StudioRunOutcome {
    pub agent_id: String,
    pub finished_title: String,
    pub goal: String,
    pub linked_task_id: Option<u64>,
    pub origin_room_id: Option<String>,
    pub completed_cleanly: bool,
    pub checkpointed_cleanly: bool,
    pub halted_by_user: bool,
    pub fatigue_aborted: bool,
    pub wrote_any_files: bool,
    pub energy_after: f64,
    pub autonomous_builds_allowed: bool,
    pub mock_hardware: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContinuationProspect {
    QueuedCommitment { commitment_id: u64, task_id: Option<u64>, title: String },
    OwnedActiveTask { task_id: u64, title: String },
    TriageTask { task_id: u64, title: String, room_id: String },
}

impl ContinuationProspect {
    pub fn kind_str(&self) -> &'static str {
        match self {
            Self::QueuedCommitment { .. } => "queued_commitment",
            Self::OwnedActiveTask { .. } => "owned_active_task",
            Self::TriageTask { .. } => "triage_task",
        }
    }

    pub fn task_id(&self) -> Option<u64> {
        match self {
            Self::QueuedCommitment { task_id, .. } => *task_id,
            Self::OwnedActiveTask { task_id, .. } | Self::TriageTask { task_id, .. } => Some(*task_id),
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Self::QueuedCommitment { title, .. }
            | Self::OwnedActiveTask { title, .. }
            | Self::TriageTask { title, .. } => title,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContinuationStopReason {
    Disabled,
    MockHardware,
    HaltedByUser,
    FatigueAborted,
    LowEnergy,
    RunNotClean,
    CircuitBreakerOpen,
    ConsecutiveChainCapReached,
    WindowBudgetExhausted,
    DuplicateProspect,
    NoQueuedProspect,
}

impl ContinuationStopReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::MockHardware => "mock_hardware",
            Self::HaltedByUser => "halted_by_user",
            Self::FatigueAborted => "fatigue_aborted",
            Self::LowEnergy => "low_energy",
            Self::RunNotClean => "run_not_clean",
            Self::CircuitBreakerOpen => "circuit_breaker_open",
            Self::ConsecutiveChainCapReached => "consecutive_chain_cap_reached",
            Self::WindowBudgetExhausted => "window_budget_exhausted",
            Self::DuplicateProspect => "duplicate_prospect",
            Self::NoQueuedProspect => "no_queued_prospect",
        }
    }

    pub fn is_guardrail_stop(self) -> bool {
        !matches!(self, Self::NoQueuedProspect | Self::MockHardware)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContinuationDecision {
    Continue {
        prospect: ContinuationProspect,
        next_chain_count: u32,
        settle_delay_secs: u64,
    },
    Stop {
        reason: ContinuationStopReason,
    },
}

pub fn load_continuation_state(db: &EpisodicDb) -> StudioContinuationState {
    db.get_kv(STUDIO_CONTINUATION_KV_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<StudioContinuationState>(&raw).ok())
        .unwrap_or_default()
}

pub fn save_continuation_state(db: &EpisodicDb, state: &StudioContinuationState) {
    if let Ok(json) = serde_json::to_string(state) {
        let _ = db.set_kv(STUDIO_CONTINUATION_KV_KEY, &json);
    }
}

/// Reset consecutive chain and failure counters when a human/chat turn initiates a fresh run.
pub fn reset_continuation_chain_on_manual_start(db: &EpisodicDb) {
    let mut state = load_continuation_state(db);
    if state.consecutive_chains > 0 || state.consecutive_failures > 0 {
        state.consecutive_chains = 0;
        state.consecutive_failures = 0;
        save_continuation_state(db, &state);
    }
}

fn normalized_signature(title: &str, goal: &str) -> String {
    let clean = |raw: &str, max: usize| -> String {
        raw.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase().chars().take(max).collect()
    };
    let (t, g) = (clean(title, 80), clean(goal, 160));
    if g.is_empty() || g == t { t } else { format!("{t}|{g}") }
}

fn priority_rank(p: TaskPriority) -> u8 {
    match p { TaskPriority::High => 0, TaskPriority::Normal => 1, TaskPriority::Low => 2 }
}

/// Select the highest-priority claimable `Triage` prospect for `agent_id`:
/// self-assigned triage first, then unassigned triage, ranked by priority, same-room affinity,
/// oldest `created_at`, and lowest `id`. Never selects tasks owned by another agent/`user` or
/// tasks that already carry a `pr_url`.
pub fn select_next_triage_prospect<'a>(
    tasks: &'a [BackchannelTask],
    agent_id: &str,
    preferred_room_id: Option<&str>,
    exclude_task_id: Option<u64>,
) -> Option<&'a BackchannelTask> {
    let mut candidates: Vec<&BackchannelTask> = tasks
        .iter()
        .filter(|t| {
            t.status == TaskStatus::Triage
                && t.pr_url.is_none()
                && exclude_task_id != Some(t.id)
                && match t.assignee_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    None => true,
                    Some(owner) => owner.eq_ignore_ascii_case(agent_id),
                }
        })
        .collect();

    let pref_room = preferred_room_id.map(str::trim).filter(|s| !s.is_empty());
    candidates.sort_by(|a, b| {
        let self_rank = |t: &BackchannelTask| {
            u8::from(t.assignee_id.as_deref().is_none_or(|o| !o.eq_ignore_ascii_case(agent_id)))
        };
        let room_rank = |t: &BackchannelTask| u8::from(pref_room.is_some_and(|r| t.effective_room_id() != r));
        self_rank(a)
            .cmp(&self_rank(b))
            .then_with(|| priority_rank(a.priority).cmp(&priority_rank(b.priority)))
            .then_with(|| room_rank(a).cmp(&room_rank(b)))
            .then_with(|| a.created_at.cmp(&b.created_at))
            .then_with(|| a.id.cmp(&b.id))
    });
    candidates.into_iter().next()
}

fn roll_windows(state: &mut StudioContinuationState, policy: &StudioContinuationPolicy, now: DateTime<Utc>) {
    if state.last_run_ended_at.is_some_and(|last| (now - last) > Duration::minutes(policy.chain_reset_idle_minutes.max(1))) {
        state.consecutive_chains = 0;
        state.consecutive_failures = 0;
    }
    if state.window_started_at.is_some_and(|start| (now - start) >= Duration::minutes(policy.window_minutes.max(1))) {
        state.window_started_at = None;
        state.chains_in_window = 0;
    }
}

/// Pure deterministic evaluation of whether a just-finished Studio run should automatically
/// chain into the next queued prospect, mutating `state` to track chain/window/failure budgets.
pub fn evaluate_studio_continuation(
    state: &mut StudioContinuationState,
    outcome: &StudioRunOutcome,
    commitments: &CommitmentQueueState,
    tasks: &[BackchannelTask],
    policy: &StudioContinuationPolicy,
    now: DateTime<Utc>,
) -> ContinuationDecision {
    roll_windows(state, policy, now);
    let finished_sig = normalized_signature(&outcome.finished_title, &outcome.goal);
    state.last_run_ended_at = Some(now);
    state.last_finished_task_id = outcome.linked_task_id;
    state.last_finished_sig = (!finished_sig.is_empty()).then_some(finished_sig.clone());

    if outcome.halted_by_user {
        state.consecutive_chains = 0;
        return ContinuationDecision::Stop { reason: ContinuationStopReason::HaltedByUser };
    }
    if outcome.fatigue_aborted {
        state.consecutive_chains = 0;
        return ContinuationDecision::Stop { reason: ContinuationStopReason::FatigueAborted };
    }
    if !outcome.completed_cleanly && !outcome.checkpointed_cleanly {
        state.consecutive_failures = state.consecutive_failures.saturating_add(1);
        state.consecutive_chains = 0;
        return ContinuationDecision::Stop { reason: ContinuationStopReason::RunNotClean };
    }
    if outcome.completed_cleanly {
        state.consecutive_failures = 0;
    }
    if state.consecutive_failures >= policy.max_consecutive_failures.max(1) {
        return ContinuationDecision::Stop { reason: ContinuationStopReason::CircuitBreakerOpen };
    }
    if policy.max_consecutive_chains == 0 {
        return ContinuationDecision::Stop { reason: ContinuationStopReason::Disabled };
    }
    if outcome.mock_hardware {
        return ContinuationDecision::Stop { reason: ContinuationStopReason::MockHardware };
    }
    if outcome.energy_after < policy.min_energy {
        return ContinuationDecision::Stop { reason: ContinuationStopReason::LowEnergy };
    }
    if state.consecutive_chains >= policy.max_consecutive_chains {
        return ContinuationDecision::Stop { reason: ContinuationStopReason::ConsecutiveChainCapReached };
    }
    if state.chains_in_window >= policy.max_chains_per_window {
        return ContinuationDecision::Stop { reason: ContinuationStopReason::WindowBudgetExhausted };
    }

    if let Some(cand) = select_next_dispatchable(commitments, tasks, &outcome.agent_id, now) {
        let same_task = outcome.linked_task_id.is_some() && cand.task_id == outcome.linked_task_id;
        let same_sig = !finished_sig.is_empty() && normalized_signature(&cand.title, &cand.goal) == finished_sig;
        if same_task || same_sig {
            return ContinuationDecision::Stop { reason: ContinuationStopReason::DuplicateProspect };
        }
        let prospect = if let Some(commitment_id) = cand.commitment_id {
            ContinuationProspect::QueuedCommitment { commitment_id, task_id: cand.task_id, title: cand.title }
        } else if let Some(task_id) = cand.task_id {
            ContinuationProspect::OwnedActiveTask { task_id, title: cand.title }
        } else {
            return ContinuationDecision::Stop { reason: ContinuationStopReason::NoQueuedProspect };
        };
        return commit_continue(state, prospect, policy, now);
    }

    if outcome.completed_cleanly && outcome.autonomous_builds_allowed {
        if let Some(triage) = select_next_triage_prospect(
            tasks,
            &outcome.agent_id,
            outcome.origin_room_id.as_deref(),
            outcome.linked_task_id,
        ) {
            let prospect = ContinuationProspect::TriageTask {
                task_id: triage.id,
                title: triage.title.clone(),
                room_id: triage.effective_room_id().to_string(),
            };
            return commit_continue(state, prospect, policy, now);
        }
    }

    state.consecutive_chains = 0;
    ContinuationDecision::Stop { reason: ContinuationStopReason::NoQueuedProspect }
}

fn commit_continue(
    state: &mut StudioContinuationState,
    prospect: ContinuationProspect,
    policy: &StudioContinuationPolicy,
    now: DateTime<Utc>,
) -> ContinuationDecision {
    state.consecutive_chains = state.consecutive_chains.saturating_add(1);
    state.window_started_at.get_or_insert(now);
    state.chains_in_window = state.chains_in_window.saturating_add(1);
    state.last_continued_at = Some(now);
    ContinuationDecision::Continue {
        prospect,
        next_chain_count: state.consecutive_chains,
        settle_delay_secs: policy.settle_delay_secs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::commitment::{
        enqueue_commitment, CommitmentChannel, CommitmentSource, EnqueueCommitmentRequest,
    };

    fn sample_outcome(agent_id: &str) -> StudioRunOutcome {
        StudioRunOutcome {
            agent_id: agent_id.into(),
            finished_title: "Audit Studio Loop".into(),
            goal: "Audit studio completion lifecycle".into(),
            linked_task_id: Some(10),
            origin_room_id: Some("general".into()),
            completed_cleanly: true,
            checkpointed_cleanly: false,
            halted_by_user: false,
            fatigue_aborted: false,
            wrote_any_files: true,
            energy_after: 0.72,
            autonomous_builds_allowed: true,
            mock_hardware: false,
        }
    }

    fn sample_task(
        id: u64, title: &str, status: TaskStatus, priority: TaskPriority,
        assignee: Option<&str>, room: &str, created_at: &str,
    ) -> BackchannelTask {
        BackchannelTask {
            id, title: title.into(), status, priority,
            assignee_id: assignee.map(str::to_string), assignee_name: assignee.map(str::to_string),
            note: None, spec: None, acceptance_criteria: Vec::new(), context_refs: Vec::new(),
            room_id: Some(room.into()), claimed_at: None, completed_at: None, pr_url: None,
            execution: None, created_by: "User".into(), created_at: created_at.into(), updated_at: created_at.into(),
        }
    }

    #[test]
    fn chains_into_queued_commitment_first_then_owned_active_then_triage() {
        let (now, policy, mut state, mut q) = (Utc::now(), StudioContinuationPolicy::default(), StudioContinuationState::default(), CommitmentQueueState::default());
        let cid = enqueue_commitment(&mut q, EnqueueCommitmentRequest {
            title: "Fix push preview".into(), goal: "Trim image markers from push preview".into(),
            phase: "Starting".into(), channel: CommitmentChannel::Backchannel, room_id: Some("general".into()),
            peer_id: None, peer_name: None, source: CommitmentSource::StudioDelegate, linked_task_id: None, prompt_context: None,
        }, now).unwrap();
        let tasks = vec![
            sample_task(11, "Owned active", TaskStatus::Active, TaskPriority::Normal, Some("alpha"), "general", "2026-01-01T00:00:00Z"),
            sample_task(12, "Urgent triage", TaskStatus::Triage, TaskPriority::High, None, "general", "2026-01-01T00:01:00Z"),
        ];

        assert_eq!(
            evaluate_studio_continuation(&mut state, &sample_outcome("alpha"), &q, &tasks, &policy, now),
            ContinuationDecision::Continue {
                prospect: ContinuationProspect::QueuedCommitment { commitment_id: cid, task_id: None, title: "Fix push preview".into() },
                next_chain_count: 1, settle_delay_secs: DEFAULT_SETTLE_DELAY_SECS,
            }
        );
        assert_eq!(
            evaluate_studio_continuation(&mut state, &sample_outcome("alpha"), &CommitmentQueueState::default(), &tasks, &policy, now + Duration::minutes(2)),
            ContinuationDecision::Continue {
                prospect: ContinuationProspect::OwnedActiveTask { task_id: 11, title: "Owned active".into() },
                next_chain_count: 2, settle_delay_secs: DEFAULT_SETTLE_DELAY_SECS,
            }
        );
        let triage_only = vec![tasks[1].clone()];
        assert_eq!(
            evaluate_studio_continuation(&mut state, &sample_outcome("alpha"), &CommitmentQueueState::default(), &triage_only, &policy, now + Duration::minutes(4)),
            ContinuationDecision::Continue {
                prospect: ContinuationProspect::TriageTask { task_id: 12, title: "Urgent triage".into(), room_id: "general".into() },
                next_chain_count: 3, settle_delay_secs: DEFAULT_SETTLE_DELAY_SECS,
            }
        );
        assert_eq!(
            evaluate_studio_continuation(&mut state, &sample_outcome("alpha"), &CommitmentQueueState::default(), &triage_only, &policy, now + Duration::minutes(6)),
            ContinuationDecision::Stop { reason: ContinuationStopReason::ConsecutiveChainCapReached }
        );
    }

    #[test]
    fn triage_ranking_respects_ownership_priority_room_affinity_and_skips_foreign_or_pr_tasks() {
        let mut pr_task = sample_task(20, "Has PR", TaskStatus::Triage, TaskPriority::High, None, "general", "2026-01-01T00:00:00Z");
        pr_task.pr_url = Some("https://github.com/org/repo/pull/5".into());
        let mut tasks = vec![
            pr_task,
            sample_task(21, "Foreign", TaskStatus::Triage, TaskPriority::High, Some("beta"), "general", "2026-01-01T00:00:00Z"),
            sample_task(22, "Human", TaskStatus::Triage, TaskPriority::High, Some("user"), "general", "2026-01-01T00:00:00Z"),
            sample_task(23, "Other room high", TaskStatus::Triage, TaskPriority::High, None, "design", "2026-01-01T00:00:00Z"),
            sample_task(24, "Same room high", TaskStatus::Triage, TaskPriority::High, None, "general", "2026-01-01T00:02:00Z"),
            sample_task(25, "Same room normal", TaskStatus::Triage, TaskPriority::Normal, None, "general", "2026-01-01T00:00:00Z"),
        ];
        assert_eq!(select_next_triage_prospect(&tasks, "alpha", Some("general"), Some(10)).unwrap().id, 24);
        tasks.push(sample_task(26, "Self triage", TaskStatus::Triage, TaskPriority::Normal, Some("alpha"), "design", "2026-01-01T00:05:00Z"));
        assert_eq!(select_next_triage_prospect(&tasks, "alpha", Some("general"), Some(10)).unwrap().id, 26);
    }

    #[test]
    fn guardrails_block_halt_fatigue_low_energy_non_clean_disabled_and_permissions() {
        let (now, policy, q) = (Utc::now(), StudioContinuationPolicy::default(), CommitmentQueueState::default());
        let tasks = vec![sample_task(30, "Next prospect", TaskStatus::Triage, TaskPriority::High, None, "general", "2026-01-01T00:00:00Z")];

        let mut st = StudioContinuationState { consecutive_chains: 2, ..Default::default() };
        let mut out = sample_outcome("alpha");
        out.halted_by_user = true;
        assert_eq!(evaluate_studio_continuation(&mut st, &out, &q, &tasks, &policy, now), ContinuationDecision::Stop { reason: ContinuationStopReason::HaltedByUser });
        assert_eq!(st.consecutive_chains, 0);

        out = sample_outcome("alpha");
        out.fatigue_aborted = true;
        assert_eq!(evaluate_studio_continuation(&mut st, &out, &q, &tasks, &policy, now), ContinuationDecision::Stop { reason: ContinuationStopReason::FatigueAborted });

        out = sample_outcome("alpha");
        out.energy_after = 0.15;
        assert_eq!(evaluate_studio_continuation(&mut st, &out, &q, &tasks, &policy, now), ContinuationDecision::Stop { reason: ContinuationStopReason::LowEnergy });

        let disabled = StudioContinuationPolicy { max_consecutive_chains: 0, ..Default::default() };
        assert_eq!(evaluate_studio_continuation(&mut st, &sample_outcome("alpha"), &q, &tasks, &disabled, now), ContinuationDecision::Stop { reason: ContinuationStopReason::Disabled });

        out = sample_outcome("alpha");
        out.mock_hardware = true;
        assert_eq!(evaluate_studio_continuation(&mut st, &out, &q, &tasks, &policy, now), ContinuationDecision::Stop { reason: ContinuationStopReason::MockHardware });

        let mut fail_st = StudioContinuationState::default();
        let mut fail_out = sample_outcome("alpha");
        fail_out.completed_cleanly = false;
        assert_eq!(evaluate_studio_continuation(&mut fail_st, &fail_out, &q, &tasks, &policy, now), ContinuationDecision::Stop { reason: ContinuationStopReason::RunNotClean });
        assert_eq!(evaluate_studio_continuation(&mut fail_st, &fail_out, &q, &tasks, &policy, now + Duration::minutes(1)), ContinuationDecision::Stop { reason: ContinuationStopReason::RunNotClean });
        let mut cp_out = sample_outcome("alpha");
        cp_out.completed_cleanly = false;
        cp_out.checkpointed_cleanly = true;
        assert_eq!(evaluate_studio_continuation(&mut fail_st, &cp_out, &q, &tasks, &policy, now + Duration::minutes(2)), ContinuationDecision::Stop { reason: ContinuationStopReason::CircuitBreakerOpen });

        let mut fresh_st = StudioContinuationState::default();
        assert_eq!(evaluate_studio_continuation(&mut fresh_st, &cp_out, &q, &tasks, &policy, now), ContinuationDecision::Stop { reason: ContinuationStopReason::NoQueuedProspect });
        let mut no_auto = sample_outcome("alpha");
        no_auto.autonomous_builds_allowed = false;
        assert_eq!(evaluate_studio_continuation(&mut fresh_st, &no_auto, &q, &tasks, &policy, now), ContinuationDecision::Stop { reason: ContinuationStopReason::NoQueuedProspect });
    }

    #[test]
    fn duplicate_guard_and_sliding_window_budget_work_cleanly() {
        let now = Utc::now();
        let policy = StudioContinuationPolicy { max_consecutive_chains: 5, max_chains_per_window: 2, window_minutes: 60, ..Default::default() };
        let mut st = StudioContinuationState::default();
        let mut q = CommitmentQueueState::default();
        let _ = enqueue_commitment(&mut q, EnqueueCommitmentRequest {
            title: "Audit Studio Loop".into(), goal: "Audit studio completion lifecycle".into(),
            phase: "Starting".into(), channel: CommitmentChannel::Backchannel, room_id: Some("general".into()),
            peer_id: None, peer_name: None, source: CommitmentSource::StudioDelegate, linked_task_id: None, prompt_context: None,
        }, now);
        assert_eq!(evaluate_studio_continuation(&mut st, &sample_outcome("alpha"), &q, &[], &policy, now), ContinuationDecision::Stop { reason: ContinuationStopReason::DuplicateProspect });

        let tasks = vec![sample_task(41, "Task A", TaskStatus::Triage, TaskPriority::Normal, None, "general", "2026-01-01T00:00:00Z")];
        let empty_q = CommitmentQueueState::default();
        assert!(matches!(evaluate_studio_continuation(&mut st, &sample_outcome("alpha"), &empty_q, &tasks, &policy, now), ContinuationDecision::Continue { next_chain_count: 1, .. }));
        assert!(matches!(evaluate_studio_continuation(&mut st, &sample_outcome("alpha"), &empty_q, &tasks, &policy, now + Duration::minutes(5)), ContinuationDecision::Continue { next_chain_count: 2, .. }));
        assert_eq!(evaluate_studio_continuation(&mut st, &sample_outcome("alpha"), &empty_q, &tasks, &policy, now + Duration::minutes(10)), ContinuationDecision::Stop { reason: ContinuationStopReason::WindowBudgetExhausted });
        assert!(matches!(evaluate_studio_continuation(&mut st, &sample_outcome("alpha"), &empty_q, &tasks, &policy, now + Duration::minutes(65)), ContinuationDecision::Continue { next_chain_count: 1, .. }));
    }
}
