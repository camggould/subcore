use std::sync::Arc;

use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;

use crate::core::rooms::{clear_room_messages, DEFAULT_ROOM_ID};
use super::hub::AgentHub;

pub(super) async fn api_backchannel_clear(
    State(hub): State<Arc<AgentHub>>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    clear_room_messages(&hub.root_data_dir, DEFAULT_ROOM_ID)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(Deserialize)]
pub(super) struct BackchannelStudioSteerPayload {
    note: String,
}

fn lookup_hub_agent(hub: &AgentHub, agent_id: &str) -> Result<Arc<crate::AppState>, (StatusCode, String)> {
    hub.entries
        .read()
        .ok()
        .and_then(|m| m.get(agent_id).map(|e| Arc::clone(&e.state)))
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("Unknown agent '{agent_id}'")))
}

pub(super) async fn api_backchannel_studio_stop(
    State(hub): State<Arc<AgentHub>>,
    AxumPath(agent_id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    lookup_hub_agent(&hub, &agent_id)?.stop_creative_studio_loop().await;
    Ok(Json(serde_json::json!({ "ok": true, "agent_id": agent_id })))
}

pub(super) async fn api_backchannel_studio_steer(
    State(hub): State<Arc<AgentHub>>,
    AxumPath(agent_id): AxumPath<String>,
    Json(body): Json<BackchannelStudioSteerPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let note = body.note.trim();
    if note.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Steer note cannot be empty".to_string()));
    }
    let state = lookup_hub_agent(&hub, &agent_id)?;
    let active = state.studio_status.lock().await.active;
    if !active {
        return Err((StatusCode::CONFLICT, "Agent has no active Studio run".to_string()));
    }
    state.studio_inbox.lock().await.push(note.to_string());
    Ok(Json(serde_json::json!({ "ok": true, "agent_id": agent_id })))
}
