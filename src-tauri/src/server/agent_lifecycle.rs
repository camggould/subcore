use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::StatusCode;
use axum::Json;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::AppState;

use super::build_companion_router;
use super::hub::{AgentHub, AgentRuntimeEntry};

fn default_true_flag() -> bool { true }
fn lock_err<E>(_: E) -> (StatusCode, String) {
    (StatusCode::INTERNAL_SERVER_ERROR, "registry lock poisoned".to_string())
}

#[derive(Deserialize)]
pub(super) struct CreateAgentPayload {
    pub(super) name: String,
    pub(super) tagline: Option<String>,
    pub(super) accent: Option<String>,
    pub(super) preset: Option<String>,
    #[serde(default)]
    pub(super) tts_voice: Option<String>,
    #[serde(default = "default_true_flag")]
    pub(super) activate: bool,
}

#[derive(Deserialize, Default)]
pub(super) struct UpdateAgentPayload {
    #[serde(default)]
    pub(super) name: Option<String>,
    #[serde(default)]
    pub(super) tagline: Option<Option<String>>,
    #[serde(default)]
    pub(super) accent: Option<String>,
    #[serde(default)]
    pub(super) tts_voice: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct DeleteAgentQuery {
    #[serde(default = "default_true_flag")]
    pub(super) purge_data: bool,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub(super) struct AgentCleanupReport {
    pub(super) tasks_unassigned: usize,
    pub(super) rooms_updated: usize,
    pub(super) rooms_archived: usize,
    pub(super) peer_dms_archived: usize,
    pub(super) worktrees_removed: usize,
}

fn sanitize_accent(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| s.starts_with('#') && (4..=9).contains(&s.len()))
        .map(String::from)
}

fn allocate_unique_slug(root_data_dir: &Path, existing_ids: &HashSet<String>, raw_name: &str) -> String {
    let mut base = crate::config::sanitize_sandbox_slug(raw_name);
    if base.is_empty() || base == "primary" {
        base = format!("agent-{}", chrono::Utc::now().timestamp() % 10000);
    }
    let agents_root = root_data_dir.join("agents");
    let taken = |c: &str| existing_ids.contains(c) || agents_root.join(c).exists();
    if !taken(&base) {
        return base;
    }
    for idx in 2..1000u32 {
        let candidate = format!("{base}-{idx}");
        if !taken(&candidate) {
            return candidate;
        }
    }
    format!("{base}-{}", chrono::Utc::now().timestamp() % 100000)
}

/// Remove an isolated secondary agent's data directory only after verifying it is a
/// direct child of `<root_data_dir>/agents` (defense against path traversal or primary wipe).
fn safe_purge_agent_data_dir(root_data_dir: &Path, agent_dir: &Path, agent_id: &str) -> bool {
    if agent_id.is_empty() || agent_id == "primary" {
        return false;
    }
    let expected = root_data_dir.join("agents").join(agent_id);
    if agent_dir != expected || !agent_dir.exists() {
        return false;
    }
    let agents_root = root_data_dir.join("agents");
    let canon_root = fs::canonicalize(&agents_root).unwrap_or(agents_root);
    let canon_dir = fs::canonicalize(agent_dir).unwrap_or_else(|_| agent_dir.to_path_buf());
    if canon_dir == canon_root || !canon_dir.starts_with(&canon_root) {
        return false;
    }
    match fs::remove_dir_all(&canon_dir) {
        Ok(()) => true,
        Err(err) => {
            warn!("Failed purging data directory for agent '{agent_id}': {err}");
            false
        }
    }
}

pub(super) async fn api_agents_list(State(hub): State<Arc<AgentHub>>) -> Json<serde_json::Value> {
    let active_id = hub.active_id.read().map(|g| g.clone()).unwrap_or_else(|_| "primary".to_string());
    let order = hub.order.read().map(|g| g.clone()).unwrap_or_default();
    let entries: Vec<(crate::config::AgentProfile, Arc<AppState>)> = hub
        .entries
        .read()
        .map(|map| {
            order.iter().filter_map(|id| map.get(id).map(|e| (e.profile.clone(), Arc::clone(&e.state)))).collect()
        })
        .unwrap_or_default();

    let mut list = Vec::with_capacity(entries.len());
    for (prof, st) in entries {
        let ident = crate::load_agent_identity(&st.db);
        let eff = st.settings.effective();
        let cells_count = st.fabric.lock().await.state.cells.len();
        list.push(serde_json::json!({
            "id": prof.id,
            "name": if ident.name.trim().is_empty() { prof.name } else { ident.name },
            "tagline": prof.tagline.or(ident.tagline),
            "accent": prof.accent,
            "is_primary": prof.is_primary,
            "active": prof.id == active_id,
            "avatar_url": ident.avatar_url,
            "tts_voice": eff.tts_voice,
            "cells_count": cells_count,
            "sandboxes_count": eff.sandboxes.len(),
            "connections": eff.connections,
        }));
    }
    Json(serde_json::json!({ "active_id": active_id, "agents": list }))
}

pub(super) async fn api_agents_create(
    State(hub): State<Arc<AgentHub>>,
    Json(body): Json<CreateAgentPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let name = body.name.trim();
    if name.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Agent name is required.".to_string()));
    }
    let existing_ids: HashSet<String> = hub.entries.read().map_err(lock_err)?.keys().cloned().collect();
    let slug = allocate_unique_slug(&hub.root_data_dir, &existing_ids, name);
    let accent = sanitize_accent(body.accent.as_deref()).unwrap_or_else(|| "#a78bfa".to_string());
    let tagline = body.tagline.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    let preset = body.preset.as_deref().unwrap_or("researcher");

    let profile = crate::config::AgentProfile {
        id: slug.clone(),
        name: name.chars().take(40).collect(),
        tagline: tagline.clone(),
        accent,
        is_primary: false,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    let dir = crate::config::agent_data_dir(&hub.root_data_dir, &profile);
    let cfg_path = dir.join("subcore.config.json");
    let mut file_cfg = crate::config::SubcoreFileConfig::default();
    file_cfg.onboarding_completed = true;
    file_cfg.user_name = Some(hub.primary_state.settings.effective_user_name());
    file_cfg.agent_name = Some(profile.name.clone());
    file_cfg.agent_tagline = tagline.clone();
    file_cfg.tts_voice = body
        .tts_voice
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    file_cfg.connections = crate::config::ConnectionsConfig::for_preset(preset);
    file_cfg.mock_hardware = Some(hub.primary_state.settings.effective().mock_hardware);
    crate::config::save_file_config(&cfg_path, &file_cfg)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    let agent_settings = crate::config::Settings::for_agent_dir(&hub.primary_state.settings, &profile, &dir);
    let mut raw_st = AppState::new(agent_settings).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    raw_st.permission_requests = Arc::clone(&hub.primary_state.permission_requests);
    let st = Arc::new(raw_st);
    {
        let mut ident = crate::load_agent_identity(&st.db);
        ident.name = profile.name.clone();
        ident.tagline = tagline.clone();
        crate::save_agent_identity(&st.db, &ident);
    }
    let router = build_companion_router(Arc::clone(&st));
    let bg_tasks = crate::spawn_agent_background_loops(Arc::clone(&st), Some(Arc::clone(&hub.primary_state)));

    hub.entries.write().map_err(lock_err)?.insert(
        slug.clone(),
        AgentRuntimeEntry { profile: profile.clone(), state: st, router, bg_tasks },
    );
    if let Ok(mut ord) = hub.order.write() {
        if !ord.contains(&slug) {
            ord.push(slug.clone());
        }
    }
    if body.activate {
        if let Ok(mut act) = hub.active_id.write() {
            *act = slug.clone();
        }
    }
    let _ = hub.persist_registry();
    Ok(Json(serde_json::json!({
        "ok": true,
        "agent": profile,
        "active_id": hub.active_id.read().map(|g| g.clone()).unwrap_or(slug),
    })))
}

pub(super) async fn api_agents_update(
    State(hub): State<Arc<AgentHub>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<UpdateAgentPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (updated_profile, state) = {
        let mut map = hub.entries.write().map_err(lock_err)?;
        let Some(entry) = map.get_mut(&id) else {
            return Err((StatusCode::NOT_FOUND, format!("Agent '{id}' not found.")));
        };
        let live_ident = crate::load_agent_identity(&entry.state.db);
        if !live_ident.name.trim().is_empty() {
            entry.profile.name = live_ident.name.trim().chars().take(40).collect();
        }
        if let Some(tag) = live_ident.tagline.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            entry.profile.tagline = Some(tag.chars().take(80).collect());
        }
        if let Some(ref raw_name) = body.name {
            let trimmed = raw_name.trim();
            if trimmed.is_empty() {
                return Err((StatusCode::BAD_REQUEST, "Agent name cannot be empty.".to_string()));
            }
            entry.profile.name = trimmed.chars().take(40).collect();
        }
        if let Some(ref raw_tagline) = body.tagline {
            entry.profile.tagline = raw_tagline
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.chars().take(80).collect());
        }
        if let Some(clean) = sanitize_accent(body.accent.as_deref()) {
            entry.profile.accent = clean;
        }
        (entry.profile.clone(), Arc::clone(&entry.state))
    };

    let mut ident = crate::load_agent_identity(&state.db);
    ident.name = updated_profile.name.clone();
    ident.tagline = updated_profile.tagline.clone();
    crate::save_agent_identity(&state.db, &ident);

    let cfg_path = state.settings.config_path.clone();
    let mut cfg = crate::config::load_file_config(&cfg_path);
    cfg.agent_name = Some(updated_profile.name.clone());
    cfg.agent_tagline = updated_profile.tagline.clone();
    if let Some(ref raw_voice) = body.tts_voice {
        let trimmed = raw_voice.trim();
        if !trimmed.is_empty() {
            cfg.tts_voice = Some(trimmed.to_string());
        }
    }
    let _ = crate::config::save_file_config(&cfg_path, &cfg);
    crate::config::set_runtime_config_for_path(&cfg_path, cfg);

    let effective_voice = state.settings.effective().tts_voice;
    let _ = hub.persist_registry();
    Ok(Json(serde_json::json!({ "ok": true, "agent": updated_profile, "tts_voice": effective_voice })))
}

pub(super) async fn api_agents_activate(
    State(hub): State<Arc<AgentHub>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    if !hub.entries.read().map(|m| m.contains_key(&id)).unwrap_or(false) {
        return Err((StatusCode::NOT_FOUND, format!("Agent '{id}' not found.")));
    }
    if let Ok(mut act) = hub.active_id.write() {
        *act = id.clone();
    }
    let _ = hub.persist_registry();
    Ok(Json(serde_json::json!({ "ok": true, "active_id": id })))
}

pub(super) async fn api_agents_delete(
    State(hub): State<Arc<AgentHub>>,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<DeleteAgentQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    if id == "primary" {
        return Err((StatusCode::BAD_REQUEST, "Cannot remove the primary agent.".to_string()));
    }
    let entry = {
        let mut map = hub.entries.write().map_err(lock_err)?;
        match map.get(&id) {
            Some(existing) if existing.profile.is_primary => {
                return Err((StatusCode::BAD_REQUEST, "Cannot remove the primary agent.".to_string()));
            }
            Some(_) => map.remove(&id).unwrap(),
            None => return Err((StatusCode::NOT_FOUND, format!("Agent '{id}' not found."))),
        }
    };

    if let Ok(mut ord) = hub.order.write() {
        ord.retain(|x| x != &id);
    }
    let next_active_id = hub.active_id.write().map(|mut act| {
        if *act == id {
            *act = "primary".to_string();
        }
        act.clone()
    }).unwrap_or_else(|_| "primary".to_string());

    // 1. Signal cooperative shutdown, cancel active Studio/followups, and abort owned loops.
    entry.state.request_shutdown();
    for handle in &entry.bg_tasks {
        handle.abort();
    }
    crate::core::backchannel::clear_backchannel_agent_active(&id);
    crate::core::peer_dms::clear_peer_dm_agent_active(&id);

    // 2. Snapshot paths & sandbox lists, evict config cache, flush WAL, then drop handles.
    let agent_dir: PathBuf = crate::config::agent_data_dir(&hub.root_data_dir, &entry.profile);
    let cfg_path = entry.state.settings.config_path.clone();
    let agent_sandbox_dir = entry.state.settings.sandbox_dir.clone();
    let agent_sandboxes = entry.state.settings.effective().sandboxes;
    let primary_sandbox_dir = hub.primary_state.settings.sandbox_dir.clone();
    let primary_sandboxes = hub.primary_state.settings.effective().sandboxes;

    crate::config::remove_runtime_config_for_path(&cfg_path);
    entry.state.db.checkpoint_wal();
    drop(entry);

    // 3. Persist updated agents.json immediately.
    let _ = hub.persist_registry();

    // 4. Clean cross-agent references: Backchannel tasks, custom rooms, and contrib worktrees.
    let mut cleanup = AgentCleanupReport::default();
    match crate::core::backchannel_tasks::unassign_tasks_for_agent(&hub.root_data_dir, &id) {
        Ok(n) => cleanup.tasks_unassigned = n,
        Err(err) => warn!("Failed unassigning tasks for deleted agent '{id}': {err}"),
    }
    match crate::core::rooms::remove_agent_from_rooms(&hub.root_data_dir, &id) {
        Ok(r) => {
            cleanup.rooms_updated = r.rooms_updated;
            cleanup.rooms_archived = r.rooms_archived;
        }
        Err(err) => warn!("Failed pruning room membership for deleted agent '{id}': {err}"),
    }
    match crate::core::peer_dms::archive_peer_dms_for_agent(&hub.root_data_dir, &id) {
        Ok(n) => cleanup.peer_dms_archived = n,
        Err(err) => warn!("Failed archiving peer DMs for deleted agent '{id}': {err}"),
    }
    cleanup.worktrees_removed += crate::core::contrib_worktree::remove_agent_contrib_worktrees(
        &agent_sandboxes, &agent_sandbox_dir, &id,
    );
    cleanup.worktrees_removed += crate::core::contrib_worktree::remove_agent_contrib_worktrees(
        &primary_sandboxes, &primary_sandbox_dir, &id,
    );

    // 5. Purge isolated disk directory when requested (default: true).
    let purged_data = query.purge_data && safe_purge_agent_data_dir(&hub.root_data_dir, &agent_dir, &id);
    info!(
        "Deleted agent '{id}' (purged_data={purged_data}, tasks_unassigned={}, rooms_updated={}, rooms_archived={}, worktrees_removed={})",
        cleanup.tasks_unassigned, cleanup.rooms_updated, cleanup.rooms_archived, cleanup.worktrees_removed
    );

    Ok(Json(serde_json::json!({
        "ok": true,
        "removed": id,
        "active_id": next_active_id,
        "purged_data": purged_data,
        "cleanup": cleanup,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::config::{SandboxAppConfig, Settings, SubcoreFileConfig};
    use crate::core::backchannel_tasks::{
        create_task, list_tasks, update_task, CreateTaskInput, TaskActor, TaskStatus, UpdateTaskInput,
    };
    use crate::core::contrib_worktree::ensure_agent_contrib_worktree;
    use crate::core::rooms::{create_room, get_room_meta, DEFAULT_ROOM_ID};

    fn temp_root(tag: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("subcore-agent-lifecycle-{tag}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        fs::canonicalize(&dir).unwrap_or(dir)
    }

    fn init_git_repo(repo_dir: &Path) {
        fs::create_dir_all(repo_dir).unwrap();
        let run = |args: &[&str]| {
            let mut cmd = Command::new("git");
            cmd.current_dir(repo_dir).args(args);
            for var in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_PREFIX"] {
                cmd.env_remove(var);
            }
            let out = cmd.output().unwrap();
            assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
        };
        run(&["init", "-b", "main"]);
        run(&["config", "user.name", "Test User"]);
        run(&["config", "user.email", "test@example.com"]);
        fs::write(repo_dir.join("README.md"), "# repo\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-m", "init"]);
    }

    fn boot_test_hub(root: &Path, sandboxes: Vec<SandboxAppConfig>) -> Arc<AgentHub> {
        let mut cfg = SubcoreFileConfig::default();
        cfg.onboarding_completed = true;
        cfg.agent_name = Some("Primary".to_string());
        cfg.tts_voice = Some(crate::core::voice_stream::DEFAULT_TTS_VOICE.to_string());
        cfg.mock_hardware = Some(true);
        cfg.sandboxes = sandboxes;
        crate::config::save_file_config(&root.join("subcore.config.json"), &cfg).unwrap();

        let primary_settings = Settings::for_agent_dir(&Settings::for_test(root), &crate::config::AgentProfile::default(), root);
        Arc::new(AgentHub::boot(Arc::new(AppState::new(primary_settings).unwrap())))
    }

    #[tokio::test]
    async fn full_agent_lifecycle_create_update_delete_purges_all_state() {
        let root = temp_root("full-purge");
        let repo_dir = root.join("sandbox").join("contrib-demo");
        init_git_repo(&repo_dir);

        let sb = SandboxAppConfig {
            id: "contrib-demo".into(),
            name: "Contrib Demo".into(),
            dir: "contrib-demo".into(),
            repos: vec!["org/contrib-demo".into()],
            contribution_mode: Some(true),
            ..Default::default()
        };
        let hub = boot_test_hub(&root, vec![sb.clone()]);

        let created = api_agents_create(State(Arc::clone(&hub)), Json(CreateAgentPayload {
            name: "Atlas".into(), tagline: Some("systems researcher".into()),
            accent: Some("#34d399".into()), preset: Some("researcher".into()),
            tts_voice: Some("am_puck".into()), activate: true,
        })).await.expect("create failed").0;
        let agent_id = created["agent"]["id"].as_str().unwrap().to_string();
        assert_eq!(agent_id, "atlas");
        assert_eq!(created["active_id"].as_str(), Some("atlas"));
        let agent_dir = root.join("agents").join(&agent_id);
        assert!(agent_dir.join("subcortical.db").exists());

        let list_before = api_agents_list(State(Arc::clone(&hub))).await.0;
        let atlas_before = list_before["agents"].as_array().unwrap().iter().find(|a| a["id"] == "atlas").unwrap();
        let primary_before = list_before["agents"].as_array().unwrap().iter().find(|a| a["id"] == "primary").unwrap();
        assert_eq!(atlas_before["tts_voice"].as_str(), Some("am_puck"));
        assert_ne!(primary_before["tts_voice"].as_str(), Some("am_puck"));

        let updated = api_agents_update(State(Arc::clone(&hub)), AxumPath(agent_id.clone()), Json(UpdateAgentPayload {
            name: Some("Atlas Prime".into()), tagline: Some(Some("distributed systems".into())),
            accent: Some("#f59e0b".into()), tts_voice: Some("bf_emma".into()),
        })).await.expect("update failed").0;
        assert_eq!(updated["agent"]["name"].as_str(), Some("Atlas Prime"));
        assert_eq!(updated["agent"]["tagline"].as_str(), Some("distributed systems"));
        assert_eq!(updated["agent"]["accent"].as_str(), Some("#f59e0b"));
        assert_eq!(updated["tts_voice"].as_str(), Some("bf_emma"));
        assert_ne!(hub.primary_state.settings.effective().tts_voice, "bf_emma");

        let shared_room = create_room(&root, "Pair Room", vec!["primary".into(), agent_id.clone()]).unwrap();
        let solo_room = create_room(&root, "Solo Atlas", vec![agent_id.clone()]).unwrap();
        crate::core::peer_dms::append_peer_dm_message(
            &root, "primary", "Primary", "#38bdf8", None, &agent_id, "Atlas Prime", "Check logs", 0,
        ).unwrap();
        let active_task = create_task(&root, CreateTaskInput {
            title: "Active work".into(), status: Some(TaskStatus::Active),
            assignee_id: Some(agent_id.clone()), assignee_name: Some("Atlas Prime".into()),
            created_by: "user".into(), actor: TaskActor::Human, ..Default::default()
        }).unwrap();
        let done_task = create_task(&root, CreateTaskInput {
            title: "Shipped PR".into(), status: Some(TaskStatus::Triage),
            assignee_id: Some(agent_id.clone()), assignee_name: Some("Atlas Prime".into()),
            created_by: "user".into(), actor: TaskActor::Human, ..Default::default()
        }).unwrap();
        update_task(&root, done_task.id, UpdateTaskInput {
            status: Some(TaskStatus::Done), actor: TaskActor::Human, ..Default::default()
        }).unwrap();

        let wt = ensure_agent_contrib_worktree(&sb, &root.join("sandbox"), &agent_id).unwrap();
        assert!(wt.worktree_dir.is_dir());
        let state_ref = Arc::clone(&hub.entries.read().unwrap().get(&agent_id).unwrap().state);
        assert!(!state_ref.is_shutting_down());

        let deleted = api_agents_delete(
            State(Arc::clone(&hub)), AxumPath(agent_id.clone()), Query(DeleteAgentQuery { purge_data: true }),
        ).await.expect("delete failed").0;
        assert_eq!(deleted["ok"], true);
        assert_eq!(deleted["active_id"].as_str(), Some("primary"));
        assert_eq!(deleted["purged_data"], true);
        assert_eq!(deleted["cleanup"]["tasks_unassigned"], 1);
        assert_eq!(deleted["cleanup"]["rooms_updated"], 2);
        assert_eq!(deleted["cleanup"]["rooms_archived"], 1);
        assert_eq!(deleted["cleanup"]["peer_dms_archived"], 1);
        assert_eq!(deleted["cleanup"]["worktrees_removed"], 1);
        assert!(crate::core::peer_dms::list_peer_dm_threads(&root).is_empty());

        assert!(state_ref.is_shutting_down());
        assert!(!agent_dir.exists());
        assert!(!wt.worktree_dir.exists());
        assert!(repo_dir.join("README.md").is_file());

        let list = api_agents_list(State(Arc::clone(&hub))).await.0;
        assert_eq!(list["agents"].as_array().unwrap().len(), 1);
        assert_eq!(get_room_meta(&root, &shared_room.id).unwrap().member_ids, vec!["primary".to_string()]);
        assert!(get_room_meta(&root, &solo_room.id).is_none());
        assert!(get_room_meta(&root, DEFAULT_ROOM_ID).is_some());

        let tasks = list_tasks(&root);
        let t_active = tasks.iter().find(|t| t.id == active_task.id).unwrap();
        assert_eq!(t_active.status, TaskStatus::Triage);
        assert!(t_active.assignee_id.is_none());
        let t_done = tasks.iter().find(|t| t.id == done_task.id).unwrap();
        assert_eq!(t_done.status, TaskStatus::Done);
        assert_eq!(t_done.assignee_id.as_deref(), Some("atlas"));
        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn delete_with_keep_data_preserves_folder_and_avoids_slug_collision() {
        let root = temp_root("keep-data");
        let hub = boot_test_hub(&root, vec![]);
        let first = api_agents_create(State(Arc::clone(&hub)), Json(CreateAgentPayload {
            name: "Nova".into(), tagline: None, accent: None, preset: None, tts_voice: None, activate: false,
        })).await.unwrap().0;
        assert_eq!(first["agent"]["id"].as_str(), Some("nova"));
        let first_dir = root.join("agents").join("nova");
        assert!(first_dir.is_dir());

        let del = api_agents_delete(
            State(Arc::clone(&hub)), AxumPath("nova".into()), Query(DeleteAgentQuery { purge_data: false }),
        ).await.unwrap().0;
        assert_eq!(del["purged_data"], false);
        assert!(first_dir.is_dir());

        let second = api_agents_create(State(Arc::clone(&hub)), Json(CreateAgentPayload {
            name: "Nova".into(), tagline: None, accent: None, preset: None, tts_voice: None, activate: false,
        })).await.unwrap().0;
        assert_eq!(second["agent"]["id"].as_str(), Some("nova-2"));
        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn delete_rejects_primary_and_missing_agents() {
        let root = temp_root("guards");
        let hub = boot_test_hub(&root, vec![]);
        assert_eq!(
            api_agents_delete(State(Arc::clone(&hub)), AxumPath("primary".into()), Query(DeleteAgentQuery { purge_data: true }))
                .await.unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            api_agents_delete(State(Arc::clone(&hub)), AxumPath("ghost".into()), Query(DeleteAgentQuery { purge_data: true }))
                .await.unwrap_err().0,
            StatusCode::NOT_FOUND
        );
        let _ = fs::remove_dir_all(&root);
    }
}
