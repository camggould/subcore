use std::sync::Arc;

use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;

use crate::core::permissions::{
    remove_permission_approval, upsert_permission_approval, PermissionApproval,
    PermissionDecision, PermissionScope,
};
use crate::AppState;

#[derive(Deserialize, Default)]
pub(super) struct UpsertApprovalPayload {
    #[serde(default)]
    id: Option<String>,
    scope: PermissionScope,
    target: String,
    decision: PermissionDecision,
    #[serde(default)]
    note: Option<String>,
}

#[derive(Deserialize, Default)]
pub(super) struct SystemPermissionsPayload {
    #[serde(default)]
    allow_agent_rebuild: Option<bool>,
    #[serde(default)]
    auto_deploy_ios_on_rebuild: Option<bool>,
}

pub(super) async fn api_get_permissions(
    State(state): State<Arc<AppState>>,
) -> Json<serde_json::Value> {
    let file_cfg = crate::config::load_file_config(&state.settings.config_path);
    let sandboxes: Vec<serde_json::Value> = file_cfg
        .sandboxes
        .iter()
        .map(|sb| {
            serde_json::json!({
                "id": sb.id,
                "name": sb.name,
                "contribution_mode": sb.is_contribution_mode(),
                "pr_policy": sb.effective_pr_policy(),
                "max_open_prs": sb.max_open_prs.unwrap_or(2),
            })
        })
        .collect();

    Json(serde_json::json!({
        "ok": true,
        "system": {
            "allow_agent_rebuild": file_cfg.allow_agent_rebuild.unwrap_or(false),
            "auto_deploy_ios_on_rebuild": file_cfg.auto_deploy_ios_on_rebuild.unwrap_or(false),
        },
        "sandboxes": sandboxes,
        "approvals": file_cfg.permission_approvals,
    }))
}

pub(super) async fn api_upsert_permission_approval(
    State(state): State<Arc<AppState>>,
    Json(body): Json<UpsertApprovalPayload>,
) -> (StatusCode, Json<serde_json::Value>) {
    let mut file_cfg = crate::config::load_file_config(&state.settings.config_path);
    let incoming = PermissionApproval {
        id: body.id.unwrap_or_default(),
        scope: body.scope,
        target: body.target,
        decision: body.decision,
        note: body.note,
        updated_at: String::new(),
    };
    let saved = match upsert_permission_approval(&mut file_cfg.permission_approvals, incoming) {
        Ok(rule) => rule,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "ok": false, "error": err })),
            );
        }
    };
    if let Err(err) = crate::config::save_file_config(&state.settings.config_path, &file_cfg) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": format!("Failed to save config: {err}") })),
        );
    }
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "ok": true,
            "approval": saved,
            "approvals": file_cfg.permission_approvals,
        })),
    )
}

pub(super) async fn api_delete_permission_approval(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> (StatusCode, Json<serde_json::Value>) {
    let mut file_cfg = crate::config::load_file_config(&state.settings.config_path);
    let removed = remove_permission_approval(&mut file_cfg.permission_approvals, id.trim());
    if !removed {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "ok": false, "error": "Permission approval not found." })),
        );
    }
    if let Err(err) = crate::config::save_file_config(&state.settings.config_path, &file_cfg) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": format!("Failed to save config: {err}") })),
        );
    }
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "ok": true,
            "removed": true,
            "approvals": file_cfg.permission_approvals,
        })),
    )
}

pub(super) async fn api_update_system_permissions(
    State(state): State<Arc<AppState>>,
    Json(body): Json<SystemPermissionsPayload>,
) -> (StatusCode, Json<serde_json::Value>) {
    let mut file_cfg = crate::config::load_file_config(&state.settings.config_path);
    if let Some(v) = body.allow_agent_rebuild {
        file_cfg.allow_agent_rebuild = Some(v);
    }
    if let Some(v) = body.auto_deploy_ios_on_rebuild {
        file_cfg.auto_deploy_ios_on_rebuild = Some(v);
    }
    if let Err(err) = crate::config::save_file_config(&state.settings.config_path, &file_cfg) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": format!("Failed to save config: {err}") })),
        );
    }
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "ok": true,
            "system": {
                "allow_agent_rebuild": file_cfg.allow_agent_rebuild.unwrap_or(false),
                "auto_deploy_ios_on_rebuild": file_cfg.auto_deploy_ios_on_rebuild.unwrap_or(false),
            },
        })),
    )
}
