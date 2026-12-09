use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use tower_http::services::ServeDir;
use tracing::{info, warn};

use crate::actuators::totem::{read_totem_snapshot, TotemHubSnapshot};
use crate::actuators::{ActuatorRequest, MotorCortex};
use crate::core::sandbox::{
    ensure_dir, exec_in_sandbox, get_sandbox_status, list_sandbox_artifacts, run_sandbox_script,
    SandboxArtifact, SandboxRunResult, SandboxStatus,
};
use crate::cortex::sleep_cycle::run_sleep_cycle;
use crate::schemas::{
    ActuatorActionLog, AgentExperience, BasalGangliaSnapshot, CompiledSkill, CuriositySnapshot,
    EnergySummary, FtsHit, IosIngestResponse, IosSignalPayload, MemoryTopic, SocialRhythmSnapshot,
};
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

async fn api_plasticity(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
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

async fn api_ingest_ios(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<IosSignalPayload>,
) -> Result<Json<IosIngestResponse>, (StatusCode, String)> {
    verify_ios_ingest_auth(&headers, state.settings.ios_ingest_token.as_deref())?;
    state
        .ingest_ios_signal(payload)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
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
    Json(read_totem_snapshot(&state.settings).await)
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
    exec_in_sandbox(&state.settings.sandbox_dir, &body.command, "exec", "sh", 15)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

async fn api_social_rhythm(State(state): State<Arc<AppState>>) -> Json<SocialRhythmSnapshot> {
    Json(state.social_rhythm.lock().await.snapshot(chrono::Local::now()))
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
        .route("/api/actuators", get(api_list_actuators))
        .route("/api/actuators/focus", post(api_actuator_focus))
        .route("/api/actuators/push", post(api_actuator_push))
        .route("/api/actuators/wiz", post(api_actuator_wiz))
        .route(
            "/api/actuators/totem",
            get(api_actuator_totem_status).post(api_actuator_totem_exec),
        )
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
        .nest_service("/sandbox", ServeDir::new(sandbox_dir))
        .nest_service("/gallery", ServeDir::new(gallery_dir))
        .fallback_service(ServeDir::new("./web"))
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
