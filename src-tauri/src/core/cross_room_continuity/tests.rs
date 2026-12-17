use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{Duration, Utc};

use super::*;
use crate::config::{save_agent_registry, AgentProfile, AgentRegistry, Settings};
use crate::core::atelier::{Atelier, BuildRecord};
use crate::core::backchannel_tasks::{
    create_task, CreateTaskInput, TaskActor, TaskPriority, TaskStatus,
};
use crate::core::commitment::{
    enqueue_commitment, mark_commitment_dispatched, reconcile_commitment_end, save_commitments,
    CommitmentQueueState, CommitmentSource, EnqueueCommitmentRequest,
};
use crate::core::rooms::{append_room_message, create_room, DEFAULT_ROOM_ID};

fn test_env(tag: &str) -> (PathBuf, EpisodicDb) {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("subcore_continuity_{tag}_{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();
    let db = EpisodicDb::open(&Settings::for_test(&dir).db_path).unwrap();
    let reg = AgentRegistry {
        active_id: "alpha".into(),
        agents: vec![
            AgentProfile {
                id: "alpha".into(), name: "Alpha".into(), tagline: Some("builder".into()),
                accent: "#38bdf8".into(), is_primary: true, created_at: "2026-01-01T00:00:00Z".into(),
            },
            AgentProfile {
                id: "beta".into(), name: "Beta".into(), tagline: Some("reviewer".into()),
                accent: "#34d399".into(), is_primary: false, created_at: "2026-01-01T00:00:00Z".into(),
            },
        ],
    };
    save_agent_registry(&dir, &reg).unwrap();
    (dir, db)
}

fn commit_req(
    title: &str,
    goal: &str,
    channel: CommitmentChannel,
    room_id: Option<&str>,
    peer: Option<(&str, &str)>,
    task_id: Option<u64>,
) -> EnqueueCommitmentRequest {
    EnqueueCommitmentRequest {
        title: title.into(), goal: goal.into(), phase: "Queued".into(), channel,
        room_id: room_id.map(str::to_string),
        peer_id: peer.map(|(id, _)| id.to_string()),
        peer_name: peer.map(|(_, n)| n.to_string()),
        source: CommitmentSource::SubcortexClassified, linked_task_id: task_id, prompt_context: None,
    }
}

fn post_room(dir: &Path, room_id: &str, text: &str) {
    append_room_message(dir, room_id, "user", "Alex", "#e4e4e7", None, text, None).unwrap();
}

#[test]
fn returns_none_when_quiet_or_all_items_already_visible() {
    let (dir, db) = test_env("empty");
    let now = Utc::now();

    assert!(build_cross_room_continuity_block(&CrossRoomContinuityInput {
        root_data_dir: &dir, db: &db, agent_id: "alpha", surface: ContinuitySurface::Dm,
        active_studio_title: None, already_visible_texts: &[], already_visible_task_ids: &[],
        now, max_chars: None,
    }).is_none());

    let mut at = Atelier::load(&db);
    at.recent_builds.push(BuildRecord {
        title: "Proactive Alignment".into(),
        summary: "Landed Draft PR https://github.com/org/repo/pull/107 with 293 green tests.".into(),
        workspace_dir: None, arc_slug: None, is_continuation: false, novelty_score: 0.9,
        completed_at: now - Duration::minutes(12),
    });
    Atelier::save(&db, &at);

    let visible = ["Just landed https://github.com/org/repo/pull/107 — all tests green."];
    assert!(build_cross_room_continuity_block(&CrossRoomContinuityInput {
        root_data_dir: &dir, db: &db, agent_id: "alpha",
        surface: ContinuitySurface::Backchannel { room_id: DEFAULT_ROOM_ID },
        active_studio_title: None, already_visible_texts: &visible, already_visible_task_ids: &[],
        now, max_chars: None,
    }).is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn carries_commitments_completions_and_custom_room_decisions_into_dm_without_duplicates() {
    let (dir, db) = test_env("dm_bridge");
    let now = Utc::now();

    let mut q = CommitmentQueueState::default();
    enqueue_commitment(
        &mut q,
        commit_req(
            "Cross-room continuity bridge",
            "Build deduplicated continuity across DM, Backchannel, and Studio",
            CommitmentChannel::Backchannel, Some(DEFAULT_ROOM_ID), None, Some(42),
        ),
        now - Duration::minutes(8),
    );
    save_commitments(&db, &q);

    // Same completion in Atelier + Done task -> merged into ONE line with PR #88.
    let mut at = Atelier::load(&db);
    at.recent_builds.push(BuildRecord {
        title: "Audio Filter Calibration".into(),
        summary: "Reduced sub-floor drift by 4.2 dB across 16 cassette test clips.".into(),
        workspace_dir: None, arc_slug: None, is_continuation: false, novelty_score: 0.85,
        completed_at: now - Duration::minutes(25),
    });
    Atelier::save(&db, &at);
    create_task(&dir, CreateTaskInput {
        title: "Audio Filter Calibration".into(), status: Some(TaskStatus::Done),
        priority: Some(TaskPriority::Normal), assignee_id: Some("alpha".into()),
        assignee_name: Some("Alpha".into()), note: Some("Verified on 16 cassette clips".into()),
        pr_url: Some("https://github.com/org/repo/pull/88".into()),
        room_id: Some(DEFAULT_ROOM_ID.into()), created_by: "Human".into(),
        actor: TaskActor::Human, ..Default::default()
    }).unwrap();

    post_room(&dir, DEFAULT_ROOM_ID, "lol nice");
    post_room(&dir, DEFAULT_ROOM_ID, "Decision: keep the general prompt block strictly under 900 chars without nagging.");
    let lab = create_room(&dir, "Audio Lab", vec!["alpha".into(), "beta".into()]).unwrap();
    post_room(&dir, &lab.id, "Agreed: must cap cassette dub tanh normalization in src-tauri/src/core/audio.rs and never compress upward.");

    let visible = ["[Alex] Decision: keep the general prompt block strictly under 900 chars without nagging."];
    let block = build_cross_room_continuity_block(&CrossRoomContinuityInput {
        root_data_dir: &dir, db: &db, agent_id: "alpha", surface: ContinuitySurface::Dm,
        active_studio_title: None, already_visible_texts: &visible, already_visible_task_ids: &[],
        now, max_chars: None,
    }).expect("expected continuity block");

    assert!(block.contains("DO NOT RE-ANNOUNCE OR NAG"));
    assert!(block.contains("Cross-room continuity bridge (task #42)"));
    assert_eq!(block.matches("Audio Filter Calibration").count(), 1);
    assert!(block.contains("PR #88"));
    assert!(block.contains("#audio-lab") && block.contains("cassette dub tanh normalization"));
    assert!(!block.contains("strictly under 900 chars"));
    assert!(!block.contains("lol nice"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn backchannel_enforces_room_membership_and_dm_privacy_boundary() {
    let (dir, db) = test_env("room_privacy");
    let now = Utc::now();

    let mut q = CommitmentQueueState::default();
    enqueue_commitment(
        &mut q,
        commit_req(
            "Refactor local cache",
            "Private secret calendar details for user dentist appointment should stay private",
            CommitmentChannel::Dm, None, None, None,
        ),
        now - Duration::minutes(5),
    );
    save_commitments(&db, &q);

    let shared = create_room(&dir, "Infra", vec!["alpha".into(), "beta".into()]).unwrap();
    let private_other = create_room(&dir, "Private Beta", vec!["beta".into()]).unwrap();
    post_room(&dir, &shared.id, "Decision: always run ./scripts/verify_agent_pr.sh before pushing any draft PR.");
    post_room(&dir, &private_other.id, "Decision: secret beta-only rollout plan for src-tauri/src/core/secret.rs.");
    post_room(&dir, DEFAULT_ROOM_ID, "Decision: keep #general messages local to #general only.");

    let block = build_cross_room_continuity_block(&CrossRoomContinuityInput {
        root_data_dir: &dir, db: &db, agent_id: "alpha",
        surface: ContinuitySurface::Backchannel { room_id: DEFAULT_ROOM_ID },
        active_studio_title: None, already_visible_texts: &[], already_visible_task_ids: &[],
        now, max_chars: None,
    }).expect("expected continuity block");

    assert!(block.contains("[queued · DM] Refactor local cache"));
    assert!(!block.contains("dentist appointment"));
    assert!(block.contains("#infra") && block.contains("verify_agent_pr.sh"));
    assert!(!block.contains("secret beta-only rollout"));
    assert!(!block.contains("keep #general messages local"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn studio_excludes_currently_running_commitment_and_respects_ttl_and_char_cap() {
    let (dir, db) = test_env("studio_cap");
    let now = Utc::now();

    let mut q = CommitmentQueueState::default();
    let cid1 = enqueue_commitment(
        &mut q,
        commit_req("Current Active Build", "Running feature", CommitmentChannel::Backchannel, Some(DEFAULT_ROOM_ID), None, Some(10)),
        now - Duration::minutes(10),
    ).unwrap();
    mark_commitment_dispatched(&mut q, cid1, Some(10), now - Duration::minutes(9));
    enqueue_commitment(
        &mut q,
        commit_req("Next Queued Follow-Up", "Add focused unit tests for scheduler edge cases", CommitmentChannel::PeerDm, None, Some(("beta", "Beta")), None),
        now - Duration::minutes(4),
    );
    let cid3 = enqueue_commitment(
        &mut q,
        commit_req("Reconciled Telemetry Patch", "Patch telemetry", CommitmentChannel::Dm, None, None, None),
        now - Duration::hours(3),
    ).unwrap();
    mark_commitment_dispatched(&mut q, cid3, None, now - Duration::hours(3));
    reconcile_commitment_end(
        &mut q, "Reconciled Telemetry Patch", None, true, false, false,
        Some("Opened https://github.com/org/repo/pull/99 with 12 green tests."),
        now - Duration::hours(2),
    );
    save_commitments(&db, &q);

    let mut at = Atelier::load(&db);
    at.recent_builds.push(BuildRecord {
        title: "Ancient Forgotten Build".into(),
        summary: "Should be filtered by 18h recency window.".into(),
        workspace_dir: None, arc_slug: None, is_continuation: false, novelty_score: 0.7,
        completed_at: now - Duration::hours(30),
    });
    Atelier::save(&db, &at);

    let cap = 360;
    let block = build_cross_room_continuity_block(&CrossRoomContinuityInput {
        root_data_dir: &dir, db: &db, agent_id: "alpha",
        surface: ContinuitySurface::Studio {
            origin_channel: CommitmentChannel::Backchannel,
            origin_room_id: Some(DEFAULT_ROOM_ID),
            active_title: Some("Current Active Build"),
            linked_task_id: Some(10),
        },
        active_studio_title: Some("Current Active Build"),
        already_visible_texts: &[], already_visible_task_ids: &[10],
        now, max_chars: Some(cap),
    }).expect("expected studio continuity block");

    assert!(block.chars().count() <= cap, "block exceeded cap: {}", block.chars().count());
    assert!(!block.contains("Current Active Build"));
    assert!(block.contains("Next Queued Follow-Up"));
    assert!(block.contains("Reconciled Telemetry Patch"));
    assert!(!block.contains("Ancient Forgotten Build"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn peer_dm_receives_backchannel_decisions_and_deduplicates_action_card_prs() {
    let (dir, db) = test_env("peer_dm_bridge");
    let now = Utc::now();

    post_room(&dir, DEFAULT_ROOM_ID, "Decision: keep Backchannel debounce window at 900ms in src-tauri/src/core/backchannel_debounce.rs.");
    let mut at = Atelier::load(&db);
    at.recent_builds.push(BuildRecord {
        title: "Debounce Fix".into(),
        summary: "Shipped https://github.com/org/repo/pull/112 with deterministic timer tests.".into(),
        workspace_dir: None, arc_slug: None, is_continuation: false, novelty_score: 0.9,
        completed_at: now - Duration::minutes(15),
    });
    Atelier::save(&db, &at);

    let visible = [
        "[[action_card:{\"kind\":\"studio_complete\",\"title\":\"Debounce Fix\",\"url\":\"https://github.com/org/repo/pull/112\"}]]",
    ];
    let block = build_cross_room_continuity_block(&CrossRoomContinuityInput {
        root_data_dir: &dir, db: &db, agent_id: "alpha",
        surface: ContinuitySurface::PeerDm { peer_id: "beta" },
        active_studio_title: None, already_visible_texts: &visible, already_visible_task_ids: &[],
        now, max_chars: None,
    }).expect("expected peer dm continuity block");

    assert!(!block.contains("Debounce Fix"));
    assert!(block.contains("Backchannel decisions:") && block.contains("backchannel_debounce.rs"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn skips_commitments_for_completed_or_reassigned_tasks_and_dedupes_studio_origin_decisions() {
    let (dir, db) = test_env("stale_and_studio_decisions");
    let now = Utc::now();

    let done_task = create_task(&dir, CreateTaskInput {
        title: "Already Shipped Task".into(), status: Some(TaskStatus::Done),
        priority: Some(TaskPriority::Normal), assignee_id: Some("alpha".into()),
        assignee_name: Some("Alpha".into()), pr_url: Some("https://github.com/org/repo/pull/120".into()),
        room_id: Some(DEFAULT_ROOM_ID.into()), created_by: "Alex".into(),
        actor: TaskActor::Human, ..Default::default()
    }).unwrap();
    let reassigned = create_task(&dir, CreateTaskInput {
        title: "Taken Over By Beta".into(), status: Some(TaskStatus::Active),
        priority: Some(TaskPriority::Normal), assignee_id: Some("beta".into()),
        assignee_name: Some("Beta".into()), room_id: Some(DEFAULT_ROOM_ID.into()),
        created_by: "Alex".into(), actor: TaskActor::Human, ..Default::default()
    }).unwrap();

    let mut q = CommitmentQueueState::default();
    enqueue_commitment(&mut q, commit_req("Already Shipped Task", "Done", CommitmentChannel::Backchannel, Some(DEFAULT_ROOM_ID), None, Some(done_task.id)), now - Duration::minutes(15));
    enqueue_commitment(&mut q, commit_req("Taken Over By Beta", "Reassigned", CommitmentChannel::Backchannel, Some(DEFAULT_ROOM_ID), None, Some(reassigned.id)), now - Duration::minutes(10));
    save_commitments(&db, &q);

    post_room(&dir, DEFAULT_ROOM_ID, "Decision: keep Studio handoff summaries under 3 sentences without code dumps.");
    let release = create_room(&dir, "Release", vec!["alpha".into(), "beta".into()]).unwrap();
    post_room(&dir, &release.id, "Decision: freeze schema changes in src-tauri/src/schemas.rs until Friday.");

    let visible = ["- [Alex] Decision: keep Studio handoff summaries under 3 sentences without code dumps."];
    let block = build_cross_room_continuity_block(&CrossRoomContinuityInput {
        root_data_dir: &dir, db: &db, agent_id: "alpha",
        surface: ContinuitySurface::Studio {
            origin_channel: CommitmentChannel::Backchannel,
            origin_room_id: Some(DEFAULT_ROOM_ID),
            active_title: Some("Current Work"),
            linked_task_id: None,
        },
        active_studio_title: Some("Current Work"),
        already_visible_texts: &visible, already_visible_task_ids: &[],
        now, max_chars: None,
    }).expect("expected continuity block");

    assert!(!block.contains("Active commitments:"));
    assert!(!block.contains("Taken Over By Beta"));
    assert!(block.contains("Already Shipped Task (PR #120"));
    assert!(block.contains("#release") && block.contains("src-tauri/src/schemas.rs"));
    assert!(!block.contains("handoff summaries under 3 sentences"));
    let _ = std::fs::remove_dir_all(dir);
}
