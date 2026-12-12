#![allow(unused_imports)]
use std::collections::HashMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::{Path as AxumPath, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;
use tower::ServiceExt;
use tower_http::services::ServeDir;
use tracing::{info, warn};

use crate::actuators::music::{
    add_track_to_agent_playlist, dispatch_music_takeover, is_actively_listening, load_now_playing,
    load_playlist_snapshot, read_mac_apple_music, resolve_live_now_playing, save_now_playing,
};
use crate::actuators::push_apns::{
    is_apns_configured, load_apns_devices, register_apns_device, try_send_apns_push_with_kind,
    try_send_apns_silent_music_poll,
};
use crate::actuators::totem::{read_totem_snapshot, TotemHubSnapshot};
use crate::actuators::{ActuatorRequest, MotorCortex};
use crate::core::associative::AssociativeMemory;
use crate::core::monologue::InternalMonologue;
use crate::core::sandbox::{
    ensure_dir, exec_in_sandbox, get_sandbox_status, list_sandbox_artifacts, run_sandbox_script,
    SandboxArtifact, SandboxRunResult, SandboxStatus,
};
use crate::core::voice::{VoiceTurnRequest, VoiceTurnResponse};
use crate::cortex::sleep_cycle::run_sleep_cycle;
use crate::schemas::{
    ActuatorActionLog, AgentExperience, AssociativePrototype, AssociativeSnapshot,
    BasalGangliaSnapshot, BrainActivationEvent, CompiledSkill, CuriositySnapshot, EnergySummary,
    FtsHit, IosIngestResponse, IosSignalPayload, MemoryTopic, MonologueEntry, MonologueSnapshot,
    SocialRhythmSnapshot, WorkingMemorySnapshot,
};
use crate::{read_workspace_file_inner, AppState};
use super::chat_api::*;

pub(super) async fn api_energy(
    State(state): State<Arc<AppState>>,
) -> Result<Json<EnergySummary>, (StatusCode, String)> {
    let batt = *state.last_battery_watts.lock().await;
    state
        .db
        .summarize_energy_24h(batt)
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

pub(super) async fn api_memory_search(
    State(state): State<Arc<AppState>>,
    Query(q): Query<SearchQuery>,
) -> Result<Json<Vec<FtsHit>>, (StatusCode, String)> {
    state
        .db
        .search_past_experience(&q.q, 10)
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

pub(super) async fn api_memory_topics(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<MemoryTopic>>, (StatusCode, String)> {
    state
        .db
        .list_memory_topics()
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

pub(super) async fn api_memory_skills(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<CompiledSkill>>, (StatusCode, String)> {
    state
        .db
        .list_skills()
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

pub(super) async fn api_feedback(
    State(state): State<Arc<AppState>>,
    Json(body): Json<FeedbackPayload>,
) -> Result<Json<BasalGangliaSnapshot>, (StatusCode, String)> {
    state
        .record_user_feedback(body.positive)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

pub(super) async fn api_vibe_correct(
    State(state): State<Arc<AppState>>,
    Json(body): Json<VibeCorrectPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    state
        .correct_vibe(&body.vibe)
        .await
        .map(|(msg, snap)| Json(serde_json::json!({ "message": msg, "snapshot": snap })))
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

pub(super) async fn api_curiosity(State(state): State<Arc<AppState>>) -> Json<CuriositySnapshot> {
    Json(state.curiosity.lock().await.snapshot(
        &state.db,
        &state.settings.inner_notebook_path,
        &state.settings.sandbox_dir,
    ))
}

pub(super) async fn api_curiosity_forage(
    State(state): State<Arc<AppState>>,
    body: Option<Json<ForagePayload>>,
) -> Result<Json<AgentExperience>, (StatusCode, String)> {
    let (topic, mode) = match body {
        Some(Json(p)) => (p.topic, p.mode),
        None => (None, None),
    };
    state
        .trigger_curiosity_forage(topic.as_deref(), mode.as_deref())
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}


pub(super) async fn api_social_rhythm(State(state): State<Arc<AppState>>) -> Json<SocialRhythmSnapshot> {
    Json(state.social_rhythm.lock().await.snapshot(chrono::Local::now()))
}

#[derive(Deserialize)]
pub(super) struct SpeakerRenamePayload {
    key: String,
    label: String,
}

pub(super) async fn api_brain_activations(
    State(state): State<Arc<AppState>>,
) -> Json<Vec<BrainActivationEvent>> {
    Json(state.get_recent_activations(32).await)
}

pub(super) async fn api_brain_stream(
    State(state): State<Arc<AppState>>,
) -> Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>> {
    let rx = state.brain_tx.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|msg| match msg {
        Ok(ev) => serde_json::to_string(&ev)
            .ok()
            .map(|json| Ok(Event::default().event("activation").data(json))),
        Err(_) => None,
    });
    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("pulse"),
    )
}

pub(super) async fn api_monologue(State(state): State<Arc<AppState>>) -> Json<MonologueSnapshot> {
    let last = state.monologue.lock().await.state.last_thought_at;
    Json(InternalMonologue::snapshot(&state.db, last))
}

pub(super) async fn api_monologue_think(
    State(state): State<Arc<AppState>>,
) -> Result<Json<MonologueEntry>, (StatusCode, String)> {
    state
        .trigger_monologue_thought()
        .await
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

pub(super) async fn api_stories(State(state): State<Arc<AppState>>) -> Json<crate::schemas::StoriesSnapshot> {
    Json(state.db.stories_snapshot(chrono::Utc::now()))
}

pub(super) async fn api_stories_trigger(
    State(state): State<Arc<AppState>>,
) -> Result<Json<crate::schemas::AgentStory>, (StatusCode, String)> {
    state
        .post_autonomous_story(None)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

pub(super) async fn api_story_view(
    State(state): State<Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<i64>,
) -> Result<Json<crate::schemas::StoriesSnapshot>, (StatusCode, String)> {
    state
        .handle_story_view(id)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

#[derive(Deserialize)]
pub(super) struct StoryReactReq {
    reaction: String,
}

pub(super) async fn api_story_react(
    State(state): State<Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<i64>,
    Json(req): Json<StoryReactReq>,
) -> Result<Json<crate::schemas::StoriesSnapshot>, (StatusCode, String)> {
    state
        .handle_story_reaction(id, &req.reaction)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

#[derive(Deserialize)]
pub(super) struct StoryReplyReq {
    text: String,
}

pub(super) async fn api_story_reply(
    State(state): State<Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<i64>,
    Json(req): Json<StoryReplyReq>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let reply = state
        .handle_story_reply(id, &req.text)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "reply": reply })))
}

pub(super) async fn api_working_memory(State(state): State<Arc<AppState>>) -> Json<WorkingMemorySnapshot> {
    Json(state.fabric.lock().await.project_working_memory())
}

pub(super) async fn api_atelier(
    State(state): State<Arc<AppState>>,
) -> Json<crate::core::atelier::AtelierSnapshot> {
    Json(crate::core::atelier::Atelier::snapshot(&state.db))
}

pub(super) async fn api_associative(State(state): State<Arc<AppState>>) -> Json<AssociativeSnapshot> {
    Json(AssociativeMemory::snapshot(&state.db))
}

pub(super) async fn api_fabric(
    State(state): State<Arc<AppState>>,
) -> Json<crate::core::fabric::FabricSnapshot> {
    let now = chrono::Utc::now();
    let (ins_snap, action_scores) = {
        let ins = state.insula.lock().await;
        (ins.snapshot(now), ins.score_actions())
    };
    let mut fab = state.fabric.lock().await;
    if fab.state.day_horizon.is_none() {
        let _ = fab.simulate_day_horizon(&ins_snap, &action_scores, chrono::Local::now(), now);
        fab.save(&state.db);
    }
    Json(fab.snapshot(
        Some(ins_snap.endocrine.clone()),
        ins_snap.energy,
        &ins_snap.felt_texture,
        now,
    ))
}

pub(super) async fn api_fabric_project(
    State(state): State<Arc<AppState>>,
) -> Json<crate::core::fabric::DayHorizonProjection> {
    let now = chrono::Utc::now();
    let (ins_snap, action_scores) = {
        let ins = state.insula.lock().await;
        (ins.snapshot(now), ins.score_actions())
    };
    let proj = {
        let mut fab = state.fabric.lock().await;
        let p = fab.simulate_day_horizon(&ins_snap, &action_scores, chrono::Local::now(), now);
        fab.save(&state.db);
        p
    };
    state
        .emit_activation("fabric", 0.78, 0.30, "Day horizon projected", proj.summary.clone())
        .await;
    Json(proj)
}

#[derive(Deserialize)]
pub(super) struct FabricForgetBody {
    cell_id: u64,
}

pub(super) async fn api_fabric_forget(
    State(state): State<Arc<AppState>>,
    Json(body): Json<FabricForgetBody>,
) -> Json<serde_json::Value> {
    let removed = {
        let mut fab = state.fabric.lock().await;
        let ok = fab.forget_cell(body.cell_id);
        if ok {
            fab.save(&state.db);
        }
        ok
    };
    Json(serde_json::json!({ "ok": removed, "cell_id": body.cell_id }))
}

pub(super) async fn api_soundscape(
    State(state): State<Arc<AppState>>,
) -> Json<crate::sensors::soundscape::SoundscapeState> {
    Json(state.soundscape.lock().await.state.clone())
}

#[derive(Deserialize)]
pub(super) struct SoundscapeToggleBody {
    enabled: bool,
    interval_sec: Option<u64>,
    device_index: Option<String>,
}

pub(super) async fn api_soundscape_toggle(
    State(state): State<Arc<AppState>>,
    Json(body): Json<SoundscapeToggleBody>,
) -> Json<crate::sensors::soundscape::SoundscapeState> {
    let mut ss = state.soundscape.lock().await;
    ss.set_config(body.enabled, body.interval_sec, body.device_index);
    ss.save(&state.db);
    Json(ss.state.clone())
}

pub(super) async fn api_soundscape_sample(
    State(state): State<Arc<AppState>>,
) -> Result<Json<crate::sensors::soundscape::SoundscapeSample>, (StatusCode, String)> {
    let now = chrono::Utc::now();
    let res = {
        let mut ss = state.soundscape.lock().await;
        let r = ss.sample_once(now).await;
        ss.save(&state.db);
        r
    };
    res.map(Json)
        .map_err(|e| (StatusCode::BAD_GATEWAY, e))
}

pub(super) async fn api_fabric_rem(
    State(state): State<Arc<AppState>>,
) -> Json<serde_json::Value> {
    let now = chrono::Utc::now();
    let rem_pair = {
        let mut fab = state.fabric.lock().await;
        // Allow manual REM trigger regardless of cooldown by clearing last_rem_at temporarily
        fab.state.last_rem_at = None;
        let pair = fab.quiet_rem_replay(0.85, now);
        fab.save(&state.db);
        pair
    };
    if let Some((parent_a, parent_b, bridge)) = rem_pair {
        let agent_name = crate::load_agent_identity(&state.db).name;
        let rem_prompt = format!(
            "You are {agent_name} drifting in quiet REM reflection.\n\
             Two distant memories just fired together:\n\
             1. \"{}\"\n\
             2. \"{}\"\n\n\
             Write ONE short, genuine insight or unexpected connection (max 24 words) bridging them. Plain prose only.",
            parent_a.label, parent_b.label
        );
        let insight = match crate::cortex::small_model::SmallModel::generate(
            &state.settings,
            &rem_prompt,
            "Synthesize one crisp bridge thought between these two memories.",
            12,
        )
        .await
        {
            Ok((txt, _)) if !txt.trim().is_empty() => txt.trim().to_string(),
            _ => format!("{} ↔ {}", parent_a.label, parent_b.label),
        };
        {
            let mut fab = state.fabric.lock().await;
            fab.record_rem_insight(bridge.id, &parent_a.label, &parent_b.label, &insight, now);
            fab.save(&state.db);
        }
        state
            .emit_activation("fabric", 0.85, bridge.valence as f64, "REM bridge formed", insight.clone())
            .await;
        Json(serde_json::json!({
            "ok": true,
            "cell_id": bridge.id,
            "parent_a": parent_a.label,
            "parent_b": parent_b.label,
            "insight": insight
        }))
    } else {
        Json(serde_json::json!({ "ok": false, "reason": "not enough distant cells yet" }))
    }
}

#[derive(Deserialize)]
pub(super) struct ChatSearchQuery {
    q: String,
    limit: Option<usize>,
}

pub(super) async fn api_chat_search(
    State(state): State<Arc<AppState>>,
    Query(params): Query<ChatSearchQuery>,
) -> Result<Json<Vec<crate::schemas::ChatArchiveHit>>, (StatusCode, String)> {
    let lim = params.limit.unwrap_or(8).clamp(1, 20);
    state
        .db
        .search_chat_archive(&params.q, &[], lim)
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

#[derive(Deserialize)]
pub(super) struct PlayMacMusicPayload {
    #[serde(default)]
    track_id: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    artist: Option<String>,
    #[serde(default)]
    playlist_name: Option<String>,
}

pub(super) async fn api_music_play_mac(
    State(state): State<Arc<AppState>>,
    Json(body): Json<PlayMacMusicPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let playlist = body.playlist_name.or_else(|| {
        if body.track_id.is_none() && body.title.is_none() {
            Some(crate::actuators::music::load_playlist_snapshot(&state.db).name)
        } else {
            None
        }
    });
    let detail = crate::actuators::music::play_on_mac_apple_music(
        body.track_id.as_deref(),
        body.title.as_deref(),
        body.artist.as_deref(),
        playlist.as_deref(),
    )
    .await
    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "detail": detail })))
}

pub(super) async fn api_voice_turn(
    State(state): State<Arc<AppState>>,
    Json(body): Json<VoiceTurnRequest>,
) -> Result<Json<VoiceTurnResponse>, (StatusCode, String)> {
    state
        .process_voice_turn(body)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

pub(super) async fn api_voice_speaker_rename(
    State(state): State<Arc<AppState>>,
    Json(body): Json<SpeakerRenamePayload>,
) -> Result<Json<AssociativePrototype>, (StatusCode, String)> {
    if body.key.trim().is_empty() || body.label.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "key and label are required".to_string()));
    }
    AssociativeMemory::rename_speaker_prototype(
        &state.db,
        body.key.trim(),
        body.label.trim(),
        chrono::Utc::now(),
    )
    .map(Json)
    .map_err(|e| (StatusCode::NOT_FOUND, e))
}

