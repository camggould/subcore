use super::*;
use crate::core::atelier::{AtelierSnapshot, CreativeArc};
use crate::core::backchannel_tasks::{
    create_task, reconcile_studio_run_end, CreateTaskInput, StudioEndContext, TaskActor,
    TaskPriority,
};
use crate::core::fabric::MotorBinding;
use crate::schemas::DmnThread;
use chrono::Duration;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

struct TestDir(PathBuf);

impl TestDir {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("subcore_pa_{label}_{}_{}", std::process::id(), n));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn path(&self) -> &Path { &self.0 }
}

impl Drop for TestDir {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn empty_dmn() -> DmnSnapshot {
    DmnSnapshot {
        total_wanderings: 0, mind_changes_total: 0, last_wander_at: None,
        last_synthesis: None, active_threads: Vec::new(), evolved_threads: Vec::new(),
    }
}

fn peer_work(id: &str, name: &str, title: &str, phase: &str, now: DateTime<Utc>) -> LiveStudioWork {
    LiveStudioWork {
        agent_id: id.into(), agent_name: Some(name.into()),
        title: Some(title.into()), phase: Some(phase.into()),
        step: 2, max_steps: 20, linked_task_id: None,
        started_at: Some(now.to_rfc3339()), updated_at: Some(now.to_rfc3339()),
    }
}

fn intention_cell(label: &str, target: &str, payload: &str) -> PatternCell {
    let now = Utc::now();
    PatternCell {
        id: 1, kind: "intention".into(), label: label.into(), key: None,
        centroid_q: vec![0; 64], layer: 0, activation: 0.75, vitality: 0.8,
        adaptation: 0.0, myelination: 0.2, valence: 0.3, arousal: 0.5, tension: 0.2,
        source_action: None, source_state: None,
        motor: Some(MotorBinding {
            kind: "intention".into(), target: target.into(),
            payload: payload.into(), armed: false, fires_count: 1,
        }),
        edges: Vec::new(), distinct_days: 1, last_fired_day: None,
        fire_count: 1, created_at: now, last_fired_at: now,
    }
}

#[test]
fn autonomous_planner_claims_triage_avoids_peer_collision_and_prevents_double_claim() {
    let tmp = TestDir::new("triage");
    let now = Utc::now();
    let t1 = create_task(tmp.path(), CreateTaskInput {
        title: "Refactor voice stream reconnection".into(), status: Some(TaskStatus::Triage),
        priority: Some(TaskPriority::High), room_id: Some("engineering".into()),
        created_by: "User".into(), actor: TaskActor::Human, ..Default::default()
    }).unwrap();
    let t2 = create_task(tmp.path(), CreateTaskInput {
        title: "Add proactive alignment context".into(), status: Some(TaskStatus::Triage),
        priority: Some(TaskPriority::Normal), room_id: Some("general".into()),
        created_by: "User".into(), actor: TaskActor::Human, ..Default::default()
    }).unwrap();

    let mut live = HashMap::new();
    live.insert("beta".into(), peer_work("beta", "Beta", "Voice stream reconnection fix", "Testing reconnect", now));

    // Peer beta overlaps t1 -> alpha claims t2 instead
    let alpha = plan_autonomous_studio_work(tmp.path(), "alpha", "Alpha", &AtelierSnapshot::default(), &empty_dmn(), None, &live, now);
    assert_eq!(alpha.source_label, "claimed_triage");
    assert_eq!(alpha.linked_task_id, Some(t2.id));
    assert_eq!(alpha.origin, StudioOrigin::Backchannel { room_id: "general".into() });

    // Alpha already owns an unstarted Active task -> will not hoard t1
    let alpha2 = plan_autonomous_studio_work(tmp.path(), "alpha", "Alpha", &AtelierSnapshot::default(), &empty_dmn(), None, &HashMap::new(), now);
    assert_eq!(alpha2.source_label, "workbench");
    assert_eq!(alpha2.linked_task_id, None);

    // Gamma claims t1 (never double-claiming t2)
    let gamma = plan_autonomous_studio_work(tmp.path(), "gamma", "Gamma", &AtelierSnapshot::default(), &empty_dmn(), None, &HashMap::new(), now);
    assert_eq!(gamma.source_label, "claimed_triage");
    assert_eq!(gamma.linked_task_id, Some(t1.id));
    assert_eq!(gamma.origin, StudioOrigin::Backchannel { room_id: "engineering".into() });
}

#[test]
fn autonomous_planner_resumes_checkpointed_task_and_rescues_stale_peer_claim() {
    let tmp = TestDir::new("resume_rescue");
    let t0 = Utc::now();
    let own = create_task(tmp.path(), CreateTaskInput {
        title: "Build offline memory bench".into(), status: Some(TaskStatus::Active),
        assignee_id: Some("alpha".into()), assignee_name: Some("Alpha".into()),
        room_id: Some("general".into()), created_by: "User".into(), actor: TaskActor::Human,
        ..Default::default()
    }).unwrap();
    let _ = reconcile_studio_run_end(tmp.path(), StudioEndContext {
        linked_task_id: Some(own.id), agent_id: "alpha", finished_title: "Build offline memory bench",
        completed_cleanly: false, checkpointed_cleanly: true, halted_by_user: false,
        fatigue_aborted: false, wrote_any_files: true, final_summary: Some("Pass 1 done"),
        final_message: None, step_ledger: &[],
    });

    let atelier = AtelierSnapshot {
        active_arcs: vec![CreativeArc {
            slug: "sound-study".into(), title: "Sound Study".into(), vision: "Measure room decay".into(),
            workspace_dir: Some("/workspace/sound".into()), status: "active".into(), sessions: 2,
            stalled_sessions: 0, current_frontier: "Run FFT sweep".into(),
            milestones: vec![], draws_from: vec![], handoff_files: vec![], handoff_steps: vec![],
            handoff_note: None, created_at: t0, updated_at: t0,
        }],
        ..Default::default()
    };

    // Before cooldown -> Atelier arc wins
    let early = plan_autonomous_studio_work(tmp.path(), "alpha", "Alpha", &atelier, &empty_dmn(), None, &HashMap::new(), t0 + Duration::minutes(5));
    assert_eq!(early.source_label, "atelier_arc");

    // Past cooldown -> resumes own checkpointed task
    let resumed = plan_autonomous_studio_work(tmp.path(), "alpha", "Alpha", &atelier, &empty_dmn(), None, &HashMap::new(), t0 + Duration::minutes(CHECKPOINT_RESUME_COOLDOWN_MINS + 5));
    assert_eq!(resumed.source_label, "resumed_task");
    assert_eq!(resumed.linked_task_id, Some(own.id));

    // Stale unstarted peer claim past STALE_RESCUE_THRESHOLD_MINS -> rescued by idle peer
    let stale_task = create_task(tmp.path(), CreateTaskInput {
        title: "Repair stale queue watcher".into(), status: Some(TaskStatus::Active),
        assignee_id: Some("stalled_peer".into()), assignee_name: Some("StalledPeer".into()),
        room_id: Some("ops".into()), created_by: "User".into(), actor: TaskActor::Human,
        ..Default::default()
    }).unwrap();
    let rescued = plan_autonomous_studio_work(tmp.path(), "beta", "Beta", &AtelierSnapshot::default(), &empty_dmn(), None, &HashMap::new(), t0 + Duration::minutes(STALE_RESCUE_THRESHOLD_MINS + 5));
    assert_eq!(rescued.source_label, "rescued_stale_task");
    assert_eq!(rescued.linked_task_id, Some(stale_task.id));
    assert_eq!(rescued.origin, StudioOrigin::Backchannel { room_id: "ops".into() });

    // DMN fallback when no tasks or Atelier arcs exist
    let dmn = DmnSnapshot {
        active_threads: vec![DmnThread {
            slug: "calm-cadence".into(), thesis: "Less chatter raises signal.".into(),
            conviction: 0.8, emotional_charge: 0.6, revision_count: 1,
            status: "active".into(), stance_history: vec![], created_at: t0, updated_at: t0,
        }],
        ..empty_dmn()
    };
    let dmn_plan = plan_autonomous_studio_work(tmp.path(), "gamma", "Gamma", &AtelierSnapshot::default(), &dmn, None, &HashMap::new(), t0);
    assert_eq!(dmn_plan.source_label, "dmn_thread");
}

#[test]
fn shared_alignment_context_and_impulse_origin_surface_real_priorities() {
    let tmp = TestDir::new("context");
    let db = EpisodicDb::open(&tmp.path().join("agent.db")).unwrap();
    let now = Utc::now();

    let t = create_task(tmp.path(), CreateTaskInput {
        title: "Fix quiet-hours digest routing".into(), status: Some(TaskStatus::Triage),
        priority: Some(TaskPriority::High), room_id: Some("eng".into()),
        created_by: "User".into(), actor: TaskActor::Human, ..Default::default()
    }).unwrap();
    let _ = db.insert_chat_message("user", "ok", None, false);
    let _ = db.insert_chat_message("user", "Can you tighten proactive agent alignment so idle ticks finish real tasks?", None, false);

    let mut live = HashMap::new();
    live.insert("peer_b".into(), peer_work("peer_b", "PeerB", "UI polish", "Verifying CSS", now));

    let ctx = build_shared_alignment_context(
        tmp.path(), &db, "peer_a", "User",
        &["When evening arrives -> check open triage board".into()], &live, now,
    );
    assert!(ctx.has_actionable_team_work);
    assert!(ctx.prompt_block.contains("Fix quiet-hours digest routing"));
    assert!(ctx.prompt_block.contains("PeerB"));
    assert!(ctx.prompt_block.contains("tighten proactive agent alignment"));
    assert!(ctx.prompt_block.contains("check open triage board"));
    assert!(!ctx.prompt_block.contains("  - [DM · User]: ok"));
    assert!(ctx.prompt_block.chars().count() <= MAX_ALIGNMENT_CONTEXT_CHARS);

    let (origin, linked) = resolve_impulse_studio_origin(tmp.path(), "peer_a", &format!("Task #{}", t.id), "Ship routing fix");
    assert_eq!(origin, StudioOrigin::Backchannel { room_id: "eng".into() });
    assert_eq!(linked, Some(t.id));
}

#[test]
fn route_triggered_intention_and_prompt_formatter_cover_all_targets() {
    let st = intention_cell("When idle", "studio", "Audit open triage tasks");
    assert!(matches!(route_triggered_intention(&st), TriggeredIntentionAction::QueueStudio { .. }));

    let fu = intention_cell("After evening run", "chat_followup", "Ask how the run felt");
    assert!(matches!(route_triggered_intention(&fu), TriggeredIntentionAction::ProactiveUserFollowup { .. }));

    let cur = intention_cell("When music plays", "curiosity", "Dig into dub techno labels");
    assert!(matches!(route_triggered_intention(&cur), TriggeredIntentionAction::NudgeCuriosity { .. }));

    let note = intention_cell("Sunset cue", "totem", "Warm lights to 2400K");
    assert!(matches!(route_triggered_intention(&note), TriggeredIntentionAction::PrivateNote { .. }));

    let block = format_triggered_intentions_block(&[fu]).unwrap();
    assert!(block.contains("PROSPECTIVE INTENTION JUST WOKE UP"));
    assert!(block.contains("Ask how the run felt"));
}
