use std::sync::Arc;

use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::Utc;
use serde::Deserialize;

use crate::core::permissions::{
    format_resolution_steer_note, host_permissions_config_path, remove_permission_approval,
    upsert_permission_approval, PendingPermissionRequest, PermissionApproval,
    PermissionCheckOutcome, PermissionDecision, PermissionResolution, PermissionScope,
};
use crate::schemas::BrainActivationEvent;
use crate::AppState;

use super::AgentHub;

#[derive(Deserialize, Default)]
pub(super) struct UpsertApprovalPayload {
    #[serde(default)] id: Option<String>,
    scope: PermissionScope,
    target: String,
    decision: PermissionDecision,
    #[serde(default)] note: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct CreateRequestPayload {
    #[serde(default)] agent_id: Option<String>,
    #[serde(default)] agent_name: Option<String>,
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

fn emit_permissions_event(state: &Arc<AppState>, hub: Option<&Arc<AgentHub>>, label: &str, detail: &str) {
    let ev = BrainActivationEvent {
        timestamp: Utc::now(),
        organ: "permissions".to_string(),
        intensity: 0.72,
        valence: 0.0,
        label: label.to_string(),
        detail: detail.to_string(),
    };
    if let Some(hub) = hub {
        if let Ok(map) = hub.entries.read() {
            for entry in map.values() { let _ = entry.state.brain_tx.send(ev.clone()); }
            return;
        }
    }
    let _ = state.brain_tx.send(ev);
}

fn resolve_agent_display_name(state: &Arc<AppState>, hub: Option<&Arc<AgentHub>>, agent_id: &str) -> Option<String> {
    if let Some(hub) = hub {
        if let Ok(map) = hub.entries.read() {
            if let Some(entry) = map.get(agent_id) {
                let name = crate::load_agent_identity(&entry.state.db).name;
                if !name.trim().is_empty() { return Some(name); }
            }
        }
    }
    let name = crate::load_agent_identity(&state.db).name;
    if name.trim().is_empty() { None } else { Some(name) }
}

async fn notify_studio_if_active(state: &Arc<AppState>, hub: Option<&Arc<AgentHub>>, resolved: &PendingPermissionRequest) {
    let target = if let Some(hub) = hub {
        hub.entries.read().ok().and_then(|m| m.get(&resolved.agent_id).map(|e| Arc::clone(&e.state)))
    } else if state.settings.agent_id == resolved.agent_id {
        Some(Arc::clone(state))
    } else {
        None
    };
    if let Some(st) = target {
        if st.studio_status.lock().await.active {
            let mut inbox = st.studio_inbox.lock().await;
            if inbox.len() < 16 { inbox.push(format_resolution_steer_note(resolved)); }
        }
    }
}

async fn handle_get_permissions(state: &Arc<AppState>) -> Json<serde_json::Value> {
    let cfg = crate::config::load_file_config(&host_permissions_config_path(&state.settings.config_path));
    let (pending, recent) = state.permission_requests.lock()
        .map(|q| (q.list_pending(), q.list_recent(12))).unwrap_or_default();
    Json(serde_json::json!({
        "ok": true, "approvals": cfg.permission_approvals,
        "pending_requests": pending, "recent_requests": recent, "pending_count": pending.len(),
    }))
}

async fn handle_list_requests(state: &Arc<AppState>) -> Json<serde_json::Value> {
    let (pending, recent) = state.permission_requests.lock()
        .map(|q| (q.list_pending(), q.list_recent(12))).unwrap_or_default();
    Json(serde_json::json!({ "ok": true, "pending_count": pending.len(), "pending": pending, "recent": recent }))
}

async fn handle_create_request(
    state: &Arc<AppState>,
    hub: Option<&Arc<AgentHub>>,
    body: CreateRequestPayload,
) -> (StatusCode, Json<serde_json::Value>) {
    let cfg = crate::config::load_file_config(&host_permissions_config_path(&state.settings.config_path));
    let agent_id = body.agent_id.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(&state.settings.agent_id);
    let agent_name = body.agent_name.as_deref().map(str::trim).filter(|s| !s.is_empty())
        .map(String::from).or_else(|| resolve_agent_display_name(state, hub, agent_id));

    let (outcome, pending_count) = {
        let Ok(mut queue) = state.permission_requests.lock() else {
            return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "Permission queue unavailable.");
        };
        let out = queue.process_request(
            agent_id, agent_name.as_deref(), body.scope, &body.target, &body.reason,
            body.source.as_deref(), &cfg.permission_approvals,
        );
        (out, queue.list_pending().len())
    };
    match outcome {
        PermissionCheckOutcome::AllowedSaved => (StatusCode::OK, Json(serde_json::json!({ "ok": true, "decision": "allow", "status": "already_allowed" }))),
        PermissionCheckOutcome::AllowedOnce => (StatusCode::OK, Json(serde_json::json!({ "ok": true, "decision": "allow", "status": "allowed_once" }))),
        PermissionCheckOutcome::DeniedSaved => (StatusCode::OK, Json(serde_json::json!({ "ok": true, "decision": "deny", "status": "denied" }))),
        PermissionCheckOutcome::Queued(req) => {
            emit_permissions_event(state, hub, &format!("Permission requested: {}", req.scope.as_str()), &req.target);
            (StatusCode::OK, Json(serde_json::json!({ "ok": true, "decision": "ask", "status": "pending", "request": req, "pending_count": pending_count })))
        }
        PermissionCheckOutcome::Invalid(err) => err_resp(StatusCode::BAD_REQUEST, err),
    }
}

async fn handle_resolve_request(
    state: &Arc<AppState>,
    hub: Option<&Arc<AgentHub>>,
    id: String,
    body: ResolveRequestPayload,
) -> (StatusCode, Json<serde_json::Value>) {
    let cfg_path = host_permissions_config_path(&state.settings.config_path);
    let mut cfg = crate::config::load_file_config(&cfg_path);
    let (resolved, saved_rule, pending, recent) = {
        let Ok(mut queue) = state.permission_requests.lock() else {
            return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "Permission queue unavailable.");
        };
        match queue.resolve(&id, body.resolution, &mut cfg.permission_approvals) {
            Ok((req, rule)) => (req, rule, queue.list_pending(), queue.list_recent(12)),
            Err(err) => return err_resp(StatusCode::BAD_REQUEST, err),
        }
    };
    if saved_rule.is_some() {
        if let Err(err) = crate::config::save_file_config(&cfg_path, &cfg) {
            return err_resp(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to save config: {err}"));
        }
    }
    notify_studio_if_active(state, hub, &resolved).await;
    emit_permissions_event(state, hub, &format!("Permission resolved: {}", resolved.scope.as_str()), &resolved.target);
    (StatusCode::OK, Json(serde_json::json!({
        "ok": true, "request": resolved, "approval": saved_rule,
        "approvals": cfg.permission_approvals, "pending": pending, "recent": recent, "pending_count": pending.len(),
    })))
}

async fn handle_upsert_approval(
    state: &Arc<AppState>,
    hub: Option<&Arc<AgentHub>>,
    body: UpsertApprovalPayload,
) -> (StatusCode, Json<serde_json::Value>) {
    let cfg_path = host_permissions_config_path(&state.settings.config_path);
    let mut cfg = crate::config::load_file_config(&cfg_path);
    let saved = match upsert_permission_approval(&mut cfg.permission_approvals, PermissionApproval {
        id: body.id.unwrap_or_default(), scope: body.scope, target: body.target,
        decision: body.decision, note: body.note, updated_at: String::new(),
    }) {
        Ok(rule) => rule,
        Err(err) => return err_resp(StatusCode::BAD_REQUEST, err),
    };
    if let Err(err) = crate::config::save_file_config(&cfg_path, &cfg) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to save config: {err}"));
    }
    emit_permissions_event(state, hub, "Permission rule updated", &saved.target);
    (StatusCode::OK, Json(serde_json::json!({ "ok": true, "approval": saved, "approvals": cfg.permission_approvals })))
}

async fn handle_delete_approval(state: &Arc<AppState>, hub: Option<&Arc<AgentHub>>, id: String) -> (StatusCode, Json<serde_json::Value>) {
    let cfg_path = host_permissions_config_path(&state.settings.config_path);
    let mut cfg = crate::config::load_file_config(&cfg_path);
    if !remove_permission_approval(&mut cfg.permission_approvals, id.trim()) {
        return err_resp(StatusCode::NOT_FOUND, "Permission rule not found.");
    }
    if let Err(err) = crate::config::save_file_config(&cfg_path, &cfg) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to save config: {err}"));
    }
    emit_permissions_event(state, hub, "Permission rule revoked", id.trim());
    (StatusCode::OK, Json(serde_json::json!({ "ok": true, "removed": true, "approvals": cfg.permission_approvals })))
}

pub(super) async fn api_get_permissions(State(s): State<Arc<AppState>>) -> Json<serde_json::Value> { handle_get_permissions(&s).await }
pub(super) async fn api_list_permission_requests(State(s): State<Arc<AppState>>) -> Json<serde_json::Value> { handle_list_requests(&s).await }
pub(super) async fn api_create_permission_request(State(s): State<Arc<AppState>>, Json(b): Json<CreateRequestPayload>) -> (StatusCode, Json<serde_json::Value>) { handle_create_request(&s, None, b).await }
pub(super) async fn api_resolve_permission_request(State(s): State<Arc<AppState>>, AxumPath(id): AxumPath<String>, Json(b): Json<ResolveRequestPayload>) -> (StatusCode, Json<serde_json::Value>) { handle_resolve_request(&s, None, id, b).await }
pub(super) async fn api_upsert_permission_approval(State(s): State<Arc<AppState>>, Json(b): Json<UpsertApprovalPayload>) -> (StatusCode, Json<serde_json::Value>) { handle_upsert_approval(&s, None, b).await }
pub(super) async fn api_delete_permission_approval(State(s): State<Arc<AppState>>, AxumPath(id): AxumPath<String>) -> (StatusCode, Json<serde_json::Value>) { handle_delete_approval(&s, None, id).await }

pub(super) async fn api_hub_get_permissions(State(h): State<Arc<AgentHub>>) -> Json<serde_json::Value> { handle_get_permissions(&h.primary_state).await }
pub(super) async fn api_hub_list_permission_requests(State(h): State<Arc<AgentHub>>) -> Json<serde_json::Value> { handle_list_requests(&h.primary_state).await }
pub(super) async fn api_hub_create_permission_request(State(h): State<Arc<AgentHub>>, Json(b): Json<CreateRequestPayload>) -> (StatusCode, Json<serde_json::Value>) { handle_create_request(&h.primary_state, Some(&h), b).await }
pub(super) async fn api_hub_resolve_permission_request(State(h): State<Arc<AgentHub>>, AxumPath(id): AxumPath<String>, Json(b): Json<ResolveRequestPayload>) -> (StatusCode, Json<serde_json::Value>) { handle_resolve_request(&h.primary_state, Some(&h), id, b).await }
pub(super) async fn api_hub_upsert_permission_approval(State(h): State<Arc<AgentHub>>, Json(b): Json<UpsertApprovalPayload>) -> (StatusCode, Json<serde_json::Value>) { handle_upsert_approval(&h.primary_state, Some(&h), b).await }
pub(super) async fn api_hub_delete_permission_approval(State(h): State<Arc<AgentHub>>, AxumPath(id): AxumPath<String>) -> (StatusCode, Json<serde_json::Value>) { handle_delete_approval(&h.primary_state, Some(&h), id).await }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AgentProfile, Settings};

    #[tokio::test]
    async fn api_request_resolve_and_studio_steer_end_to_end() {
        let dir = std::env::temp_dir().join(format!("subcore-perm-api-{}", Utc::now().timestamp_nanos_opt().unwrap_or(1)));
        std::fs::create_dir_all(&dir).unwrap();
        let state = Arc::new(AppState::new(Settings::for_agent_dir(&Settings::default(), &AgentProfile::default(), &dir)).unwrap());
        state.studio_status.lock().await.active = true;
        let mut rx = state.brain_tx.subscribe();

        let (st, Json(created)) = handle_create_request(&state, None, CreateRequestPayload {
            agent_id: Some("primary".into()), agent_name: Some("Tester".into()),
            scope: PermissionScope::Network, target: "crates.io".into(), reason: "Fetch index".into(), source: Some("studio".into()),
        }).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(created["status"], "pending");
        assert_eq!(rx.try_recv().unwrap().organ, "permissions");

        let req_id = created["request"]["id"].as_str().unwrap().to_string();
        let (st2, Json(resolved)) = handle_resolve_request(&state, None, req_id, ResolveRequestPayload { resolution: PermissionResolution::AlwaysAllow }).await;
        assert_eq!(st2, StatusCode::OK);
        assert_eq!(resolved["request"]["status"], "always_allowed");
        assert_eq!(resolved["pending_count"], 0);
        assert_eq!(rx.try_recv().unwrap().organ, "permissions");
        assert!(state.studio_inbox.lock().await.first().map(|s| s.contains("ALWAYS ALLOWED") && s.contains("crates.io")).unwrap_or(false));

        let (st3, Json(rechecked)) = handle_create_request(&state, None, CreateRequestPayload {
            agent_id: Some("primary".into()), agent_name: None,
            scope: PermissionScope::Network, target: "crates.io".into(), reason: "Again".into(), source: Some("chat".into()),
        }).await;
        assert_eq!(st3, StatusCode::OK);
        assert_eq!(rechecked["status"], "already_allowed");

        let rule_id = resolved["approval"]["id"].as_str().unwrap().to_string();
        let (st4, Json(del)) = handle_delete_approval(&state, None, rule_id).await;
        assert!(st4 == StatusCode::OK && del["removed"] == true);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
