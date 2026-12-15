use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::Utc;
use serde::Deserialize;

use crate::core::backchannel_tasks::{
    clear_done_tasks, create_task, delete_task, evaluate_task_health_with_work,
    list_task_views_with_work, snapshot_live_studio_work, update_task_with_live,
    BackchannelTaskView, CreateTaskInput, LiveStudioWork, TaskActor, TaskPriority, TaskStatus,
    UpdateTaskInput,
};

use super::hub::AgentHub;

#[derive(Deserialize)]
pub(super) struct CreateBackchannelTaskPayload {
    title: String,
    #[serde(default)] status: Option<String>,
    #[serde(default)] priority: Option<String>,
    #[serde(default)] assignee_id: Option<String>,
    #[serde(default)] note: Option<String>,
    #[serde(default)] spec: Option<String>,
    #[serde(default)] acceptance_criteria: Option<Vec<String>>,
    #[serde(default)] pr_url: Option<String>,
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
    #[serde(default)] spec: Option<String>,
    #[serde(default)] acceptance_criteria: Option<Vec<String>>,
    #[serde(default)] pr_url: Option<String>,
    #[serde(default)] clear_pr_url: bool,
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

pub(super) fn merge_studio_loop_into_live_work(
    live: &mut HashMap<String, LiveStudioWork>,
    agent_id: &str,
    agent_name: &str,
    studio: &crate::schemas::StudioLoopStatus,
) {
    if !studio.active {
        return;
    }
    let existing = live.get(agent_id);
    let linked_task_id = existing.and_then(|e| e.linked_task_id);
    let updated_at = existing
        .and_then(|e| e.updated_at.clone())
        .or_else(|| Some(Utc::now().to_rfc3339()));
    let name = if agent_name.trim().is_empty() {
        existing.and_then(|e| e.agent_name.clone())
    } else {
        Some(agent_name.trim().to_string())
    };
    live.insert(
        agent_id.to_string(),
        LiveStudioWork {
            agent_id: agent_id.to_string(),
            agent_name: name,
            title: studio
                .title
                .clone()
                .or_else(|| existing.and_then(|e| e.title.clone())),
            phase: studio
                .phase
                .clone()
                .or_else(|| studio.last_note.clone())
                .or_else(|| existing.and_then(|e| e.phase.clone())),
            step: studio.step,
            max_steps: studio.max_steps,
            linked_task_id,
            started_at: studio
                .started_at
                .map(|dt| dt.to_rfc3339())
                .or_else(|| existing.and_then(|e| e.started_at.clone())),
            updated_at,
        },
    );
}

async fn live_studio_work_for_hub(hub: &AgentHub) -> HashMap<String, LiveStudioWork> {
    let mut live = snapshot_live_studio_work();
    let entries: Vec<(String, String, Arc<crate::AppState>)> = hub
        .entries
        .read()
        .map(|m| {
            m.values()
                .map(|e| (e.profile.id.clone(), e.profile.name.clone(), Arc::clone(&e.state)))
                .collect()
        })
        .unwrap_or_default();
    for (agent_id, fallback_name, state) in entries {
        let studio = state.studio_status.lock().await.clone();
        if studio.active {
            let ident = crate::load_agent_identity(&state.db);
            let name = if ident.name.trim().is_empty() {
                fallback_name
            } else {
                ident.name
            };
            merge_studio_loop_into_live_work(&mut live, &agent_id, &name, &studio);
        }
    }
    live
}

async fn task_views_for_hub(hub: &AgentHub) -> Vec<BackchannelTaskView> {
    let live = live_studio_work_for_hub(hub).await;
    list_task_views_with_work(&hub.root_data_dir, &live, Utc::now())
}

pub(super) async fn api_backchannel_tasks_list(State(hub): State<Arc<AgentHub>>) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "tasks": task_views_for_hub(&hub).await }))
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
        spec: body.spec,
        acceptance_criteria: body.acceptance_criteria,
        pr_url: body.pr_url,
        room_id: body.room_id,
        created_by: hub.primary_state.settings.effective_user_name(),
        actor: TaskActor::Human,
    }).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let live = live_studio_work_for_hub(&hub).await;
    let now = Utc::now();
    let task_view = evaluate_task_health_with_work(&task, &live, now);
    let tasks = list_task_views_with_work(&hub.root_data_dir, &live, now);
    Ok(Json(serde_json::json!({ "ok": true, "task": task_view, "tasks": tasks })))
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
    let pr_url = if body.clear_pr_url {
        Some(None)
    } else {
        body.pr_url.map(Some)
    };
    let live = live_studio_work_for_hub(&hub).await;
    let live_ids: std::collections::HashSet<String> = live.keys().cloned().collect();
    let now = Utc::now();
    let task = update_task_with_live(
        &hub.root_data_dir,
        task_id,
        UpdateTaskInput {
            title: body.title,
            status,
            priority,
            assignee_id,
            assignee_name,
            note: body.note.map(Some),
            spec: body.spec.map(Some),
            acceptance_criteria: body.acceptance_criteria,
            pr_url,
            actor: TaskActor::Human,
        },
        &live_ids,
        now,
    )
    .map_err(|e| (if e.contains("not found") { StatusCode::NOT_FOUND } else { StatusCode::BAD_REQUEST }, e))?;
    let task_view = evaluate_task_health_with_work(&task, &live, now);
    let tasks = list_task_views_with_work(&hub.root_data_dir, &live, now);
    Ok(Json(serde_json::json!({ "ok": true, "task": task_view, "tasks": tasks })))
}

pub(super) async fn api_backchannel_tasks_delete(
    State(hub): State<Arc<AgentHub>>,
    AxumPath(task_id): AxumPath<u64>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    delete_task(&hub.root_data_dir, task_id).map_err(|e| (StatusCode::NOT_FOUND, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "tasks": task_views_for_hub(&hub).await })))
}

pub(super) async fn api_backchannel_tasks_clear_done(
    State(hub): State<Arc<AgentHub>>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let removed = clear_done_tasks(&hub.root_data_dir).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "removed": removed, "tasks": task_views_for_hub(&hub).await })))
}
