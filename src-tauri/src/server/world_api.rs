use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;

use crate::actuators::push_apns::try_send_apns_push_with_kind;
use crate::actuators::totem::{read_totem_snapshot, TotemHubSnapshot};
use crate::actuators::{ActuatorRequest, MotorCortex};
use crate::schemas::ActuatorActionLog;
use crate::AppState;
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
    let eff = state.settings.effective();
    let mut snap = read_totem_snapshot(&eff).await;
    crate::actuators::totem::apply_totem_aliases(&mut snap, &state.db);
    Json(snap)
}

pub(super) async fn api_actuator_totem_restart(State(state): State<Arc<AppState>>) -> Json<TotemHubSnapshot> {
    let eff = state.settings.effective();
    let mut snap = crate::actuators::totem::restart_totemd(&eff).await;
    crate::actuators::totem::apply_totem_aliases(&mut snap, &state.db);
    Json(snap)
}

pub(super) async fn api_actuator_totem_rename(
    State(state): State<Arc<AppState>>,
    Json(body): Json<TotemRenamePayload>,
) -> Result<Json<TotemHubSnapshot>, (StatusCode, String)> {
    crate::actuators::totem::save_totem_alias(&state.db, &body.device_name, &body.alias)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let eff = state.settings.effective();
    let mut snap = read_totem_snapshot(&eff).await;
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
    let reply_to_id = body.reply_to_id;
    let state_bg = Arc::clone(&state);
    let handle = tokio::spawn(async move {
        let res = state_bg
            .process_user_message_with_reply(&combined, None, reply_to_id)
            .await;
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
    let eff = state.settings.effective();
    let log = MotorCortex::execute(
        ActuatorRequest::TotemAction {
            action: body.action,
            target: body.target,
            setting: body.setting,
            value: body.value,
            reason: body.reason.unwrap_or_else(|| "API trigger".to_string()),
        },
        &eff,
        &state.db,
    )
    .await;
    Json(log)
}

