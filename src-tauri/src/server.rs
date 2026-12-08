use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use tower_http::services::ServeDir;
use tracing::{info, warn};

use crate::cortex::sleep_cycle::run_sleep_cycle;
use crate::{read_workspace_file_inner, AppState};

#[derive(Deserialize)]
struct TextPayload {
    text: String,
}

#[derive(Deserialize)]
struct NotePayload {
    note: String,
}

#[derive(Deserialize)]
struct FileQuery {
    path: String,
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
    state
        .process_user_message(&body.text, None)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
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

async fn api_plasticity(
    State(state): State<Arc<AppState>>,
) -> Json<serde_json::Value> {
    let locked = state.plasticity_gate.toggle();
    state.current_state.lock().await.plasticity_locked = locked;
    Json(serde_json::json!({ "locked": locked }))
}

async fn api_dream(
    State(state): State<Arc<AppState>>,
) -> Result<Json<crate::cortex::sleep_cycle::SleepCycleSummary>, (StatusCode, String)> {
    let cur = state.current_state.lock().await.clone();
    run_sleep_cycle(&state.settings, &state.db, &cur)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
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

pub async fn start_companion_server(app_state: Arc<AppState>) {
    let port = app_state.settings.api_port;
    let router = Router::new()
        .route("/api/snapshot", get(api_snapshot))
        .route("/api/message", post(api_message))
        .route("/api/sync", post(api_sync))
        .route("/api/plasticity", post(api_plasticity))
        .route("/api/dream", post(api_dream))
        .route("/api/note", post(api_note))
        .route("/api/file", get(api_file))
        .route("/api/checkins", get(api_list_checkins).post(api_upsert_checkin))
        .route("/api/checkins/{id}", delete(api_delete_checkin))
        .fallback_service(ServeDir::new("./web"))
        .with_state(app_state);

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => {
            info!("Subcore companion HTTP server listening on http://127.0.0.1:{port} (ready for Tailscale)");
            if let Err(err) = axum::serve(listener, router).await {
                warn!("Companion HTTP server exited: {err}");
            }
        }
        Err(err) => {
            warn!("Could not bind companion HTTP server on port {port}: {err}");
        }
    }
}
