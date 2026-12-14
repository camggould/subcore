use std::sync::Arc;

use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;

use crate::core::permissions::{
    evaluate_saved_decision, remove_permission_approval, upsert_permission_approval,
    PermissionApproval, PermissionDecision, PermissionResolution, PermissionScope,
};
use crate::AppState;

#[derive(Deserialize, Default)]
pub(super) struct UpsertApprovalPayload {
    #[serde(default)] id: Option<String>,
    scope: PermissionScope,
    target: String,
    decision: PermissionDecision,
    #[serde(default)] note: Option<String>,
}

#[derive(Deserialize, Default)]
pub(super) struct SystemPermissionsPayload {
    #[serde(default)] allow_agent_rebuild: Option<bool>,
    #[serde(default)] auto_deploy_ios_on_rebuild: Option<bool>,
}

#[derive(Deserialize)]
pub(super) struct CreateRequestPayload {
    #[serde(default)] agent_id: Option<String>,
    scope: PermissionScope,
    target: String,
    #[serde(default)] reason: String,
    #[serde(default)] source: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct ResolveRequestPayload { resolution: PermissionResolution }

fn err_resp(status: StatusCode, msg: impl Into<String>) -> (StatusCode, Json<serde_json::Value>) {
    (status, Json(serde_json::json!({ "ok": false, "error": msg.into() })))
}

pub(super) async fn api_get_permissions(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let cfg = crate::config::load_file_config(&state.settings.config_path);
    let sandboxes: Vec<_> = cfg.sandboxes.iter().map(|sb| serde_json::json!({
        "id": sb.id, "name": sb.name, "contribution_mode": sb.is_contribution_mode(),
        "pr_policy": sb.effective_pr_policy(), "max_open_prs": sb.max_open_prs.unwrap_or(2),
    })).collect();
    let pending_requests = state.permission_requests.lock().map(|q| q.list_pending()).unwrap_or_default();
    Json(serde_json::json!({
        "ok": true,
        "system": {
            "allow_agent_rebuild": cfg.allow_agent_rebuild.unwrap_or(false),
            "auto_deploy_ios_on_rebuild": cfg.auto_deploy_ios_on_rebuild.unwrap_or(false),
        },
        "sandboxes": sandboxes,
        "approvals": cfg.permission_approvals,
        "pending_requests": pending_requests,
    }))
}

pub(super) async fn api_upsert_permission_approval(
    State(state): State<Arc<AppState>>,
    Json(body): Json<UpsertApprovalPayload>,
) -> (StatusCode, Json<serde_json::Value>) {
    let mut cfg = crate::config::load_file_config(&state.settings.config_path);
    let incoming = PermissionApproval {
        id: body.id.unwrap_or_default(), scope: body.scope, target: body.target,
        decision: body.decision, note: body.note, updated_at: String::new(),
    };
    let saved = match upsert_permission_approval(&mut cfg.permission_approvals, incoming) {
        Ok(rule) => rule,
        Err(err) => return err_resp(StatusCode::BAD_REQUEST, err),
    };
    if let Err(err) = crate::config::save_file_config(&state.settings.config_path, &cfg) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to save config: {err}"));
    }
    (StatusCode::OK, Json(serde_json::json!({ "ok": true, "approval": saved, "approvals": cfg.permission_approvals })))
}

pub(super) async fn api_delete_permission_approval(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> (StatusCode, Json<serde_json::Value>) {
    let mut cfg = crate::config::load_file_config(&state.settings.config_path);
    if !remove_permission_approval(&mut cfg.permission_approvals, id.trim()) {
        return err_resp(StatusCode::NOT_FOUND, "Permission approval not found.");
    }
    if let Err(err) = crate::config::save_file_config(&state.settings.config_path, &cfg) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to save config: {err}"));
    }
    (StatusCode::OK, Json(serde_json::json!({ "ok": true, "removed": true, "approvals": cfg.permission_approvals })))
}

pub(super) async fn api_update_system_permissions(
    State(state): State<Arc<AppState>>,
    Json(body): Json<SystemPermissionsPayload>,
) -> (StatusCode, Json<serde_json::Value>) {
    let mut cfg = crate::config::load_file_config(&state.settings.config_path);
    if let Some(v) = body.allow_agent_rebuild { cfg.allow_agent_rebuild = Some(v); }
    if let Some(v) = body.auto_deploy_ios_on_rebuild { cfg.auto_deploy_ios_on_rebuild = Some(v); }
    if let Err(err) = crate::config::save_file_config(&state.settings.config_path, &cfg) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to save config: {err}"));
    }
    (StatusCode::OK, Json(serde_json::json!({
        "ok": true,
        "system": {
            "allow_agent_rebuild": cfg.allow_agent_rebuild.unwrap_or(false),
            "auto_deploy_ios_on_rebuild": cfg.auto_deploy_ios_on_rebuild.unwrap_or(false),
        },
    })))
}

pub(super) async fn api_list_permission_requests(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let (pending, recent) = state.permission_requests.lock().map(|q| (q.list_pending(), q.list_recent(12))).unwrap_or_default();
    Json(serde_json::json!({ "ok": true, "pending_count": pending.len(), "pending": pending, "recent": recent }))
}

pub(super) async fn api_create_permission_request(
    State(state): State<Arc<AppState>>,
    Json(body): Json<CreateRequestPayload>,
) -> (StatusCode, Json<serde_json::Value>) {
    let cfg = crate::config::load_file_config(&state.settings.config_path);
    match evaluate_saved_decision(&cfg.permission_approvals, body.scope, &body.target) {
        PermissionDecision::Allow => return (StatusCode::OK, Json(serde_json::json!({ "ok": true, "decision": "allow", "status": "already_allowed" }))),
        PermissionDecision::Deny => return (StatusCode::OK, Json(serde_json::json!({ "ok": true, "decision": "deny", "status": "denied" }))),
        PermissionDecision::Ask => {}
    }
    let agent = body.agent_id.as_deref().unwrap_or(&state.settings.agent_id);
    let mut queue = match state.permission_requests.lock() {
        Ok(q) => q,
        Err(_) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "Permission queue unavailable."),
    };
    match queue.enqueue(agent, body.scope, &body.target, &body.reason, body.source.as_deref()) {
        Ok(req) => (StatusCode::OK, Json(serde_json::json!({ "ok": true, "decision": "ask", "status": "pending", "request": req, "pending_count": queue.list_pending().len() }))),
        Err(err) => err_resp(StatusCode::BAD_REQUEST, err),
    }
}

pub(super) async fn api_resolve_permission_request(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<ResolveRequestPayload>,
) -> (StatusCode, Json<serde_json::Value>) {
    let mut cfg = crate::config::load_file_config(&state.settings.config_path);
    let (resolved, saved_rule, pending) = {
        let mut queue = match state.permission_requests.lock() {
            Ok(q) => q,
            Err(_) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "Permission queue unavailable."),
        };
        match queue.resolve(&id, body.resolution, &mut cfg.permission_approvals) {
            Ok((req, rule)) => (req, rule, queue.list_pending()),
            Err(err) => return err_resp(StatusCode::BAD_REQUEST, err),
        }
    };
    if saved_rule.is_some() {
        if let Err(err) = crate::config::save_file_config(&state.settings.config_path, &cfg) {
            return err_resp(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to save config: {err}"));
        }
    }
    (StatusCode::OK, Json(serde_json::json!({
        "ok": true, "request": resolved, "approval": saved_rule,
        "approvals": cfg.permission_approvals, "pending": pending, "pending_count": pending.len(),
    })))
}
