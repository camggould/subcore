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
use super::hub::AgentHub;


#[derive(Deserialize)]
pub(super) struct BackchannelSendPayload {
    text: String,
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
        None,
    )
    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "message": msg })))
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

