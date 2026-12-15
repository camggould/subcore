use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::Utc;
use tokio::sync::{broadcast, Mutex};

use crate::app::studio_tags::extract_studio_tags;
use crate::config::Settings;
use crate::core::commitment::{load_commitments, select_next_dispatchable, CommitmentChannel};
use crate::core::fabric::PatternFabric;
use crate::core::insula::Insula;
use crate::core::peer_dms::{append_peer_dm_message, get_peer_dm_thread, list_peer_dm_threads};
use crate::core::rooms::{append_room_message, create_room, delete_room, load_room_log, DEFAULT_ROOM_ID};
use crate::core::studio_origin::StudioOrigin;
use crate::db::EpisodicDb;
use crate::schemas::BrainActivationEvent;
use crate::AppState;

use super::{compose_studio_handoff_with_fn, deliver_studio_handoff, StudioHandoffInput};

fn routing_env(
    tag: &str,
    agent_id: &str,
    mock_hardware: bool,
) -> (PathBuf, Settings, EpisodicDb, Arc<Mutex<PatternFabric>>, broadcast::Sender<BrainActivationEvent>) {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("subcore_studio_routing_{tag}_{nanos}"));
    std::fs::create_dir_all(dir.join("gallery")).unwrap();
    std::fs::create_dir_all(dir.join("sandbox")).unwrap();
    let mut settings = Settings::load();
    settings.agent_id = agent_id.to_string();
    settings.mock_hardware = mock_hardware;
    settings.config_path = dir.join("subcore.config.json");
    settings.db_path = dir.join("subcortical.db");
    settings.gallery_dir = dir.join("gallery");
    settings.sandbox_dir = dir.join("sandbox");
    settings.user_name = "Alex".to_string();
    let db = EpisodicDb::open(&settings.db_path).unwrap();
    let fabric = Arc::new(Mutex::new(PatternFabric::load_or_seed(&db)));
    let (brain_tx, _) = broadcast::channel(16);
    (dir, settings, db, fabric, brain_tx)
}

fn handoff_input(origin: StudioOrigin, raw_msg: &str) -> StudioHandoffInput {
    StudioHandoffInput {
        finished_title: "Routing Audit".to_string(),
        goal: "Verify completion routing back to originating channel".to_string(),
        finished_steps: 3,
        halted_by_user: false,
        checkpointed_cleanly: false,
        completed_cleanly: true,
        fatigue_aborted: false,
        wrote_any_files: true,
        studio_sub: "All routing tests green".to_string(),
        raw_final_message: Some(raw_msg.to_string()),
        primary_artifact: None,
        artifacts: Vec::new(),
        captured_screenshots: Vec::new(),
        recent_step_lines: vec!["- step 1: Verified channel routing [Edited / wrote files]".to_string()],
        last_touched_dir: None,
        insula_snapshot: Insula::new(None).snapshot(Utc::now()),
        origin,
    }
}

#[tokio::test]
async fn custom_backchannel_room_routes_prompt_and_completion_exclusively_to_that_room() {
    let (dir, settings, db, fabric, brain_tx) = routing_env("custom_room", "alpha", false);
    let room = create_room(&dir, "Audio Lab", vec!["alpha".into(), "beta".into()]).unwrap();
    append_room_message(&dir, DEFAULT_ROOM_ID, "user", "Alex", "#e4e4e7", None, "general noise", None).unwrap();
    append_room_message(&dir, &room.id, "user", "Alex", "#e4e4e7", None, "measure transient decay in audio-lab", None).unwrap();

    // 1. Verify handoff prompt reads the custom room's transcript, not general.
    let prompt_input = handoff_input(
        StudioOrigin::backchannel(&room.id),
        "Measured decay curve and updated coefficients.",
    );
    let mut seen_prompt = String::new();
    let _ = compose_studio_handoff_with_fn(&prompt_input, &settings, &db, &fabric, |p| {
        seen_prompt = p;
        async { Ok("Measured decay curve in Audio Lab and verified tests.".to_string()) }
    })
    .await;
    assert!(seen_prompt.contains("SHARED BACKCHANNEL GROUP CHAT (Audio Lab)"));
    assert!(seen_prompt.contains("measure transient decay in audio-lab"));
    assert!(!seen_prompt.contains("general noise"));

    // 2. Verify live delivery writes ONLY to the custom room (not general, not 1-on-1 DM).
    let mut delivery_settings = settings.clone();
    delivery_settings.mock_hardware = true;
    let delivery_input = handoff_input(
        StudioOrigin::backchannel(&room.id),
        "Audio Lab decay pass complete: 6/6 tests green.",
    );
    deliver_studio_handoff(delivery_input, &delivery_settings, &db, &fabric, &brain_tx).await;

    let room_msgs = load_room_log(&dir, &room.id).messages;
    assert_eq!(room_msgs.len(), 2);
    assert_eq!(room_msgs[1].sender_id, "alpha");
    assert!(room_msgs[1].content.contains("Audio Lab decay pass complete: 6/6 tests green."));
    assert!(room_msgs[1].content.contains("[[action_card:"));
    assert_eq!(load_room_log(&dir, DEFAULT_ROOM_ID).messages.len(), 1, "general room must stay untouched");
    assert!(db.get_recent_messages(10).unwrap().is_empty(), "1-on-1 DM DB must stay empty");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn deleted_custom_room_falls_back_to_general_backchannel_without_leaking_to_dm() {
    let (dir, settings, db, fabric, brain_tx) = routing_env("deleted_room", "alpha", true);
    let room = create_room(&dir, "Temp Room", vec!["alpha".into()]).unwrap();
    delete_room(&dir, &room.id).unwrap();

    let input = handoff_input(
        StudioOrigin::backchannel(&room.id),
        "Finished work after room was removed.",
    );
    deliver_studio_handoff(input, &settings, &db, &fabric, &brain_tx).await;

    let general_msgs = load_room_log(&dir, DEFAULT_ROOM_ID).messages;
    assert_eq!(general_msgs.len(), 1);
    assert!(general_msgs[0].content.contains("Finished work after room was removed."));
    assert!(db.get_recent_messages(10).unwrap().is_empty(), "must not leak into 1-on-1 DM");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn peer_dm_origin_routes_prompt_and_completion_exclusively_to_peer_dm_thread() {
    let (dir, mut settings, db, fabric, brain_tx) = routing_env("peer_dm", "beta", false);
    // Simulate a non-primary nested agent under `<root>/agents/beta/subcore.config.json`
    // to verify root data dir resolution writes into shared `<root>/peer_dms/`.
    let nested_dir = dir.join("agents").join("beta");
    std::fs::create_dir_all(&nested_dir).unwrap();
    settings.config_path = nested_dir.join("subcore.config.json");
    append_peer_dm_message(&dir, "alpha", "Alpha", "#34d399", None, "beta", "Beta", "Check the audio flag in peer DM?", 0).unwrap();

    let origin = StudioOrigin::peer_dm("beta", "alpha", "Alpha");
    let prompt_input = handoff_input(origin.clone(), "Audited audio flag and opened Draft PR.");
    let mut seen_prompt = String::new();
    let _ = compose_studio_handoff_with_fn(&prompt_input, &settings, &db, &fabric, |p| {
        seen_prompt = p;
        async { Ok("Checked the audio flag and patched it.".to_string()) }
    })
    .await;
    assert!(seen_prompt.contains("TARGET CHANNEL: DIRECT PEER DM WITH Alpha"));
    assert!(seen_prompt.contains("Check the audio flag in peer DM?"));

    let mut delivery_settings = settings.clone();
    delivery_settings.mock_hardware = true;
    let delivery_input = handoff_input(origin, "Patched audio flag and ran unit tests.");
    deliver_studio_handoff(delivery_input, &delivery_settings, &db, &fabric, &brain_tx).await;

    let (_, thread_log) = get_peer_dm_thread(&dir, "alpha__beta").expect("peer DM thread");
    assert_eq!(thread_log.messages.len(), 2);
    assert_eq!(thread_log.messages[1].from_id, "beta");
    assert_eq!(thread_log.messages[1].to_id, "alpha");
    assert!(thread_log.messages[1].content.contains("Patched audio flag and ran unit tests."));
    assert!(thread_log.messages[1].content.contains("[[action_card:"));
    assert!(load_room_log(&dir, DEFAULT_ROOM_ID).messages.is_empty(), "Backchannel must stay empty");
    assert!(db.get_recent_messages(10).unwrap().is_empty(), "1-on-1 DM DB must stay empty");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn dm_origin_routes_completion_to_one_on_one_dm_only() {
    let (dir, settings, db, fabric, brain_tx) = routing_env("user_dm", "alpha", true);
    let input = handoff_input(StudioOrigin::Dm, "Finished your 1-on-1 request.");
    deliver_studio_handoff(input, &settings, &db, &fabric, &brain_tx).await;

    let dm_msgs = db.get_recent_messages(10).unwrap();
    assert_eq!(dm_msgs.len(), 1);
    assert_eq!(dm_msgs[0].role, "assistant");
    assert!(dm_msgs[0].content.contains("Finished your 1-on-1 request."));
    assert!(dm_msgs[0].content.contains("[[action_card:"));
    assert!(load_room_log(&dir, DEFAULT_ROOM_ID).messages.is_empty());
    assert!(list_peer_dm_threads(&dir).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn busy_studio_delegate_queues_exact_origin_for_custom_room_and_peer_dm() {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("subcore_queue_origin_{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut settings = Settings::load();
    settings.agent_id = "alpha".to_string();
    settings.mock_hardware = true;
    settings.config_path = dir.join("subcore.config.json");
    settings.db_path = dir.join("subcortical.db");
    settings.gallery_dir = dir.join("gallery");
    settings.sandbox_dir = dir.join("sandbox");
    let state = AppState::new(settings).unwrap();

    // 1. Busy-queued delegation from custom Backchannel room preserves room_id.
    let parsed_room = extract_studio_tags(
        "<studio_delegate title=\"Room Task\" goal=\"Fix audio-lab filter\">Inspect filter</studio_delegate>",
    );
    assert!(
        state
            .apply_studio_tags_lifecycle(
                parsed_room,
                true,
                "fix audio-lab filter and preserve transient gain staging",
                String::new(),
                Vec::new(),
                StudioOrigin::backchannel("audio-lab"),
                None,
            )
            .await
    );

    // 2. Busy-queued delegation from Peer DM preserves peer_id & peer_name.
    let parsed_peer = extract_studio_tags(
        "<studio_delegate title=\"Peer Task\" goal=\"Audit shared parser for Beta\">Read parser</studio_delegate>",
    );
    assert!(
        state
            .apply_studio_tags_lifecycle(
                parsed_peer,
                true,
                "audit shared parser",
                String::new(),
                Vec::new(),
                StudioOrigin::peer_dm("alpha", "beta", "Beta"),
                None,
            )
            .await
    );

    let mut q = load_commitments(&state.db);
    assert_eq!(q.items.len(), 2);

    let first = select_next_dispatchable(&q, &[], "alpha", Utc::now()).unwrap();
    assert_eq!(first.channel, CommitmentChannel::Backchannel);
    assert!(first
        .prompt_context
        .as_deref()
        .unwrap_or("")
        .contains("preserve transient gain staging"));
    assert_eq!(
        StudioOrigin::from_dispatch(
            "alpha",
            first.channel,
            first.room_id.as_deref(),
            first.peer_id.as_deref(),
            first.peer_name.as_deref(),
        ),
        StudioOrigin::Backchannel {
            room_id: "audio-lab".into()
        }
    );
    crate::core::commitment::mark_commitment_dispatched(&mut q, first.commitment_id.unwrap(), None, Utc::now());

    let second = select_next_dispatchable(&q, &[], "alpha", Utc::now()).unwrap();
    assert_eq!(second.channel, CommitmentChannel::PeerDm);
    assert_eq!(
        StudioOrigin::from_dispatch(
            "alpha",
            second.channel,
            second.room_id.as_deref(),
            second.peer_id.as_deref(),
            second.peer_name.as_deref(),
        ),
        StudioOrigin::PeerDm {
            peer_id: "beta".into(),
            peer_name: "Beta".into(),
            thread_id: Some("alpha__beta".into()),
        }
    );

    let _ = std::fs::remove_dir_all(dir);
}
