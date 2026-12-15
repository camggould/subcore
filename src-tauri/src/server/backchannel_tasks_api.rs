use std::sync::Arc;

use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;

use crate::core::backchannel_tasks::{
    clear_done_tasks, create_task, delete_task, list_tasks, update_task, CreateTaskInput,
    TaskPriority, TaskStatus, UpdateTaskInput,
};

use super::hub::AgentHub;

#[derive(Deserialize)]
pub(super) struct CreateBackchannelTaskPayload {
    title: String,
    #[serde(default)] status: Option<String>,
    #[serde(default)] priority: Option<String>,
    #[serde(default)] assignee_id: Option<String>,
    #[serde(default)] note: Option<String>,
    #[serde(default)] room_id: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct UpdateBackchannelTaskPayload {
    #[serde(default)] title: Option<String>,
    #[serde(default)] status: Option<String>,
    #[serde(default)] priority: Option<String>,
    #[serde(default)] assignee_id: Option<String>,
    #[serde(default)] clear_assignee: bool,
    #[serde(default)] note: Option<String>,
}

fn parse_status(raw: Option<&str>) -> Result<Option<TaskStatus>, (StatusCode, String)> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => TaskStatus::parse(s).map(Some).ok_or_else(|| (StatusCode::BAD_REQUEST, format!("Invalid status '{s}'"))),
        None => Ok(None),
    }
}

fn parse_priority(raw: Option<&str>) -> Result<Option<TaskPriority>, (StatusCode, String)> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => TaskPriority::parse(s).map(Some).ok_or_else(|| (StatusCode::BAD_REQUEST, format!("Invalid priority '{s}'"))),
        None => Ok(None),
    }
}

fn resolve_assignee(hub: &AgentHub, raw_id: &str) -> Option<(String, String)> {
    let trimmed = raw_id.trim();
    if trimmed.is_empty() { return None; }
    if trimmed.eq_ignore_ascii_case("user") {
        return Some(("user".to_string(), hub.primary_state.settings.effective_user_name()));
    }
    if let Ok(map) = hub.entries.read() {
        if let Some(entry) = map.get(trimmed) {
            let ident = crate::load_agent_identity(&entry.state.db);
            let name = if ident.name.trim().is_empty() { entry.profile.name.clone() } else { ident.name };
            return Some((entry.profile.id.clone(), name));
        }
    }
    Some((trimmed.to_string(), trimmed.to_string()))
}

pub(super) async fn api_backchannel_tasks_list(State(hub): State<Arc<AgentHub>>) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "tasks": list_tasks(&hub.root_data_dir) }))
}

pub(super) async fn api_backchannel_tasks_create(
    State(hub): State<Arc<AgentHub>>,
    Json(body): Json<CreateBackchannelTaskPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let status = parse_status(body.status.as_deref())?;
    let priority = parse_priority(body.priority.as_deref())?;
    let (assignee_id, assignee_name) = body.assignee_id.as_deref()
        .and_then(|id| resolve_assignee(&hub, id))
        .map(|(id, name)| (Some(id), Some(name)))
        .unwrap_or((None, None));
    let task = create_task(&hub.root_data_dir, CreateTaskInput {
        title: body.title, status, priority, assignee_id, assignee_name, note: body.note,
        room_id: body.room_id,
        created_by: hub.primary_state.settings.effective_user_name(),
    }).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "task": task, "tasks": list_tasks(&hub.root_data_dir) })))
}

pub(super) async fn api_backchannel_tasks_update(
    State(hub): State<Arc<AgentHub>>,
    AxumPath(task_id): AxumPath<u64>,
    Json(body): Json<UpdateBackchannelTaskPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let status = parse_status(body.status.as_deref())?;
    let priority = parse_priority(body.priority.as_deref())?;
    let (assignee_id, assignee_name) = if body.clear_assignee {
        (Some(None), Some(None))
    } else if let Some(ref raw_id) = body.assignee_id {
        match resolve_assignee(&hub, raw_id) {
            Some((id, name)) => (Some(Some(id)), Some(Some(name))),
            None => (Some(None), Some(None)),
        }
    } else {
        (None, None)
    };
    let task = update_task(&hub.root_data_dir, task_id, UpdateTaskInput {
        title: body.title, status, priority, assignee_id, assignee_name, note: body.note.map(Some),
    }).map_err(|e| (if e.contains("not found") { StatusCode::NOT_FOUND } else { StatusCode::BAD_REQUEST }, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "task": task, "tasks": list_tasks(&hub.root_data_dir) })))
}

pub(super) async fn api_backchannel_tasks_delete(
    State(hub): State<Arc<AgentHub>>,
    AxumPath(task_id): AxumPath<u64>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    delete_task(&hub.root_data_dir, task_id).map_err(|e| (StatusCode::NOT_FOUND, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "tasks": list_tasks(&hub.root_data_dir) })))
}

pub(super) async fn api_backchannel_tasks_clear_done(
    State(hub): State<Arc<AgentHub>>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let removed = clear_done_tasks(&hub.root_data_dir).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "removed": removed, "tasks": list_tasks(&hub.root_data_dir) })))
}
