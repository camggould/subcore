use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;

use crate::actuators::music::{
    is_actively_listening, load_now_playing,
};
use crate::core::sandbox::{
    ensure_dir, list_sandbox_artifacts, SandboxArtifact,
};
use crate::AppState;
use super::hub::{AgentHub, resolve_hub_agent_state};

pub(super) async fn api_sandbox_list(State(state): State<Arc<AppState>>) -> Json<Vec<SandboxArtifact>> {
    Json(list_sandbox_artifacts(&state.settings.sandbox_dir, 20))
}

fn resolve_registered_sandbox(
    state: &AppState,
    id: &str,
) -> Option<(crate::config::SandboxAppConfig, std::path::PathBuf)> {
    let slug = crate::config::sanitize_sandbox_slug(id);
    let eff = state.settings.effective();
    let cfg = eff.sandboxes.into_iter().find(|s| s.id == slug)?;
    let dir = cfg.resolve_dir(&state.settings.sandbox_dir);
    Some((cfg, dir))
}

fn sandbox_telemetry_kv_key(id: &str) -> String {
    format!("sandbox_telemetry_{}_v1", crate::config::sanitize_sandbox_slug(id))
}

/// Pure-Rust live physical sensor feed usable by ANY registered interactive sandbox (~0 ms, 0 tokens).
pub(super) async fn api_sandbox_sensors(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    use chrono::Timelike;
    let now_local = chrono::Local::now();
    let hour = now_local.hour() as f64 + (now_local.minute() as f64 / 60.0);

    let (ambient_light, ambient_motion) = {
        let vis = state.vision.lock().await;
        let luma = vis.state.last_luma.unwrap_or_else(|| {
            // Smooth circadian daylight fallback when camera sensor is resting
            let rad = std::f64::consts::PI * ((hour - 6.0) / 12.0);
            (0.15 + 0.70 * rad.sin().max(0.0)).clamp(0.05, 0.95)
        });
        let motion = vis.state.last_motion.unwrap_or(0.0);
        (luma.clamp(0.0, 1.0), motion.clamp(0.0, 1.0))
    };

    let (sound_energy, sound_low, sound_high) = {
        let ss = state.soundscape.lock().await;
        (
            ss.state.energy_norm.clamp(0.0, 1.0),
            ss.state.band_low.clamp(0.0, 1.0),
            ss.state.band_high.clamp(0.0, 1.0),
        )
    };

    let music_playing = load_now_playing(&state.db)
        .as_ref()
        .map(is_actively_listening)
        .unwrap_or(false);

    Json(serde_json::json!({
        "hour": hour,
        "ambient_light": ambient_light,
        "ambient_motion": ambient_motion,
        "sound_energy": if music_playing { sound_energy.max(0.35) } else { sound_energy },
        "sound_low": sound_low,
        "sound_high": sound_high,
        "music_playing": music_playing,
        "updated_at": chrono::Utc::now().to_rfc3339(),
    }))
}

/// List all user-registered interactive sandboxes with live disk/apps/bench/telemetry status.
pub(super) async fn api_sandboxes_list(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let eff = state.settings.effective();
    let mut live_ports: Vec<u16> = Vec::new();
    for port in 9000u16..=9009u16 {
        let addr = format!("127.0.0.1:{port}");
        if tokio::time::timeout(
            Duration::from_millis(35),
            tokio::net::TcpStream::connect(&addr),
        )
        .await
        .is_ok_and(|r| r.is_ok())
        {
            live_ports.push(port);
        }
    }

    let items: Vec<serde_json::Value> = eff
        .sandboxes
        .iter()
        .map(|sb| {
            let dir = sb.resolve_dir(&state.settings.sandbox_dir);
            let installed = dir.is_dir();
            let last_bench: Option<serde_json::Value> =
                std::fs::read_to_string(dir.join("last_bench.json"))
                    .ok()
                    .and_then(|s| serde_json::from_str(&s).ok());
            let telemetry: Option<serde_json::Value> = state
                .db
                .get_kv(&sandbox_telemetry_kv_key(&sb.id))
                .ok()
                .flatten()
                .and_then(|s| serde_json::from_str(&s).ok());

            let mut apps: Vec<serde_json::Value> = Vec::new();
            let mut seen_urls: std::collections::HashSet<String> = std::collections::HashSet::new();
            if !sb.entry_url.trim().is_empty() {
                seen_urls.insert(sb.entry_url.clone());
                apps.push(serde_json::json!({
                    "label": "Main App",
                    "url": sb.entry_url,
                    "kind": "primary",
                }));
            } else if dir.join("index.html").is_file() {
                let url = format!("/sandbox/{}/index.html", sb.dir);
                seen_urls.insert(url.clone());
                apps.push(serde_json::json!({
                    "label": "Main App",
                    "url": url,
                    "kind": "primary",
                }));
            }
            let mut file_count: usize = 0;
            let mut newest_mtime: Option<std::time::SystemTime> = None;
            if let Ok(entries) = std::fs::read_dir(&dir) {
                let mut extra_html: Vec<(String, String)> = Vec::new();
                for entry in entries.flatten() {
                    let path = entry.path();
                    if let Ok(meta) = entry.metadata() {
                        if meta.is_file() {
                            file_count += 1;
                            if let Ok(mt) = meta.modified() {
                                if newest_mtime.is_none_or(|cur| mt > cur) {
                                    newest_mtime = Some(mt);
                                }
                            }
                            if let Some(fname) = path.file_name().and_then(|n| n.to_str()) {
                                if fname.ends_with(".html") {
                                    let url = format!("/sandbox/{}/{fname}", sb.dir);
                                    if !seen_urls.contains(&url) {
                                        let label = fname
                                            .trim_end_matches(".html")
                                            .replace(['-', '_'], " ");
                                        extra_html.push((label, url));
                                    }
                                }
                            }
                        }
                    }
                }
                extra_html.sort_by(|a, b| a.0.cmp(&b.0));
                for (label, url) in extra_html {
                    seen_urls.insert(url.clone());
                    apps.push(serde_json::json!({
                        "label": label,
                        "url": url,
                        "kind": "page",
                    }));
                }
            }
            let last_modified: Option<String> = newest_mtime.map(|mt| {
                let dt: chrono::DateTime<chrono::Utc> = mt.into();
                dt.to_rfc3339()
            });

            let (worktree_path, shared_cache_dir) = if sb.is_contribution_mode() {
                let wt = crate::core::contrib_worktree::resolve_agent_contrib_dir(
                    sb,
                    &state.settings.sandbox_dir,
                    &state.settings.agent_id,
                );
                let wt_str = if wt != dir {
                    Some(wt.display().to_string())
                } else {
                    None
                };
                let cache = crate::core::contrib_worktree::shared_cache_dir_for_base(&dir)
                    .display()
                    .to_string();
                (wt_str, Some(cache))
            } else {
                (None, None)
            };

            serde_json::json!({
                "id": sb.id,
                "name": sb.name,
                "description": sb.description,
                "repo": sb.repo,
                "repos": sb.all_repos(),
                "dir": sb.dir,
                "path": dir.display().to_string(),
                "worktree_path": worktree_path,
                "shared_cache_dir": shared_cache_dir,
                "entry_url": sb.entry_url,
                "bench_cmd": sb.bench_cmd,
                "tick_cmd": sb.tick_cmd,
                "instructions": sb.instructions,
                "shared_path": sb.shared_path,
                "contribution_mode": sb.is_contribution_mode(),
                "pr_policy": sb.effective_pr_policy(),
                "branch_prefix": sb.effective_branch_prefix(),
                "protected_branches": sb.effective_protected_branches(),
                "max_open_prs": sb.effective_max_open_prs(),
                "installed": installed,
                "file_count": file_count,
                "last_modified": last_modified,
                "apps": apps,
                "last_bench": last_bench,
                "telemetry": telemetry,
            })
        })
        .collect();
    Json(serde_json::json!({
        "sandboxes": items,
        "live_ports": live_ports,
    }))
}

/// Register or update a sandbox app in `data/subcore.config.json`.
pub(super) async fn api_sandboxes_upsert(
    State(state): State<Arc<AppState>>,
    Json(body): Json<crate::config::SandboxAppConfig>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let saved = crate::config::upsert_sandbox_config(
        &state.settings.config_path,
        &state.settings.sandbox_dir,
        body,
    )
    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    if saved.is_contribution_mode() {
        let dir = saved.resolve_dir(&state.settings.sandbox_dir);
        let _ = crate::core::contribution_guard::install_contribution_git_hooks(&dir, &saved);
        let _ = crate::core::contrib_worktree::ensure_agent_contrib_worktree(
            &saved,
            &state.settings.sandbox_dir,
            &state.settings.agent_id,
        );
    }
    Ok(Json(serde_json::json!({ "ok": true, "sandbox": saved })))
}

/// Unregister a sandbox from `data/subcore.config.json` (files on disk are preserved).
pub(super) async fn api_sandboxes_delete(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let removed = crate::config::remove_sandbox_config(&state.settings.config_path, &id)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "removed": removed })))
}

#[derive(Deserialize)]
pub(super) struct SandboxStatePostPayload {
    state: serde_json::Value,
    #[serde(default)]
    telemetry: Option<serde_json::Value>,
}

async fn read_sandbox_state_json(
    state: &AppState,
    id: &str,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (cfg, dir) = resolve_registered_sandbox(state, id).ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            format!("sandbox '{id}' is not registered in config"),
        )
    })?;
    let state_val: Option<serde_json::Value> = std::fs::read_to_string(dir.join("state.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok());
    let last_bench: Option<serde_json::Value> =
        std::fs::read_to_string(dir.join("last_bench.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok());
    let telemetry: Option<serde_json::Value> = state
        .db
        .get_kv(&sandbox_telemetry_kv_key(&cfg.id))
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok());

    Ok(Json(serde_json::json!({
        "id": cfg.id,
        "name": cfg.name,
        "repo": cfg.repo,
        "url": cfg.entry_url,
        "installed": dir.is_dir(),
        "state": state_val,
        "telemetry": telemetry,
        "last_bench": last_bench,
    })))
}

async fn write_sandbox_state_json(
    state: &AppState,
    id: &str,
    body: SandboxStatePostPayload,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (cfg, dir) = resolve_registered_sandbox(state, id).ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            format!("sandbox '{id}' is not registered in config"),
        )
    })?;
    let _ = ensure_dir(&dir);
    let serialized = serde_json::to_string(&body.state)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("invalid state json: {e}")))?;
    if serialized.len() > 512 * 1024 {
        return Err((
            StatusCode::PAYLOAD_TOO_LARGE,
            "sandbox state exceeds 512 KB cap".to_string(),
        ));
    }
    let tmp = dir.join("state.json.tmp");
    let dst = dir.join("state.json");
    std::fs::write(&tmp, serialized.as_bytes())
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    std::fs::rename(&tmp, &dst)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    if let Some(ref tel) = body.telemetry {
        if let Ok(tel_json) = serde_json::to_string(tel) {
            let _ = state.db.set_kv(&sandbox_telemetry_kv_key(&cfg.id), &tel_json);
        }
    }
    Ok(Json(serde_json::json!({ "ok": true, "bytes": serialized.len() })))
}

async fn run_sandbox_bench_cmd(
    state: &AppState,
    id: &str,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (cfg, dir) = resolve_registered_sandbox(state, id).ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            format!("sandbox '{id}' is not registered in config"),
        )
    })?;
    let bench_cmd = cfg.bench_cmd.as_deref().map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            format!("sandbox '{}' has no bench_cmd configured", cfg.id),
        )
    })?;
    if !dir.is_dir() {
        return Err((
            StatusCode::NOT_FOUND,
            format!("sandbox directory {} not found", dir.display()),
        ));
    }
    let mut cmd = tokio::process::Command::new("sh");
    cmd.arg("-lc").arg(bench_cmd).current_dir(&dir).kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(20), cmd.output())
        .await
        .map_err(|_| (StatusCode::GATEWAY_TIMEOUT, format!("bench command timed out: {bench_cmd}")))?
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("failed running bench command: {e}")))?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    let parsed: Option<serde_json::Value> = std::fs::read_to_string(dir.join("last_bench.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok());
    Ok(Json(serde_json::json!({
        "passed": out.status.success(),
        "bench": parsed,
        "stdout": stdout,
        "stderr": stderr,
    })))
}

pub(super) async fn api_sandbox_state_get_by_id(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    read_sandbox_state_json(&state, &id).await
}

pub(super) async fn api_sandbox_state_post_by_id(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<SandboxStatePostPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    write_sandbox_state_json(&state, &id, body).await
}

pub(super) async fn api_sandbox_bench_by_id(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    run_sandbox_bench_cmd(&state, &id).await
}

/// Same-origin reverse proxy for full-stack HTTP backends running inside `subcore-playground`
/// on ports 9000..=9009. Works seamlessly on Mac desktop AND iPhone over Tailscale with zero CORS!
async fn proxy_sandbox_port(
    port: u16,
    subpath: String,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, (StatusCode, String)> {
    if !(9000..=9009).contains(&port) {
        return Err((
            StatusCode::FORBIDDEN,
            "Sandbox proxy only forwards ports 9000..=9009".to_string(),
        ));
    }
    let clean_sub = subpath.trim_start_matches('/');
    let query_part = uri
        .query()
        .map(|q| format!("?{q}"))
        .unwrap_or_default();
    let target_url = format!("http://127.0.0.1:{port}/{clean_sub}{query_part}");

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let req_method = reqwest::Method::from_bytes(method.as_str().as_bytes())
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let mut req = client.request(req_method, &target_url);
    if let Some(ct) = headers.get("content-type").and_then(|v| v.to_str().ok()) {
        req = req.header("content-type", ct);
    }
    if let Some(acc) = headers.get("accept").and_then(|v| v.to_str().ok()) {
        req = req.header("accept", acc);
    }
    if !body.is_empty() {
        req = req.body(body.to_vec());
    }

    let upstream = req.send().await.map_err(|e| {
        (
            StatusCode::BAD_GATEWAY,
            format!("Sandbox backend on port {port} unreachable: {e}"),
        )
    })?;

    let status = StatusCode::from_u16(upstream.status().as_u16())
        .unwrap_or(StatusCode::BAD_GATEWAY);
    let ct = upstream
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();
    let resp_bytes = upstream
        .bytes()
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;

    Response::builder()
        .status(status)
        .header("content-type", ct)
        .header("cache-control", "no-store")
        .body(axum::body::Body::from(resp_bytes))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

pub(super) async fn api_sandbox_proxy_root(
    AxumPath(port): AxumPath<u16>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, (StatusCode, String)> {
    proxy_sandbox_port(port, String::new(), method, uri, headers, body).await
}

pub(super) async fn api_sandbox_proxy_path(
    AxumPath((port, rest)): AxumPath<(u16, String)>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, (StatusCode, String)> {
    proxy_sandbox_port(port, rest, method, uri, headers, body).await
}

pub(super) async fn api_studio_stop(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let was_active = state.stop_creative_studio_loop().await;
    Json(serde_json::json!({ "stopped": was_active }))
}

pub(super) async fn api_hub_sandbox_file(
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
        return (StatusCode::BAD_REQUEST, "invalid sandbox path").into_response();
    }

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

    let (first_seg, rest_seg) = match trimmed.split_once('/') {
        Some((a, b)) => (a, b),
        None => (trimmed, "index.html"),
    };

    let mut ordered_states: Vec<Arc<AppState>> = Vec::new();
    if let Ok(map) = hub.entries.read() {
        if let Some(pref) = map.get(&preferred_id) {
            ordered_states.push(Arc::clone(&pref.state));
        }
        let order = hub.order.read().map(|g| g.clone()).unwrap_or_default();
        for id in order {
            if id == preferred_id {
                continue;
            }
            if let Some(entry) = map.get(&id) {
                ordered_states.push(Arc::clone(&entry.state));
            }
        }
    }
    if ordered_states.is_empty() {
        ordered_states.push(Arc::clone(&hub.primary_state));
    }

    let mut resolved: Option<PathBuf> = None;
    // 1. Check registered sandboxes (including agent contrib worktrees and shared_path co-working sandboxes!)
    'outer: for st in &ordered_states {
        let eff = st.settings.effective();
        for sb in &eff.sandboxes {
            if sb.dir == first_seg || sb.id == first_seg {
                let bases = [
                    crate::core::contrib_worktree::resolve_agent_contrib_dir(
                        sb,
                        &st.settings.sandbox_dir,
                        &st.settings.agent_id,
                    ),
                    sb.resolve_dir(&st.settings.sandbox_dir),
                ];
                for base in bases {
                    let mut candidate = base.join(rest_seg);
                    if candidate.is_dir() {
                        candidate = candidate.join("index.html");
                    }
                    if let (Ok(canon), Ok(canon_base)) =
                        (candidate.canonicalize(), base.canonicalize())
                    {
                        if canon.starts_with(&canon_base) && canon.is_file() {
                            resolved = Some(canon);
                            break 'outer;
                        }
                    }
                }
            }
        }
        // 2. Direct lookup under this agent's sandbox_dir
        let mut direct = st.settings.sandbox_dir.join(trimmed);
        if direct.is_dir() {
            direct = direct.join("index.html");
        }
        if let (Ok(canon), Ok(canon_base)) =
            (direct.canonicalize(), st.settings.sandbox_dir.canonicalize())
        {
            if canon.starts_with(&canon_base) && canon.is_file() {
                resolved = Some(canon);
                break 'outer;
            }
        }
    }

    let Some(file_path) = resolved else {
        return (StatusCode::NOT_FOUND, "sandbox asset not found").into_response();
    };
    let bytes = match tokio::fs::read(&file_path).await {
        Ok(b) => b,
        Err(_) => return (StatusCode::NOT_FOUND, "sandbox asset unreadable").into_response(),
    };
    let mime = match file_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("html") | Some("htm") => "text/html; charset=utf-8",
        Some("js") | Some("mjs") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml; charset=utf-8",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("wasm") => "application/wasm",
        Some("txt") | Some("md") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    };
    let mut resp = Response::new(Body::from(bytes));
    resp.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    resp
}


pub(super) async fn api_hub_sandboxes_list(
    State(hub): State<Arc<AgentHub>>,
    Query(params): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Json<serde_json::Value> {
    let (_agent_id, state) = resolve_hub_agent_state(&hub, &headers, &params);
    let mut val = api_sandboxes_list(State(Arc::clone(&state))).await.0;

    // Enrich each sandbox with live `shared_agents` (every agent whose config points at the exact
    // same canonical directory on disk) so the UI displays co-workers and sharing state accurately.
    let mut dir_to_agents: HashMap<String, Vec<serde_json::Value>> = HashMap::new();
    let order = hub.order.read().map(|g| g.clone()).unwrap_or_default();
    if let Ok(map) = hub.entries.read() {
        for id in &order {
            if let Some(entry) = map.get(id) {
                let ident = crate::load_agent_identity(&entry.state.db);
                let eff = entry.state.settings.effective();
                for sb in &eff.sandboxes {
                    let key = sb.canonical_dir_key(&entry.state.settings.sandbox_dir);
                    dir_to_agents.entry(key).or_default().push(serde_json::json!({
                        "id": entry.profile.id,
                        "name": ident.name,
                        "accent": entry.profile.accent,
                        "avatar_url": ident.avatar_url,
                    }));
                }
            }
        }
    }

    let eff = state.settings.effective();
    if let Some(arr) = val.get_mut("sandboxes").and_then(|v| v.as_array_mut()) {
        for item in arr.iter_mut() {
            if let Some(sb_id) = item.get("id").and_then(|v| v.as_str()) {
                if let Some(sb_cfg) = eff.sandboxes.iter().find(|s| s.id == sb_id) {
                    let key = sb_cfg.canonical_dir_key(&state.settings.sandbox_dir);
                    let shared_agents = dir_to_agents.get(&key).cloned().unwrap_or_default();
                    let is_shared = shared_agents.len() > 1 || sb_cfg.shared_path.is_some();
                    if let Some(obj) = item.as_object_mut() {
                        obj.insert("shared_agents".to_string(), serde_json::Value::Array(shared_agents));
                        obj.insert("is_shared".to_string(), serde_json::Value::Bool(is_shared));
                    }
                }
            }
        }
    }
    Json(val)
}

#[derive(Deserialize)]
pub(super) struct HubSandboxUpsertPayload {
    #[serde(flatten)]
    sandbox: crate::config::SandboxAppConfig,
    #[serde(default)]
    share_with: Vec<String>,
}

pub(super) async fn api_hub_sandboxes_upsert(
    State(hub): State<Arc<AgentHub>>,
    Query(params): Query<HashMap<String, String>>,
    headers: HeaderMap,
    Json(body): Json<HubSandboxUpsertPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (owner_id, owner_state) = resolve_hub_agent_state(&hub, &headers, &params);
    let mut saved = crate::config::upsert_sandbox_config(
        &owner_state.settings.config_path,
        &owner_state.settings.sandbox_dir,
        body.sandbox,
    )
    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    if saved.is_contribution_mode() {
        let dir = saved.resolve_dir(&owner_state.settings.sandbox_dir);
        let _ = crate::core::contribution_guard::install_contribution_git_hooks(&dir, &saved);
        let _ = crate::core::contrib_worktree::ensure_agent_contrib_worktree(
            &saved,
            &owner_state.settings.sandbox_dir,
            &owner_state.settings.agent_id,
        );
    }

    if !body.share_with.is_empty() {
        let abs_dir = saved.resolve_dir(&owner_state.settings.sandbox_dir);
        let canonical = std::fs::canonicalize(&abs_dir)
            .unwrap_or(abs_dir)
            .to_string_lossy()
            .to_string();
        if saved.shared_path.is_none() {
            saved.shared_path = Some(canonical.clone());
            let _ = crate::config::upsert_sandbox_config(
                &owner_state.settings.config_path,
                &owner_state.settings.sandbox_dir,
                saved.clone(),
            );
        }
        for target_id in &body.share_with {
            if target_id == &owner_id {
                continue;
            }
            let target_opt = hub
                .entries
                .read()
                .ok()
                .and_then(|m| m.get(target_id).map(|e| Arc::clone(&e.state)));
            if let Some(target_st) = target_opt {
                let mut shared_copy = saved.clone();
                shared_copy.shared_path = Some(canonical.clone());
                let _ = crate::config::upsert_sandbox_config(
                    &target_st.settings.config_path,
                    &target_st.settings.sandbox_dir,
                    shared_copy.clone(),
                );
                if shared_copy.is_contribution_mode() {
                    let _ = crate::core::contrib_worktree::ensure_agent_contrib_worktree(
                        &shared_copy,
                        &target_st.settings.sandbox_dir,
                        &target_st.settings.agent_id,
                    );
                }
            }
        }
    }
    Ok(Json(serde_json::json!({ "ok": true, "sandbox": saved })))
}

#[derive(Deserialize)]
pub(super) struct ShareSandboxPayload {
    /// Complete list of peer agent IDs (excluding or including owner) that should have read/write
    /// access to this sandbox.
    agent_ids: Vec<String>,
}

pub(super) async fn api_hub_sandbox_share(
    State(hub): State<Arc<AgentHub>>,
    AxumPath(sandbox_id): AxumPath<String>,
    Query(params): Query<HashMap<String, String>>,
    headers: HeaderMap,
    Json(body): Json<ShareSandboxPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (owner_id, owner_state) = resolve_hub_agent_state(&hub, &headers, &params);
    let slug = crate::config::sanitize_sandbox_slug(&sandbox_id);
    let owner_eff = owner_state.settings.effective();
    let Some(mut source_sb) = owner_eff.sandboxes.into_iter().find(|s| s.id == slug) else {
        return Err((StatusCode::NOT_FOUND, format!("sandbox '{slug}' not found")));
    };

    let resolved_dir = source_sb.resolve_dir(&owner_state.settings.sandbox_dir);
    let _ = std::fs::create_dir_all(&resolved_dir);
    let canonical_path = std::fs::canonicalize(&resolved_dir)
        .unwrap_or(resolved_dir)
        .to_string_lossy()
        .to_string();

    let desired_set: std::collections::HashSet<String> = body
        .agent_ids
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    // Ensure the source sandbox keeps its canonical shared_path when shared with >= 1 peer
    let has_other_peers = desired_set.iter().any(|id| id != &owner_id);
    source_sb.shared_path = if has_other_peers {
        Some(canonical_path.clone())
    } else {
        source_sb.shared_path
    };
    let _ = crate::config::upsert_sandbox_config(
        &owner_state.settings.config_path,
        &owner_state.settings.sandbox_dir,
        source_sb.clone(),
    );

    let all_entries: Vec<(String, Arc<AppState>)> = hub
        .entries
        .read()
        .map(|m| m.iter().map(|(id, e)| (id.clone(), Arc::clone(&e.state))).collect())
        .unwrap_or_default();

    let mut shared_with: Vec<String> = vec![owner_id.clone()];
    for (peer_id, peer_state) in all_entries {
        if peer_id == owner_id {
            continue;
        }
        let want = desired_set.contains(&peer_id);
        let peer_eff = peer_state.settings.effective();
        let existing_same = peer_eff.sandboxes.iter().find(|s| {
            s.canonical_dir_key(&peer_state.settings.sandbox_dir) == canonical_path
                || s.id == source_sb.id
        });
        if want {
            let mut copy = source_sb.clone();
            copy.shared_path = Some(canonical_path.clone());
            let _ = crate::config::upsert_sandbox_config(
                &peer_state.settings.config_path,
                &peer_state.settings.sandbox_dir,
                copy.clone(),
            );
            if copy.is_contribution_mode() {
                let _ = crate::core::contrib_worktree::ensure_agent_contrib_worktree(
                    &copy,
                    &peer_state.settings.sandbox_dir,
                    &peer_state.settings.agent_id,
                );
            }
            shared_with.push(peer_id);
        } else if let Some(ex) = existing_same {
            if ex.canonical_dir_key(&peer_state.settings.sandbox_dir) == canonical_path {
                let _ = crate::config::remove_sandbox_config(
                    &peer_state.settings.config_path,
                    &ex.id,
                );
            }
        }
    }

    Ok(Json(serde_json::json!({
        "ok": true,
        "sandbox_id": source_sb.id,
        "shared_path": canonical_path,
        "shared_with": shared_with,
    })))
}

