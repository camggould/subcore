use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;

use crate::AppState;
use super::hub::AgentHub;


#[derive(Deserialize)]
pub(super) struct BackchannelSendPayload {
    text: String,
    #[serde(default)]
    reply_to: Option<u64>,
}

#[derive(Deserialize)]
pub(super) struct BackchannelImagePayload {
    image_base64: String,
    #[serde(default)]
    mime_type: Option<String>,
    #[serde(default)]
    caption: Option<String>,
    #[serde(default)]
    reply_to: Option<u64>,
}

#[derive(Deserialize)]
pub(super) struct BackchannelReactPayload {
    message_id: u64,
    emoji: String,
}

#[derive(Deserialize, Default)]
pub(super) struct BackchannelSparkPayload {
    #[serde(default)]
    agent_id: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct BackchannelSettingsPayload {
    auto_reply: bool,
}

pub(super) async fn api_backchannel_get(State(hub): State<Arc<AgentHub>>) -> Json<serde_json::Value> {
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

pub(super) async fn api_backchannel_send(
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
        body.reply_to,
    )
    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "message": msg })))
}

pub(super) async fn api_backchannel_image(
    State(hub): State<Arc<AgentHub>>,
    Json(body): Json<BackchannelImagePayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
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
        return Err((
            StatusCode::BAD_REQUEST,
            "Image must be between 1B and 12MB".to_string(),
        ));
    }
    let ext = match body
        .mime_type
        .as_deref()
        .unwrap_or("image/jpeg")
        .to_ascii_lowercase()
        .as_str()
    {
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => "jpg",
    };
    let gallery_dir = &hub.primary_state.settings.gallery_dir;
    let _ = std::fs::create_dir_all(gallery_dir);
    let fname = format!("bc-{}.{ext}", chrono::Utc::now().timestamp_millis());
    let dest = gallery_dir.join(&fname);
    std::fs::write(&dest, &bytes)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let caption = body.caption.unwrap_or_default().trim().to_string();
    let combined = if caption.is_empty() {
        format!("[[image:/gallery/{fname}]]")
    } else {
        format!("[[image:/gallery/{fname}]]\n{caption}")
    };
    let user_name = hub.primary_state.settings.effective_user_name();
    let msg = crate::core::backchannel::append_backchannel_message(
        &hub.root_data_dir,
        "user",
        &user_name,
        "#e4e4e7",
        None,
        &combined,
        body.reply_to,
    )
    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "message": msg })))
}

pub(super) async fn api_backchannel_react(
    State(hub): State<Arc<AgentHub>>,
    Json(body): Json<BackchannelReactPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let actor = hub.primary_state.settings.effective_user_name();
    let reactions = crate::core::backchannel::toggle_backchannel_reaction(
        &hub.root_data_dir,
        body.message_id,
        &body.emoji,
        &actor,
    )
    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::json!({
        "ok": true,
        "message_id": body.message_id,
        "reactions": reactions,
    })))
}

pub(super) async fn api_backchannel_spark(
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

pub(super) async fn api_backchannel_settings(
    State(hub): State<Arc<AgentHub>>,
    Json(body): Json<BackchannelSettingsPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let mut bc = crate::core::backchannel::load_backchannel(&hub.root_data_dir);
    bc.auto_reply = body.auto_reply;
    crate::core::backchannel::save_backchannel(&hub.root_data_dir, &bc)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "auto_reply": bc.auto_reply })))
}

pub(super) async fn api_backchannel_clear(
    State(hub): State<Arc<AgentHub>>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let mut bc = crate::core::backchannel::load_backchannel(&hub.root_data_dir);
    bc.messages.clear();
    crate::core::backchannel::save_backchannel(&hub.root_data_dir, &bc)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

