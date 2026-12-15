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
                let router = build_companion_router(Arc::clone(&primary_state));
                entries.insert(
                    profile.id.clone(),
                    AgentRuntimeEntry {
                        profile: profile.clone(),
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
                        let router = build_companion_router(Arc::clone(&arc_st));
                        entries.insert(
                            profile.id.clone(),
                            AgentRuntimeEntry {
                                profile: profile.clone(),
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
            .read()
            .map(|map| {
                order
                    .iter()
                    .filter_map(|id| map.get(id).map(|e| e.profile.clone()))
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

