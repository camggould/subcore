use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::Json;
use serde::{Deserialize, Serialize};

use crate::AppState;
use super::hub::AgentHub;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(super) struct WorkspaceActivity {
    id: String,
    name: String,
    branch: String,
    short_branch: String,
    dirty_count: usize,
    commit_hash: Option<String>,
    commit_subject: Option<String>,
    commit_at: Option<String>,
    #[serde(skip_serializing)]
    commit_ts: i64,
    is_shared: bool,
}

fn short_branch_label(branch: &str) -> String {
    let trimmed = branch.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    trimmed
        .rsplit('/')
        .next()
        .filter(|seg| !seg.is_empty())
        .unwrap_or(trimmed)
        .to_string()
}

fn parse_git_log_record(raw: &str) -> (Option<String>, Option<String>, i64, Option<String>) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (None, None, 0, None);
    }
    let mut parts = trimmed.splitn(3, '\x1f');
    let hash = parts
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let subject = parts
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let ts = parts
        .next()
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(0);
    let commit_at = if ts > 0 {
        chrono::DateTime::from_timestamp(ts, 0).map(|dt| dt.to_rfc3339())
    } else {
        None
    };
    (hash, subject, ts, commit_at)
}

fn inspect_git_workspace(
    id: String,
    name: String,
    dir: &Path,
    is_shared: bool,
) -> Option<WorkspaceActivity> {
    if !dir.is_dir() || !dir.join(".git").exists() {
        return None;
    }

    let raw_branch = Command::new("git")
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .current_dir(dir)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();

    let dirty_count = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(dir)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter(|line| !line.trim().is_empty())
                .count()
        })
        .unwrap_or(0);

    let log_raw = Command::new("git")
        .args(["log", "-n", "1", "--format=%h%x1f%s%x1f%ct"])
        .current_dir(dir)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();

    let (commit_hash, commit_subject, commit_ts, commit_at) = parse_git_log_record(&log_raw);
    let branch = if raw_branch.is_empty() || raw_branch == "HEAD" {
        commit_hash.clone().unwrap_or_else(|| "detached".to_string())
    } else {
        raw_branch
    };
    let short_branch = short_branch_label(&branch);

    Some(WorkspaceActivity {
        id,
        name,
        branch,
        short_branch,
        dirty_count,
        commit_hash,
        commit_subject,
        commit_at,
        commit_ts,
        is_shared,
    })
}

async fn collect_hub_workspaces(hub: &AgentHub) -> Vec<WorkspaceActivity> {
    let mut unique: HashMap<String, (String, String, PathBuf, usize, bool)> = HashMap::new();
    let order = hub.order.read().map(|g| g.clone()).unwrap_or_default();
    if let Ok(map) = hub.entries.read() {
        for agent_id in &order {
            if let Some(entry) = map.get(agent_id) {
                let eff = entry.state.settings.effective();
                for sb in &eff.sandboxes {
                    let key = sb.canonical_dir_key(&entry.state.settings.sandbox_dir);
                    let dir = sb.resolve_dir(&entry.state.settings.sandbox_dir);
                    let display_name = if sb.name.trim().is_empty() {
                        sb.id.clone()
                    } else {
                        sb.name.trim().to_string()
                    };
                    let has_shared_path = sb.shared_path.is_some();
                    unique
                        .entry(key)
                        .and_modify(|(_, _, _, count, shared)| {
                            *count += 1;
                            *shared = *shared || has_shared_path;
                        })
                        .or_insert((sb.id.clone(), display_name, dir, 1, has_shared_path));
                }
            }
        }
    }

    let candidates: Vec<(String, String, PathBuf, bool)> = unique
        .into_values()
        .map(|(id, name, dir, count, has_shared_path)| (id, name, dir, count > 1 || has_shared_path))
        .collect();

    if candidates.is_empty() {
        return Vec::new();
    }

    tokio::task::spawn_blocking(move || {
        let mut items: Vec<WorkspaceActivity> = candidates
            .into_iter()
            .filter_map(|(id, name, dir, is_shared)| {
                inspect_git_workspace(id, name, &dir, is_shared)
            })
            .collect();
        items.sort_by(|a, b| {
            (b.dirty_count > 0)
                .cmp(&(a.dirty_count > 0))
                .then_with(|| b.is_shared.cmp(&a.is_shared))
                .then_with(|| b.commit_ts.cmp(&a.commit_ts))
                .then_with(|| a.name.cmp(&b.name))
        });
        items
    })
    .await
    .unwrap_or_default()
}


#[derive(Deserialize)]
pub(super) struct BackchannelSendPayload {
    text: String,
    #[serde(default)]
    reply_to: Option<u64>,
}

#[derive(Deserialize)]
pub(super) struct BackchannelImagePayload {
    image_base64: String,
    #[serde(default)]
    mime_type: Option<String>,
    #[serde(default)]
    caption: Option<String>,
    #[serde(default)]
    reply_to: Option<u64>,
}

#[derive(Deserialize)]
pub(super) struct BackchannelReactPayload {
    message_id: u64,
    emoji: String,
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
    let agent_entries: Vec<(crate::config::AgentProfile, Arc<AppState>)> = hub
        .entries
        .read()
        .map(|map| {
            order
                .iter()
                .filter_map(|id| map.get(id).map(|e| (e.profile.clone(), Arc::clone(&e.state))))
                .collect()
        })
        .unwrap_or_default();

    let mut participants: Vec<serde_json::Value> = Vec::with_capacity(agent_entries.len());
    for (profile, state) in agent_entries {
        let ident = crate::load_agent_identity(&state.db);
        let studio = state.studio_status.lock().await.clone();
        participants.push(serde_json::json!({
            "id": profile.id,
            "name": if ident.name.trim().is_empty() { profile.name } else { ident.name },
            "tagline": profile.tagline.or(ident.tagline),
            "accent": profile.accent,
            "avatar_url": ident.avatar_url,
            "studio": studio,
        }));
    }

    let workspaces = collect_hub_workspaces(&hub).await;
    let active_agents = crate::core::backchannel::snapshot_backchannel_activity();
    let tasks = crate::core::backchannel_tasks::list_tasks(&hub.root_data_dir);

    Json(serde_json::json!({
        "auto_reply": bc.auto_reply,
        "messages": bc.messages,
        "participants": participants,
        "workspaces": workspaces,
        "active_agents": active_agents,
        "tasks": tasks,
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
        body.reply_to,
    )
    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "message": msg })))
}

pub(super) async fn api_backchannel_image(
    State(hub): State<Arc<AgentHub>>,
    Json(body): Json<BackchannelImagePayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    use base64::Engine as _;
    let raw_b64 = body
        .image_base64
        .split(',')
        .last()
        .unwrap_or(&body.image_base64)
        .trim();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(raw_b64)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("Invalid base64 image: {e}")))?;
    if bytes.is_empty() || bytes.len() > 12 * 1024 * 1024 {
        return Err((
            StatusCode::BAD_REQUEST,
            "Image must be between 1B and 12MB".to_string(),
        ));
    }
    let ext = match body
        .mime_type
        .as_deref()
        .unwrap_or("image/jpeg")
        .to_ascii_lowercase()
        .as_str()
    {
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => "jpg",
    };
    let gallery_dir = &hub.primary_state.settings.gallery_dir;
    let _ = std::fs::create_dir_all(gallery_dir);
    let fname = format!("bc-{}.{ext}", chrono::Utc::now().timestamp_millis());
    let dest = gallery_dir.join(&fname);
    std::fs::write(&dest, &bytes)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let caption = body.caption.unwrap_or_default().trim().to_string();
    let combined = if caption.is_empty() {
        format!("[[image:/gallery/{fname}]]")
    } else {
        format!("[[image:/gallery/{fname}]]\n{caption}")
    };
    let user_name = hub.primary_state.settings.effective_user_name();
    let msg = crate::core::backchannel::append_backchannel_message(
        &hub.root_data_dir,
        "user",
        &user_name,
        "#e4e4e7",
        None,
        &combined,
        body.reply_to,
    )
    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "message": msg })))
}

pub(super) async fn api_backchannel_react(
    State(hub): State<Arc<AgentHub>>,
    Json(body): Json<BackchannelReactPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let actor = hub.primary_state.settings.effective_user_name();
    let reactions = crate::core::backchannel::toggle_backchannel_reaction(
        &hub.root_data_dir,
        body.message_id,
        &body.emoji,
        &actor,
    )
    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::json!({
        "ok": true,
        "message_id": body.message_id,
        "reactions": reactions,
    })))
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

#[derive(Deserialize)]
pub(super) struct BackchannelStudioSteerPayload {
    note: String,
}

pub(super) async fn api_backchannel_studio_stop(
    State(hub): State<Arc<AgentHub>>,
    AxumPath(agent_id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let state = hub
        .entries
        .read()
        .ok()
        .and_then(|m| m.get(&agent_id).map(|e| Arc::clone(&e.state)))
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("Unknown agent '{agent_id}'")))?;
    state
        .studio_cancel
        .store(true, std::sync::atomic::Ordering::SeqCst);
    {
        let mut st = state.studio_status.lock().await;
        if st.active {
            st.phase = Some("Stopping studio…".to_string());
        }
    }
    Ok(Json(serde_json::json!({ "ok": true, "agent_id": agent_id })))
}

pub(super) async fn api_backchannel_studio_steer(
    State(hub): State<Arc<AgentHub>>,
    AxumPath(agent_id): AxumPath<String>,
    Json(body): Json<BackchannelStudioSteerPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let note = body.note.trim();
    if note.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Steer note cannot be empty".to_string()));
    }
    let state = hub
        .entries
        .read()
        .ok()
        .and_then(|m| m.get(&agent_id).map(|e| Arc::clone(&e.state)))
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("Unknown agent '{agent_id}'")))?;
    let active = state.studio_status.lock().await.active;
    if !active {
        return Err((StatusCode::CONFLICT, "Agent has no active Studio run".to_string()));
    }
    state.studio_inbox.lock().await.push(note.to_string());
    Ok(Json(serde_json::json!({ "ok": true, "agent_id": agent_id })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_branch_label_strips_nested_prefix() {
        assert_eq!(short_branch_label("agent/demo/live-pill"), "live-pill");
        assert_eq!(short_branch_label("main"), "main");
        assert_eq!(short_branch_label("  feature/ui  "), "ui");
        assert_eq!(short_branch_label(""), "");
    }

    #[test]
    fn parse_git_log_record_handles_subject_and_timestamp() {
        let (hash, subject, ts, iso) =
            parse_git_log_record("b246c42\x1fFix backchannel routing | unread\x1f1765650000\n");
        assert_eq!(hash.as_deref(), Some("b246c42"));
        assert_eq!(subject.as_deref(), Some("Fix backchannel routing | unread"));
        assert_eq!(ts, 1765650000);
        assert!(iso.is_some());
    }

    #[test]
    fn parse_git_log_record_handles_empty_output() {
        let (hash, subject, ts, iso) = parse_git_log_record("   ");
        assert!(hash.is_none());
        assert!(subject.is_none());
        assert_eq!(ts, 0);
        assert!(iso.is_none());
    }

    #[test]
    fn inspect_git_workspace_returns_none_without_git_dir() {
        let tmp = std::env::temp_dir().join(format!(
            "subcore_ws_test_{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&tmp);
        let res = inspect_git_workspace("demo".into(), "Demo".into(), &tmp, true);
        let _ = std::fs::remove_dir_all(&tmp);
        assert!(res.is_none());
    }
}

