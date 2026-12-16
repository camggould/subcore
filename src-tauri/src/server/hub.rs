use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use axum::body::Body;
use axum::extract::{Path as AxumPath, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Router;
use tower::ServiceExt;
use tracing::warn;

use crate::AppState;
use super::build_companion_router;

pub(super) struct AgentRuntimeEntry {
    pub(super) profile: crate::config::AgentProfile,
    pub(super) state: Arc<AppState>,
    pub(super) router: Router,
    pub(super) bg_tasks: Vec<tokio::task::JoinHandle<()>>,
}

/// Multi-agent host coordinator: manages isolated `AppState` + `Router` instances for every
/// registered agent while sharing a single lightweight HTTP/Tauri server.
pub struct AgentHub {
    pub(super) root_data_dir: PathBuf,
    pub(super) primary_state: Arc<AppState>,
    pub(super) entries: RwLock<HashMap<String, AgentRuntimeEntry>>,
    pub(super) order: RwLock<Vec<String>>,
    pub(super) active_id: RwLock<String>,
    pub stt: Arc<crate::sensors::speech_stt::SttController>,
}

pub(super) fn resolve_entry_display_name(
    profile: &crate::config::AgentProfile,
    state: &AppState,
) -> String {
    let ident = crate::load_agent_identity(&state.db);
    if ident.name.trim().is_empty() {
        profile.name.clone()
    } else {
        ident.name
    }
}

fn reconcile_profile_from_identity(
    profile: &mut crate::config::AgentProfile,
    db: &crate::db::EpisodicDb,
) {
    let ident = crate::load_agent_identity(db);
    let clean_name = ident.name.trim();
    if !clean_name.is_empty() {
        profile.name = clean_name.chars().take(40).collect();
    }
    if let Some(tag) = ident.tagline.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        profile.tagline = Some(tag.chars().take(80).collect());
    }
}

impl AgentHub {
    pub fn boot(primary_state: Arc<AppState>) -> Self {
        let root_data_dir = primary_state
            .settings
            .config_path
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(crate::config::default_data_dir);
        let primary_ident = crate::load_agent_identity(&primary_state.db);
        let reg = crate::config::load_agent_registry(
            &root_data_dir,
            &primary_ident.name,
            primary_ident.tagline.as_deref(),
        );

        let mut entries = HashMap::new();
        let mut order = Vec::new();
        for profile in &reg.agents {
            if profile.is_primary || profile.id == "primary" {
                let mut reconciled = profile.clone();
                reconcile_profile_from_identity(&mut reconciled, &primary_state.db);
                let router = build_companion_router(Arc::clone(&primary_state));
                entries.insert(
                    reconciled.id.clone(),
                    AgentRuntimeEntry {
                        profile: reconciled,
                        state: Arc::clone(&primary_state),
                        router,
                        bg_tasks: Vec::new(),
                    },
                );
                order.push(profile.id.clone());
            } else {
                let dir = crate::config::agent_data_dir(&root_data_dir, profile);
                let agent_settings =
                    crate::config::Settings::for_agent_dir(&primary_state.settings, profile, &dir);
                match AppState::new(agent_settings) {
                    Ok(mut st) => {
                        st.permission_requests = Arc::clone(&primary_state.permission_requests);
                        let arc_st = Arc::new(st);
                        let mut reconciled = profile.clone();
                        reconcile_profile_from_identity(&mut reconciled, &arc_st.db);
                        let router = build_companion_router(Arc::clone(&arc_st));
                        entries.insert(
                            reconciled.id.clone(),
                            AgentRuntimeEntry {
                                profile: reconciled,
                                state: arc_st,
                                router,
                                bg_tasks: Vec::new(),
                            },
                        );
                        order.push(profile.id.clone());
                    }
                    Err(e) => {
                        warn!("Failed to boot secondary agent '{}': {e}", profile.id);
                    }
                }
            }
        }
        let active_id = if entries.contains_key(&reg.active_id) {
            reg.active_id.clone()
        } else {
            "primary".to_string()
        };
        let hub = Self {
            root_data_dir,
            primary_state,
            entries: RwLock::new(entries),
            order: RwLock::new(order),
            active_id: RwLock::new(active_id),
            stt: Arc::new(crate::sensors::speech_stt::SttController::new()),
        };
        let _ = hub.persist_registry();
        hub
    }

    pub fn sandbox_lookup_roots(
        &self,
        preferred_agent: Option<&str>,
    ) -> Vec<crate::app::commands::SandboxLookupRoot> {
        let preferred_id = preferred_agent
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .unwrap_or_else(|| {
                self.active_id
                    .read()
                    .map(|g| g.clone())
                    .unwrap_or_else(|_| "primary".to_string())
            });

        let mut roots = Vec::new();
        if let Ok(map) = self.entries.read() {
            if let Some(pref) = map.get(&preferred_id) {
                roots.push(crate::app::commands::SandboxLookupRoot::from_state(&pref.state));
            }
            let order = self.order.read().map(|g| g.clone()).unwrap_or_default();
            for id in order {
                if id == preferred_id {
                    continue;
                }
                if let Some(entry) = map.get(&id) {
                    roots.push(crate::app::commands::SandboxLookupRoot::from_state(&entry.state));
                }
            }
        }
        if roots.is_empty() {
            roots.push(crate::app::commands::SandboxLookupRoot::from_state(
                &self.primary_state,
            ));
        }
        roots
    }

    pub fn spawn_all_background_loops(self: &Arc<Self>) {
        // Consume any pending restart handoff BEFORE spawning agent background loops and gate
        // affected agents so queued commitments cannot steal their Studio slot before recovery runs.
        let pending_handoff = crate::core::local_rebuild::take_restart_handoff(&self.root_data_dir);
        let states: Vec<(String, bool, Arc<AppState>)> = self
            .entries
            .read()
            .map(|m| {
                m.iter()
                    .map(|(id, e)| (id.clone(), e.profile.is_primary, Arc::clone(&e.state)))
                    .collect()
            })
            .unwrap_or_default();
        if let Some(ref handoff) = pending_handoff {
            for paused in &handoff.interrupted_studios {
                if let Some((_, _, st)) = states.iter().find(|(id, _, _)| id == &paused.agent_id) {
                    st.restart_recovery_pending
                        .store(true, std::sync::atomic::Ordering::SeqCst);
                }
            }
        }
        for (id, is_primary, st) in states {
            let host = if is_primary {
                None
            } else {
                Some(Arc::clone(&self.primary_state))
            };
            let handles = crate::spawn_agent_background_loops(st, host);
            if let Ok(mut map) = self.entries.write() {
                if let Some(entry) = map.get_mut(&id) {
                    entry.bg_tasks.extend(handles);
                } else {
                    for h in handles {
                        h.abort();
                    }
                }
            }
        }
        Self::spawn_backchannel_relay(Arc::clone(self));
        Self::spawn_autonomous_backchannel_impulses(Arc::clone(self));
        Self::spawn_peer_dm_relay(Arc::clone(self));
        Self::spawn_rebuild_listener(Arc::clone(self));
        Self::spawn_ios_deploy_listener(Arc::clone(self));
        if let Some(handoff) = pending_handoff {
            Self::spawn_post_restart_recovery(Arc::clone(self), handoff);
        }
    }

    pub(super) fn persist_registry(&self) -> Result<(), String> {
        let order = self.order.read().map(|g| g.clone()).unwrap_or_default();
        let active_id = self
            .active_id
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "primary".to_string());
        let agents = self
            .entries
            .write()
            .map(|mut map| {
                order
                    .iter()
                    .filter_map(|id| {
                        map.get_mut(id).map(|e| {
                            reconcile_profile_from_identity(&mut e.profile, &e.state.db);
                            e.profile.clone()
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        crate::config::save_agent_registry(
            &self.root_data_dir,
            &crate::config::AgentRegistry { active_id, agents },
        )
    }

    fn router_for(&self, requested_id: Option<&str>) -> Router {
        let active = self
            .active_id
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "primary".to_string());
        let target_id = requested_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(active.as_str());
        if let Ok(map) = self.entries.read() {
            if let Some(entry) = map.get(target_id) {
                return entry.router.clone();
            }
            if let Some(primary) = map.get("primary") {
                return primary.router.clone();
            }
        }
        build_companion_router(Arc::clone(&self.primary_state))
    }
}

fn extract_requested_agent_id(req: &Request<Body>) -> Option<String> {
    if let Some(h) = req
        .headers()
        .get("x-subcore-agent")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(h.to_string());
    }
    if let Some(q) = req.uri().query() {
        for pair in q.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                if k == "agent" && !v.trim().is_empty() {
                    return Some(v.trim().to_string());
                }
            }
        }
    }
    None
}

pub(super) async fn dispatch_to_agent(State(hub): State<Arc<AgentHub>>, req: Request<Body>) -> Response {
    let req_agent = extract_requested_agent_id(&req);
    let router = hub.router_for(req_agent.as_deref());
    match router.oneshot(req).await {
        Ok(resp) => resp,
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Agent dispatch error: {err}"),
        )
            .into_response(),
    }
}

pub(super) async fn api_hub_gallery(
    State(hub): State<Arc<AgentHub>>,
    AxumPath(rel_path): AxumPath<String>,
    Query(params): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let trimmed = rel_path.trim_start_matches('/');
    if trimmed.is_empty()
        || trimmed.contains("..")
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        return (StatusCode::BAD_REQUEST, "invalid gallery path").into_response();
    }

    // Prefer the explicitly requested agent (`?agent=` / `X-Subcore-Agent` / active agent),
    // then fall back across every registered agent's gallery_dir so cross-agent avatars
    // (sidebar rail, Backchannel room, iOS app) never break regardless of active selection.
    let preferred_id = params
        .get("agent")
        .map(String::as_str)
        .or_else(|| headers.get("x-subcore-agent").and_then(|v| v.to_str().ok()))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| {
            hub.active_id
                .read()
                .map(|g| g.clone())
                .unwrap_or_else(|_| "primary".to_string())
        });

    let mut candidate_dirs: Vec<PathBuf> = Vec::new();
    if let Ok(map) = hub.entries.read() {
        if let Some(pref) = map.get(&preferred_id) {
            candidate_dirs.push(pref.state.settings.gallery_dir.clone());
        }
        let order = hub.order.read().map(|g| g.clone()).unwrap_or_default();
        for id in order {
            if id == preferred_id {
                continue;
            }
            if let Some(entry) = map.get(&id) {
                let d = entry.state.settings.gallery_dir.clone();
                if !candidate_dirs.contains(&d) {
                    candidate_dirs.push(d);
                }
            }
        }
        for (id, entry) in map.iter() {
            if *id == preferred_id {
                continue;
            }
            let d = entry.state.settings.gallery_dir.clone();
            if !candidate_dirs.contains(&d) {
                candidate_dirs.push(d);
            }
        }
    }
    if candidate_dirs.is_empty() {
        candidate_dirs.push(hub.primary_state.settings.gallery_dir.clone());
    }

    let mut resolved: Option<PathBuf> = None;
    for dir in candidate_dirs {
        let candidate = dir.join(trimmed);
        if candidate.is_file() {
            resolved = Some(candidate);
            break;
        }
    }
    let Some(file_path) = resolved else {
        return (StatusCode::NOT_FOUND, "gallery asset not found").into_response();
    };

    let bytes = match tokio::fs::read(&file_path).await {
        Ok(b) => b,
        Err(_) => return (StatusCode::NOT_FOUND, "gallery asset unreadable").into_response(),
    };
    let mime = match file_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("svg") => "image/svg+xml; charset=utf-8",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("avif") => "image/avif",
        Some("ico") => "image/x-icon",
        _ => "application/octet-stream",
    };

    let mut resp = Response::new(Body::from(bytes));
    resp.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=300"),
    );
    resp
}


pub(super) fn resolve_hub_agent_state(
    hub: &AgentHub,
    headers: &HeaderMap,
    params: &HashMap<String, String>,
) -> (String, Arc<AppState>) {
    let requested = params
        .get("agent")
        .map(String::as_str)
        .or_else(|| headers.get("x-subcore-agent").and_then(|v| v.to_str().ok()))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| {
            hub.active_id
                .read()
                .map(|g| g.clone())
                .unwrap_or_else(|_| "primary".to_string())
        });
    if let Ok(map) = hub.entries.read() {
        if let Some(entry) = map.get(&requested) {
            return (entry.profile.id.clone(), Arc::clone(&entry.state));
        }
        if let Some(primary) = map.get("primary") {
            return (primary.profile.id.clone(), Arc::clone(&primary.state));
        }
    }
    ("primary".to_string(), Arc::clone(&hub.primary_state))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};
    use crate::config::{AgentProfile, AgentRegistry, Settings, SubcoreFileConfig};

    #[test]
    fn boot_and_set_identity_keep_registry_synced_with_display_names() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("subcore_hub_display_sync_{nanos}"));
        fs::create_dir_all(&root).unwrap();

        let primary_cfg = SubcoreFileConfig {
            onboarding_completed: true,
            agent_name: Some("Alpha".into()),
            mock_hardware: Some(true),
            ..Default::default()
        };
        crate::config::save_file_config(&root.join("subcore.config.json"), &primary_cfg).unwrap();

        let stale_secondary = AgentProfile {
            id: "legacy_slug".into(),
            name: "OldSlugName".into(),
            tagline: None,
            accent: "#34d399".into(),
            is_primary: false,
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        crate::config::save_agent_registry(
            &root,
            &AgentRegistry {
                active_id: "primary".into(),
                agents: vec![
                    AgentProfile {
                        id: "primary".into(),
                        name: "Alpha".into(),
                        tagline: None,
                        accent: "#38bdf8".into(),
                        is_primary: true,
                        created_at: chrono::Utc::now().to_rfc3339(),
                    },
                    stale_secondary.clone(),
                ],
            },
        )
        .unwrap();

        // Pre-seed secondary agent's SQLite identity with its renamed display name.
        let sec_dir = crate::config::agent_data_dir(&root, &stale_secondary);
        let sec_settings = Settings::for_agent_dir(&Settings::for_test(&root), &stale_secondary, &sec_dir);
        {
            let sec_state = AppState::new(sec_settings).unwrap();
            let mut ident = crate::load_agent_identity(&sec_state.db);
            ident.name = "Nova".into();
            ident.tagline = Some("sharp critic".into());
            crate::save_agent_identity(&sec_state.db, &ident);
        }

        let primary_state = Arc::new(
            AppState::new(Settings::for_agent_dir(
                &Settings::for_test(&root),
                &AgentProfile::default(),
                &root,
            ))
            .unwrap(),
        );
        {
            let mut p_ident = crate::load_agent_identity(&primary_state.db);
            p_ident.name = "Alpha".into();
            crate::save_agent_identity(&primary_state.db, &p_ident);
        }

        let hub = AgentHub::boot(primary_state);
        let reg_after_boot = crate::config::read_agent_registry(&root);
        let sec_after_boot = reg_after_boot
            .agents
            .iter()
            .find(|a| a.id == "legacy_slug")
            .expect("secondary profile persisted");
        assert_eq!(sec_after_boot.name, "Nova");
        assert_eq!(sec_after_boot.tagline.as_deref(), Some("sharp critic"));

        // Renaming via <set_identity> immediately propagates to agents.json and survives persist_registry().
        let sec_arc = Arc::clone(&hub.entries.read().unwrap().get("legacy_slug").unwrap().state);
        crate::app::tags::extract_and_apply_identity_tags_with_sync(
            r#"<set_identity name="Vega" tagline="systems builder" />"#,
            &sec_arc.db,
            &sec_arc.settings,
        );
        let reg_after_tag = crate::config::read_agent_registry(&root);
        assert_eq!(
            reg_after_tag.agents.iter().find(|a| a.id == "legacy_slug").unwrap().name,
            "Vega"
        );
        hub.persist_registry().unwrap();
        let reg_after_persist = crate::config::read_agent_registry(&root);
        assert_eq!(
            reg_after_persist.agents.iter().find(|a| a.id == "legacy_slug").unwrap().name,
            "Vega"
        );

        let _ = fs::remove_dir_all(root);
    }
}

