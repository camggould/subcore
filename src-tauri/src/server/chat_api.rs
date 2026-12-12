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

#[derive(Deserialize)]
pub(super) struct PageQuery {
    pub(super) before_id: Option<i64>,
    pub(super) offset: Option<usize>,
    pub(super) limit: Option<usize>,
    pub(super) category: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct ChatImagePayload {
    pub(super) image_base64: String,
    pub(super) mime_type: Option<String>,
    pub(super) caption: Option<String>,
    pub(super) source: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct TotemRenamePayload {
    pub(super) device_name: String,
    pub(super) alias: String,
}

#[derive(Deserialize)]
pub(super) struct TextPayload {
    pub(super) text: String,
    #[serde(default)]
    pub(super) source: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct NotePayload {
    pub(super) note: String,
}

#[derive(Deserialize)]
pub(super) struct FileQuery {
    pub(super) path: String,
}

#[derive(Deserialize)]
pub(super) struct FocusPayload {
    pub(super) enabled: bool,
    pub(super) reason: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct PushPayload {
    pub(super) title: Option<String>,
    pub(super) body: Option<String>,
    pub(super) priority: Option<u8>,
}

#[derive(Deserialize)]
pub(super) struct DeviceTokenPayload {
    pub(super) device_token: String,
    pub(super) environment: Option<String>,
    pub(super) device_name: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct IosMusicStatePayload {
    pub(super) is_playing: bool,
    pub(super) title: Option<String>,
    pub(super) artist: Option<String>,
    pub(super) album: Option<String>,
    pub(super) aux_mode: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct MusicTakeoverPayload {
    pub(super) query: String,
    pub(super) mode: Option<String>,
    pub(super) note: Option<String>,
    #[serde(default)]
    pub(super) require_active_listening: bool,
}

#[derive(Deserialize)]
pub(super) struct PlaylistAddPayload {
    pub(super) query: String,
    pub(super) note: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct PlaylistSyncedPayload {
    pub(super) track_ids: Vec<String>,
}

#[derive(Deserialize)]
pub(super) struct ScreenshotPayload {
    pub(super) url: String,
    pub(super) viewport: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct SearchQuery {
    pub(super) q: String,
}

#[derive(Deserialize)]
pub(super) struct FeedbackPayload {
    pub(super) positive: bool,
}

#[derive(Deserialize)]
pub(super) struct VibeCorrectPayload {
    pub(super) vibe: String,
}

#[derive(Deserialize, Default)]
pub(super) struct ForagePayload {
    pub(super) topic: Option<String>,
    pub(super) mode: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct SandboxRunPayload {
    pub(super) lang: String,
    pub(super) filename: String,
    pub(super) code: String,
}

#[derive(Deserialize)]
pub(super) struct SandboxExecPayload {
    pub(super) command: String,
}

#[derive(Deserialize)]
pub(super) struct WizPayload {
    pub(super) brightness: i64,
    pub(super) colortemp: i64,
    pub(super) reason: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct TotemActionPayload {
    pub(super) action: String,
    pub(super) target: String,
    pub(super) setting: Option<String>,
    pub(super) value: Option<String>,
    pub(super) reason: Option<String>,
}


pub(super) fn resolve_ios_ingest_token(state: &AppState) -> (Option<String>, &'static str) {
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
pub(super) struct IosTokenUpdatePayload {
    token: Option<String>,
    generate: Option<bool>,
}

pub(super) async fn api_get_ios_ingest_settings(
    State(state): State<Arc<AppState>>,
) -> Json<serde_json::Value> {
    let (tok, source) = resolve_ios_ingest_token(&state);
    Json(serde_json::json!({
        "configured": tok.is_some(),
        "token": tok.unwrap_or_default(),
        "source": source,
    }))
}

pub(super) async fn api_set_ios_ingest_settings(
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

pub(super) async fn api_snapshot(
    State(state): State<Arc<AppState>>,
) -> Result<Json<crate::schemas::LiveSnapshot>, (StatusCode, String)> {
    state
        .build_snapshot()
        .await
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

pub(super) async fn api_message(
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

pub(super) async fn api_sync(
    State(state): State<Arc<AppState>>,
) -> Result<Json<crate::schemas::LiveSnapshot>, (StatusCode, String)> {
    state.run_sensor_tick(true).await;
    state
        .build_snapshot()
        .await
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

pub(super) async fn api_plasticity(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let locked = state.plasticity_gate.toggle();
    state.current_state.lock().await.plasticity_locked = locked;
    Json(serde_json::json!({ "locked": locked }))
}

pub(super) async fn api_dream(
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

pub(super) async fn api_note(
    State(state): State<Arc<AppState>>,
    Json(body): Json<NotePayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    state
        .log_user_note(&body.note)
        .await
        .map(|msg| Json(serde_json::json!({ "message": msg })))
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

pub(super) async fn api_file(
    Query(q): Query<FileQuery>,
) -> Result<Json<crate::WorkspaceFileContent>, (StatusCode, String)> {
    read_workspace_file_inner(&q.path)
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

pub(super) async fn api_list_checkins(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<crate::schemas::ScheduledCheckin>>, (StatusCode, String)> {
    state
        .db
        .list_checkins()
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

pub(super) async fn api_upsert_checkin(
    State(state): State<Arc<AppState>>,
    Json(item): Json<crate::schemas::ScheduledCheckin>,
) -> Result<Json<crate::schemas::ScheduledCheckin>, (StatusCode, String)> {
    state
        .db
        .upsert_checkin(&item)
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

pub(super) async fn api_delete_checkin(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
) -> Result<StatusCode, (StatusCode, String)> {
    state
        .db
        .delete_checkin(id)
        .map(|_| StatusCode::NO_CONTENT)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

pub(super) async fn api_ingest_ios(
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

pub(super) async fn api_register_ios_device_token(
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

pub(super) async fn api_ios_push_status(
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

pub(super) async fn api_ios_music_state(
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

pub(super) async fn api_playlist_get(
    State(state): State<Arc<AppState>>,
) -> Json<crate::schemas::AgentPlaylistSnapshot> {
    Json(load_playlist_snapshot(&state.db))
}

pub(super) async fn api_playlist_add(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<PlaylistAddPayload>,
) -> Result<Json<crate::schemas::AgentPlaylistTrack>, (StatusCode, String)> {
    add_track_to_agent_playlist(&state.settings, &state.db, &payload.query, payload.note.as_deref())
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

pub(super) async fn api_playlist_mark_synced(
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

