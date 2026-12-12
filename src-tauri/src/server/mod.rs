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

mod backchannel_api;
mod chat_api;
mod config_api;
mod hub;
mod mind_api;
mod sandboxes;
mod world_api;

pub use hub::AgentHub;

use backchannel_api::*;
use chat_api::*;
use config_api::*;
use hub::*;
use mind_api::*;
use sandboxes::*;
use world_api::*;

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
