use std::net::SocketAddr;
use std::sync::Arc;

use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, delete, get, patch, post};
use axum::Router;
use tower_http::services::ServeDir;
use tracing::{info, warn};

use crate::core::sandbox::ensure_dir;
use crate::AppState;

mod agent_lifecycle;
mod app_update_api;
mod backchannel_api;
mod backchannel_tasks_api;
mod brief_api;
mod chat_api;
mod config_api;
mod connections_api;
mod hub;
mod hub_instincts;
mod hub_peer_dm;
mod hub_rebuild;
mod hub_room_relay;
mod local_build_api;
mod mind_api;
mod peer_dms_api;
mod permissions_api;
mod rooms_api;
mod sandboxes;
mod stt_api;
mod voice_api;
mod world_api;

pub use hub::AgentHub;

use agent_lifecycle::*;
use app_update_api::*;
use backchannel_api::*;
use backchannel_tasks_api::*;
use brief_api::*;
use chat_api::*;
use config_api::*;
use connections_api::*;
use hub::*;
use local_build_api::*;
use mind_api::*;
use peer_dms_api::*;
use permissions_api::*;
use rooms_api::*;
use sandboxes::*;
use stt_api::*;
use voice_api::*;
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
            HeaderValue::from_static("GET, POST, PATCH, DELETE, OPTIONS"),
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
        .route("/api/open", post(api_open_target))
        .route(
            "/api/checkins",
            get(api_list_checkins).post(api_upsert_checkin),
        )
        .route("/api/checkins/{id}", delete(api_delete_checkin))
        .route("/api/ingest/ios", post(api_ingest_ios))
        .route("/api/ios/device-token", post(api_register_ios_device_token))
        .route("/api/ios/music-state", post(api_ios_music_state))
        .route("/api/music/play-mac", post(api_music_play_mac))
        .route("/api/playlist", get(api_playlist_get))
        .route("/api/playlist/mark-synced", post(api_playlist_mark_synced))
        .route("/api/screen-time", get(api_screen_time))
        .route("/api/bluesky", get(api_bluesky_status))
        .route("/api/bluesky/pulse", post(api_bluesky_pulse))
        .route("/api/autonomic", get(api_autonomic_status))
        .route("/api/autonomic/toggle", post(api_autonomic_toggle))
        .route("/api/vision", get(api_vision_status))
        .route("/api/vision/toggle", post(api_vision_toggle))
        .route("/api/vision/glance", post(api_vision_glance))
        .route("/api/vision/cameras", get(api_vision_cameras))
        .route(
            "/api/vision/live-frame",
            post(api_live_vision_frame).delete(api_live_vision_clear),
        )
        .route(
            "/api/vision/live-snapshot",
            get(api_live_vision_snapshot_get).post(api_live_vision_snapshot_post),
        )
        .route("/api/vision/vjepa/status", get(api_live_vision_vjepa_status))
        .route("/api/dmn", get(api_dmn))
        .route("/api/dmn/wander", post(api_dmn_wander))
        .route("/api/brain/stream", get(api_brain_stream))
        .route("/api/brain/activations", get(api_brain_activations))
        .route("/api/monologue", get(api_monologue))
        .route("/api/monologue/think", post(api_monologue_think))
        .route("/api/stories", get(api_stories))
        .route("/api/stories/{id}/view", post(api_story_view))
        .route("/api/stories/{id}/react", post(api_story_react))
        .route("/api/stories/{id}/reply", post(api_story_reply))
        .route("/api/fabric", get(api_fabric))
        .route("/api/fabric/forget", post(api_fabric_forget))
        .route("/api/fabric/rem", post(api_fabric_rem))
        .route("/api/soundscape", get(api_soundscape))
        .route("/api/soundscape/toggle", post(api_soundscape_toggle))
        .route("/api/soundscape/sample", post(api_soundscape_sample))
        .route("/api/voice/turn", post(api_voice_turn))
        .route("/api/voice/turn/stream", post(api_voice_turn_stream))
        .route("/api/voice/voices", get(api_voice_voices))
        .route("/api/voice/preview", post(api_voice_preview))
        .route("/api/actuators", get(api_list_actuators))
        .route("/api/actuators/focus", post(api_actuator_focus))
        .route("/api/actuators/push", post(api_actuator_push))
        .route(
            "/api/actuators/totem",
            get(api_actuator_totem_status).post(api_actuator_totem_exec),
        )
        .route("/api/actuators/totem/rename", post(api_actuator_totem_rename))
        .route("/api/actuators/totem/restart", post(api_actuator_totem_restart))
        .route("/api/chat/messages", get(api_chat_messages_page))
        .route("/api/chat/react", post(api_chat_react))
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
        .route("/api/app/update", get(api_check_app_update))
        .route("/api/app/update/install", post(api_install_app_update))
        .route("/api/app/update/status", get(api_app_update_status))
        .route("/api/connections", get(api_get_connections).post(api_set_connections))
        .route("/api/connections/{id}/configure", post(api_configure_connection))
        .route("/api/connections/{id}/test", post(api_test_connection))
        .route("/api/permissions", get(api_get_permissions))
        .route("/api/permissions/requests", get(api_list_permission_requests).post(api_create_permission_request))
        .route("/api/permissions/requests/{id}/resolve", post(api_resolve_permission_request))
        .route("/api/permissions/approvals", post(api_upsert_permission_approval))
        .route("/api/permissions/approvals/{id}", delete(api_delete_permission_approval))
        .route("/api/config/test-cortex", post(api_test_cortex))
        .route("/api/vibe/correct", post(api_vibe_correct))
        .route("/api/curiosity", get(api_curiosity))
        .route("/api/curiosity/forage", post(api_curiosity_forage))
        .route("/api/curiosity/interests", post(api_curiosity_add_interest))
        .route(
            "/api/curiosity/interests/{slug}",
            delete(api_curiosity_delete_interest),
        )
        .route("/api/sandbox", get(api_sandbox_list))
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
        .route("/api/file", get(api_hub_file))
        .route("/api/open", post(api_hub_open_target))
        .route(
            "/api/sandboxes",
            get(api_hub_sandboxes_list).post(api_hub_sandboxes_upsert),
        )
        .route("/api/sandboxes/{id}/share", post(api_hub_sandbox_share))
        .route("/api/agents", get(api_agents_list).post(api_agents_create))
        .route("/api/agents/{id}/activate", post(api_agents_activate))
        .route(
            "/api/agents/{id}",
            patch(api_agents_update).delete(api_agents_delete),
        )
        .route("/api/inbox", get(api_inbox))
        .route("/api/brief", get(api_hub_get_brief))
        .route("/api/brief/ack", post(api_hub_ack_brief))
        .route("/api/brief/dismiss", post(api_hub_dismiss_brief))
        .route("/api/peer-dms", get(api_peer_dms_list))
        .route("/api/peer-dms/{id}", get(api_peer_dms_get))
        .route("/api/peer-dms/{id}/clear", post(api_peer_dms_clear))
        .route("/api/rooms", get(api_rooms_list).post(api_rooms_create))
        .route(
            "/api/rooms/{id}",
            get(api_rooms_get)
                .patch(api_rooms_update)
                .delete(api_rooms_delete),
        )
        .route("/api/rooms/{id}/send", post(api_rooms_send))
        .route(
            "/api/rooms/{id}/image",
            post(api_rooms_image)
                .layer(axum::extract::DefaultBodyLimit::max(20 * 1024 * 1024)),
        )
        .route("/api/rooms/{id}/react", post(api_rooms_react))
        .route("/api/rooms/{id}/clear", post(api_rooms_clear))
        .route("/api/backchannel/clear", post(api_backchannel_clear))
        .route("/api/backchannel/studio/{id}/stop", post(api_backchannel_studio_stop))
        .route("/api/backchannel/studio/{id}/steer", post(api_backchannel_studio_steer))
        .route(
            "/api/backchannel/tasks",
            get(api_backchannel_tasks_list).post(api_backchannel_tasks_create),
        )
        .route(
            "/api/backchannel/tasks/clear-done",
            post(api_backchannel_tasks_clear_done),
        )
        .route(
            "/api/backchannel/tasks/{id}",
            post(api_backchannel_tasks_update).delete(api_backchannel_tasks_delete),
        )
        .route("/api/app/local-build", get(api_hub_local_build_status))
        .route("/api/app/local-build/rebuild", post(api_hub_local_build_rebuild))
        .route("/api/app/local-build/ios", get(api_hub_ios_deploy_status))
        .route("/api/app/local-build/ios-devices", get(api_hub_ios_devices))
        .route("/api/app/local-build/deploy-ios", post(api_hub_ios_deploy))
        .route("/api/permissions", get(api_hub_get_permissions))
        .route("/api/permissions/requests", get(api_hub_list_permission_requests).post(api_hub_create_permission_request))
        .route("/api/permissions/requests/{id}/resolve", post(api_hub_resolve_permission_request))
        .route("/api/permissions/approvals", post(api_hub_upsert_permission_approval))
        .route("/api/permissions/approvals/{id}", delete(api_hub_delete_permission_approval))
        .route("/api/stt/status", get(api_stt_status))
        .route("/api/stt/start", post(api_stt_start))
        .route("/api/stt/stop", post(api_stt_stop))
        .route("/api/stt/stream", get(api_stt_stream))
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
