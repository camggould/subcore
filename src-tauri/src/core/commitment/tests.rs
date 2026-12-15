use super::*;
use crate::core::backchannel_tasks::{TaskExecutionLink, TaskPriority, TaskStatus};

fn req(
    title: &str,
    goal: &str,
    channel: CommitmentChannel,
    source: CommitmentSource,
    linked_task_id: Option<u64>,
) -> EnqueueCommitmentRequest {
    EnqueueCommitmentRequest {
        title: title.into(),
        goal: goal.into(),
        phase: "Starting".into(),
        channel,
        room_id: (channel == CommitmentChannel::Backchannel).then(|| "general".into()),
        peer_id: (channel == CommitmentChannel::PeerDm).then(|| "beta".into()),
        peer_name: (channel == CommitmentChannel::PeerDm).then(|| "Beta".into()),
        source,
        linked_task_id,
        prompt_context: None,
    }
}

fn sample_task(
    id: u64, title: &str, status: TaskStatus, priority: TaskPriority,
    assignee: Option<&str>, exec_state: Option<&str>, pr_url: Option<&str>,
) -> BackchannelTask {
    let now = Utc::now().to_rfc3339();
    BackchannelTask {
        id, title: title.into(), status, priority,
        assignee_id: assignee.map(str::to_string), assignee_name: assignee.map(str::to_string),
        note: None, spec: None, acceptance_criteria: Vec::new(), context_refs: Vec::new(),
        room_id: Some("general".into()),
        claimed_at: (status == TaskStatus::Active).then(|| now.clone()),
        completed_at: None, pr_url: pr_url.map(str::to_string),
        execution: exec_state.map(|s| TaskExecutionLink {
            agent_id: assignee.unwrap_or("alpha").into(), studio_title: Some(title.into()),
            started_at: now.clone(), ended_at: (s != "running").then(|| now.clone()), state: s.into(),
        }),
        created_by: "User".into(), created_at: now.clone(), updated_at: now,
    }
}

#[test]
fn enqueues_deduplicates_and_selects_commitments_fifo() {
    let (mut q, now) = (CommitmentQueueState::default(), Utc::now());
    let id1 = enqueue_commitment(
        &mut q,
        req("Audit peer handoff", "Inspect peer_chat.rs and fix stalled task dispatch", CommitmentChannel::Backchannel, CommitmentSource::SubcortexClassified, None),
        now,
    )
    .expect("first commitment should enqueue");

    let dup = enqueue_commitment(
        &mut q,
        req("Audit peer handoff", "Inspect peer_chat.rs and fix stalled task dispatch loop", CommitmentChannel::Backchannel, CommitmentSource::SubcortexClassified, Some(7)),
        now,
    );
    assert!(dup.is_none());
    assert_eq!(q.items.len(), 1);
    assert_eq!(q.items[0].linked_task_id, Some(7));

    let next = select_next_dispatchable(&q, &[], "alpha", now).expect("must select queued item");
    assert_eq!(next.commitment_id, Some(id1));
    assert_eq!(next.task_id, Some(7));
    assert_eq!(next.channel, CommitmentChannel::Backchannel);
}

#[test]
fn selects_unstarted_active_owned_task_by_priority_and_skips_running_done_or_foreign() {
    let (q, now) = (CommitmentQueueState::default(), Utc::now());
    let tasks = vec![
        sample_task(1, "Already running", TaskStatus::Active, TaskPriority::High, Some("alpha"), Some("running"), None),
        sample_task(2, "Foreign high task", TaskStatus::Active, TaskPriority::High, Some("beta"), None, None),
        sample_task(3, "Triage backlog", TaskStatus::Triage, TaskPriority::High, Some("alpha"), None, None),
        sample_task(4, "Normal owned task", TaskStatus::Active, TaskPriority::Normal, Some("alpha"), None, None),
        sample_task(5, "High owned task", TaskStatus::Active, TaskPriority::High, Some("alpha"), None, None),
        sample_task(6, "PR already attached", TaskStatus::Active, TaskPriority::High, Some("alpha"), None, Some("https://github.com/org/repo/pull/9")),
        sample_task(7, "Previously halted", TaskStatus::Active, TaskPriority::High, Some("alpha"), Some("halted"), None),
    ];

    let next = select_next_dispatchable(&q, &tasks, "alpha", now).expect("must select #5");
    assert_eq!(next.commitment_id, None);
    assert_eq!(next.task_id, Some(5));
    assert_eq!(next.source, CommitmentSource::TaskClaim);
    assert!(next.goal.contains("#5"));
}

#[test]
fn skips_commitment_whose_linked_task_was_completed_or_reassigned() {
    let (mut q, now) = (CommitmentQueueState::default(), Utc::now());
    let _ = enqueue_commitment(
        &mut q,
        req("Fix audio routing", "Fix iOS speaker routing", CommitmentChannel::Backchannel, CommitmentSource::SubcortexClassified, Some(12)),
        now,
    );

    let done_tasks = vec![sample_task(12, "Fix audio routing", TaskStatus::Done, TaskPriority::High, Some("alpha"), Some("completed"), None)];
    assert!(select_next_dispatchable(&q, &done_tasks, "alpha", now).is_none());

    let reassigned = vec![sample_task(12, "Fix audio routing", TaskStatus::Active, TaskPriority::High, Some("beta"), None, None)];
    assert!(select_next_dispatchable(&q, &reassigned, "alpha", now).is_none());
}

#[test]
fn expires_stale_pending_commitments_and_reconciles_completion() {
    let mut q = CommitmentQueueState::default();
    let t0 = Utc::now() - Duration::hours(COMMITMENT_TTL_HOURS + 1);
    let id_old = enqueue_commitment(&mut q, req("Old expired", "Should expire", CommitmentChannel::Dm, CommitmentSource::SubcortexClassified, None), t0).unwrap();
    let now = Utc::now();
    assert!(select_next_dispatchable(&q, &[], "alpha", now).is_none());
    prune_commitments(&mut q, now);
    assert_eq!(q.items.iter().find(|c| c.id == id_old).unwrap().status, CommitmentStatus::Abandoned);

    let id_live = enqueue_commitment(&mut q, req("Ship commitment loop", "Build subcortex commitment queue", CommitmentChannel::PeerDm, CommitmentSource::StudioDelegate, Some(9)), now).unwrap();
    mark_commitment_dispatched(&mut q, id_live, Some(9), now);
    assert!(select_next_dispatchable(&q, &[], "alpha", now).is_none());
    assert!(reconcile_commitment_end(&mut q, "Ship commitment loop", Some(9), true, false, false, Some("Opened Draft PR"), now));
    let item = q.items.iter().find(|c| c.id == id_live).unwrap();
    assert_eq!(item.status, CommitmentStatus::Completed);
    assert_eq!(item.note.as_deref(), Some("Opened Draft PR"));
}

#[test]
fn parses_subcortex_classifier_outputs_cleanly() {
    assert_eq!(
        parse_subcortex_turn_classification("COMMIT_STUDIO | Fix Backchannel Handoff | Audit peer_chat.rs and wire commitment dispatch loop", false),
        SubcortexTurnClassification::CommitStudio {
            title: "Fix Backchannel Handoff".into(),
            goal: "Audit peer_chat.rs and wire commitment dispatch loop".into(),
        }
    );
    assert_eq!(parse_subcortex_turn_classification("COMMIT_STUDIO | Fix Backchannel Handoff | Audit peer_chat.rs", true), SubcortexTurnClassification::None);
    assert_eq!(
        parse_subcortex_turn_classification("- `ADOPTED | Prototype subcortex commitment queue | build_studio`", false),
        SubcortexTurnClassification::CommitStudio {
            title: "Prototype subcortex commitment queue".into(),
            goal: "Prototype subcortex commitment queue".into(),
        }
    );
    assert_eq!(
        parse_subcortex_turn_classification("ADOPTED | Follow ambient sound design threads | explore_novelty", false),
        SubcortexTurnClassification::Adopted { summary: "Follow ambient sound design threads".into(), domain: Some("explore_novelty".into()) }
    );
    assert_eq!(parse_subcortex_turn_classification("HELD_BOUNDARY", false), SubcortexTurnClassification::HeldBoundary);
    assert_eq!(parse_subcortex_turn_classification("SOFTENED", true), SubcortexTurnClassification::Softened);
    assert_eq!(parse_subcortex_turn_classification("NONE", false), SubcortexTurnClassification::None);
}

#[test]
fn recovers_orphaned_dispatched_commitments_when_studio_is_idle() {
    let (mut q, now) = (CommitmentQueueState::default(), Utc::now());
    let id = enqueue_commitment(&mut q, req("Crash recovery test", "Verify orphaned dispatched commitment retries once", CommitmentChannel::Dm, CommitmentSource::StudioDelegate, None), now).unwrap();
    mark_commitment_dispatched(&mut q, id, None, now);
    assert!(recover_orphaned_dispatched(&mut q, now));
    assert_eq!(q.items[0].status, CommitmentStatus::Pending);
    assert!(select_next_dispatchable(&q, &[], "alpha", now).is_some());

    mark_commitment_dispatched(&mut q, id, None, now);
    assert!(recover_orphaned_dispatched(&mut q, now));
    assert_eq!(q.items[0].status, CommitmentStatus::Abandoned);
    assert!(select_next_dispatchable(&q, &[], "alpha", now).is_none());
}

#[test]
fn external_active_assignment_notifies_task_wake_bus() {
    use crate::core::backchannel_tasks::{create_task, task_wake_bus, CreateTaskInput, TaskActor};
    let dir = std::env::temp_dir().join(format!("subcore_wake_test_{}", Utc::now().timestamp_nanos_opt().unwrap_or(0)));
    let _ = std::fs::create_dir_all(&dir);
    let mut rx = task_wake_bus().subscribe();
    let _ = create_task(&dir, CreateTaskInput {
        title: "Self-claimed task".into(), status: Some(TaskStatus::Active), priority: Some(TaskPriority::Normal),
        assignee_id: Some("alpha".into()), assignee_name: Some("Alpha".into()),
        note: None, pr_url: None, room_id: Some("general".into()),
        created_by: "Alpha".into(), actor: TaskActor::Agent("alpha".into()),
        ..Default::default()
    }).unwrap();
    assert!(rx.try_recv().is_err(), "self-assignment must not emit external wake");

    let _ = create_task(&dir, CreateTaskInput {
        title: "Externally assigned task".into(), status: Some(TaskStatus::Active), priority: Some(TaskPriority::High),
        assignee_id: Some("beta".into()), assignee_name: Some("Beta".into()),
        note: None, pr_url: None, room_id: Some("general".into()),
        created_by: "User".into(), actor: TaskActor::Human,
        ..Default::default()
    }).unwrap();
    assert_eq!(rx.try_recv().ok().as_deref(), Some("beta"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn preserves_custom_room_id_and_peer_dm_target_through_queue_serialization() {
    let (mut q, now) = (CommitmentQueueState::default(), Utc::now());
    let id_room = enqueue_commitment(
        &mut q,
        EnqueueCommitmentRequest {
            title: "Audit custom room".into(),
            goal: "Inspect studio handoff for audio-lab".into(),
            phase: "Starting".into(),
            channel: CommitmentChannel::Backchannel,
            room_id: Some("audio-lab".into()),
            peer_id: None,
            peer_name: None,
            source: CommitmentSource::StudioDelegate,
            linked_task_id: None,
            prompt_context: Some("Request (Alex): Audit custom room handoff".into()),
        },
        now,
    )
    .expect("custom room commitment");
    let id_peer = enqueue_commitment(
        &mut q,
        EnqueueCommitmentRequest {
            title: "Verify peer flag".into(),
            goal: "Check audio routing flag for Beta".into(),
            phase: "Starting".into(),
            channel: CommitmentChannel::PeerDm,
            room_id: None,
            peer_id: Some("beta".into()),
            peer_name: Some("Beta".into()),
            source: CommitmentSource::SubcortexClassified,
            linked_task_id: None,
            prompt_context: Some("Request (Beta): Check audio routing flag\nYour commitment: Checking now.".into()),
        },
        now,
    )
    .expect("peer dm commitment");

    let json = serde_json::to_string(&q).unwrap();
    let mut restored: CommitmentQueueState = serde_json::from_str(&json).unwrap();

    let first = select_next_dispatchable(&restored, &[], "alpha", now).expect("first item");
    assert_eq!(first.commitment_id, Some(id_room));
    assert_eq!(first.channel, CommitmentChannel::Backchannel);
    assert_eq!(first.room_id.as_deref(), Some("audio-lab"));
    assert_eq!(first.peer_id, None);
    assert_eq!(
        first.prompt_context.as_deref(),
        Some("Request (Alex): Audit custom room handoff")
    );
    mark_commitment_dispatched(&mut restored, id_room, None, now);

    let second = select_next_dispatchable(&restored, &[], "alpha", now).expect("second item");
    assert_eq!(second.commitment_id, Some(id_peer));
    assert_eq!(second.channel, CommitmentChannel::PeerDm);
    assert_eq!(second.peer_id.as_deref(), Some("beta"));
    assert_eq!(second.peer_name.as_deref(), Some("Beta"));
    assert!(second
        .prompt_context
        .as_deref()
        .unwrap_or("")
        .contains("Your commitment: Checking now."));

    // Custom room Backchannel task preserves its room_id when picked up directly.
    let mut custom_task = sample_task(21, "Room scoped task", TaskStatus::Active, TaskPriority::High, Some("alpha"), None, None);
    custom_task.room_id = Some("design-critique".into());
    let task_cand = select_next_dispatchable(&CommitmentQueueState::default(), &[custom_task], "alpha", now).expect("task candidate");
    assert_eq!(task_cand.channel, CommitmentChannel::Backchannel);
    assert_eq!(task_cand.room_id.as_deref(), Some("design-critique"));
}
