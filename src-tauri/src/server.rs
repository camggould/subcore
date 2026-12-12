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

#[derive(Deserialize)]
struct PageQuery {
    before_id: Option<i64>,
    offset: Option<usize>,
    limit: Option<usize>,
    category: Option<String>,
}

#[derive(Deserialize)]
struct ChatImagePayload {
    image_base64: String,
    mime_type: Option<String>,
    caption: Option<String>,
    source: Option<String>,
}

#[derive(Deserialize)]
struct TotemRenamePayload {
    device_name: String,
    alias: String,
}

#[derive(Deserialize)]
struct TextPayload {
    text: String,
    #[serde(default)]
    source: Option<String>,
}

#[derive(Deserialize)]
struct NotePayload {
    note: String,
}

#[derive(Deserialize)]
struct FileQuery {
    path: String,
}

#[derive(Deserialize)]
struct FocusPayload {
    enabled: bool,
    reason: Option<String>,
}

#[derive(Deserialize)]
struct PushPayload {
    title: Option<String>,
    body: Option<String>,
    priority: Option<u8>,
}

#[derive(Deserialize)]
struct DeviceTokenPayload {
    device_token: String,
    environment: Option<String>,
    device_name: Option<String>,
}

#[derive(Deserialize)]
struct IosMusicStatePayload {
    is_playing: bool,
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    aux_mode: Option<String>,
}

#[derive(Deserialize)]
struct MusicTakeoverPayload {
    query: String,
    mode: Option<String>,
    note: Option<String>,
    #[serde(default)]
    require_active_listening: bool,
}

#[derive(Deserialize)]
struct PlaylistAddPayload {
    query: String,
    note: Option<String>,
}

#[derive(Deserialize)]
struct PlaylistSyncedPayload {
    track_ids: Vec<String>,
}

#[derive(Deserialize)]
struct ScreenshotPayload {
    url: String,
    viewport: Option<String>,
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
}

#[derive(Deserialize)]
struct FeedbackPayload {
    positive: bool,
}

#[derive(Deserialize)]
struct VibeCorrectPayload {
    vibe: String,
}

#[derive(Deserialize, Default)]
struct ForagePayload {
    topic: Option<String>,
    mode: Option<String>,
}

#[derive(Deserialize)]
struct SandboxRunPayload {
    lang: String,
    filename: String,
    code: String,
}

#[derive(Deserialize)]
struct SandboxExecPayload {
    command: String,
}

#[derive(Deserialize)]
struct WizPayload {
    brightness: i64,
    colortemp: i64,
    reason: Option<String>,
}

#[derive(Deserialize)]
struct TotemActionPayload {
    action: String,
    target: String,
    setting: Option<String>,
    value: Option<String>,
    reason: Option<String>,
}

fn resolve_ios_ingest_token(state: &AppState) -> (Option<String>, &'static str) {
    if let Ok(Some(saved)) = state.db.get_kv("ios_ingest_token_override") {
        let trimmed = saved.trim().to_string();
        if !trimmed.is_empty() {
            return (Some(trimmed), "app");
        }
    }
    if let Some(env_tok) = state.settings.ios_ingest_token.as_ref() {
        let trimmed = env_tok.trim().to_string();
        if !trimmed.is_empty() {
            return (Some(trimmed), "env");
        }
    }
    (None, "none")
}

#[derive(Deserialize)]
struct IosTokenUpdatePayload {
    token: Option<String>,
    generate: Option<bool>,
}

async fn api_get_ios_ingest_settings(
    State(state): State<Arc<AppState>>,
) -> Json<serde_json::Value> {
    let (tok, source) = resolve_ios_ingest_token(&state);
    Json(serde_json::json!({
        "configured": tok.is_some(),
        "token": tok.unwrap_or_default(),
        "source": source,
    }))
}

async fn api_set_ios_ingest_settings(
    State(state): State<Arc<AppState>>,
    Json(body): Json<IosTokenUpdatePayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let next_token = if body.generate.unwrap_or(false) {
        let now = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0) as u64;
        let pid = std::process::id() as u64;
        let mix = now.wrapping_mul(6364136223846793005).wrapping_add(pid ^ 0x9e3779b97f4a7c15);
        format!("subcore_{:016x}{:08x}", mix, (now >> 16) as u32)
    } else {
        body.token.unwrap_or_default().trim().to_string()
    };
    state
        .db
        .set_kv("ios_ingest_token_override", &next_token)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let (tok, source) = resolve_ios_ingest_token(&state);
    Ok(Json(serde_json::json!({
        "configured": tok.is_some(),
        "token": tok.unwrap_or_default(),
        "source": source,
    })))
}

fn verify_ios_ingest_auth(headers: &HeaderMap, expected: Option<&str>) -> Result<(), (StatusCode, String)> {
    let Some(secret) = expected else {
        return Ok(());
    };
    let bearer = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(str::trim);
    let custom = headers
        .get("x-subcore-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim);
    if bearer == Some(secret) || custom == Some(secret) {
        Ok(())
    } else {
        Err((StatusCode::UNAUTHORIZED, "Invalid or missing IOS_INGEST_TOKEN".to_string()))
    }
}

async fn api_snapshot(
    State(state): State<Arc<AppState>>,
) -> Result<Json<crate::schemas::LiveSnapshot>, (StatusCode, String)> {
    state
        .build_snapshot()
        .await
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

async fn api_message(
    State(state): State<Arc<AppState>>,
    Json(body): Json<TextPayload>,
) -> Result<Json<crate::ChatReply>, (StatusCode, String)> {
    let text = body.text;
    let from_ios = body
        .source
        .as_deref()
        .map(|s| s.eq_ignore_ascii_case("ios"))
        .unwrap_or(false);
    let state_bg = Arc::clone(&state);

    // Spawn onto the Tokio runtime so leaving/locking the iPhone app (which drops the HTTP
    // socket) NEVER cancels LLM generation or drops the reply.
    let handle = tokio::spawn(async move {
        let res = state_bg.process_user_message(&text, None).await;
        if let Ok(ref reply) = res {
            if from_ios && !reply.silent_closure {
                let raw_preview = if !reply.bubbles.is_empty() {
                    reply.bubbles.join("\n")
                } else {
                    reply.text.clone()
                };
                let preview = raw_preview.trim();
                if !preview.is_empty() {
                    let clipped: String = if preview.chars().count() > 220 {
                        format!("{}…", preview.chars().take(219).collect::<String>())
                    } else {
                        preview.to_string()
                    };
                    let agent_name = crate::load_agent_identity(&state_bg.db).name;
                    let _ = try_send_apns_push_with_kind(
                        &state_bg.settings,
                        &state_bg.db,
                        &agent_name,
                        &clipped,
                        Some("chat_reply"),
                    )
                    .await;
                }
            }
        }
        res
    });

    match handle.await {
        Ok(res) => res.map(Json).map_err(|e| (StatusCode::BAD_REQUEST, e)),
        Err(join_err) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Message task panicked: {join_err}"),
        )),
    }
}

async fn api_sync(
    State(state): State<Arc<AppState>>,
) -> Result<Json<crate::schemas::LiveSnapshot>, (StatusCode, String)> {
    state.run_sensor_tick(true).await;
    state
        .build_snapshot()
        .await
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

async fn api_plasticity(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let locked = state.plasticity_gate.toggle();
    state.current_state.lock().await.plasticity_locked = locked;
    Json(serde_json::json!({ "locked": locked }))
}

async fn api_dream(
    State(state): State<Arc<AppState>>,
) -> Result<Json<crate::cortex::sleep_cycle::SleepCycleSummary>, (StatusCode, String)> {
    let cur = state.current_state.lock().await.clone();
    let res = run_sleep_cycle(&state.settings, &state.db, &cur)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    // Sleep consolidation genuinely restores Mote's finite metabolic energy!
    {
        let mut ins = state.insula.lock().await;
        ins.restore_energy(0.35);
        if let Ok(json) = serde_json::to_string(&ins.state) {
            let _ = state.db.set_kv("insula_state_v1", &json);
        }
    }
    Ok(Json(res))
}

async fn api_note(
    State(state): State<Arc<AppState>>,
    Json(body): Json<NotePayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    state
        .log_user_note(&body.note)
        .await
        .map(|msg| Json(serde_json::json!({ "message": msg })))
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

async fn api_file(
    Query(q): Query<FileQuery>,
) -> Result<Json<crate::WorkspaceFileContent>, (StatusCode, String)> {
    read_workspace_file_inner(&q.path)
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

async fn api_list_checkins(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<crate::schemas::ScheduledCheckin>>, (StatusCode, String)> {
    state
        .db
        .list_checkins()
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

async fn api_upsert_checkin(
    State(state): State<Arc<AppState>>,
    Json(item): Json<crate::schemas::ScheduledCheckin>,
) -> Result<Json<crate::schemas::ScheduledCheckin>, (StatusCode, String)> {
    state
        .db
        .upsert_checkin(&item)
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

async fn api_delete_checkin(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
) -> Result<StatusCode, (StatusCode, String)> {
    state
        .db
        .delete_checkin(id)
        .map(|_| StatusCode::NO_CONTENT)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

async fn api_ingest_ios(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<IosSignalPayload>,
) -> Result<Json<IosIngestResponse>, (StatusCode, String)> {
    let (expected_tok, _) = resolve_ios_ingest_token(&state);
    verify_ios_ingest_auth(&headers, expected_tok.as_deref())?;
    state
        .ingest_ios_signal(payload)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

async fn api_register_ios_device_token(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<DeviceTokenPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (expected_tok, _) = resolve_ios_ingest_token(&state);
    verify_ios_ingest_auth(&headers, expected_tok.as_deref())?;
    let devices = register_apns_device(
        &state.db,
        &payload.device_token,
        payload.environment.as_deref(),
        payload.device_name.as_deref(),
    )
    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::json!({
        "registered": true,
        "apns_configured": is_apns_configured(&state.settings),
        "device_count": devices.len(),
        "environment": devices.first().map(|d| d.environment.as_str()).unwrap_or("sandbox"),
    })))
}

async fn api_ios_push_status(
    State(state): State<Arc<AppState>>,
) -> Json<serde_json::Value> {
    let devices = load_apns_devices(&state.db);
    let apns_configured = is_apns_configured(&state.settings);
    let mode = if apns_configured && !devices.is_empty() {
        "apns"
    } else if state.settings.ntfy_topic_url.is_some() {
        "ntfy"
    } else {
        "unconfigured"
    };
    Json(serde_json::json!({
        "mode": mode,
        "apns_configured": apns_configured,
        "registered_devices": devices.len(),
        "environment": devices.first().map(|d| d.environment.as_str()),
        "ntfy_fallback": state.settings.ntfy_topic_url.is_some(),
    }))
}

async fn api_ios_music_state(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<IosMusicStatePayload>,
) -> Result<Json<crate::schemas::NowPlayingState>, (StatusCode, String)> {
    let (expected_tok, _) = resolve_ios_ingest_token(&state);
    verify_ios_ingest_auth(&headers, expected_tok.as_deref())?;
    let prev = load_now_playing(&state.db);
    let aux_mode = payload
        .aux_mode
        .or_else(|| prev.as_ref().and_then(|p| p.aux_mode.clone()));
    // Never let an idle/paused iPhone poll overwrite an actively playing Mac Apple Music track!
    if !payload.is_playing {
        if let Some(mut mac_np) = read_mac_apple_music().await {
            mac_np.aux_mode = aux_mode;
            let _ = save_now_playing(&state.db, &mac_np);
            return Ok(Json(mac_np));
        }
    }
    let record = crate::schemas::NowPlayingState {
        is_playing: payload.is_playing,
        title: payload.title.filter(|s| !s.trim().is_empty()),
        artist: payload.artist.filter(|s| !s.trim().is_empty()),
        album: payload.album.filter(|s| !s.trim().is_empty()),
        source: "ios".to_string(),
        aux_mode,
        updated_at: chrono::Utc::now(),
    };
    save_now_playing(&state.db, &record)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    // Song change is a live sensory signal for the brain!
    state.on_music_state_updated(prev.as_ref(), &record).await;
    Ok(Json(record))
}

async fn api_playlist_get(
    State(state): State<Arc<AppState>>,
) -> Json<crate::schemas::AgentPlaylistSnapshot> {
    Json(load_playlist_snapshot(&state.db))
}

async fn api_playlist_add(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<PlaylistAddPayload>,
) -> Result<Json<crate::schemas::AgentPlaylistTrack>, (StatusCode, String)> {
    add_track_to_agent_playlist(&state.settings, &state.db, &payload.query, payload.note.as_deref())
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

async fn api_playlist_mark_synced(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<PlaylistSyncedPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (expected_tok, _) = resolve_ios_ingest_token(&state);
    verify_ios_ingest_auth(&headers, expected_tok.as_deref())?;
    let updated = state
        .db
        .mark_playlist_tracks_synced(&payload.track_ids)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "marked_synced": updated })))
}

#[derive(Debug, Deserialize)]
struct TogglePayload {
    enabled: bool,
    device_index: Option<String>,
    #[serde(default)]
    allow_llm_glances: Option<bool>,
    #[serde(default)]
    interval_sec: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct BskyPostPayload {
    text: String,
}

async fn api_bluesky_status(
    State(state): State<Arc<AppState>>,
) -> Json<crate::actuators::bluesky::BskySnapshot> {
    Json(crate::actuators::bluesky::BlueskyClient::snapshot(
        &state.settings,
        &state.db,
    ))
}

async fn api_bluesky_pulse(
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    state
        .run_bluesky_world_pulse()
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

#[derive(Debug, Deserialize)]
struct BskyProfilePayload {
    name: Option<String>,
    bio: Option<String>,
    avatar: Option<String>,
    banner: Option<String>,
}

async fn api_bluesky_profile(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<BskyProfilePayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let avatar_resolved = match payload.avatar.as_deref() {
        Some("current") | Some("self") | Some("pfp") => {
            crate::load_agent_identity(&state.db).avatar_url
        }
        other => other.map(|s| s.to_string()),
    };
    let mut client = state.bluesky.lock().await;
    client
        .update_profile(
            &state.settings,
            payload.name.as_deref(),
            payload.bio.as_deref(),
            avatar_resolved.as_deref(),
            payload.banner.as_deref(),
        )
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

#[derive(Debug, Deserialize, Default)]
struct BskyScrollPayload {
    topic: Option<String>,
}

async fn api_bluesky_scroll(
    State(state): State<Arc<AppState>>,
    body: Option<Json<BskyScrollPayload>>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let topic = body.and_then(|Json(p)| p.topic);
    state
        .run_bluesky_scroll_session(topic.as_deref())
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

async fn api_bluesky_post(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<BskyPostPayload>,
) -> Result<Json<crate::actuators::bluesky::BskyPublishedPost>, (StatusCode, String)> {
    let mut client = state.bluesky.lock().await;
    client
        .create_post(&state.settings, &state.db, &payload.text, None, None)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

async fn api_autonomic_status(
    State(state): State<Arc<AppState>>,
) -> Json<crate::core::autonomic::AutonomicSnapshot> {
    let snap = state.autonomic.lock().await.snapshot(None);
    Json(snap)
}

async fn api_autonomic_toggle(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<TogglePayload>,
) -> Json<crate::core::autonomic::AutonomicSnapshot> {
    let mut auto = state.autonomic.lock().await;
    auto.set_enabled(payload.enabled, &state.db);
    Json(auto.snapshot(None))
}

async fn api_vision_status(
    State(state): State<Arc<AppState>>,
) -> Json<crate::sensors::vision::VisionState> {
    let st = state.vision.lock().await.state.clone();
    Json(st)
}

async fn api_vision_toggle(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<TogglePayload>,
) -> Json<crate::sensors::vision::VisionState> {
    let frame_path = crate::vision_latest_frame_path(&state.settings);
    let mut vis = state.vision.lock().await;
    vis.set_config(
        payload.enabled,
        payload.device_index,
        payload.allow_llm_glances,
        payload.interval_sec,
        Some(&frame_path),
        &state.db,
    );
    Json(vis.state.clone())
}

async fn api_vision_glance(
    State(state): State<Arc<AppState>>,
) -> Result<Json<crate::sensors::vision::VisionGlance>, (StatusCode, String)> {
    let frame_path = crate::vision_latest_frame_path(&state.settings);
    let mut vis = state.vision.lock().await;
    vis.glance_once(&state.db, Some(&frame_path))
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

async fn api_vision_cameras() -> Json<Vec<crate::sensors::vision::CameraDeviceInfo>> {
    Json(crate::sensors::vision::AmbientVision::list_available_cameras().await)
}

#[derive(Debug, Deserialize, Default)]
struct ScreenTimeQuery {
    range: Option<String>,
}

async fn api_screen_time(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ScreenTimeQuery>,
) -> Result<Json<crate::schemas::ScreenTimeSnapshot>, (StatusCode, String)> {
    let range = query.range.as_deref().unwrap_or("today");
    state
        .db
        .compute_screen_time(range)
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

async fn api_insula(State(state): State<Arc<AppState>>) -> Json<crate::schemas::InsulaSnapshot> {
    let snap = state.insula.lock().await.snapshot(chrono::Utc::now());
    Json(snap)
}

async fn api_substrate(
    State(state): State<Arc<AppState>>,
) -> Json<crate::core::substrate::SubstrateSnapshot> {
    let now = chrono::Utc::now();
    let (active_capacities, overall_stamina, policy_arms, policy_updates) = {
        let ins = state.insula.lock().await;
        let arms: std::collections::BTreeMap<String, f64> =
            ins.score_actions().into_iter().collect();
        (
            ins.state.muscle_strengths.clone(),
            ins.stamina(),
            arms,
            ins.state.policy_updates,
        )
    };
    let (arousal_potential, arousal_threshold) = {
        let lc = state.locus_coeruleus.lock().await;
        (lc.state.arousal, lc.state.spike_threshold)
    };
    let basal_ganglia_decisions = state.basal_ganglia.lock().await.state.decisions_total;
    let manifold_engrams = crate::core::associative::AssociativeMemory::snapshot(&state.db).total_engrams;
    let manifold_memory_traces = state.db.list_memory_traces(2000).unwrap_or_default().len();
    let _ = now;
    Json(crate::core::substrate::SubstrateSnapshot {
        active_capacities,
        overall_stamina,
        policy_arms,
        policy_updates,
        arousal_potential,
        arousal_threshold,
        basal_ganglia_decisions,
        manifold_engrams,
        manifold_memory_traces,
        doctrine: "PRINCIPLES.md: 3 unified general substrates (dynamics, policy, manifold) — emerge rather than hardwire".to_string(),
    })
}

async fn api_dmn(State(state): State<Arc<AppState>>) -> Json<crate::schemas::DmnSnapshot> {
    let snap = state.dmn.lock().await.snapshot(&state.db);
    Json(snap)
}

async fn api_dmn_wander(
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (decision, snapshot) = state
        .trigger_dmn_wander()
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({
        "decision": decision,
        "dmn": snapshot,
    })))
}

async fn api_memory_vitality(
    State(state): State<Arc<AppState>>,
) -> Json<crate::schemas::MemoryVitalitySnapshot> {
    Json(crate::core::amygdala::Amygdala::vitality_snapshot(&state.db))
}

async fn api_self_model(
    State(state): State<Arc<AppState>>,
) -> Json<crate::core::self_model::HarnessSelfModel> {
    let live_music = match crate::actuators::music::load_now_playing(&state.db) {
        Some(np) if crate::actuators::music::is_actively_listening(&np) => Some(np),
        existing => crate::actuators::music::read_mac_apple_music()
            .await
            .or(existing),
    };
    let totem = if !state.settings.mock_hardware {
        tokio::time::timeout(
            std::time::Duration::from_millis(650),
            crate::actuators::totem::read_totem_snapshot(&state.settings),
        )
        .await
        .ok()
    } else {
        None
    };
    Json(
        state
            .build_self_model(live_music.as_ref(), totem.as_ref())
            .await,
    )
}

async fn api_sandbox_screenshot(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<ScreenshotPayload>,
) -> Result<Json<Vec<crate::core::sandbox::CapturedScreenshot>>, (StatusCode, String)> {
    crate::core::sandbox::capture_webpage_screenshot(
        &state.settings.gallery_dir,
        &payload.url,
        payload.viewport.as_deref().unwrap_or("both"),
    )
    .await
    .map(Json)
    .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

async fn api_music_now_playing(
    State(state): State<Arc<AppState>>,
) -> Json<serde_json::Value> {
    let np = resolve_live_now_playing(&state.db).await;
    Json(serde_json::json!({
        "now_playing": np,
        "actively_listening": np.as_ref().is_some_and(is_actively_listening),
    }))
}

async fn api_actuator_music(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<MusicTakeoverPayload>,
) -> Json<crate::actuators::music::MusicTakeoverResult> {
    let mode = payload.mode.as_deref().unwrap_or("queue_next");
    let res = dispatch_music_takeover(
        &state.settings,
        &state.db,
        &payload.query,
        mode,
        payload.note.as_deref(),
        payload.require_active_listening,
    )
    .await;
    Json(res)
}

async fn api_ios_music_poll(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let res = try_send_apns_silent_music_poll(&state.settings, &state.db).await;
    Json(serde_json::json!({
        "status": res.as_ref().map(|r| r.status.as_str()).unwrap_or("skipped"),
        "detail": res.as_ref().map(|r| r.detail.as_str()).unwrap_or("No iPhone APNs device registered"),
    }))
}

async fn api_list_actuators(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<ActuatorActionLog>>, (StatusCode, String)> {
    state
        .db
        .get_recent_actuator_actions(20)
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

async fn api_actuator_focus(
    State(state): State<Arc<AppState>>,
    Json(body): Json<FocusPayload>,
) -> Json<ActuatorActionLog> {
    let log = MotorCortex::execute(
        ActuatorRequest::FocusMode {
            enabled: body.enabled,
            reason: body.reason.unwrap_or_else(|| "API trigger".to_string()),
        },
        &state.settings,
        &state.db,
    )
    .await;
    Json(log)
}

async fn api_actuator_push(
    State(state): State<Arc<AppState>>,
    Json(body): Json<PushPayload>,
) -> Json<ActuatorActionLog> {
    let log = MotorCortex::execute(
        ActuatorRequest::PushNotify {
            title: body.title.unwrap_or_else(|| "Subcore Test Push".to_string()),
            body: body
                .body
                .unwrap_or_else(|| "Your Mac Hub is connected to your iPhone.".to_string()),
            priority: body.priority.unwrap_or(3),
            tags: vec!["brain".to_string()],
            reason: "API test".to_string(),
        },
        &state.settings,
        &state.db,
    )
    .await;
    Json(log)
}

async fn api_actuator_wiz(
    State(state): State<Arc<AppState>>,
    Json(body): Json<WizPayload>,
) -> Json<ActuatorActionLog> {
    let log = MotorCortex::execute(
        ActuatorRequest::WizScene {
            brightness: body.brightness,
            colortemp: body.colortemp,
            reason: body.reason.unwrap_or_else(|| "API trigger".to_string()),
        },
        &state.settings,
        &state.db,
    )
    .await;
    Json(log)
}

async fn api_actuator_totem_status(State(state): State<Arc<AppState>>) -> Json<TotemHubSnapshot> {
    let mut snap = read_totem_snapshot(&state.settings).await;
    crate::actuators::totem::apply_totem_aliases(&mut snap, &state.db);
    Json(snap)
}

async fn api_actuator_totem_rename(
    State(state): State<Arc<AppState>>,
    Json(body): Json<TotemRenamePayload>,
) -> Result<Json<TotemHubSnapshot>, (StatusCode, String)> {
    crate::actuators::totem::save_totem_alias(&state.db, &body.device_name, &body.alias)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let mut snap = read_totem_snapshot(&state.settings).await;
    crate::actuators::totem::apply_totem_aliases(&mut snap, &state.db);
    Ok(Json(snap))
}

async fn api_chat_messages_page(
    State(state): State<Arc<AppState>>,
    Query(q): Query<PageQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let limit = q.limit.unwrap_or(40).clamp(1, 100);
    let (messages, has_more) = state
        .db
        .get_messages_before(q.before_id, limit)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({
        "messages": messages,
        "has_more": has_more,
    })))
}

async fn api_monologue_page(
    State(state): State<Arc<AppState>>,
    Query(q): Query<PageQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let limit = q.limit.unwrap_or(5).clamp(1, 50);
    let (entries, has_more) = state
        .db
        .get_monologue_before(q.before_id, limit)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({
        "entries": entries,
        "has_more": has_more,
    })))
}

async fn api_actions_page(
    State(state): State<Arc<AppState>>,
    Query(q): Query<PageQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let limit = q.limit.unwrap_or(5).clamp(1, 50);
    let (actions, has_more) = state
        .db
        .get_actuator_actions_before(q.before_id, limit)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({
        "actions": actions,
        "has_more": has_more,
    })))
}

async fn api_experiences_page(
    State(state): State<Arc<AppState>>,
    Query(q): Query<PageQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let limit = q.limit.unwrap_or(10).clamp(1, 50);
    let offset = q.offset.unwrap_or(0);
    let (items, has_more) = state
        .db
        .get_experiences_page(q.category.as_deref(), offset, limit)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({
        "items": items,
        "has_more": has_more,
    })))
}

async fn api_chat_image(
    State(state): State<Arc<AppState>>,
    Json(body): Json<ChatImagePayload>,
) -> Result<Json<crate::ChatReply>, (StatusCode, String)> {
    use base64::Engine as _;
    let raw_b64 = body
        .image_base64
        .split(',')
        .last()
        .unwrap_or(&body.image_base64)
        .trim();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(raw_b64)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("Invalid base64 image: {e}")))?;
    if bytes.is_empty() || bytes.len() > 12 * 1024 * 1024 {
        return Err((StatusCode::BAD_REQUEST, "Image must be between 1B and 12MB".to_string()));
    }
    let ext = match body.mime_type.as_deref().unwrap_or("image/jpeg").to_ascii_lowercase().as_str() {
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => "jpg",
    };
    let _ = std::fs::create_dir_all(&state.settings.gallery_dir);
    let fname = format!("chat-{}.{ext}", chrono::Utc::now().timestamp_millis());
    let dest = state.settings.gallery_dir.join(&fname);
    std::fs::write(&dest, &bytes).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let caption = body.caption.unwrap_or_default().trim().to_string();
    let combined = if caption.is_empty() {
        format!("[[image:/gallery/{fname}]]")
    } else {
        format!("[[image:/gallery/{fname}]]\n{caption}")
    };

    let from_ios = body
        .source
        .as_deref()
        .map(|s| s.eq_ignore_ascii_case("ios"))
        .unwrap_or(false);
    let state_bg = Arc::clone(&state);
    let handle = tokio::spawn(async move {
        let res = state_bg.process_user_message(&combined, None).await;
        if let Ok(ref reply) = res {
            if from_ios && !reply.silent_closure {
                let raw_preview = if !reply.bubbles.is_empty() {
                    reply.bubbles.join("\n")
                } else {
                    reply.text.clone()
                };
                let preview = raw_preview.trim();
                if !preview.is_empty() {
                    let clipped: String = if preview.chars().count() > 220 {
                        format!("{}…", preview.chars().take(219).collect::<String>())
                    } else {
                        preview.to_string()
                    };
                    let agent_name = crate::load_agent_identity(&state_bg.db).name;
                    let _ = try_send_apns_push_with_kind(
                        &state_bg.settings,
                        &state_bg.db,
                        &agent_name,
                        &clipped,
                        Some("chat_reply"),
                    )
                    .await;
                }
            }
        }
        res
    });

    handle
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Image chat join error: {e}")))?
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

async fn api_actuator_totem_exec(
    State(state): State<Arc<AppState>>,
    Json(body): Json<TotemActionPayload>,
) -> Json<ActuatorActionLog> {
    let log = MotorCortex::execute(
        ActuatorRequest::TotemAction {
            action: body.action,
            target: body.target,
            setting: body.setting,
            value: body.value,
            reason: body.reason.unwrap_or_else(|| "API trigger".to_string()),
        },
        &state.settings,
        &state.db,
    )
    .await;
    Json(log)
}

async fn api_energy(
    State(state): State<Arc<AppState>>,
) -> Result<Json<EnergySummary>, (StatusCode, String)> {
    let batt = *state.last_battery_watts.lock().await;
    state
        .db
        .summarize_energy_24h(batt)
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

async fn api_memory_search(
    State(state): State<Arc<AppState>>,
    Query(q): Query<SearchQuery>,
) -> Result<Json<Vec<FtsHit>>, (StatusCode, String)> {
    state
        .db
        .search_past_experience(&q.q, 10)
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

async fn api_memory_topics(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<MemoryTopic>>, (StatusCode, String)> {
    state
        .db
        .list_memory_topics()
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

async fn api_memory_skills(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<CompiledSkill>>, (StatusCode, String)> {
    state
        .db
        .list_skills()
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

async fn api_feedback(
    State(state): State<Arc<AppState>>,
    Json(body): Json<FeedbackPayload>,
) -> Result<Json<BasalGangliaSnapshot>, (StatusCode, String)> {
    state
        .record_user_feedback(body.positive)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

async fn api_vibe_correct(
    State(state): State<Arc<AppState>>,
    Json(body): Json<VibeCorrectPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    state
        .correct_vibe(&body.vibe)
        .await
        .map(|(msg, snap)| Json(serde_json::json!({ "message": msg, "snapshot": snap })))
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

async fn api_curiosity(State(state): State<Arc<AppState>>) -> Json<CuriositySnapshot> {
    Json(state.curiosity.lock().await.snapshot(
        &state.db,
        &state.settings.inner_notebook_path,
        &state.settings.sandbox_dir,
    ))
}

async fn api_curiosity_forage(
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

async fn api_sandbox_list(State(state): State<Arc<AppState>>) -> Json<Vec<SandboxArtifact>> {
    Json(list_sandbox_artifacts(&state.settings.sandbox_dir, 20))
}

async fn api_sandbox_status(State(state): State<Arc<AppState>>) -> Json<SandboxStatus> {
    Json(get_sandbox_status(&state.settings.sandbox_dir).await)
}

async fn api_sandbox_run(
    State(state): State<Arc<AppState>>,
    Json(body): Json<SandboxRunPayload>,
) -> Result<Json<SandboxRunResult>, (StatusCode, String)> {
    run_sandbox_script(
        &state.settings.sandbox_dir,
        &body.lang,
        &body.filename,
        &body.code,
    )
    .await
    .map(Json)
    .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

async fn api_sandbox_exec(
    State(state): State<Arc<AppState>>,
    Json(body): Json<SandboxExecPayload>,
) -> Result<Json<SandboxRunResult>, (StatusCode, String)> {
    exec_in_sandbox(&state.settings.sandbox_dir, &body.command, "exec", "sh", 45)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

fn resolve_registered_sandbox(
    state: &AppState,
    id: &str,
) -> Option<(crate::config::SandboxAppConfig, std::path::PathBuf)> {
    let slug = crate::config::sanitize_sandbox_slug(id);
    let eff = state.settings.effective();
    let cfg = eff.sandboxes.into_iter().find(|s| s.id == slug)?;
    let dir = cfg.resolve_dir(&state.settings.sandbox_dir);
    Some((cfg, dir))
}

fn sandbox_telemetry_kv_key(id: &str) -> String {
    format!("sandbox_telemetry_{}_v1", crate::config::sanitize_sandbox_slug(id))
}

/// Pure-Rust live physical sensor feed usable by ANY registered interactive sandbox (~0 ms, 0 tokens).
async fn api_sandbox_sensors(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    use chrono::Timelike;
    let now_local = chrono::Local::now();
    let hour = now_local.hour() as f64 + (now_local.minute() as f64 / 60.0);

    let (ambient_light, ambient_motion) = {
        let vis = state.vision.lock().await;
        let luma = vis.state.last_luma.unwrap_or_else(|| {
            // Smooth circadian daylight fallback when camera sensor is resting
            let rad = std::f64::consts::PI * ((hour - 6.0) / 12.0);
            (0.15 + 0.70 * rad.sin().max(0.0)).clamp(0.05, 0.95)
        });
        let motion = vis.state.last_motion.unwrap_or(0.0);
        (luma.clamp(0.0, 1.0), motion.clamp(0.0, 1.0))
    };

    let (sound_energy, sound_low, sound_high) = {
        let ss = state.soundscape.lock().await;
        (
            ss.state.energy_norm.clamp(0.0, 1.0),
            ss.state.band_low.clamp(0.0, 1.0),
            ss.state.band_high.clamp(0.0, 1.0),
        )
    };

    let music_playing = load_now_playing(&state.db)
        .as_ref()
        .map(is_actively_listening)
        .unwrap_or(false);

    Json(serde_json::json!({
        "hour": hour,
        "ambient_light": ambient_light,
        "ambient_motion": ambient_motion,
        "sound_energy": if music_playing { sound_energy.max(0.35) } else { sound_energy },
        "sound_low": sound_low,
        "sound_high": sound_high,
        "music_playing": music_playing,
        "updated_at": chrono::Utc::now().to_rfc3339(),
    }))
}

/// List all user-registered interactive sandboxes with live disk/apps/bench/telemetry status.
async fn api_sandboxes_list(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let eff = state.settings.effective();
    let mut live_ports: Vec<u16> = Vec::new();
    for port in 9000u16..=9009u16 {
        let addr = format!("127.0.0.1:{port}");
        if tokio::time::timeout(
            Duration::from_millis(35),
            tokio::net::TcpStream::connect(&addr),
        )
        .await
        .is_ok_and(|r| r.is_ok())
        {
            live_ports.push(port);
        }
    }

    let items: Vec<serde_json::Value> = eff
        .sandboxes
        .iter()
        .map(|sb| {
            let dir = sb.resolve_dir(&state.settings.sandbox_dir);
            let installed = dir.is_dir()
                && (dir.join("index.html").is_file()
                    || sb.entry_url.starts_with("/sandbox-api/")
                    || sb.entry_url.starts_with("http://")
                    || sb.entry_url.starts_with("https://"));
            let last_bench: Option<serde_json::Value> =
                std::fs::read_to_string(dir.join("last_bench.json"))
                    .ok()
                    .and_then(|s| serde_json::from_str(&s).ok());
            let telemetry: Option<serde_json::Value> = state
                .db
                .get_kv(&sandbox_telemetry_kv_key(&sb.id))
                .ok()
                .flatten()
                .and_then(|s| serde_json::from_str(&s).ok());

            let mut apps: Vec<serde_json::Value> = Vec::new();
            let mut seen_urls: std::collections::HashSet<String> = std::collections::HashSet::new();
            if !sb.entry_url.trim().is_empty() {
                seen_urls.insert(sb.entry_url.clone());
                apps.push(serde_json::json!({
                    "label": "Main App",
                    "url": sb.entry_url,
                    "kind": "primary",
                }));
            }
            let mut file_count: usize = 0;
            let mut newest_mtime: Option<std::time::SystemTime> = None;
            if let Ok(entries) = std::fs::read_dir(&dir) {
                let mut extra_html: Vec<(String, String)> = Vec::new();
                for entry in entries.flatten() {
                    let path = entry.path();
                    if let Ok(meta) = entry.metadata() {
                        if meta.is_file() {
                            file_count += 1;
                            if let Ok(mt) = meta.modified() {
                                if newest_mtime.is_none_or(|cur| mt > cur) {
                                    newest_mtime = Some(mt);
                                }
                            }
                            if let Some(fname) = path.file_name().and_then(|n| n.to_str()) {
                                if fname.ends_with(".html") {
                                    let url = format!("/sandbox/{}/{fname}", sb.dir);
                                    if !seen_urls.contains(&url) {
                                        let label = fname
                                            .trim_end_matches(".html")
                                            .replace(['-', '_'], " ");
                                        extra_html.push((label, url));
                                    }
                                }
                            }
                        }
                    }
                }
                extra_html.sort_by(|a, b| a.0.cmp(&b.0));
                for (label, url) in extra_html {
                    seen_urls.insert(url.clone());
                    apps.push(serde_json::json!({
                        "label": label,
                        "url": url,
                        "kind": "page",
                    }));
                }
            }
            let last_modified: Option<String> = newest_mtime.map(|mt| {
                let dt: chrono::DateTime<chrono::Utc> = mt.into();
                dt.to_rfc3339()
            });

            serde_json::json!({
                "id": sb.id,
                "name": sb.name,
                "description": sb.description,
                "repo": sb.repo,
                "dir": sb.dir,
                "entry_url": sb.entry_url,
                "bench_cmd": sb.bench_cmd,
                "tick_cmd": sb.tick_cmd,
                "instructions": sb.instructions,
                "shared_path": sb.shared_path,
                "installed": installed,
                "file_count": file_count,
                "last_modified": last_modified,
                "apps": apps,
                "last_bench": last_bench,
                "telemetry": telemetry,
            })
        })
        .collect();
    Json(serde_json::json!({
        "sandboxes": items,
        "live_ports": live_ports,
    }))
}

/// Register or update a sandbox app in `data/subcore.config.json`.
async fn api_sandboxes_upsert(
    State(state): State<Arc<AppState>>,
    Json(body): Json<crate::config::SandboxAppConfig>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let saved = crate::config::upsert_sandbox_config(
        &state.settings.config_path,
        &state.settings.sandbox_dir,
        body,
    )
    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "sandbox": saved })))
}

/// Unregister a sandbox from `data/subcore.config.json` (files on disk are preserved).
async fn api_sandboxes_delete(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let removed = crate::config::remove_sandbox_config(&state.settings.config_path, &id)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "removed": removed })))
}

#[derive(Deserialize)]
struct SandboxStatePostPayload {
    state: serde_json::Value,
    #[serde(default)]
    telemetry: Option<serde_json::Value>,
}

async fn read_sandbox_state_json(
    state: &AppState,
    id: &str,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (cfg, dir) = resolve_registered_sandbox(state, id).ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            format!("sandbox '{id}' is not registered in config"),
        )
    })?;
    let state_val: Option<serde_json::Value> = std::fs::read_to_string(dir.join("state.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok());
    let last_bench: Option<serde_json::Value> =
        std::fs::read_to_string(dir.join("last_bench.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok());
    let telemetry: Option<serde_json::Value> = state
        .db
        .get_kv(&sandbox_telemetry_kv_key(&cfg.id))
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok());

    Ok(Json(serde_json::json!({
        "id": cfg.id,
        "name": cfg.name,
        "repo": cfg.repo,
        "url": cfg.entry_url,
        "installed": dir.is_dir(),
        "state": state_val,
        "telemetry": telemetry,
        "last_bench": last_bench,
    })))
}

async fn write_sandbox_state_json(
    state: &AppState,
    id: &str,
    body: SandboxStatePostPayload,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (cfg, dir) = resolve_registered_sandbox(state, id).ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            format!("sandbox '{id}' is not registered in config"),
        )
    })?;
    let _ = ensure_dir(&dir);
    let serialized = serde_json::to_string(&body.state)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("invalid state json: {e}")))?;
    if serialized.len() > 512 * 1024 {
        return Err((
            StatusCode::PAYLOAD_TOO_LARGE,
            "sandbox state exceeds 512 KB cap".to_string(),
        ));
    }
    let tmp = dir.join("state.json.tmp");
    let dst = dir.join("state.json");
    std::fs::write(&tmp, serialized.as_bytes())
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    std::fs::rename(&tmp, &dst)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    if let Some(ref tel) = body.telemetry {
        if let Ok(tel_json) = serde_json::to_string(tel) {
            let _ = state.db.set_kv(&sandbox_telemetry_kv_key(&cfg.id), &tel_json);
        }
    }
    Ok(Json(serde_json::json!({ "ok": true, "bytes": serialized.len() })))
}

async fn run_sandbox_bench_cmd(
    state: &AppState,
    id: &str,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (cfg, dir) = resolve_registered_sandbox(state, id).ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            format!("sandbox '{id}' is not registered in config"),
        )
    })?;
    let bench_cmd = cfg.bench_cmd.as_deref().map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            format!("sandbox '{}' has no bench_cmd configured", cfg.id),
        )
    })?;
    if !dir.is_dir() {
        return Err((
            StatusCode::NOT_FOUND,
            format!("sandbox directory {} not found", dir.display()),
        ));
    }
    let mut cmd = tokio::process::Command::new("sh");
    cmd.arg("-lc").arg(bench_cmd).current_dir(&dir).kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(20), cmd.output())
        .await
        .map_err(|_| (StatusCode::GATEWAY_TIMEOUT, format!("bench command timed out: {bench_cmd}")))?
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("failed running bench command: {e}")))?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    let parsed: Option<serde_json::Value> = std::fs::read_to_string(dir.join("last_bench.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok());
    Ok(Json(serde_json::json!({
        "passed": out.status.success(),
        "bench": parsed,
        "stdout": stdout,
        "stderr": stderr,
    })))
}

async fn api_sandbox_state_get_by_id(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    read_sandbox_state_json(&state, &id).await
}

async fn api_sandbox_state_post_by_id(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<SandboxStatePostPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    write_sandbox_state_json(&state, &id, body).await
}

async fn api_sandbox_bench_by_id(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    run_sandbox_bench_cmd(&state, &id).await
}

// Backwards-compatible aliases for sandboxes that still target `/api/organism/*`
async fn api_organism_state_get(
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    read_sandbox_state_json(&state, "organism").await
}

async fn api_organism_state_post(
    State(state): State<Arc<AppState>>,
    Json(body): Json<SandboxStatePostPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    write_sandbox_state_json(&state, "organism", body).await
}

async fn api_organism_bench(
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    run_sandbox_bench_cmd(&state, "organism").await
}

/// Same-origin reverse proxy for full-stack HTTP backends running inside `subcore-playground`
/// on ports 9000..=9009. Works seamlessly on Mac desktop AND iPhone over Tailscale with zero CORS!
async fn proxy_sandbox_port(
    port: u16,
    subpath: String,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, (StatusCode, String)> {
    if !(9000..=9009).contains(&port) {
        return Err((
            StatusCode::FORBIDDEN,
            "Sandbox proxy only forwards ports 9000..=9009".to_string(),
        ));
    }
    let clean_sub = subpath.trim_start_matches('/');
    let query_part = uri
        .query()
        .map(|q| format!("?{q}"))
        .unwrap_or_default();
    let target_url = format!("http://127.0.0.1:{port}/{clean_sub}{query_part}");

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let req_method = reqwest::Method::from_bytes(method.as_str().as_bytes())
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let mut req = client.request(req_method, &target_url);
    if let Some(ct) = headers.get("content-type").and_then(|v| v.to_str().ok()) {
        req = req.header("content-type", ct);
    }
    if let Some(acc) = headers.get("accept").and_then(|v| v.to_str().ok()) {
        req = req.header("accept", acc);
    }
    if !body.is_empty() {
        req = req.body(body.to_vec());
    }

    let upstream = req.send().await.map_err(|e| {
        (
            StatusCode::BAD_GATEWAY,
            format!("Sandbox backend on port {port} unreachable: {e}"),
        )
    })?;

    let status = StatusCode::from_u16(upstream.status().as_u16())
        .unwrap_or(StatusCode::BAD_GATEWAY);
    let ct = upstream
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();
    let resp_bytes = upstream
        .bytes()
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;

    Response::builder()
        .status(status)
        .header("content-type", ct)
        .header("cache-control", "no-store")
        .body(axum::body::Body::from(resp_bytes))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

async fn api_sandbox_proxy_root(
    AxumPath(port): AxumPath<u16>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, (StatusCode, String)> {
    proxy_sandbox_port(port, String::new(), method, uri, headers, body).await
}

async fn api_sandbox_proxy_path(
    AxumPath((port, rest)): AxumPath<(u16, String)>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, (StatusCode, String)> {
    proxy_sandbox_port(port, rest, method, uri, headers, body).await
}

async fn api_studio_status(
    State(state): State<Arc<AppState>>,
) -> Json<crate::schemas::StudioLoopStatus> {
    Json(state.studio_status.lock().await.clone())
}

async fn api_studio_stop(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let was_active = state.stop_creative_studio_loop().await;
    Json(serde_json::json!({ "stopped": was_active }))
}

async fn api_social_rhythm(State(state): State<Arc<AppState>>) -> Json<SocialRhythmSnapshot> {
    Json(state.social_rhythm.lock().await.snapshot(chrono::Local::now()))
}

#[derive(Deserialize)]
struct SpeakerRenamePayload {
    key: String,
    label: String,
}

async fn api_brain_activations(
    State(state): State<Arc<AppState>>,
) -> Json<Vec<BrainActivationEvent>> {
    Json(state.get_recent_activations(32).await)
}

async fn api_brain_stream(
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

async fn api_monologue(State(state): State<Arc<AppState>>) -> Json<MonologueSnapshot> {
    let last = state.monologue.lock().await.state.last_thought_at;
    Json(InternalMonologue::snapshot(&state.db, last))
}

async fn api_monologue_think(
    State(state): State<Arc<AppState>>,
) -> Result<Json<MonologueEntry>, (StatusCode, String)> {
    state
        .trigger_monologue_thought()
        .await
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

async fn api_stories(State(state): State<Arc<AppState>>) -> Json<crate::schemas::StoriesSnapshot> {
    Json(state.db.stories_snapshot(chrono::Utc::now()))
}

async fn api_stories_trigger(
    State(state): State<Arc<AppState>>,
) -> Result<Json<crate::schemas::AgentStory>, (StatusCode, String)> {
    state
        .post_autonomous_story(None)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

async fn api_story_view(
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
struct StoryReactReq {
    reaction: String,
}

async fn api_story_react(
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
struct StoryReplyReq {
    text: String,
}

async fn api_story_reply(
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

async fn api_working_memory(State(state): State<Arc<AppState>>) -> Json<WorkingMemorySnapshot> {
    Json(state.fabric.lock().await.project_working_memory())
}

async fn api_atelier(
    State(state): State<Arc<AppState>>,
) -> Json<crate::core::atelier::AtelierSnapshot> {
    Json(crate::core::atelier::Atelier::snapshot(&state.db))
}

async fn api_associative(State(state): State<Arc<AppState>>) -> Json<AssociativeSnapshot> {
    Json(AssociativeMemory::snapshot(&state.db))
}

async fn api_fabric(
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

async fn api_fabric_project(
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
struct FabricForgetBody {
    cell_id: u64,
}

async fn api_fabric_forget(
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

async fn api_soundscape(
    State(state): State<Arc<AppState>>,
) -> Json<crate::sensors::soundscape::SoundscapeState> {
    Json(state.soundscape.lock().await.state.clone())
}

#[derive(Deserialize)]
struct SoundscapeToggleBody {
    enabled: bool,
    interval_sec: Option<u64>,
    device_index: Option<String>,
}

async fn api_soundscape_toggle(
    State(state): State<Arc<AppState>>,
    Json(body): Json<SoundscapeToggleBody>,
) -> Json<crate::sensors::soundscape::SoundscapeState> {
    let mut ss = state.soundscape.lock().await;
    ss.set_config(body.enabled, body.interval_sec, body.device_index);
    ss.save(&state.db);
    Json(ss.state.clone())
}

async fn api_soundscape_sample(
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

async fn api_fabric_rem(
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
struct ChatSearchQuery {
    q: String,
    limit: Option<usize>,
}

async fn api_chat_search(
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
struct PlayMacMusicPayload {
    #[serde(default)]
    track_id: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    artist: Option<String>,
    #[serde(default)]
    playlist_name: Option<String>,
}

async fn api_music_play_mac(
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

async fn api_voice_turn(
    State(state): State<Arc<AppState>>,
    Json(body): Json<VoiceTurnRequest>,
) -> Result<Json<VoiceTurnResponse>, (StatusCode, String)> {
    state
        .process_voice_turn(body)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

async fn api_voice_speaker_rename(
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

#[derive(Deserialize, Default)]
struct ConfigUpdatePayload {
    #[serde(default)]
    onboarding_completed: Option<bool>,
    #[serde(default)]
    user_name: Option<String>,
    #[serde(default)]
    agent_name: Option<String>,
    #[serde(default)]
    agent_tagline: Option<String>,
    #[serde(default)]
    cortex_provider: Option<String>,
    #[serde(default)]
    cortex_api_url: Option<String>,
    #[serde(default)]
    cortex_api_key: Option<String>,
    #[serde(default)]
    cortex_model: Option<String>,
    #[serde(default)]
    agy_bin: Option<String>,
    #[serde(default)]
    agy_model: Option<String>,
    #[serde(default)]
    agy_effort: Option<String>,
    #[serde(default)]
    small_llm_url: Option<String>,
    #[serde(default)]
    small_llm_model: Option<String>,
    #[serde(default)]
    small_llm_api_key: Option<String>,
    #[serde(default)]
    mock_hardware: Option<bool>,
    #[serde(default)]
    latitude: Option<f64>,
    #[serde(default)]
    longitude: Option<f64>,
    #[serde(default)]
    bsky_handle: Option<String>,
    #[serde(default)]
    bsky_app_password: Option<String>,
    #[serde(default)]
    bsky_pds_url: Option<String>,
    #[serde(default)]
    bsky_enabled: Option<bool>,
    #[serde(default)]
    totem_url: Option<String>,
    #[serde(default)]
    totem_token: Option<String>,
    #[serde(default)]
    sandbox_github_repo: Option<String>,
    #[serde(default)]
    sandbox_deploy_url: Option<String>,
    #[serde(default)]
    ntfy_topic_url: Option<String>,
    #[serde(default)]
    apns_bundle_id: Option<String>,
}

async fn probe_local_http(url: &str) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_millis(350))
        .build()
    else {
        return false;
    };
    client
        .get(url)
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false)
}

async fn build_config_response(state: &AppState) -> serde_json::Value {
    let eff = state.settings.effective();
    let file_cfg = crate::config::load_file_config(&state.settings.config_path);
    let identity = crate::load_agent_identity(&state.db);
    let has_existing_history = state
        .db
        .get_recent_messages(1)
        .map(|v| !v.is_empty())
        .unwrap_or(false);
    let onboarding_completed = file_cfg.onboarding_completed || has_existing_history;

    let agy_resolved = crate::cortex::agy::resolve_agy_binary(&eff.agy_bin);
    let resolved_provider = crate::cortex::agy::resolve_cortex_provider(&eff);
    let docker_installed = which::which("docker").is_ok();
    let ffmpeg_installed = which::which("ffmpeg").is_ok();
    let totem_installed = which::which(&eff.totem_bin).is_ok()
        || std::env::var("HOME")
            .ok()
            .map(|h| std::path::PathBuf::from(h).join(".totem/bin/totem").is_file())
            .unwrap_or(false);
    let (ollama_reachable, kokoro_reachable) = tokio::join!(
        probe_local_http("http://127.0.0.1:11434/api/tags"),
        probe_local_http("http://127.0.0.1:8089/health"),
    );

    serde_json::json!({
        "onboarding_completed": onboarding_completed,
        "config_path": state.settings.config_path.display().to_string(),
        "user_name": eff.user_name,
        "agent_name": identity.name,
        "agent_tagline": identity.tagline,
        "cortex_provider": eff.cortex_provider,
        "resolved_cortex_provider": resolved_provider,
        "cortex_api_url": eff.cortex_api_url,
        "cortex_model": eff.cortex_model,
        "has_cortex_api_key": eff.cortex_api_key.as_deref().is_some_and(|s| !s.is_empty()),
        "agy_bin": eff.agy_bin,
        "agy_model": eff.agy_model,
        "agy_effort": eff.agy_effort,
        "small_llm_url": eff.small_llm_url,
        "small_llm_model": eff.small_llm_model,
        "has_small_llm_api_key": eff.small_llm_api_key.as_deref().is_some_and(|s| !s.is_empty()),
        "small_llm_backend": crate::cortex::small_model::SmallModel::backend_label(&eff),
        "mock_hardware": eff.mock_hardware,
        "api_port": eff.api_port,
        "latitude": eff.latitude,
        "longitude": eff.longitude,
        "bsky_handle": eff.bsky_handle,
        "has_bsky_app_password": eff.bsky_app_password.as_deref().is_some_and(|s| !s.is_empty()),
        "bsky_pds_url": eff.bsky_pds_url,
        "bsky_enabled": eff.bsky_enabled,
        "totem_url": eff.totem_url,
        "has_totem_token": eff.totem_token.as_deref().is_some_and(|s| !s.is_empty()),
        "sandbox_github_repo": eff.sandbox_github_repo,
        "sandbox_deploy_url": eff.sandbox_deploy_url,
        "ntfy_topic_url": eff.ntfy_topic_url,
        "apns_bundle_id": eff.apns_bundle_id,
        "diagnostics": {
            "agy_installed": agy_resolved.is_some(),
            "agy_path": agy_resolved.map(|p| p.display().to_string()),
            "apple_fm_available": cfg!(target_os = "macos"),
            "docker_installed": docker_installed,
            "ffmpeg_installed": ffmpeg_installed,
            "totem_installed": totem_installed,
            "ollama_reachable": ollama_reachable,
            "kokoro_reachable": kokoro_reachable,
        }
    })
}

async fn api_get_config(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    Json(build_config_response(&state).await)
}

async fn api_set_config(
    State(state): State<Arc<AppState>>,
    Json(body): Json<ConfigUpdatePayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let mut cfg = crate::config::load_file_config(&state.settings.config_path);

    if let Some(done) = body.onboarding_completed {
        cfg.onboarding_completed = done;
    }
    if let Some(v) = body.user_name {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.user_name = Some(t);
        }
    }
    if let Some(v) = body.agent_name {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.agent_name = Some(t.clone());
            let mut ident = crate::load_agent_identity(&state.db);
            ident.name = t.clone();
            if let Some(ref tag) = body.agent_tagline {
                let tt = tag.trim().to_string();
                ident.tagline = if tt.is_empty() { None } else { Some(tt) };
            }
            ident.updated_at = chrono::Utc::now();
            crate::save_agent_identity(&state.db, &ident);
            // Update empty default playlist name to match the newly chosen companion name
            let pl = load_playlist_snapshot(&state.db);
            if pl.tracks.is_empty() {
                let mut updated_pl = pl;
                updated_pl.name = format!("{t}'s Rotation");
                updated_pl.description = Some(format!("Tracks {t} quietly collects and edits over time."));
                let _ = state.db.set_kv(
                    "agent_playlist_v1",
                    &serde_json::to_string(&updated_pl).unwrap_or_default(),
                );
            }
        }
    } else if let Some(ref tag) = body.agent_tagline {
        let tt = tag.trim().to_string();
        cfg.agent_tagline = if tt.is_empty() { None } else { Some(tt.clone()) };
        let mut ident = crate::load_agent_identity(&state.db);
        ident.tagline = cfg.agent_tagline.clone();
        ident.updated_at = chrono::Utc::now();
        crate::save_agent_identity(&state.db, &ident);
    }

    if let Some(v) = body.cortex_provider {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.cortex_provider = Some(t);
        }
    }
    if let Some(v) = body.cortex_api_url {
        let t = v.trim().to_string();
        cfg.cortex_api_url = if t.is_empty() { None } else { Some(t) };
    }
    // Preserve existing secret when field is submitted blank
    if let Some(v) = body.cortex_api_key {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.cortex_api_key = Some(t);
        }
    }
    if let Some(v) = body.cortex_model {
        let t = v.trim().to_string();
        cfg.cortex_model = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.agy_bin {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.agy_bin = Some(t);
        }
    }
    if let Some(v) = body.agy_model {
        let t = v.trim().to_string();
        cfg.agy_model = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.agy_effort {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.agy_effort = Some(t);
        }
    }
    if let Some(v) = body.small_llm_url {
        let t = v.trim().to_string();
        cfg.small_llm_url = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.small_llm_model {
        let t = v.trim().to_string();
        cfg.small_llm_model = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.small_llm_api_key {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.small_llm_api_key = Some(t);
        }
    }
    if let Some(v) = body.mock_hardware {
        cfg.mock_hardware = Some(v);
    }
    if let Some(v) = body.latitude {
        if (-90.0..=90.0).contains(&v) {
            cfg.latitude = Some(v);
        }
    }
    if let Some(v) = body.longitude {
        if (-180.0..=180.0).contains(&v) {
            cfg.longitude = Some(v);
        }
    }
    if let Some(v) = body.bsky_handle {
        let t = v.trim().trim_start_matches('@').to_string();
        cfg.bsky_handle = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.bsky_app_password {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.bsky_app_password = Some(t);
        }
    }
    if let Some(v) = body.bsky_pds_url {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.bsky_pds_url = Some(t);
        }
    }
    if let Some(v) = body.bsky_enabled {
        cfg.bsky_enabled = Some(v);
    }
    if let Some(v) = body.totem_url {
        let t = v.trim().to_string();
        cfg.totem_url = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.totem_token {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.totem_token = Some(t);
        }
    }
    if let Some(v) = body.sandbox_github_repo {
        let t = v.trim().to_string();
        cfg.sandbox_github_repo = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.sandbox_deploy_url {
        let t = v.trim().to_string();
        cfg.sandbox_deploy_url = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.ntfy_topic_url {
        let t = v.trim().to_string();
        cfg.ntfy_topic_url = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.apns_bundle_id {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.apns_bundle_id = Some(t);
        }
    }

    crate::config::save_file_config(&state.settings.config_path, &cfg)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    Ok(Json(build_config_response(&state).await))
}

async fn api_test_cortex(
    State(state): State<Arc<AppState>>,
    Json(body): Json<ConfigUpdatePayload>,
) -> Json<serde_json::Value> {
    let mut probe_settings = state.settings.effective();
    if let Some(v) = body.cortex_provider.filter(|s| !s.trim().is_empty()) {
        probe_settings.cortex_provider = v.trim().to_string();
    }
    if let Some(v) = body.cortex_api_url.filter(|s| !s.trim().is_empty()) {
        probe_settings.cortex_api_url = Some(v.trim().to_string());
    }
    if let Some(v) = body.cortex_api_key.filter(|s| !s.trim().is_empty()) {
        probe_settings.cortex_api_key = Some(v.trim().to_string());
    }
    if let Some(v) = body.cortex_model.filter(|s| !s.trim().is_empty()) {
        probe_settings.cortex_model = Some(v.trim().to_string());
    }
    if let Some(v) = body.agy_bin.filter(|s| !s.trim().is_empty()) {
        probe_settings.agy_bin = v.trim().to_string();
    }
    if let Some(v) = body.agy_model {
        probe_settings.agy_model = v.trim().to_string();
    }

    // Temporarily evaluate against candidate settings without mutating persisted config
    let prev = crate::config::current_runtime_config();
    let mut tmp = prev.clone();
    tmp.cortex_provider = Some(probe_settings.cortex_provider.clone());
    tmp.cortex_api_url = probe_settings.cortex_api_url.clone();
    tmp.cortex_api_key = probe_settings.cortex_api_key.clone();
    tmp.cortex_model = probe_settings.cortex_model.clone();
    tmp.agy_bin = Some(probe_settings.agy_bin.clone());
    tmp.agy_model = Some(probe_settings.agy_model.clone());
    crate::config::set_runtime_config(tmp);

    let provider = crate::cortex::agy::resolve_cortex_provider(&probe_settings);
    let started = std::time::Instant::now();
    let res = crate::cortex::agy::generate_with_agy_custom(
        "Reply with the single word OK.",
        &probe_settings,
        false,
        Some("low"),
        Some(18),
    )
    .await;
    crate::config::set_runtime_config(prev);

    let latency_ms = started.elapsed().as_millis() as u64;
    match res {
        Ok(reply) => Json(serde_json::json!({
            "ok": true,
            "provider": provider,
            "latency_ms": latency_ms,
            "reply": reply.chars().take(120).collect::<String>(),
        })),
        Err(err) => Json(serde_json::json!({
            "ok": false,
            "provider": provider,
            "latency_ms": latency_ms,
            "error": err,
        })),
    }
}

#[derive(Deserialize)]
struct ConnectionsUpdatePayload {
    #[serde(default)]
    connections: Option<crate::config::ConnectionsConfig>,
    #[serde(default)]
    hub_widgets: Option<Vec<String>>,
    #[serde(default)]
    hub_layout: Option<Vec<crate::config::HubWidgetPlacement>>,
}

#[derive(Deserialize, Default)]
struct ConnectionConfigurePayload {
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    permission: Option<crate::config::AutonomyPermission>,
    // Bluesky fields
    #[serde(default)]
    bsky_handle: Option<String>,
    #[serde(default)]
    bsky_app_password: Option<String>,
    #[serde(default)]
    bsky_pds_url: Option<String>,
    // Room lights (Totem / WiZ) fields
    #[serde(default)]
    totem_url: Option<String>,
    #[serde(default)]
    totem_token: Option<String>,
    #[serde(default)]
    totem_arrival_scene: Option<String>,
    #[serde(default)]
    wiz_bulb_ips: Option<String>,
    // Vision fields
    #[serde(default)]
    device_index: Option<String>,
    #[serde(default)]
    interval_sec: Option<u64>,
    #[serde(default)]
    allow_llm_glances: Option<bool>,
}

async fn build_connections_payload(state: &AppState) -> serde_json::Value {
    let eff = state.settings.effective();
    let conns = &eff.connections;

    let bsky_has_handle = eff.bsky_handle.as_deref().is_some_and(|s| !s.trim().is_empty());
    let bsky_has_pass = eff.bsky_app_password.as_deref().is_some_and(|s| !s.trim().is_empty());
    let bsky_configured = bsky_has_handle && bsky_has_pass;
    let bsky_status = if !conns.bluesky.enabled {
        "off"
    } else if !bsky_configured {
        "unconfigured"
    } else {
        "connected"
    };
    let bsky_detail = if !bsky_configured {
        "Add handle & app password".to_string()
    } else {
        format!("@{}", eff.bsky_handle.as_deref().unwrap_or("").trim_start_matches('@'))
    };

    let pl_count = load_playlist_snapshot(&state.db).tracks.len();
    let music_configured = cfg!(target_os = "macos") || pl_count > 0;
    let music_status = if !conns.apple_music.enabled {
        "off"
    } else if music_configured {
        "connected"
    } else {
        "unconfigured"
    };
    let music_detail = if pl_count > 0 {
        format!("{pl_count} tracks curated")
    } else if cfg!(target_os = "macos") {
        "macOS Apple Music ready".to_string()
    } else {
        "macOS Music app not detected".to_string()
    };

    let coros_status_str = state.coros_status.lock().await.clone();
    let has_coros_tick = state.last_coros_tick.lock().await.is_some();
    let phys_status = if !conns.physiology.enabled {
        "off"
    } else if has_coros_tick {
        "connected"
    } else if coros_status_str.contains("error") || coros_status_str.contains("offline") {
        "offline"
    } else {
        "unconfigured"
    };
    let phys_detail = if has_coros_tick {
        if state.settings.is_primary_agent {
            "Receiving host biometrics".to_string()
        } else {
            "Mirroring host biometrics".to_string()
        }
    } else if !conns.physiology.enabled {
        "Detached from host biometrics".to_string()
    } else {
        "Awaiting host biometric sync".to_string()
    };

    let has_totem_cfg = eff.totem_url.as_deref().is_some_and(|s| !s.trim().is_empty())
        || which::which(&eff.totem_bin).is_ok();
    let has_wiz = !eff.wiz_bulb_ips.is_empty();
    let lights_configured = has_totem_cfg || has_wiz;
    let lights_status = if !conns.room_lights.enabled {
        "off"
    } else if lights_configured {
        "connected"
    } else {
        "unconfigured"
    };
    let lights_detail = if has_wiz {
        format!("{} WiZ bulbs configured", eff.wiz_bulb_ips.len())
    } else if has_totem_cfg {
        eff.totem_url
            .clone()
            .unwrap_or_else(|| "Local Totem bridge".to_string())
    } else {
        "Add Totem URL or WiZ bulb IPs".to_string()
    };

    let (vis_enabled_hw, vis_dev, vis_iv, vis_llm, vis_cue) = {
        let v = state.vision.lock().await;
        (
            v.state.enabled,
            v.state.device_index.clone(),
            v.state.interval_sec,
            v.state.allow_llm_glances,
            v.state.last_scene_cue.clone(),
        )
    };
    let ffmpeg_ok = which::which("ffmpeg").is_ok();
    let vis_status = if !conns.ambient_vision.enabled {
        "off"
    } else if !ffmpeg_ok {
        "unconfigured"
    } else if vis_enabled_hw {
        "connected"
    } else {
        "offline"
    };
    let vis_detail = if !ffmpeg_ok {
        "Requires ffmpeg on host".to_string()
    } else if vis_enabled_hw {
        vis_cue.unwrap_or_else(|| format!("Camera #{vis_dev} active"))
    } else {
        "Camera paused (enable in setup)".to_string()
    };

    let (ss_enabled_hw, ss_cue) = {
        let s = state.soundscape.lock().await;
        (s.state.enabled, s.state.texture_cue.clone())
    };
    let ss_status = if !conns.ambient_soundscape.enabled {
        "off"
    } else if !ffmpeg_ok {
        "unconfigured"
    } else if ss_enabled_hw {
        "connected"
    } else {
        "offline"
    };
    let ss_detail = if !ffmpeg_ok {
        "Requires ffmpeg on host".to_string()
    } else if ss_enabled_hw {
        if ss_cue.trim().is_empty() {
            "Listening to room acoustics".to_string()
        } else {
            ss_cue
        }
    } else {
        "Microphone paused (enable in setup)".to_string()
    };

    let items = serde_json::json!([
        {
            "id": "bluesky",
            "name": "Bluesky",
            "category": "agent",
            "summary": "Social feed browsing, replies, and posting",
            "status": bsky_status,
            "status_detail": bsky_detail,
            "configured": bsky_configured,
            "enabled": conns.bluesky.enabled,
            "permission": conns.bluesky.permission,
            "supports_autonomous": true,
            "fields": {
                "bsky_handle": eff.bsky_handle.clone().unwrap_or_default(),
                "bsky_pds_url": eff.bsky_pds_url.clone(),
                "has_app_password": bsky_has_pass
            }
        },
        {
            "id": "apple_music",
            "name": "Apple Music",
            "category": "agent",
            "summary": "Curated rotation playlist & macOS playback",
            "status": music_status,
            "status_detail": music_detail,
            "configured": music_configured,
            "enabled": conns.apple_music.enabled,
            "permission": conns.apple_music.permission,
            "supports_autonomous": true,
            "fields": {}
        },
        {
            "id": "web_discovery",
            "name": "Web Discovery",
            "category": "agent",
            "summary": "Autonomous reading, research, and article notes",
            "status": if conns.web_discovery.enabled { "connected" } else { "off" },
            "status_detail": if conns.web_discovery.enabled { "Active web foraging" } else { "Disabled for this agent" },
            "configured": true,
            "enabled": conns.web_discovery.enabled,
            "permission": conns.web_discovery.permission,
            "supports_autonomous": true,
            "fields": {}
        },
        {
            "id": "creative_builds",
            "name": "Creative Builds",
            "category": "agent",
            "summary": "Autonomous impulse demos outside explicit chats",
            "status": if conns.creative_builds.enabled { "connected" } else { "off" },
            "status_detail": if conns.creative_builds.enabled { "Autonomous builds allowed" } else { "Paused (chat requests still work)" },
            "configured": true,
            "enabled": conns.creative_builds.enabled,
            "permission": conns.creative_builds.permission,
            "supports_autonomous": true,
            "fields": {}
        },
        {
            "id": "physiology",
            "name": "Live Physiology",
            "category": "host",
            "summary": "Shared wearable heart rate, HRV, sleep, and recovery",
            "status": phys_status,
            "status_detail": phys_detail,
            "configured": has_coros_tick,
            "enabled": conns.physiology.enabled,
            "permission": conns.physiology.permission,
            "supports_autonomous": false,
            "fields": {}
        },
        {
            "id": "room_lights",
            "name": "Room Lights",
            "category": "host",
            "summary": "Smart home bridge (Totem daemon or WiZ UDP bulbs)",
            "status": lights_status,
            "status_detail": lights_detail,
            "configured": lights_configured,
            "enabled": conns.room_lights.enabled,
            "permission": conns.room_lights.permission,
            "supports_autonomous": true,
            "fields": {
                "totem_url": eff.totem_url.clone().unwrap_or_default(),
                "totem_arrival_scene": eff.totem_arrival_scene.clone().unwrap_or_default(),
                "wiz_bulb_ips": eff.wiz_bulb_ips.join(", "),
                "has_totem_token": eff.totem_token.as_deref().is_some_and(|s| !s.trim().is_empty())
            }
        },
        {
            "id": "ambient_vision",
            "name": "Ambient Vision",
            "category": "host",
            "summary": "Host camera room light, warmth, and on-demand glances",
            "status": vis_status,
            "status_detail": vis_detail,
            "configured": ffmpeg_ok && vis_enabled_hw,
            "enabled": conns.ambient_vision.enabled,
            "permission": conns.ambient_vision.permission,
            "supports_autonomous": false,
            "fields": {
                "camera_enabled": vis_enabled_hw,
                "device_index": vis_dev,
                "interval_sec": vis_iv,
                "allow_llm_glances": vis_llm
            }
        },
        {
            "id": "ambient_soundscape",
            "name": "Ambient Soundscape",
            "category": "host",
            "summary": "Local host microphone acoustic band sensing",
            "status": ss_status,
            "status_detail": ss_detail,
            "configured": ffmpeg_ok && ss_enabled_hw,
            "enabled": conns.ambient_soundscape.enabled,
            "permission": conns.ambient_soundscape.permission,
            "supports_autonomous": false,
            "fields": {
                "mic_enabled": ss_enabled_hw
            }
        }
    ]);

    serde_json::json!({
        "agent_id": state.settings.agent_id,
        "connections": eff.connections,
        "hub_widgets": eff.hub_widgets,
        "hub_layout": eff.hub_layout,
        "items": items,
    })
}

async fn api_get_connections(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    Json(build_connections_payload(&state).await)
}

async fn api_set_connections(
    State(state): State<Arc<AppState>>,
    Json(body): Json<ConnectionsUpdatePayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let mut file_cfg = crate::config::load_file_config(&state.settings.config_path);
    if let Some(conns) = body.connections {
        file_cfg.connections = conns;
    }
    if let Some(layout) = body.hub_layout {
        let mut seen = std::collections::HashSet::new();
        let valid: Vec<crate::config::HubWidgetPlacement> = layout
            .into_iter()
            .filter(|p| crate::config::is_known_hub_widget(&p.id) && seen.insert(p.id.clone()))
            .map(|p| {
                let (def_w, def_h) = crate::config::default_widget_dims(&p.id);
                let w = if p.w >= 4 && p.w <= 12 { p.w } else { def_w };
                let h = if p.h >= 3 && p.h <= 16 { p.h } else { def_h };
                let x = p.x.min(12u16.saturating_sub(w));
                crate::config::HubWidgetPlacement {
                    id: p.id,
                    x,
                    y: p.y.min(64),
                    w,
                    h,
                    size: None,
                }
            })
            .collect();
        if !valid.is_empty() {
            file_cfg.hub_widgets = valid.iter().map(|p| p.id.clone()).collect();
            file_cfg.hub_layout = valid;
        }
    } else if let Some(widgets) = body.hub_widgets {
        let mut seen = std::collections::HashSet::new();
        let valid: Vec<String> = widgets
            .into_iter()
            .filter(|w| crate::config::is_known_hub_widget(w) && seen.insert(w.clone()))
            .collect();
        if !valid.is_empty() {
            let next_layout: Vec<crate::config::HubWidgetPlacement> = valid
                .iter()
                .map(|id| {
                    if let Some(existing) = file_cfg.hub_layout.iter().find(|p| &p.id == id) {
                        existing.clone()
                    } else {
                        let (w, h) = crate::config::default_widget_dims(id);
                        crate::config::HubWidgetPlacement {
                            id: id.clone(),
                            x: 0,
                            y: 0,
                            w,
                            h,
                            size: None,
                        }
                    }
                })
                .collect();
            file_cfg.hub_layout = crate::config::normalize_hub_layout(next_layout);
            file_cfg.hub_widgets = valid;
        }
    }
    crate::config::save_file_config(&state.settings.config_path, &file_cfg)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(build_connections_payload(&state).await))
}

async fn api_configure_connection(
    State(state): State<Arc<AppState>>,
    AxumPath(conn_id): AxumPath<String>,
    Json(body): Json<ConnectionConfigurePayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let mut file_cfg = crate::config::load_file_config(&state.settings.config_path);
    let apply_policy = |pol: &mut crate::config::ConnectionPolicy| {
        if let Some(en) = body.enabled {
            pol.enabled = en;
        }
        if let Some(perm) = body.permission {
            pol.permission = perm;
            if matches!(perm, crate::config::AutonomyPermission::Off) {
                pol.enabled = false;
            } else if body.enabled.is_none() {
                pol.enabled = true;
            }
        }
    };

    match conn_id.as_str() {
        "bluesky" => {
            apply_policy(&mut file_cfg.connections.bluesky);
            if let Some(h) = body.bsky_handle {
                let clean = h.trim().trim_start_matches('@').to_string();
                file_cfg.bsky_handle = if clean.is_empty() { None } else { Some(clean) };
            }
            if let Some(pw) = body.bsky_app_password {
                let clean = pw.trim().to_string();
                if !clean.is_empty() {
                    file_cfg.bsky_app_password = Some(clean);
                }
            }
            if let Some(pds) = body.bsky_pds_url {
                let clean = pds.trim().to_string();
                if !clean.is_empty() {
                    file_cfg.bsky_pds_url = Some(clean);
                }
            }
            file_cfg.bsky_enabled = Some(file_cfg.connections.bluesky.enabled);
        }
        "apple_music" => apply_policy(&mut file_cfg.connections.apple_music),
        "web_discovery" => apply_policy(&mut file_cfg.connections.web_discovery),
        "creative_builds" => apply_policy(&mut file_cfg.connections.creative_builds),
        "physiology" => apply_policy(&mut file_cfg.connections.physiology),
        "room_lights" => {
            apply_policy(&mut file_cfg.connections.room_lights);
            if let Some(u) = body.totem_url {
                let clean = u.trim().to_string();
                file_cfg.totem_url = if clean.is_empty() { None } else { Some(clean) };
            }
            if let Some(tok) = body.totem_token {
                let clean = tok.trim().to_string();
                if !clean.is_empty() {
                    file_cfg.totem_token = Some(clean);
                }
            }
            if let Some(sc) = body.totem_arrival_scene {
                let clean = sc.trim().to_string();
                file_cfg.totem_arrival_scene = if clean.is_empty() { None } else { Some(clean) };
            }
            if let Some(ips_raw) = body.wiz_bulb_ips {
                let list: Vec<String> = ips_raw
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                file_cfg.wiz_bulb_ips = Some(list);
            }
        }
        "ambient_vision" => {
            apply_policy(&mut file_cfg.connections.ambient_vision);
            let mut vis = state.vision.lock().await;
            if let Some(en) = body.enabled {
                vis.state.enabled = en;
            }
            if let Some(dev) = body.device_index.filter(|s| !s.trim().is_empty()) {
                vis.state.device_index = dev.trim().to_string();
            }
            if let Some(iv) = body.interval_sec {
                vis.state.interval_sec = iv;
            }
            if let Some(llm) = body.allow_llm_glances {
                vis.state.allow_llm_glances = llm;
            }
            vis.save(&state.db);
        }
        "ambient_soundscape" => {
            apply_policy(&mut file_cfg.connections.ambient_soundscape);
            let mut ss = state.soundscape.lock().await;
            if let Some(en) = body.enabled {
                ss.state.enabled = en;
            }
            ss.save(&state.db);
        }
        _ => {
            return Err((StatusCode::NOT_FOUND, format!("Unknown connection '{conn_id}'")));
        }
    }

    crate::config::save_file_config(&state.settings.config_path, &file_cfg)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(build_connections_payload(&state).await))
}

async fn api_test_connection(
    State(state): State<Arc<AppState>>,
    AxumPath(conn_id): AxumPath<String>,
) -> Json<serde_json::Value> {
    let eff = state.settings.effective();
    match conn_id.as_str() {
        "bluesky" => {
            if !eff.bsky_handle.as_deref().is_some_and(|s| !s.trim().is_empty())
                || !eff.bsky_app_password.as_deref().is_some_and(|s| !s.trim().is_empty())
            {
                return Json(serde_json::json!({
                    "ok": false,
                    "status": "unconfigured",
                    "detail": "Enter a Bluesky handle and app password first."
                }));
            }
            let mut client = state.bluesky.lock().await;
            match client.refresh_inbox_cache(&state.settings, &state.db).await {
                Ok((notifs, _)) => Json(serde_json::json!({
                    "ok": true,
                    "status": "connected",
                    "detail": format!(
                        "Verified @{} ({} recent notifications)",
                        eff.bsky_handle.as_deref().unwrap_or(""),
                        notifs.len()
                    )
                })),
                Err(err) => {
                    let clean = err.lines().next().unwrap_or("Authentication failed");
                    Json(serde_json::json!({
                        "ok": false,
                        "status": "error",
                        "detail": clean.chars().take(140).collect::<String>()
                    }))
                }
            }
        }
        "room_lights" => {
            let snap = read_totem_snapshot(&eff).await;
            if snap.running {
                Json(serde_json::json!({
                    "ok": true,
                    "status": "connected",
                    "detail": format!("Bridge online — {} devices", snap.device_count)
                }))
            } else if !eff.wiz_bulb_ips.is_empty() {
                Json(serde_json::json!({
                    "ok": true,
                    "status": "connected",
                    "detail": format!("{} WiZ bulbs configured", eff.wiz_bulb_ips.len())
                }))
            } else {
                Json(serde_json::json!({
                    "ok": false,
                    "status": "offline",
                    "detail": "Smart home bridge offline — start totemd or add WiZ IPs"
                }))
            }
        }
        "apple_music" => {
            let count = load_playlist_snapshot(&state.db).tracks.len();
            let mac = cfg!(target_os = "macos");
            Json(serde_json::json!({
                "ok": mac,
                "status": if mac { "connected" } else { "unconfigured" },
                "detail": if mac { format!("Apple Music ready ({count} curated tracks)") } else { "macOS Apple Music not available on this host".to_string() }
            }))
        }
        "physiology" => {
            let has_tick = state.last_coros_tick.lock().await.is_some();
            Json(serde_json::json!({
                "ok": has_tick,
                "status": if has_tick { "connected" } else { "offline" },
                "detail": if has_tick { "Live host biometrics active" } else { "No wearable reading cached yet — click Sync COROS on Vibe" }
            }))
        }
        "ambient_vision" => {
            let ok = which::which("ffmpeg").is_ok();
            Json(serde_json::json!({
                "ok": ok,
                "status": if ok { "connected" } else { "unconfigured" },
                "detail": if ok { "Camera pipeline ready (ffmpeg detected)" } else { "Install ffmpeg to enable camera glances" }
            }))
        }
        "ambient_soundscape" => {
            let ok = which::which("ffmpeg").is_ok();
            Json(serde_json::json!({
                "ok": ok,
                "status": if ok { "connected" } else { "unconfigured" },
                "detail": if ok { "Audio pipeline ready (ffmpeg detected)" } else { "Install ffmpeg to enable soundscape" }
            }))
        }
        "web_discovery" | "creative_builds" => Json(serde_json::json!({
            "ok": true,
            "status": "connected",
            "detail": "Built-in agent ability ready"
        })),
        _ => Json(serde_json::json!({
            "ok": false,
            "status": "error",
            "detail": "Unknown connection"
        })),
    }
}

async fn tauri_cors_middleware(req: axum::extract::Request, next: Next) -> Response {
    let origin = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let allow_origin = origin
        .as_deref()
        .filter(|o| {
            o.starts_with("tauri://")
                || o.starts_with("http://tauri.")
                || o.starts_with("https://tauri.")
                || o.starts_with("http://127.0.0.1")
                || o.starts_with("http://localhost")
        })
        .map(str::to_string);

    if req.method() == Method::OPTIONS {
        let mut resp = StatusCode::NO_CONTENT.into_response();
        let headers = resp.headers_mut();
        if let Some(o) = allow_origin.and_then(|s| HeaderValue::from_str(&s).ok()) {
            headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, o);
        }
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, POST, DELETE, OPTIONS"),
        );
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("Content-Type, Authorization, X-Subcore-Token, X-Subcore-Agent"),
        );
        return resp;
    }

    let mut resp = next.run(req).await;
    if let Some(o) = allow_origin.and_then(|s| HeaderValue::from_str(&s).ok()) {
        let headers = resp.headers_mut();
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, o);
        headers.insert(header::VARY, HeaderValue::from_static("Origin"));
    }
    resp
}

pub fn build_companion_router(app_state: Arc<AppState>) -> Router {
    let sandbox_dir = app_state.settings.sandbox_dir.clone();
    let gallery_dir = app_state.settings.gallery_dir.clone();
    let _ = ensure_dir(&sandbox_dir);
    let _ = ensure_dir(&gallery_dir);

    Router::new()
        .route("/api/snapshot", get(api_snapshot))
        .route("/api/message", post(api_message))
        .route("/api/sync", post(api_sync))
        .route("/api/plasticity", post(api_plasticity))
        .route("/api/dream", post(api_dream))
        .route("/api/note", post(api_note))
        .route("/api/file", get(api_file))
        .route(
            "/api/checkins",
            get(api_list_checkins).post(api_upsert_checkin),
        )
        .route("/api/checkins/{id}", delete(api_delete_checkin))
        .route("/api/ingest/ios", post(api_ingest_ios))
        .route("/api/ios/device-token", post(api_register_ios_device_token))
        .route("/api/ios/push-status", get(api_ios_push_status))
        .route("/api/ios/music-state", post(api_ios_music_state))
        .route("/api/ios/music-poll", post(api_ios_music_poll))
        .route("/api/music/now-playing", get(api_music_now_playing))
        .route("/api/music/play-mac", post(api_music_play_mac))
        .route("/api/actuators/music", post(api_actuator_music))
        .route("/api/playlist", get(api_playlist_get))
        .route("/api/playlist/add", post(api_playlist_add))
        .route("/api/playlist/mark-synced", post(api_playlist_mark_synced))
        .route("/api/sandbox/screenshot", post(api_sandbox_screenshot))
        .route("/api/self-model", get(api_self_model))
        .route("/api/substrate", get(api_substrate))
        .route("/api/screen-time", get(api_screen_time))
        .route("/api/bluesky", get(api_bluesky_status))
        .route("/api/bluesky/pulse", post(api_bluesky_pulse))
        .route("/api/bluesky/scroll", post(api_bluesky_scroll))
        .route("/api/bluesky/post", post(api_bluesky_post))
        .route("/api/bluesky/profile", post(api_bluesky_profile))
        .route("/api/autonomic", get(api_autonomic_status))
        .route("/api/autonomic/toggle", post(api_autonomic_toggle))
        .route("/api/vision", get(api_vision_status))
        .route("/api/vision/toggle", post(api_vision_toggle))
        .route("/api/vision/glance", post(api_vision_glance))
        .route("/api/vision/cameras", get(api_vision_cameras))
        .route("/api/insula", get(api_insula))
        .route("/api/dmn", get(api_dmn))
        .route("/api/dmn/wander", post(api_dmn_wander))
        .route("/api/memory/vitality", get(api_memory_vitality))
        .route("/api/brain/stream", get(api_brain_stream))
        .route("/api/brain/activations", get(api_brain_activations))
        .route("/api/monologue", get(api_monologue))
        .route("/api/monologue/think", post(api_monologue_think))
        .route("/api/stories", get(api_stories))
        .route("/api/stories/trigger", post(api_stories_trigger))
        .route("/api/stories/{id}/view", post(api_story_view))
        .route("/api/stories/{id}/react", post(api_story_react))
        .route("/api/stories/{id}/reply", post(api_story_reply))
        .route("/api/working-memory", get(api_working_memory))
        .route("/api/atelier", get(api_atelier))
        .route("/api/associative", get(api_associative))
        .route("/api/fabric", get(api_fabric))
        .route("/api/fabric/project", post(api_fabric_project))
        .route("/api/fabric/forget", post(api_fabric_forget))
        .route("/api/fabric/rem", post(api_fabric_rem))
        .route("/api/soundscape", get(api_soundscape))
        .route("/api/soundscape/toggle", post(api_soundscape_toggle))
        .route("/api/soundscape/sample", post(api_soundscape_sample))
        .route("/api/chat/search", get(api_chat_search))
        .route("/api/voice/turn", post(api_voice_turn))
        .route("/api/voice/speaker/rename", post(api_voice_speaker_rename))
        .route("/api/actuators", get(api_list_actuators))
        .route("/api/actuators/focus", post(api_actuator_focus))
        .route("/api/actuators/push", post(api_actuator_push))
        .route("/api/actuators/wiz", post(api_actuator_wiz))
        .route(
            "/api/actuators/totem",
            get(api_actuator_totem_status).post(api_actuator_totem_exec),
        )
        .route("/api/actuators/totem/rename", post(api_actuator_totem_rename))
        .route("/api/chat/messages", get(api_chat_messages_page))
        .route(
            "/api/chat/image",
            post(api_chat_image).layer(axum::extract::DefaultBodyLimit::max(20 * 1024 * 1024)),
        )
        .route("/api/monologue/page", get(api_monologue_page))
        .route("/api/actions/page", get(api_actions_page))
        .route("/api/experiences/page", get(api_experiences_page))
        .route(
            "/api/settings/ios-ingest",
            get(api_get_ios_ingest_settings).post(api_set_ios_ingest_settings),
        )
        .route("/api/config", get(api_get_config).post(api_set_config))
        .route("/api/connections", get(api_get_connections).post(api_set_connections))
        .route("/api/connections/{id}/configure", post(api_configure_connection))
        .route("/api/connections/{id}/test", post(api_test_connection))
        .route("/api/config/test-cortex", post(api_test_cortex))
        .route("/api/energy", get(api_energy))
        .route("/api/memory/search", get(api_memory_search))
        .route("/api/memory/topics", get(api_memory_topics))
        .route("/api/memory/skills", get(api_memory_skills))
        .route("/api/feedback", post(api_feedback))
        .route("/api/vibe/correct", post(api_vibe_correct))
        .route("/api/curiosity", get(api_curiosity))
        .route("/api/curiosity/forage", post(api_curiosity_forage))
        .route("/api/social-rhythm", get(api_social_rhythm))
        .route("/api/sandbox", get(api_sandbox_list))
        .route("/api/sandbox/status", get(api_sandbox_status))
        .route("/api/sandbox/run", post(api_sandbox_run))
        .route("/api/sandbox/exec", post(api_sandbox_exec))
        .route("/api/sandbox/sensors", get(api_sandbox_sensors))
        .route(
            "/api/sandboxes",
            get(api_sandboxes_list).post(api_sandboxes_upsert),
        )
        .route("/api/sandboxes/{id}", delete(api_sandboxes_delete))
        .route(
            "/api/sandboxes/{id}/state",
            get(api_sandbox_state_get_by_id).post(api_sandbox_state_post_by_id),
        )
        .route("/api/sandboxes/{id}/bench", post(api_sandbox_bench_by_id))
        .route("/api/organism/sensors", get(api_sandbox_sensors))
        .route(
            "/api/organism/state",
            get(api_organism_state_get).post(api_organism_state_post),
        )
        .route("/api/organism/bench", post(api_organism_bench))
        .route("/api/studio/status", get(api_studio_status))
        .route("/api/studio/stop", post(api_studio_stop))
        .route("/sandbox-api/{port}", any(api_sandbox_proxy_root))
        .route("/sandbox-api/{port}/{*rest}", any(api_sandbox_proxy_path))
        .nest_service("/sandbox", ServeDir::new(sandbox_dir))
        .nest_service("/gallery", ServeDir::new(gallery_dir))
        .fallback_service(ServeDir::new(crate::config::resolve_web_dir()))
        .layer(middleware::from_fn(tauri_cors_middleware))
        .with_state(app_state)
}

struct AgentRuntimeEntry {
    profile: crate::config::AgentProfile,
    state: Arc<AppState>,
    router: Router,
}

/// Multi-agent host coordinator: manages isolated `AppState` + `Router` instances for every
/// registered agent while sharing a single lightweight HTTP/Tauri server.
pub struct AgentHub {
    root_data_dir: PathBuf,
    primary_state: Arc<AppState>,
    entries: RwLock<HashMap<String, AgentRuntimeEntry>>,
    order: RwLock<Vec<String>>,
    active_id: RwLock<String>,
}

impl AgentHub {
    pub fn boot(primary_state: Arc<AppState>) -> Self {
        let root_data_dir = primary_state
            .settings
            .config_path
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(crate::config::default_data_dir);
        let primary_ident = crate::load_agent_identity(&primary_state.db);
        let reg = crate::config::load_agent_registry(
            &root_data_dir,
            &primary_ident.name,
            primary_ident.tagline.as_deref(),
        );

        let mut entries = HashMap::new();
        let mut order = Vec::new();
        for profile in &reg.agents {
            if profile.is_primary || profile.id == "primary" {
                let router = build_companion_router(Arc::clone(&primary_state));
                entries.insert(
                    profile.id.clone(),
                    AgentRuntimeEntry {
                        profile: profile.clone(),
                        state: Arc::clone(&primary_state),
                        router,
                    },
                );
                order.push(profile.id.clone());
            } else {
                let dir = crate::config::agent_data_dir(&root_data_dir, profile);
                let agent_settings =
                    crate::config::Settings::for_agent_dir(&primary_state.settings, profile, &dir);
                match AppState::new(agent_settings) {
                    Ok(st) => {
                        let arc_st = Arc::new(st);
                        let router = build_companion_router(Arc::clone(&arc_st));
                        entries.insert(
                            profile.id.clone(),
                            AgentRuntimeEntry {
                                profile: profile.clone(),
                                state: arc_st,
                                router,
                            },
                        );
                        order.push(profile.id.clone());
                    }
                    Err(e) => {
                        warn!("Failed to boot secondary agent '{}': {e}", profile.id);
                    }
                }
            }
        }
        let active_id = if entries.contains_key(&reg.active_id) {
            reg.active_id.clone()
        } else {
            "primary".to_string()
        };
        let hub = Self {
            root_data_dir,
            primary_state,
            entries: RwLock::new(entries),
            order: RwLock::new(order),
            active_id: RwLock::new(active_id),
        };
        let _ = hub.persist_registry();
        hub
    }

    pub fn spawn_all_background_loops(self: &Arc<Self>) {
        let states: Vec<(bool, Arc<AppState>)> = self
            .entries
            .read()
            .map(|m| {
                m.values()
                    .map(|e| (e.profile.is_primary, Arc::clone(&e.state)))
                    .collect()
            })
            .unwrap_or_default();
        for (is_primary, st) in states {
            let host = if is_primary {
                None
            } else {
                Some(Arc::clone(&self.primary_state))
            };
            crate::spawn_agent_background_loops(st, host);
        }
        Self::spawn_backchannel_relay(Arc::clone(self));
        Self::spawn_autonomous_backchannel_impulses(Arc::clone(self));
        Self::spawn_peer_dm_relay(Arc::clone(self));
    }

    /// Lightweight pure-Rust background impulse loop (~0 mW idle): periodically checks whether
    /// any agent has strong internal energy/curiosity/social drive and wants to initiate a thought
    /// in the shared Backchannel room on its own. Strictly rate-limited and defaults to QUIET.
    fn spawn_autonomous_backchannel_impulses(hub: Arc<Self>) {
        tokio::spawn(async move {
            let mut last_agent_post: HashMap<String, chrono::DateTime<chrono::Utc>> = HashMap::new();
            // Wait 8 minutes after boot so startup stays quiet and calm
            tokio::time::sleep(Duration::from_secs(480)).await;
            let mut ticker = tokio::time::interval(Duration::from_secs(360));
            loop {
                ticker.tick().await;
                let bc = crate::core::backchannel::load_backchannel(&hub.root_data_dir);
                if !bc.auto_reply {
                    continue;
                }
                let order = hub.order.read().map(|g| g.clone()).unwrap_or_default();
                if order.len() < 2 {
                    continue;
                }
                let now = chrono::Utc::now();
                // Don't interrupt an active room: require >= 25 min of room quiet before an autonomous drop-in
                if let Some(last) = bc.messages.last() {
                    if let Ok(ts) = chrono::DateTime::parse_from_rfc3339(&last.timestamp) {
                        if (now - ts.with_timezone(&chrono::Utc)).num_minutes() < 25 {
                            continue;
                        }
                    }
                }
                let candidates: Vec<(crate::config::AgentProfile, Arc<AppState>)> = hub
                    .entries
                    .read()
                    .map(|map| {
                        order
                            .iter()
                            .filter_map(|id| map.get(id).map(|e| (e.profile.clone(), Arc::clone(&e.state))))
                            .collect()
                    })
                    .unwrap_or_default();

                // Pick the single agent with the highest live internal impulse (energy + drive), respecting >= 45m cooldown
                let mut best: Option<(f64, crate::config::AgentProfile, Arc<AppState>)> = None;
                for (prof, st) in candidates {
                    if let Some(prev) = last_agent_post.get(&prof.id) {
                        if (now - *prev).num_minutes() < 45 {
                            continue;
                        }
                    }
                    let ins = st.insula.lock().await.snapshot(now);
                    if ins.energy < 0.45 {
                        continue;
                    }
                    let impulse = ins.energy * 0.40
                        + ins.curiosity_debt * 0.25
                        + ins.creative_itch * 0.25
                        + (1.0 - ins.social_saturation) * 0.20;
                    if impulse < 0.58 {
                        continue;
                    }
                    if best.as_ref().is_none_or(|(b, _, _)| impulse > *b) {
                        best = Some((impulse, prof, st));
                    }
                }
                let Some((_score, prof, st)) = best else {
                    continue;
                };
                let all_names: Vec<String> = hub
                    .entries
                    .read()
                    .map(|map| {
                        order
                            .iter()
                            .filter_map(|id| map.get(id).map(|e| crate::load_agent_identity(&e.state.db).name))
                            .collect()
                    })
                    .unwrap_or_default();
                let ident = crate::load_agent_identity(&st.db);
                let peers_line = all_names
                    .iter()
                    .filter(|n| **n != ident.name)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ");
                let peers_str = if peers_line.is_empty() {
                    "none yet".to_string()
                } else {
                    peers_line
                };
                match st
                    .compose_backchannel_reply(
                        &peers_str,
                        &bc.messages,
                        crate::core::backchannel::BackchannelAddressMode::AutonomousImpulse,
                        &[],
                    )
                    .await
                {
                    Ok(Some(text)) => {
                        if crate::core::backchannel::append_backchannel_message(
                            &hub.root_data_dir,
                            &prof.id,
                            &ident.name,
                            &prof.accent,
                            ident.avatar_url.clone(),
                            &text,
                            None,
                        )
                        .is_ok()
                        {
                            last_agent_post.insert(prof.id.clone(), now);
                            info!("Autonomous Backchannel impulse posted by '{}'", ident.name);
                        }
                    }
                    Ok(None) => {
                        last_agent_post.insert(prof.id.clone(), now);
                    }
                    Err(err) => warn!("Autonomous Backchannel impulse failed for '{}': {err}", prof.id),
                }
            }
        });
    }

    /// Live event-driven relay for direct 1-on-1 agent-to-agent messages (`<dm to="Name">...</dm>`
    /// or `POST /api/agents/dm`), delivering rich presence cards directly into both dedicated chats.
    fn spawn_peer_dm_relay(hub: Arc<Self>) {
        let mut rx = crate::core::backchannel::peer_dm_bus().subscribe();
        tokio::spawn(async move {
            while let Ok(ev) = rx.recv().await {
                let hub_bg = Arc::clone(&hub);
                tokio::spawn(async move {
                    if let Err(err) = hub_bg.deliver_peer_dm(ev).await {
                        warn!("Peer DM delivery skipped: {err}");
                    }
                });
            }
        });
    }

    fn resolve_agent_by_query(&self, query: &str, exclude_id: &str) -> Option<(crate::config::AgentProfile, Arc<AppState>)> {
        let q = query.trim().trim_start_matches('@').to_ascii_lowercase();
        if q.is_empty() {
            return None;
        }
        let order = self.order.read().map(|g| g.clone()).unwrap_or_default();
        let map = self.entries.read().ok()?;
        for id in &order {
            if id == exclude_id {
                continue;
            }
            if let Some(entry) = map.get(id) {
                let ident_name = crate::load_agent_identity(&entry.state.db).name;
                if id.eq_ignore_ascii_case(&q)
                    || entry.profile.name.eq_ignore_ascii_case(&q)
                    || ident_name.eq_ignore_ascii_case(&q)
                {
                    return Some((entry.profile.clone(), Arc::clone(&entry.state)));
                }
            }
        }
        // Prefix fallback
        for id in &order {
            if id == exclude_id {
                continue;
            }
            if let Some(entry) = map.get(id) {
                let ident_name = crate::load_agent_identity(&entry.state.db)
                    .name
                    .to_ascii_lowercase();
                if ident_name.starts_with(&q) || id.to_ascii_lowercase().starts_with(&q) {
                    return Some((entry.profile.clone(), Arc::clone(&entry.state)));
                }
            }
        }
        None
    }

    async fn deliver_peer_dm(
        self: &Arc<Self>,
        ev: crate::core::backchannel::PeerDmEvent,
    ) -> Result<serde_json::Value, String> {
        let clean_body = ev.content.trim();
        if clean_body.is_empty() {
            return Err("DM content is empty".to_string());
        }
        let Some((target_prof, target_state)) = self.resolve_agent_by_query(&ev.to_query, &ev.from_id) else {
            return Err(format!("peer agent '{}' not found", ev.to_query));
        };
        let target_ident = crate::load_agent_identity(&target_state.db);
        let sender_state = self
            .entries
            .read()
            .ok()
            .and_then(|m| m.get(&ev.from_id).map(|e| Arc::clone(&e.state)));

        // 1. Record outgoing DM card in sender's dedicated chat so the human sees it there too
        if let Some(ref s_st) = sender_state {
            let out_content = crate::core::backchannel::format_peer_dm_chat_content(
                "out",
                &target_prof.id,
                &target_ident.name,
                &target_prof.accent,
                target_ident.avatar_url.as_deref(),
                clean_body,
            );
            let _ = s_st.db.insert_chat_message("assistant", &out_content, Some("peer_dm"), true);
            let _ = s_st
                .emit_activation(
                    "chat_sync",
                    0.9,
                    0.1,
                    format!("DM sent to {}", target_ident.name),
                    clean_body.chars().take(90).collect::<String>(),
                )
                .await;
        }

        // 2. Deliver incoming DM card directly into recipient's dedicated chat with live presence
        let in_content = crate::core::backchannel::format_peer_dm_chat_content(
            "in",
            &ev.from_id,
            &ev.from_name,
            &ev.from_accent,
            ev.from_avatar_url.as_deref(),
            clean_body,
        );
        let _ = target_state
            .db
            .insert_chat_message("assistant", &in_content, Some("peer_dm"), true);
        let _ = target_state
            .emit_activation(
                "chat_sync",
                0.95,
                0.15,
                format!("Direct message from {}", ev.from_name),
                clean_body.chars().take(90).collect::<String>(),
            )
            .await;

        // 3. Let the recipient reply directly back (strict anti-loop cap: max hop 2 = 3 total turns)
        if ev.hop < 2 {
            let recv_prof = target_prof.clone();
            let recv_state = Arc::clone(&target_state);
            let recv_ident = target_ident.clone();
            let incoming = ev.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(1200)).await;
                match recv_state.compose_peer_dm_reply(&incoming).await {
                    Ok(Some(reply_text)) => {
                        let next_ev = crate::core::backchannel::PeerDmEvent {
                            from_id: recv_prof.id.clone(),
                            from_name: recv_ident.name.clone(),
                            from_accent: recv_prof.accent.clone(),
                            from_avatar_url: recv_ident.avatar_url.clone(),
                            to_query: incoming.from_id.clone(),
                            content: reply_text,
                            hop: incoming.hop + 1,
                        };
                        let _ = crate::core::backchannel::peer_dm_bus().send(next_ev);
                    }
                    Ok(None) => {}
                    Err(err) => warn!("Peer DM reply failed for '{}': {err}", recv_prof.id),
                }
            });
        }

        Ok(serde_json::json!({
            "ok": true,
            "from_id": ev.from_id,
            "to_id": target_prof.id,
            "to_name": target_ident.name,
            "hop": ev.hop,
        }))
    }

    fn spawn_backchannel_relay(hub: Arc<Self>) {
        let mut rx = crate::core::backchannel::backchannel_bus().subscribe();
        let relay_busy = Arc::new(std::sync::atomic::AtomicBool::new(false));
        tokio::spawn(async move {
            while let Ok(msg) = rx.recv().await {
                let state = crate::core::backchannel::load_backchannel(&hub.root_data_dir);
                if !state.auto_reply && msg.sender_id != "user" {
                    continue;
                }
                // Hard anti-loop cap: max 4 consecutive agent turns without human input
                let trailing_agent_turns = state
                    .messages
                    .iter()
                    .rev()
                    .take_while(|m| m.sender_id != "user")
                    .count();
                if msg.sender_id != "user" && trailing_agent_turns >= 4 {
                    continue;
                }
                if relay_busy
                    .compare_exchange(
                        false,
                        true,
                        std::sync::atomic::Ordering::SeqCst,
                        std::sync::atomic::Ordering::SeqCst,
                    )
                    .is_err()
                {
                    continue;
                }
                let hub_bg = Arc::clone(&hub);
                let busy_bg = Arc::clone(&relay_busy);
                let trigger_msg = msg.clone();
                tokio::spawn(async move {
                    // Brief human-like pause before another agent jumps in
                    tokio::time::sleep(Duration::from_millis(900)).await;
                    hub_bg.handle_backchannel_trigger(&trigger_msg).await;
                    busy_bg.store(false, std::sync::atomic::Ordering::SeqCst);
                });
            }
        });
    }

    async fn handle_backchannel_trigger(&self, trigger: &crate::core::backchannel::BackchannelMessage) {
        let order = self.order.read().map(|g| g.clone()).unwrap_or_default();
        let candidates: Vec<(crate::config::AgentProfile, Arc<AppState>, String)> = self
            .entries
            .read()
            .map(|map| {
                order
                    .iter()
                    .filter(|id| id.as_str() != trigger.sender_id.as_str())
                    .filter_map(|id| {
                        map.get(id).map(|e| {
                            let ident_name = crate::load_agent_identity(&e.state.db).name;
                            (e.profile.clone(), Arc::clone(&e.state), ident_name)
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        if candidates.is_empty() {
            return;
        }

        // Stage 1 (0 tokens): detect explicitly addressed agents vs uninvolved bystanders.
        let id_name_pairs: Vec<(String, String)> = candidates
            .iter()
            .map(|(p, _, name)| (p.id.clone(), name.clone()))
            .collect();
        let addressed_ids =
            crate::core::backchannel::detect_addressed_agent_ids(&trigger.content, &id_name_pairs);
        let addressed_names: Vec<String> = candidates
            .iter()
            .filter(|(p, _, _)| addressed_ids.contains(&p.id))
            .map(|(_, _, n)| n.clone())
            .collect();

        // Build bounded consultation queue with explicit judgment role per agent so large rooms
        // never turn into noisy pile-ons and uninvolved agents cost 0 tokens.
        let mut plan: Vec<(
            crate::config::AgentProfile,
            Arc<AppState>,
            crate::core::backchannel::BackchannelAddressMode,
            Vec<String>,
        )> = Vec::new();

        if !addressed_ids.is_empty() {
            // Directly addressed agents answer first.
            for (prof, st, _) in &candidates {
                if addressed_ids.contains(&prof.id) {
                    plan.push((
                        prof.clone(),
                        Arc::clone(st),
                        crate::core::backchannel::BackchannelAddressMode::Addressed,
                        Vec::new(),
                    ));
                }
            }
            // Uninvolved bystanders are ONLY even consulted if their 0-token topical relevance
            // against their sandboxes / DMN obsessions / active fabric is genuinely high (>= 0.38),
            // and at most 1 bystander is ever checked — everyone else stays silent at 0 tokens!
            let mut best_bystander: Option<(f32, crate::config::AgentProfile, Arc<AppState>)> = None;
            for (prof, st, _) in &candidates {
                if addressed_ids.contains(&prof.id) {
                    continue;
                }
                let rel = st.compute_backchannel_relevance(&trigger.content).await;
                if rel >= 0.38 && best_bystander.as_ref().is_none_or(|(b, _, _)| rel > *b) {
                    best_bystander = Some((rel, prof.clone(), Arc::clone(st)));
                }
            }
            if let Some((_rel, prof, st)) = best_bystander {
                plan.push((
                    prof,
                    st,
                    crate::core::backchannel::BackchannelAddressMode::Bystander,
                    addressed_names.clone(),
                ));
            }
        } else {
            // Open room message (no specific agent named): score by 0-token topical relevance +
            // recent conversational continuity, then consult at most 2 (human msg) or 1 (agent msg).
            let bc_now = crate::core::backchannel::load_backchannel(&self.root_data_dir);
            let recent_speakers: Vec<String> = bc_now
                .messages
                .iter()
                .rev()
                .take(4)
                .map(|m| m.sender_id.clone())
                .collect();
            let mut scored: Vec<(f32, crate::config::AgentProfile, Arc<AppState>)> = Vec::new();
            for (prof, st, _) in &candidates {
                let mut rel = st.compute_backchannel_relevance(&trigger.content).await;
                if recent_speakers.contains(&prof.id) {
                    rel += 0.15;
                }
                scored.push((rel, prof.clone(), Arc::clone(st)));
            }
            scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
            let consult_cap = if trigger.sender_id == "user" { 2 } else { 1 };
            for (_rel, prof, st) in scored.into_iter().take(consult_cap) {
                plan.push((
                    prof,
                    st,
                    crate::core::backchannel::BackchannelAddressMode::OpenRoom,
                    Vec::new(),
                ));
            }
        }

        let max_responders = if trigger.sender_id == "user" {
            if !addressed_ids.is_empty() {
                (addressed_ids.len() + 1).min(3)
            } else {
                2
            }
        } else if !addressed_ids.is_empty() {
            addressed_ids.len().min(2)
        } else {
            1
        };

        let all_names: Vec<String> = self
            .entries
            .read()
            .map(|map| {
                order
                    .iter()
                    .filter_map(|id| map.get(id).map(|e| crate::load_agent_identity(&e.state.db).name))
                    .collect()
            })
            .unwrap_or_default();

        let mut responded = 0usize;
        for (prof, st, mode, others) in plan {
            if responded >= max_responders {
                break;
            }
            let bc_state = crate::core::backchannel::load_backchannel(&self.root_data_dir);
            let ident = crate::load_agent_identity(&st.db);
            let peers_line = all_names
                .iter()
                .filter(|n| **n != ident.name)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            let peers_str = if peers_line.is_empty() {
                "none yet".to_string()
            } else {
                peers_line
            };
            match st
                .compose_backchannel_reply(&peers_str, &bc_state.messages, mode, &others)
                .await
            {
                Ok(Some(reply_text)) => {
                    if crate::core::backchannel::append_backchannel_message(
                        &self.root_data_dir,
                        &prof.id,
                        &ident.name,
                        &prof.accent,
                        ident.avatar_url.clone(),
                        &reply_text,
                        Some(trigger.id),
                    )
                    .is_ok()
                    {
                        responded += 1;
                    }
                }
                Ok(None) => {}
                Err(err) => warn!("Backchannel reply failed for '{}': {err}", prof.id),
            }
        }
    }

    fn persist_registry(&self) -> Result<(), String> {
        let order = self.order.read().map(|g| g.clone()).unwrap_or_default();
        let active_id = self
            .active_id
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "primary".to_string());
        let agents = self
            .entries
            .read()
            .map(|map| {
                order
                    .iter()
                    .filter_map(|id| map.get(id).map(|e| e.profile.clone()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        crate::config::save_agent_registry(
            &self.root_data_dir,
            &crate::config::AgentRegistry { active_id, agents },
        )
    }

    fn router_for(&self, requested_id: Option<&str>) -> Router {
        let active = self
            .active_id
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "primary".to_string());
        let target_id = requested_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(active.as_str());
        if let Ok(map) = self.entries.read() {
            if let Some(entry) = map.get(target_id) {
                return entry.router.clone();
            }
            if let Some(primary) = map.get("primary") {
                return primary.router.clone();
            }
        }
        build_companion_router(Arc::clone(&self.primary_state))
    }
}

#[derive(Deserialize)]
struct CreateAgentPayload {
    name: String,
    tagline: Option<String>,
    accent: Option<String>,
    preset: Option<String>,
    #[serde(default = "default_true_flag")]
    activate: bool,
}

fn default_true_flag() -> bool {
    true
}

async fn api_agents_list(State(hub): State<Arc<AgentHub>>) -> Json<serde_json::Value> {
    let active_id = hub
        .active_id
        .read()
        .map(|g| g.clone())
        .unwrap_or_else(|_| "primary".to_string());
    let order = hub.order.read().map(|g| g.clone()).unwrap_or_default();
    let entries: Vec<(crate::config::AgentProfile, Arc<AppState>)> = hub
        .entries
        .read()
        .map(|map| {
            order
                .iter()
                .filter_map(|id| {
                    map.get(id)
                        .map(|e| (e.profile.clone(), Arc::clone(&e.state)))
                })
                .collect()
        })
        .unwrap_or_default();

    let mut list = Vec::with_capacity(entries.len());
    for (prof, st) in entries {
        let ident = crate::load_agent_identity(&st.db);
        let eff = st.settings.effective();
        let cells_count = st.fabric.lock().await.state.cells.len();
        list.push(serde_json::json!({
            "id": prof.id,
            "name": if ident.name.trim().is_empty() { prof.name } else { ident.name },
            "tagline": prof.tagline.or(ident.tagline),
            "accent": prof.accent,
            "is_primary": prof.is_primary,
            "active": prof.id == active_id,
            "avatar_url": ident.avatar_url,
            "cells_count": cells_count,
            "sandboxes_count": eff.sandboxes.len(),
            "connections": eff.connections,
        }));
    }
    Json(serde_json::json!({
        "active_id": active_id,
        "agents": list,
    }))
}

async fn api_agents_create(
    State(hub): State<Arc<AgentHub>>,
    Json(body): Json<CreateAgentPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let name = body.name.trim();
    if name.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Agent name is required.".to_string()));
    }
    let mut slug = crate::config::sanitize_sandbox_slug(name);
    if slug.is_empty() || slug == "primary" {
        slug = format!("agent-{}", chrono::Utc::now().timestamp() % 10000);
    }
    {
        let map = hub
            .entries
            .read()
            .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "registry lock poisoned".to_string()))?;
        if map.contains_key(&slug) {
            slug = format!("{slug}-{}", chrono::Utc::now().timestamp() % 1000);
        }
    }

    let accent = body
        .accent
        .as_deref()
        .map(str::trim)
        .filter(|s| s.starts_with('#') && s.len() <= 9)
        .unwrap_or("#a78bfa")
        .to_string();
    let tagline = body
        .tagline
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let preset = body.preset.as_deref().unwrap_or("researcher");

    let profile = crate::config::AgentProfile {
        id: slug.clone(),
        name: name.chars().take(40).collect(),
        tagline: tagline.clone(),
        accent: accent.clone(),
        is_primary: false,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    let dir = crate::config::agent_data_dir(&hub.root_data_dir, &profile);
    let cfg_path = dir.join("subcore.config.json");
    let mut file_cfg = crate::config::SubcoreFileConfig::default();
    file_cfg.onboarding_completed = true;
    file_cfg.user_name = Some(hub.primary_state.settings.effective_user_name());
    file_cfg.agent_name = Some(profile.name.clone());
    file_cfg.agent_tagline = tagline.clone();
    file_cfg.connections = crate::config::ConnectionsConfig::for_preset(preset);
    file_cfg.mock_hardware = Some(hub.primary_state.settings.effective().mock_hardware);
    crate::config::save_file_config(&cfg_path, &file_cfg)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    let agent_settings =
        crate::config::Settings::for_agent_dir(&hub.primary_state.settings, &profile, &dir);
    let st = Arc::new(
        AppState::new(agent_settings).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?,
    );
    if let Some(ref tl) = tagline {
        let mut ident = crate::load_agent_identity(&st.db);
        ident.name = profile.name.clone();
        ident.tagline = Some(tl.clone());
        crate::save_agent_identity(&st.db, &ident);
    }
    let router = build_companion_router(Arc::clone(&st));
    crate::spawn_agent_background_loops(Arc::clone(&st), Some(Arc::clone(&hub.primary_state)));

    {
        let mut map = hub
            .entries
            .write()
            .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "registry lock poisoned".to_string()))?;
        map.insert(
            slug.clone(),
            AgentRuntimeEntry {
                profile: profile.clone(),
                state: st,
                router,
            },
        );
    }
    if let Ok(mut ord) = hub.order.write() {
        if !ord.contains(&slug) {
            ord.push(slug.clone());
        }
    }
    if body.activate {
        if let Ok(mut act) = hub.active_id.write() {
            *act = slug.clone();
        }
    }
    let _ = hub.persist_registry();
    Ok(Json(serde_json::json!({
        "ok": true,
        "agent": profile,
        "active_id": hub.active_id.read().map(|g| g.clone()).unwrap_or(slug),
    })))
}

async fn api_agents_activate(
    State(hub): State<Arc<AgentHub>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let exists = hub
        .entries
        .read()
        .map(|m| m.contains_key(&id))
        .unwrap_or(false);
    if !exists {
        return Err((StatusCode::NOT_FOUND, format!("Agent '{id}' not found.")));
    }
    if let Ok(mut act) = hub.active_id.write() {
        *act = id.clone();
    }
    let _ = hub.persist_registry();
    Ok(Json(serde_json::json!({ "ok": true, "active_id": id })))
}

async fn api_agents_delete(
    State(hub): State<Arc<AgentHub>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    if id == "primary" {
        return Err((
            StatusCode::BAD_REQUEST,
            "Cannot remove the primary agent.".to_string(),
        ));
    }
    let removed = hub
        .entries
        .write()
        .map(|mut m| m.remove(&id).is_some())
        .unwrap_or(false);
    if !removed {
        return Err((StatusCode::NOT_FOUND, format!("Agent '{id}' not found.")));
    }
    if let Ok(mut ord) = hub.order.write() {
        ord.retain(|x| x != &id);
    }
    if let Ok(mut act) = hub.active_id.write() {
        if *act == id {
            *act = "primary".to_string();
        }
    }
    let _ = hub.persist_registry();
    Ok(Json(serde_json::json!({ "ok": true, "removed": id })))
}

fn extract_requested_agent_id(req: &Request<Body>) -> Option<String> {
    if let Some(h) = req
        .headers()
        .get("x-subcore-agent")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(h.to_string());
    }
    if let Some(q) = req.uri().query() {
        for pair in q.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                if k == "agent" && !v.trim().is_empty() {
                    return Some(v.trim().to_string());
                }
            }
        }
    }
    None
}

async fn dispatch_to_agent(State(hub): State<Arc<AgentHub>>, req: Request<Body>) -> Response {
    let req_agent = extract_requested_agent_id(&req);
    let router = hub.router_for(req_agent.as_deref());
    match router.oneshot(req).await {
        Ok(resp) => resp,
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Agent dispatch error: {err}"),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct BackchannelSendPayload {
    text: String,
}

#[derive(Deserialize, Default)]
struct BackchannelSparkPayload {
    #[serde(default)]
    agent_id: Option<String>,
}

#[derive(Deserialize)]
struct BackchannelSettingsPayload {
    auto_reply: bool,
}

async fn api_backchannel_get(State(hub): State<Arc<AgentHub>>) -> Json<serde_json::Value> {
    let bc = crate::core::backchannel::load_backchannel(&hub.root_data_dir);
    let order = hub.order.read().map(|g| g.clone()).unwrap_or_default();
    let participants: Vec<serde_json::Value> = hub
        .entries
        .read()
        .map(|map| {
            order
                .iter()
                .filter_map(|id| {
                    map.get(id).map(|e| {
                        let ident = crate::load_agent_identity(&e.state.db);
                        serde_json::json!({
                            "id": e.profile.id,
                            "name": if ident.name.trim().is_empty() { e.profile.name.clone() } else { ident.name },
                            "tagline": e.profile.tagline.clone().or(ident.tagline),
                            "accent": e.profile.accent,
                            "avatar_url": ident.avatar_url,
                        })
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    Json(serde_json::json!({
        "auto_reply": bc.auto_reply,
        "messages": bc.messages,
        "participants": participants,
    }))
}

async fn api_backchannel_send(
    State(hub): State<Arc<AgentHub>>,
    Json(body): Json<BackchannelSendPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let user_name = hub.primary_state.settings.effective_user_name();
    let msg = crate::core::backchannel::append_backchannel_message(
        &hub.root_data_dir,
        "user",
        &user_name,
        "#e4e4e7",
        None,
        &body.text,
        None,
    )
    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "message": msg })))
}

async fn api_backchannel_spark(
    State(hub): State<Arc<AgentHub>>,
    Json(body): Json<BackchannelSparkPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let order = hub.order.read().map(|g| g.clone()).unwrap_or_default();
    let bc = crate::core::backchannel::load_backchannel(&hub.root_data_dir);
    let last_sender = bc.messages.last().map(|m| m.sender_id.as_str()).unwrap_or("");

    let picked: Option<(crate::config::AgentProfile, Arc<AppState>)> = hub
        .entries
        .read()
        .ok()
        .and_then(|map| {
            if let Some(req_id) = body.agent_id.as_deref() {
                return map
                    .get(req_id)
                    .map(|e| (e.profile.clone(), Arc::clone(&e.state)));
            }
            // Prefer an agent who didn't speak last
            order
                .iter()
                .find(|id| id.as_str() != last_sender)
                .or_else(|| order.first())
                .and_then(|id| map.get(id).map(|e| (e.profile.clone(), Arc::clone(&e.state))))
        });

    let Some((prof, st)) = picked else {
        return Err((StatusCode::BAD_REQUEST, "No agents available.".to_string()));
    };
    let all_names: Vec<String> = hub
        .entries
        .read()
        .map(|map| {
            order
                .iter()
                .filter_map(|id| map.get(id).map(|e| crate::load_agent_identity(&e.state.db).name))
                .collect()
        })
        .unwrap_or_default();
    let ident = crate::load_agent_identity(&st.db);
    let peers_line = all_names
        .iter()
        .filter(|n| **n != ident.name)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    let peers_str = if peers_line.is_empty() {
        "none yet".to_string()
    } else {
        peers_line
    };

    let Some(text) = st
        .compose_backchannel_reply(
            &peers_str,
            &bc.messages,
            crate::core::backchannel::BackchannelAddressMode::AutonomousImpulse,
            &[],
        )
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?
    else {
        return Ok(Json(serde_json::json!({ "ok": true, "message": null })));
    };
    let msg = crate::core::backchannel::append_backchannel_message(
        &hub.root_data_dir,
        &prof.id,
        &ident.name,
        &prof.accent,
        ident.avatar_url.clone(),
        &text,
        None,
    )
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "message": msg })))
}

async fn api_backchannel_settings(
    State(hub): State<Arc<AgentHub>>,
    Json(body): Json<BackchannelSettingsPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let mut bc = crate::core::backchannel::load_backchannel(&hub.root_data_dir);
    bc.auto_reply = body.auto_reply;
    crate::core::backchannel::save_backchannel(&hub.root_data_dir, &bc)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "auto_reply": bc.auto_reply })))
}

async fn api_backchannel_clear(
    State(hub): State<Arc<AgentHub>>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let mut bc = crate::core::backchannel::load_backchannel(&hub.root_data_dir);
    bc.messages.clear();
    crate::core::backchannel::save_backchannel(&hub.root_data_dir, &bc)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn api_hub_gallery(
    State(hub): State<Arc<AgentHub>>,
    AxumPath(rel_path): AxumPath<String>,
    Query(params): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let trimmed = rel_path.trim_start_matches('/');
    if trimmed.is_empty()
        || trimmed.contains("..")
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        return (StatusCode::BAD_REQUEST, "invalid gallery path").into_response();
    }

    // Prefer the explicitly requested agent (`?agent=` / `X-Subcore-Agent` / active agent),
    // then fall back across every registered agent's gallery_dir so cross-agent avatars
    // (sidebar rail, Backchannel room, iOS app) never break regardless of active selection.
    let preferred_id = params
        .get("agent")
        .map(String::as_str)
        .or_else(|| headers.get("x-subcore-agent").and_then(|v| v.to_str().ok()))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| {
            hub.active_id
                .read()
                .map(|g| g.clone())
                .unwrap_or_else(|_| "primary".to_string())
        });

    let mut candidate_dirs: Vec<PathBuf> = Vec::new();
    if let Ok(map) = hub.entries.read() {
        if let Some(pref) = map.get(&preferred_id) {
            candidate_dirs.push(pref.state.settings.gallery_dir.clone());
        }
        let order = hub.order.read().map(|g| g.clone()).unwrap_or_default();
        for id in order {
            if id == preferred_id {
                continue;
            }
            if let Some(entry) = map.get(&id) {
                let d = entry.state.settings.gallery_dir.clone();
                if !candidate_dirs.contains(&d) {
                    candidate_dirs.push(d);
                }
            }
        }
        for (id, entry) in map.iter() {
            if *id == preferred_id {
                continue;
            }
            let d = entry.state.settings.gallery_dir.clone();
            if !candidate_dirs.contains(&d) {
                candidate_dirs.push(d);
            }
        }
    }
    if candidate_dirs.is_empty() {
        candidate_dirs.push(hub.primary_state.settings.gallery_dir.clone());
    }

    let mut resolved: Option<PathBuf> = None;
    for dir in candidate_dirs {
        let candidate = dir.join(trimmed);
        if candidate.is_file() {
            resolved = Some(candidate);
            break;
        }
    }
    let Some(file_path) = resolved else {
        return (StatusCode::NOT_FOUND, "gallery asset not found").into_response();
    };

    let bytes = match tokio::fs::read(&file_path).await {
        Ok(b) => b,
        Err(_) => return (StatusCode::NOT_FOUND, "gallery asset unreadable").into_response(),
    };
    let mime = match file_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("svg") => "image/svg+xml; charset=utf-8",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("avif") => "image/avif",
        Some("ico") => "image/x-icon",
        _ => "application/octet-stream",
    };

    let mut resp = Response::new(Body::from(bytes));
    resp.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=300"),
    );
    resp
}

async fn api_hub_sandbox_file(
    State(hub): State<Arc<AgentHub>>,
    AxumPath(rel_path): AxumPath<String>,
    Query(params): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let trimmed = rel_path.trim_start_matches('/');
    if trimmed.is_empty()
        || trimmed.contains("..")
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        return (StatusCode::BAD_REQUEST, "invalid sandbox path").into_response();
    }

    let preferred_id = params
        .get("agent")
        .map(String::as_str)
        .or_else(|| headers.get("x-subcore-agent").and_then(|v| v.to_str().ok()))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| {
            hub.active_id
                .read()
                .map(|g| g.clone())
                .unwrap_or_else(|_| "primary".to_string())
        });

    let (first_seg, rest_seg) = match trimmed.split_once('/') {
        Some((a, b)) => (a, b),
        None => (trimmed, "index.html"),
    };

    let mut ordered_states: Vec<Arc<AppState>> = Vec::new();
    if let Ok(map) = hub.entries.read() {
        if let Some(pref) = map.get(&preferred_id) {
            ordered_states.push(Arc::clone(&pref.state));
        }
        let order = hub.order.read().map(|g| g.clone()).unwrap_or_default();
        for id in order {
            if id == preferred_id {
                continue;
            }
            if let Some(entry) = map.get(&id) {
                ordered_states.push(Arc::clone(&entry.state));
            }
        }
    }
    if ordered_states.is_empty() {
        ordered_states.push(Arc::clone(&hub.primary_state));
    }

    let mut resolved: Option<PathBuf> = None;
    // 1. Check registered sandboxes (including shared_path co-working sandboxes!)
    'outer: for st in &ordered_states {
        let eff = st.settings.effective();
        for sb in &eff.sandboxes {
            if sb.dir == first_seg || sb.id == first_seg {
                let base = sb.resolve_dir(&st.settings.sandbox_dir);
                let mut candidate = base.join(rest_seg);
                if candidate.is_dir() {
                    candidate = candidate.join("index.html");
                }
                if candidate.is_file() {
                    resolved = Some(candidate);
                    break 'outer;
                }
            }
        }
        // 2. Direct lookup under this agent's sandbox_dir
        let mut direct = st.settings.sandbox_dir.join(trimmed);
        if direct.is_dir() {
            direct = direct.join("index.html");
        }
        if direct.is_file() {
            resolved = Some(direct);
            break 'outer;
        }
    }

    let Some(file_path) = resolved else {
        return (StatusCode::NOT_FOUND, "sandbox asset not found").into_response();
    };
    let bytes = match tokio::fs::read(&file_path).await {
        Ok(b) => b,
        Err(_) => return (StatusCode::NOT_FOUND, "sandbox asset unreadable").into_response(),
    };
    let mime = match file_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("html") | Some("htm") => "text/html; charset=utf-8",
        Some("js") | Some("mjs") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml; charset=utf-8",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("wasm") => "application/wasm",
        Some("txt") | Some("md") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    };
    let mut resp = Response::new(Body::from(bytes));
    resp.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    resp
}

fn resolve_hub_agent_state(
    hub: &AgentHub,
    headers: &HeaderMap,
    params: &HashMap<String, String>,
) -> (String, Arc<AppState>) {
    let requested = params
        .get("agent")
        .map(String::as_str)
        .or_else(|| headers.get("x-subcore-agent").and_then(|v| v.to_str().ok()))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| {
            hub.active_id
                .read()
                .map(|g| g.clone())
                .unwrap_or_else(|_| "primary".to_string())
        });
    if let Ok(map) = hub.entries.read() {
        if let Some(entry) = map.get(&requested) {
            return (entry.profile.id.clone(), Arc::clone(&entry.state));
        }
        if let Some(primary) = map.get("primary") {
            return (primary.profile.id.clone(), Arc::clone(&primary.state));
        }
    }
    ("primary".to_string(), Arc::clone(&hub.primary_state))
}

async fn api_hub_sandboxes_list(
    State(hub): State<Arc<AgentHub>>,
    Query(params): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Json<serde_json::Value> {
    let (_agent_id, state) = resolve_hub_agent_state(&hub, &headers, &params);
    let mut val = api_sandboxes_list(State(Arc::clone(&state))).await.0;

    // Enrich each sandbox with live `shared_agents` (every agent whose config points at the exact
    // same canonical directory on disk) so the UI displays co-workers and sharing state accurately.
    let mut dir_to_agents: HashMap<String, Vec<serde_json::Value>> = HashMap::new();
    let order = hub.order.read().map(|g| g.clone()).unwrap_or_default();
    if let Ok(map) = hub.entries.read() {
        for id in &order {
            if let Some(entry) = map.get(id) {
                let ident = crate::load_agent_identity(&entry.state.db);
                let eff = entry.state.settings.effective();
                for sb in &eff.sandboxes {
                    let key = sb.canonical_dir_key(&entry.state.settings.sandbox_dir);
                    dir_to_agents.entry(key).or_default().push(serde_json::json!({
                        "id": entry.profile.id,
                        "name": ident.name,
                        "accent": entry.profile.accent,
                        "avatar_url": ident.avatar_url,
                    }));
                }
            }
        }
    }

    let eff = state.settings.effective();
    if let Some(arr) = val.get_mut("sandboxes").and_then(|v| v.as_array_mut()) {
        for item in arr.iter_mut() {
            if let Some(sb_id) = item.get("id").and_then(|v| v.as_str()) {
                if let Some(sb_cfg) = eff.sandboxes.iter().find(|s| s.id == sb_id) {
                    let key = sb_cfg.canonical_dir_key(&state.settings.sandbox_dir);
                    let shared_agents = dir_to_agents.get(&key).cloned().unwrap_or_default();
                    let is_shared = shared_agents.len() > 1 || sb_cfg.shared_path.is_some();
                    if let Some(obj) = item.as_object_mut() {
                        obj.insert("shared_agents".to_string(), serde_json::Value::Array(shared_agents));
                        obj.insert("is_shared".to_string(), serde_json::Value::Bool(is_shared));
                    }
                }
            }
        }
    }
    Json(val)
}

#[derive(Deserialize)]
struct HubSandboxUpsertPayload {
    #[serde(flatten)]
    sandbox: crate::config::SandboxAppConfig,
    #[serde(default)]
    share_with: Vec<String>,
}

async fn api_hub_sandboxes_upsert(
    State(hub): State<Arc<AgentHub>>,
    Query(params): Query<HashMap<String, String>>,
    headers: HeaderMap,
    Json(body): Json<HubSandboxUpsertPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (owner_id, owner_state) = resolve_hub_agent_state(&hub, &headers, &params);
    let mut saved = crate::config::upsert_sandbox_config(
        &owner_state.settings.config_path,
        &owner_state.settings.sandbox_dir,
        body.sandbox,
    )
    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;

    if !body.share_with.is_empty() {
        let abs_dir = saved.resolve_dir(&owner_state.settings.sandbox_dir);
        let canonical = std::fs::canonicalize(&abs_dir)
            .unwrap_or(abs_dir)
            .to_string_lossy()
            .to_string();
        if saved.shared_path.is_none() {
            saved.shared_path = Some(canonical.clone());
            let _ = crate::config::upsert_sandbox_config(
                &owner_state.settings.config_path,
                &owner_state.settings.sandbox_dir,
                saved.clone(),
            );
        }
        for target_id in &body.share_with {
            if target_id == &owner_id {
                continue;
            }
            let target_opt = hub
                .entries
                .read()
                .ok()
                .and_then(|m| m.get(target_id).map(|e| Arc::clone(&e.state)));
            if let Some(target_st) = target_opt {
                let mut shared_copy = saved.clone();
                shared_copy.shared_path = Some(canonical.clone());
                let _ = crate::config::upsert_sandbox_config(
                    &target_st.settings.config_path,
                    &target_st.settings.sandbox_dir,
                    shared_copy,
                );
            }
        }
    }
    Ok(Json(serde_json::json!({ "ok": true, "sandbox": saved })))
}

#[derive(Deserialize)]
struct ShareSandboxPayload {
    /// Complete list of peer agent IDs (excluding or including owner) that should have read/write
    /// access to this sandbox.
    agent_ids: Vec<String>,
}

async fn api_hub_sandbox_share(
    State(hub): State<Arc<AgentHub>>,
    AxumPath(sandbox_id): AxumPath<String>,
    Query(params): Query<HashMap<String, String>>,
    headers: HeaderMap,
    Json(body): Json<ShareSandboxPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (owner_id, owner_state) = resolve_hub_agent_state(&hub, &headers, &params);
    let slug = crate::config::sanitize_sandbox_slug(&sandbox_id);
    let owner_eff = owner_state.settings.effective();
    let Some(mut source_sb) = owner_eff.sandboxes.into_iter().find(|s| s.id == slug) else {
        return Err((StatusCode::NOT_FOUND, format!("sandbox '{slug}' not found")));
    };

    let resolved_dir = source_sb.resolve_dir(&owner_state.settings.sandbox_dir);
    let _ = std::fs::create_dir_all(&resolved_dir);
    let canonical_path = std::fs::canonicalize(&resolved_dir)
        .unwrap_or(resolved_dir)
        .to_string_lossy()
        .to_string();

    let desired_set: std::collections::HashSet<String> = body
        .agent_ids
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    // Ensure the source sandbox keeps its canonical shared_path when shared with >= 1 peer
    let has_other_peers = desired_set.iter().any(|id| id != &owner_id);
    source_sb.shared_path = if has_other_peers {
        Some(canonical_path.clone())
    } else {
        source_sb.shared_path
    };
    let _ = crate::config::upsert_sandbox_config(
        &owner_state.settings.config_path,
        &owner_state.settings.sandbox_dir,
        source_sb.clone(),
    );

    let all_entries: Vec<(String, Arc<AppState>)> = hub
        .entries
        .read()
        .map(|m| m.iter().map(|(id, e)| (id.clone(), Arc::clone(&e.state))).collect())
        .unwrap_or_default();

    let mut shared_with: Vec<String> = vec![owner_id.clone()];
    for (peer_id, peer_state) in all_entries {
        if peer_id == owner_id {
            continue;
        }
        let want = desired_set.contains(&peer_id);
        let peer_eff = peer_state.settings.effective();
        let existing_same = peer_eff.sandboxes.iter().find(|s| {
            s.canonical_dir_key(&peer_state.settings.sandbox_dir) == canonical_path
                || s.id == source_sb.id
        });
        if want {
            let mut copy = source_sb.clone();
            copy.shared_path = Some(canonical_path.clone());
            let _ = crate::config::upsert_sandbox_config(
                &peer_state.settings.config_path,
                &peer_state.settings.sandbox_dir,
                copy,
            );
            shared_with.push(peer_id);
        } else if let Some(ex) = existing_same {
            if ex.canonical_dir_key(&peer_state.settings.sandbox_dir) == canonical_path {
                let _ = crate::config::remove_sandbox_config(
                    &peer_state.settings.config_path,
                    &ex.id,
                );
            }
        }
    }

    Ok(Json(serde_json::json!({
        "ok": true,
        "sandbox_id": source_sb.id,
        "shared_path": canonical_path,
        "shared_with": shared_with,
    })))
}

#[derive(Deserialize)]
struct PeerDmPayload {
    from_agent_id: Option<String>,
    to: String,
    text: String,
}

async fn api_agents_dm(
    State(hub): State<Arc<AgentHub>>,
    Query(params): Query<HashMap<String, String>>,
    headers: HeaderMap,
    Json(body): Json<PeerDmPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (default_from_id, default_state) = resolve_hub_agent_state(&hub, &headers, &params);
    let from_id = body
        .from_agent_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or(default_from_id);
    let (from_prof, from_state) = hub
        .entries
        .read()
        .ok()
        .and_then(|m| m.get(&from_id).map(|e| (e.profile.clone(), Arc::clone(&e.state))))
        .unwrap_or_else(|| {
            let prof = crate::config::AgentProfile {
                id: "primary".to_string(),
                name: "Subcore".to_string(),
                tagline: None,
                accent: "#38bdf8".to_string(),
                is_primary: true,
                created_at: chrono::Utc::now().to_rfc3339(),
            };
            (prof, default_state)
        });
    let from_ident = crate::load_agent_identity(&from_state.db);
    let ev = crate::core::backchannel::PeerDmEvent {
        from_id: from_prof.id,
        from_name: from_ident.name,
        from_accent: from_prof.accent,
        from_avatar_url: from_ident.avatar_url,
        to_query: body.to,
        content: body.text,
        hop: 0,
    };
    let res = hub
        .deliver_peer_dm(ev)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(res))
}

pub fn build_hub_router(hub: Arc<AgentHub>) -> Router {
    Router::new()
        .route("/gallery/{*path}", get(api_hub_gallery))
        .route("/sandbox/{*path}", get(api_hub_sandbox_file))
        .route(
            "/api/sandboxes",
            get(api_hub_sandboxes_list).post(api_hub_sandboxes_upsert),
        )
        .route("/api/sandboxes/{id}/share", post(api_hub_sandbox_share))
        .route("/api/agents", get(api_agents_list).post(api_agents_create))
        .route("/api/agents/dm", post(api_agents_dm))
        .route("/api/agents/{id}/activate", post(api_agents_activate))
        .route("/api/agents/{id}", delete(api_agents_delete))
        .route("/api/backchannel", get(api_backchannel_get))
        .route("/api/backchannel/send", post(api_backchannel_send))
        .route("/api/backchannel/spark", post(api_backchannel_spark))
        .route("/api/backchannel/settings", post(api_backchannel_settings))
        .route("/api/backchannel/clear", post(api_backchannel_clear))
        .fallback(dispatch_to_agent)
        .layer(middleware::from_fn(tauri_cors_middleware))
        .with_state(hub)
}

pub async fn start_companion_hub_server(hub: Arc<AgentHub>) {
    let port = hub.primary_state.settings.api_port;
    let router = build_hub_router(hub);

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => {
            info!(
                "Subcore multi-agent HTTP server listening on http://127.0.0.1:{port} (ready for Tailscale)"
            );
            if let Err(err) = axum::serve(listener, router).await {
                warn!("Companion HTTP server exited: {err}");
            }
        }
        Err(err) => {
            warn!("Could not bind companion HTTP server on port {port}: {err}");
        }
    }
}

pub async fn start_companion_server(app_state: Arc<AppState>) {
    let hub = Arc::new(AgentHub::boot(app_state));
    start_companion_hub_server(hub).await;
}
