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

#[derive(Debug, Deserialize)]
pub(super) struct TogglePayload {
    enabled: bool,
    device_index: Option<String>,
    #[serde(default)]
    allow_llm_glances: Option<bool>,
    #[serde(default)]
    interval_sec: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub(super) struct BskyPostPayload {
    text: String,
}

pub(super) async fn api_bluesky_status(
    State(state): State<Arc<AppState>>,
) -> Json<crate::actuators::bluesky::BskySnapshot> {
    Json(crate::actuators::bluesky::BlueskyClient::snapshot(
        &state.settings,
        &state.db,
    ))
}

pub(super) async fn api_bluesky_pulse(
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    state
        .run_bluesky_world_pulse()
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

#[derive(Debug, Deserialize)]
pub(super) struct BskyProfilePayload {
    name: Option<String>,
    bio: Option<String>,
    avatar: Option<String>,
    banner: Option<String>,
}

pub(super) async fn api_bluesky_profile(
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
pub(super) struct BskyScrollPayload {
    topic: Option<String>,
}

pub(super) async fn api_bluesky_scroll(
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

pub(super) async fn api_bluesky_post(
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

pub(super) async fn api_autonomic_status(
    State(state): State<Arc<AppState>>,
) -> Json<crate::core::autonomic::AutonomicSnapshot> {
    let snap = state.autonomic.lock().await.snapshot(None);
    Json(snap)
}

pub(super) async fn api_autonomic_toggle(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<TogglePayload>,
) -> Json<crate::core::autonomic::AutonomicSnapshot> {
    let mut auto = state.autonomic.lock().await;
    auto.set_enabled(payload.enabled, &state.db);
    Json(auto.snapshot(None))
}

pub(super) async fn api_vision_status(
    State(state): State<Arc<AppState>>,
) -> Json<crate::sensors::vision::VisionState> {
    let st = state.vision.lock().await.state.clone();
    Json(st)
}

pub(super) async fn api_vision_toggle(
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

pub(super) async fn api_vision_glance(
    State(state): State<Arc<AppState>>,
) -> Result<Json<crate::sensors::vision::VisionGlance>, (StatusCode, String)> {
    let frame_path = crate::vision_latest_frame_path(&state.settings);
    let mut vis = state.vision.lock().await;
    vis.glance_once(&state.db, Some(&frame_path))
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

pub(super) async fn api_vision_cameras() -> Json<Vec<crate::sensors::vision::CameraDeviceInfo>> {
    Json(crate::sensors::vision::AmbientVision::list_available_cameras().await)
}

#[derive(Debug, Deserialize, Default)]
pub(super) struct ScreenTimeQuery {
    range: Option<String>,
}

pub(super) async fn api_screen_time(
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

pub(super) async fn api_insula(State(state): State<Arc<AppState>>) -> Json<crate::schemas::InsulaSnapshot> {
    let snap = state.insula.lock().await.snapshot(chrono::Utc::now());
    Json(snap)
}

pub(super) async fn api_substrate(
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

pub(super) async fn api_dmn(State(state): State<Arc<AppState>>) -> Json<crate::schemas::DmnSnapshot> {
    let snap = state.dmn.lock().await.snapshot(&state.db);
    Json(snap)
}

pub(super) async fn api_dmn_wander(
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

pub(super) async fn api_memory_vitality(
    State(state): State<Arc<AppState>>,
) -> Json<crate::schemas::MemoryVitalitySnapshot> {
    Json(crate::core::amygdala::Amygdala::vitality_snapshot(&state.db))
}

pub(super) async fn api_self_model(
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

pub(super) async fn api_sandbox_screenshot(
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

pub(super) async fn api_music_now_playing(
    State(state): State<Arc<AppState>>,
) -> Json<serde_json::Value> {
    let np = resolve_live_now_playing(&state.db).await;
    Json(serde_json::json!({
        "now_playing": np,
        "actively_listening": np.as_ref().is_some_and(is_actively_listening),
    }))
}

pub(super) async fn api_actuator_music(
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

pub(super) async fn api_ios_music_poll(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let res = try_send_apns_silent_music_poll(&state.settings, &state.db).await;
    Json(serde_json::json!({
        "status": res.as_ref().map(|r| r.status.as_str()).unwrap_or("skipped"),
        "detail": res.as_ref().map(|r| r.detail.as_str()).unwrap_or("No iPhone APNs device registered"),
    }))
}

pub(super) async fn api_list_actuators(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<ActuatorActionLog>>, (StatusCode, String)> {
    state
        .db
        .get_recent_actuator_actions(20)
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

pub(super) async fn api_actuator_focus(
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

pub(super) async fn api_actuator_push(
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

pub(super) async fn api_actuator_wiz(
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

pub(super) async fn api_actuator_totem_status(State(state): State<Arc<AppState>>) -> Json<TotemHubSnapshot> {
    let mut snap = read_totem_snapshot(&state.settings).await;
    crate::actuators::totem::apply_totem_aliases(&mut snap, &state.db);
    Json(snap)
}

pub(super) async fn api_actuator_totem_rename(
    State(state): State<Arc<AppState>>,
    Json(body): Json<TotemRenamePayload>,
) -> Result<Json<TotemHubSnapshot>, (StatusCode, String)> {
    crate::actuators::totem::save_totem_alias(&state.db, &body.device_name, &body.alias)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let mut snap = read_totem_snapshot(&state.settings).await;
    crate::actuators::totem::apply_totem_aliases(&mut snap, &state.db);
    Ok(Json(snap))
}

pub(super) async fn api_chat_messages_page(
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

pub(super) async fn api_monologue_page(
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

pub(super) async fn api_actions_page(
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

pub(super) async fn api_experiences_page(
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

pub(super) async fn api_chat_image(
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

pub(super) async fn api_actuator_totem_exec(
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

