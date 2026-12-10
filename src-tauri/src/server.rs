use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;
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
use crate::core::reframe::PerceptualReframe;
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

async fn api_broca_status(
    State(state): State<Arc<AppState>>,
) -> Json<crate::core::broca::BrocaStatusSnapshot> {
    let br = state.broca_runtime.lock().await;
    Json(br.snapshot(&state.settings))
}

#[derive(Debug, Deserialize)]
struct BrocaModePayload {
    mode: String,
}

async fn api_broca_set_mode(
    State(state): State<Arc<AppState>>,
    Json(body): Json<BrocaModePayload>,
) -> Json<crate::core::broca::BrocaStatusSnapshot> {
    let new_mode = crate::core::broca::BrocaMode::from_str_lossy(&body.mode);
    let snap = {
        let mut br = state.broca_runtime.lock().await;
        br.mode = new_mode;
        let _ = state
            .db
            .set_kv(crate::core::broca::BROCA_MODE_KV_KEY, new_mode.as_str());
        br.snapshot(&state.settings)
    };
    state
        .emit_activation(
            "broca",
            0.80,
            0.30,
            format!("Broca mode -> {}", new_mode.as_str()),
            "Live articulator swap",
        )
        .await;
    Json(snap)
}

async fn api_broca_align_fabric(
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let labels = state.fabric.lock().await.cell_labels_for_reindex();
    if labels.is_empty() {
        return Ok(Json(serde_json::json!({ "aligned": 0 })));
    }
    let vecs = crate::cortex::small_model::SmallModel::wernicke_encode_batch(
        &state.settings,
        &labels,
    )
    .await
    .ok_or_else(|| (StatusCode::SERVICE_UNAVAILABLE, "Wernicke latent server unavailable".to_string()))?;
    let count = {
        let mut fab = state.fabric.lock().await;
        let n = fab.apply_wernicke_centroids(&vecs);
        fab.save(&state.db);
        n
    };
    state
        .emit_activation(
            "wernicke",
            0.88,
            0.40,
            format!("Unified {count} cells into neural 64-D space"),
            "Zero hash/neural mismatch",
        )
        .await;
    Ok(Json(serde_json::json!({ "aligned": count })))
}

#[derive(Debug, Deserialize, Default)]
struct SleepConsolidatePayload {
    steps: Option<u32>,
}

async fn api_broca_sleep_consolidate(
    State(state): State<Arc<AppState>>,
    Json(body): Json<SleepConsolidatePayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    // Gather recent high-salience lived exchanges (no hardcoded identity prompts — learns purely
    // from lived chat history!).
    let msgs = state.db.get_recent_messages(60).unwrap_or_default();
    let mut examples: Vec<serde_json::Value> = Vec::new();
    for i in 1..msgs.len() {
        if msgs[i].role != "assistant" {
            continue;
        }
        let reply = msgs[i].content.trim();
        if reply.len() < 18
            || reply.len() > 600
            || reply.contains("[[action_card:")
            || reply.contains("[[bsky_post:")
            || reply.contains("Bedroom light")
            || reply.contains("Holy chaos—")
            || reply.contains("in the fray")
            || reply.contains("flexing the same wild energy")
            || reply.contains("glitching, but I’m not erasing")
            || reply.contains("Call me... **Echo**")
            || reply.contains("A beat of silence")
        {
            continue;
        }
        // Collect preceding 1-3 turns ending on a user message
        let mut turns: Vec<serde_json::Value> = Vec::new();
        let start = i.saturating_sub(3);
        for m in &msgs[start..i] {
            let c = m.content.trim();
            if c.is_empty() || c.contains("[[action_card:") || c.contains("[[bsky_post:") {
                continue;
            }
            turns.push(serde_json::json!({ "role": m.role, "content": c }));
        }
        while turns
            .last()
            .and_then(|v| v.get("role").and_then(|r| r.as_str()))
            != Some("user")
            && !turns.is_empty()
        {
            turns.pop();
        }
        if turns.is_empty() {
            continue;
        }
        let next_user = msgs
            .get(i + 1)
            .filter(|m| m.role == "user")
            .map(|m| m.content.trim().to_string())
            .unwrap_or_default();
        examples.push(serde_json::json!({
            "turns": turns,
            "reply": reply,
            "next_user": next_user,
        }));
    }
    let steps = body.steps.unwrap_or(8).clamp(2, 16);
    let res = crate::cortex::small_model::SmallModel::sleep_consolidate_broca(
        &state.settings,
        &examples,
        steps,
    )
    .await
    .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))?;
    state
        .emit_activation(
            "sleep",
            0.90,
            0.50,
            "Neocortical sleep consolidation complete",
            format!(
                "{} lived turns replayed in {} steps",
                examples.len(),
                steps
            ),
        )
        .await;
    Ok(Json(res))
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
    let limit = q.limit.unwrap_or(12).clamp(1, 50);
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
    let limit = q.limit.unwrap_or(15).clamp(1, 50);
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

const ORGANISM_TELEMETRY_KV_KEY: &str = "organism_telemetry_v1";

fn organism_dir(state: &AppState) -> std::path::PathBuf {
    state.settings.sandbox_dir.join("organism")
}

/// Pure-Rust live physical sensor feed for `subcore-organism` (~0 ms, 0 tokens, zero mood labels).
async fn api_organism_sensors(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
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

/// Read persisted organism weights/state + latest falsifiable benchmark result.
async fn api_organism_state_get(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let dir = organism_dir(&state);
    let state_val: Option<serde_json::Value> = std::fs::read_to_string(dir.join("state.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok());
    let last_bench: Option<serde_json::Value> =
        std::fs::read_to_string(dir.join("last_bench.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok());
    let telemetry: Option<serde_json::Value> = state
        .db
        .get_kv(ORGANISM_TELEMETRY_KV_KEY)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok());

    Json(serde_json::json!({
        "repo": "camggould/subcore-organism",
        "url": "/sandbox/organism/index.html",
        "installed": dir.join("engine.js").is_file(),
        "state": state_val,
        "telemetry": telemetry,
        "last_bench": last_bench,
    }))
}

#[derive(Deserialize)]
struct OrganismStatePostPayload {
    state: serde_json::Value,
    #[serde(default)]
    telemetry: Option<serde_json::Value>,
}

/// Atomically persist organism learned weights/state + raw telemetry snapshot.
async fn api_organism_state_post(
    State(state): State<Arc<AppState>>,
    Json(body): Json<OrganismStatePostPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let dir = organism_dir(&state);
    let _ = ensure_dir(&dir);
    let serialized = serde_json::to_string(&body.state)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("invalid state json: {e}")))?;
    if serialized.len() > 512 * 1024 {
        return Err((
            StatusCode::PAYLOAD_TOO_LARGE,
            "organism state exceeds 512 KB cap".to_string(),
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
            let _ = state.db.set_kv(ORGANISM_TELEMETRY_KV_KEY, &tel_json);
        }
    }
    Ok(Json(serde_json::json!({ "ok": true, "bytes": serialized.len() })))
}

/// Run the falsifiable continual-learning benchmark (`node bench.mjs`) on `data/sandbox/organism`.
async fn api_organism_bench(
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let dir = organism_dir(&state);
    let bench_path = dir.join("bench.mjs");
    if !bench_path.is_file() {
        return Err((
            StatusCode::NOT_FOUND,
            "data/sandbox/organism/bench.mjs not found".to_string(),
        ));
    }
    let mut cmd = tokio::process::Command::new("node");
    cmd.arg(&bench_path).current_dir(&dir).kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(15), cmd.output())
        .await
        .map_err(|_| (StatusCode::GATEWAY_TIMEOUT, "bench.mjs timed out".to_string()))?
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("failed running node: {e}")))?;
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

async fn api_reframe_last(
    State(state): State<Arc<AppState>>,
) -> Json<Option<PerceptualReframe>> {
    Json(state.last_reframe.lock().await.clone())
}

async fn api_export_lora_jsonl(
    State(state): State<Arc<AppState>>,
) -> Result<Response, (StatusCode, String)> {
    let name = crate::load_agent_identity(&state.db).name;
    let mut body = state
        .db
        .export_lora_jsonl(&name, 250)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    // Append high-myelination PatternFabric taste & grudges as synthetic anchor turns so LoRA preserves character!
    let taste_lines: Vec<String> = {
        let fab = state.fabric.lock().await;
        fab.state
            .cells
            .iter()
            .filter(|c| (c.kind == "taste" || c.kind == "bridge") && (c.myelination >= 0.45 || c.valence.abs() >= 0.50))
            .take(40)
            .map(|c| {
                let stance = if c.valence <= -0.35 {
                    "something that genuinely rubs you the wrong way"
                } else {
                    "something that deeply resonates with your taste"
                };
                serde_json::json!({
                    "messages": [
                        { "role": "system", "content": format!("You are {name}, an autonomous companion with distinct lived taste and opinions.") },
                        { "role": "user", "content": format!("What's {stance} lately?") },
                        { "role": "assistant", "content": c.label }
                    ]
                })
                .to_string()
            })
            .collect()
    };
    if !taste_lines.is_empty() {
        if !body.is_empty() && !body.ends_with('\n') {
            body.push('\n');
        }
        body.push_str(&taste_lines.join("\n"));
        body.push('\n');
    }
    Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "application/x-ndjson; charset=utf-8")
        .body(axum::body::Body::from(body))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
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

async fn api_lora_status(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let name = crate::load_agent_identity(&state.db).name;
    let chat_rows = state
        .db
        .export_lora_jsonl(&name, 500)
        .map(|s| s.lines().filter(|l| !l.trim().is_empty()).count())
        .unwrap_or(0);
    let myelinated_cells = {
        let fab = state.fabric.lock().await;
        fab.state
            .cells
            .iter()
            .filter(|c| c.myelination >= 0.45 || c.valence.abs() >= 0.50)
            .count()
    };
    let dataset_dir = state
        .settings
        .db_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("data"))
        .join("lora_dataset");
    let train_ready = dataset_dir.join("train.jsonl").is_file();
    Json(serde_json::json!({
        "local_backend": crate::cortex::small_model::SmallModel::backend_label(&state.settings),
        "small_llm_url_configured": state.settings.small_llm_url.is_some(),
        "eligible_chat_examples": chat_rows,
        "myelinated_fabric_anchors": myelinated_cells,
        "dataset_dir": dataset_dir.to_string_lossy(),
        "dataset_exported": train_ready,
        "distill_script": "scripts/distill_lora.py"
    }))
}

async fn api_lora_export_dataset(
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let name = crate::load_agent_identity(&state.db).name;
    let raw_chat = state
        .db
        .export_lora_jsonl(&name, 400)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let mut all_lines: Vec<String> = raw_chat
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect();
    {
        let fab = state.fabric.lock().await;
        for c in fab
            .state
            .cells
            .iter()
            .filter(|c| (c.kind == "taste" || c.kind == "bridge") && (c.myelination >= 0.45 || c.valence.abs() >= 0.50))
            .take(40)
        {
            let stance = if c.valence <= -0.35 {
                "something that genuinely rubs you the wrong way"
            } else {
                "something that deeply resonates with your taste"
            };
            all_lines.push(
                serde_json::json!({
                    "messages": [
                        { "role": "system", "content": format!("You are {name}, an autonomous companion with distinct lived taste and opinions.") },
                        { "role": "user", "content": format!("What's {stance} lately?") },
                        { "role": "assistant", "content": c.label }
                    ]
                })
                .to_string(),
            );
        }
    }
    let dataset_dir = state
        .settings
        .db_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("data"))
        .join("lora_dataset");
    std::fs::create_dir_all(&dataset_dir)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let split_idx = ((all_lines.len() as f64) * 0.90).round() as usize;
    let split_idx = split_idx.clamp(1.min(all_lines.len()), all_lines.len());
    let train_str = all_lines[..split_idx].join("\n") + "\n";
    let valid_str = if split_idx < all_lines.len() {
        all_lines[split_idx..].join("\n") + "\n"
    } else {
        all_lines.last().cloned().unwrap_or_default() + "\n"
    };
    let train_path = dataset_dir.join("train.jsonl");
    let valid_path = dataset_dir.join("valid.jsonl");
    std::fs::write(&train_path, train_str)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    std::fs::write(&valid_path, valid_str)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(serde_json::json!({
        "ok": true,
        "total_examples": all_lines.len(),
        "train_examples": split_idx,
        "valid_examples": all_lines.len().saturating_sub(split_idx).max(1),
        "train_path": train_path.to_string_lossy(),
        "valid_path": valid_path.to_string_lossy(),
    })))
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
            HeaderValue::from_static("Content-Type, Authorization, X-Subcore-Token"),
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
        .route("/api/broca", get(api_broca_status))
        .route("/api/broca/mode", post(api_broca_set_mode))
        .route("/api/broca/align-fabric", post(api_broca_align_fabric))
        .route("/api/broca/sleep-consolidate", post(api_broca_sleep_consolidate))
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
        .route("/api/reframe/last", get(api_reframe_last))
        .route("/api/export/lora-jsonl", get(api_export_lora_jsonl))
        .route("/api/chat/search", get(api_chat_search))
        .route("/api/lora/status", get(api_lora_status))
        .route("/api/lora/export-dataset", post(api_lora_export_dataset))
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
        .route("/api/organism/sensors", get(api_organism_sensors))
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

pub async fn start_companion_server(app_state: Arc<AppState>) {
    let port = app_state.settings.api_port;
    let router = build_companion_router(app_state);

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => {
            info!(
                "Subcore companion HTTP server listening on http://127.0.0.1:{port} (ready for Tailscale)"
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
