use std::sync::Arc;

use chrono::Utc;
use serde::Serialize;
use tauri::State;

use crate::actuators::totem::{read_totem_snapshot, TotemHubSnapshot};
use crate::actuators::{ActuatorRequest, MotorCortex};
use crate::cortex::sleep_cycle::{run_sleep_cycle, SleepCycleSummary};
use crate::schemas::{
    ActuatorActionLog, AgentExperience, LiveSnapshot, ScheduledCheckin,
};

use crate::{AppState, ChatReply};

#[tauri::command]
pub async fn get_snapshot(app_state: State<'_, Arc<AppState>>) -> Result<LiveSnapshot, String> {
    app_state.build_snapshot().await
}

#[tauri::command]
pub async fn send_message(
    text: String,
    reply_to_id: Option<i64>,
    app: tauri::AppHandle,
    app_state: State<'_, Arc<AppState>>,
) -> Result<ChatReply, String> {
    app_state
        .process_user_message_with_reply(&text, Some(app), reply_to_id)
        .await
}

#[tauri::command]
pub async fn sync_coros_now(app_state: State<'_, Arc<AppState>>) -> Result<LiveSnapshot, String> {
    app_state.run_sensor_tick(true).await;
    get_snapshot(app_state).await
}

#[tauri::command]
pub async fn toggle_plasticity(app_state: State<'_, Arc<AppState>>) -> Result<bool, String> {
    let locked = app_state.plasticity_gate.toggle();
    app_state.current_state.lock().await.plasticity_locked = locked;
    Ok(locked)
}

#[tauri::command]
pub async fn correct_vibe(
    vibe: String,
    app_state: State<'_, Arc<AppState>>,
) -> Result<LiveSnapshot, String> {
    let (_, snap) = app_state.correct_vibe(&vibe).await?;
    Ok(snap)
}

#[tauri::command]
pub async fn trigger_curiosity_forage(
    topic: Option<String>,
    mode: Option<String>,
    app_state: State<'_, Arc<AppState>>,
) -> Result<AgentExperience, String> {
    app_state
        .trigger_curiosity_forage(topic.as_deref(), mode.as_deref())
        .await
}

#[tauri::command]
pub async fn get_totem_status(app_state: State<'_, Arc<AppState>>) -> Result<TotemHubSnapshot, String> {
    let eff = app_state.settings.effective();
    let mut snap = read_totem_snapshot(&eff).await;
    crate::actuators::totem::apply_totem_aliases(&mut snap, &app_state.db);
    Ok(snap)
}

#[tauri::command]
pub async fn trigger_totem_action(
    action: String,
    target: String,
    setting: Option<String>,
    value: Option<String>,
    reason: Option<String>,
    app_state: State<'_, Arc<AppState>>,
) -> Result<ActuatorActionLog, String> {
    let eff = app_state.settings.effective();
    Ok(MotorCortex::execute(
        ActuatorRequest::TotemAction {
            action,
            target,
            setting,
            value,
            reason: reason.unwrap_or_else(|| "manual trigger".to_string()),
        },
        &eff,
        &app_state.db,
    )
    .await)
}

#[tauri::command]
pub async fn trigger_sleep_cycle(
    app_state: State<'_, Arc<AppState>>,
) -> Result<SleepCycleSummary, String> {
    let state = app_state.current_state.lock().await.clone();
    {
        let mut fab = app_state.fabric.lock().await;
        let _ = fab.quiet_rem_replay(0.92, Utc::now());
        fab.save(&app_state.db);
    }
    run_sleep_cycle(&app_state.settings, &app_state.db, &state).await
}

#[derive(Debug, Serialize)]
pub struct WorkspaceFileContent {
    pub path: String,
    pub name: String,
    pub is_markdown: bool,
    pub content: String,
}

#[derive(Debug, Clone)]
pub struct SandboxLookupRoot {
    pub agent_id: String,
    pub sandbox_dir: std::path::PathBuf,
    pub sandboxes: Vec<crate::config::SandboxAppConfig>,
}

impl SandboxLookupRoot {
    pub fn from_state(state: &AppState) -> Self {
        Self {
            agent_id: state.settings.agent_id.clone(),
            sandbox_dir: state.settings.sandbox_dir.clone(),
            sandboxes: state.settings.effective().sandboxes,
        }
    }
}

fn percent_decode_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            ) {
                out.push(((hi << 4) | lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn strip_line_col_suffix(path: &str) -> &str {
    // Strip trailing `:123` or `:123:45` line/column numbers (e.g. `foo.rs:42:10`).
    let mut s = path;
    for _ in 0..2 {
        if let Some((head, tail)) = s.rsplit_once(':') {
            if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) && !head.is_empty() {
                s = head;
                continue;
            }
        }
        break;
    }
    s
}

fn is_sensitive_path(canon: &std::path::Path) -> bool {
    let sensitive_dirs = [".ssh", ".aws", ".gnupg", ".kube", "Keychains"];
    for comp in canon.components() {
        if let std::path::Component::Normal(os) = comp {
            let s = os.to_string_lossy();
            if sensitive_dirs.iter().any(|d| s == *d) {
                return true;
            }
        }
    }
    false
}

fn strip_virtual_sandbox_prefix(cleaned: &str) -> Option<(&'static str, &str)> {
    const PREFIXES: [&str; 6] = ["/sandbox", "/workspace", "./data/sandbox", "data/sandbox", "./sandbox", "sandbox"];
    let trimmed = cleaned.trim_end_matches('/');
    for p in PREFIXES {
        if trimmed == p {
            return Some((p, ""));
        }
        if let Some(rest) = cleaned.strip_prefix(p).and_then(|r| r.strip_prefix('/')) {
            return Some((p, rest.trim_start_matches('/')));
        }
    }
    None
}

fn has_unsafe_rel_segment(rel: &str) -> bool {
    rel.contains('\\') || rel.contains('\0') || std::path::Path::new(rel).components().any(|c| {
        matches!(c, std::path::Component::ParentDir | std::path::Component::RootDir | std::path::Component::Prefix(_))
    })
}

fn resolve_virtual_sandbox_candidate(
    rel: &str,
    allow_dirs: bool,
    roots: &[SandboxLookupRoot],
) -> Result<Option<std::path::PathBuf>, String> {
    if has_unsafe_rel_segment(rel) {
        return Err("Invalid sandbox path".to_string());
    }
    let rel_clean = rel.trim_end_matches('/');
    let preferred_agent = roots.first().map(|r| r.agent_id.as_str());
    for root in roots {
        let mut pairs: Vec<(std::path::PathBuf, std::path::PathBuf)> = Vec::new();
        if rel_clean.is_empty() {
            pairs.push((root.sandbox_dir.clone(), root.sandbox_dir.clone()));
        } else {
            let (first_seg, rest_seg) = rel_clean.split_once('/').unwrap_or((rel_clean, ""));
            let push_base = |pairs: &mut Vec<(std::path::PathBuf, std::path::PathBuf)>, base: std::path::PathBuf| {
                let cand = if rest_seg.is_empty() { base.clone() } else { base.join(rest_seg) };
                pairs.push((base, cand));
            };
            for sb in &root.sandboxes {
                if sb.dir == first_seg || sb.id == first_seg {
                    if let Some(pref) = preferred_agent.filter(|id| *id != root.agent_id.as_str()) {
                        push_base(&mut pairs, crate::core::contrib_worktree::resolve_agent_contrib_dir(sb, &root.sandbox_dir, pref));
                    }
                    push_base(&mut pairs, crate::core::contrib_worktree::resolve_agent_contrib_dir(sb, &root.sandbox_dir, &root.agent_id));
                    push_base(&mut pairs, sb.resolve_dir(&root.sandbox_dir));
                }
            }
            pairs.push((root.sandbox_dir.clone(), root.sandbox_dir.join(rel_clean)));
        }

        for (base_dir, candidate) in pairs {
            let (Ok(canon), Ok(canon_base)) = (candidate.canonicalize(), base_dir.canonicalize()) else {
                continue;
            };
            if !canon.starts_with(&canon_base) { continue; }
            if is_sensitive_path(&canon) {
                return Err("Refusing to open sensitive credential directory".to_string());
            }
            if !allow_dirs && !canon.is_file() { continue; }
            return Ok(Some(canon));
        }
    }
    Ok(None)
}

pub fn resolve_safe_local_path_with_sandboxes(
    raw_path: &str,
    allow_dirs: bool,
    roots: &[SandboxLookupRoot],
) -> Result<std::path::PathBuf, String> {
    let mut cleaned = raw_path
        .trim()
        .trim_start_matches("subcore-file://")
        .trim_start_matches("file://")
        .split('#')
        .next()
        .unwrap_or("")
        .split('?')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    cleaned = percent_decode_path(&cleaned);
    let cleaned = strip_line_col_suffix(cleaned.trim()).trim().to_string();
    if cleaned.is_empty() {
        return Err("Empty file path".to_string());
    }

    if let Some((prefix, rel)) = strip_virtual_sandbox_prefix(&cleaned) {
        if let Some(hit) = resolve_virtual_sandbox_candidate(rel, allow_dirs, roots)? {
            return Ok(hit);
        }
        if prefix.starts_with("/sandbox") || prefix.starts_with("/workspace") {
            return Err(format!("Sandbox path not found: {cleaned}"));
        }
    }

    let expanded = if let Some(rest) = cleaned.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            std::path::PathBuf::from(home).join(rest)
        } else {
            std::path::PathBuf::from(&cleaned)
        }
    } else if cleaned == "~" {
        std::env::var("HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| std::path::PathBuf::from(&cleaned))
    } else {
        std::path::PathBuf::from(&cleaned)
    };

    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if expanded.is_absolute() {
        candidates.push(expanded);
    } else {
        if !has_unsafe_rel_segment(&cleaned) {
            if let Some(hit) = resolve_virtual_sandbox_candidate(&cleaned, allow_dirs, roots)? {
                return Ok(hit);
            }
            for root in roots {
                for sb in &root.sandboxes {
                    let wt_base = crate::core::contrib_worktree::resolve_agent_contrib_dir(
                        sb,
                        &root.sandbox_dir,
                        &root.agent_id,
                    );
                    candidates.push(wt_base.join(&expanded));
                    candidates.push(sb.resolve_dir(&root.sandbox_dir).join(&expanded));
                }
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join(&expanded));
        }
        if let Ok(home) = std::env::var("HOME") {
            let home_p = std::path::PathBuf::from(&home);
            candidates.push(home_p.join("Library/Application Support/Subcore").join(&expanded));
            candidates.push(home_p.join(&expanded));
        }
    }

    let canon = candidates
        .into_iter()
        .find_map(|c| c.canonicalize().ok())
        .ok_or_else(|| format!("Path not found: {cleaned}"))?;

    let mut allowed_roots: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir().and_then(|p| p.canonicalize()) {
        allowed_roots.push(cwd);
    }
    if let Ok(home) = std::env::var("HOME") {
        if let Ok(hp) = std::path::PathBuf::from(home).canonicalize() {
            allowed_roots.push(hp);
        }
    }
    for extra in ["/tmp", "/private/tmp", "/Applications"] {
        if let Ok(ep) = std::path::PathBuf::from(extra).canonicalize() {
            allowed_roots.push(ep);
        }
    }
    for root in roots {
        if let Ok(sb_canon) = root.sandbox_dir.canonicalize() {
            allowed_roots.push(sb_canon);
        }
        for sb in &root.sandboxes {
            if let Ok(d) = sb.resolve_dir(&root.sandbox_dir).canonicalize() {
                allowed_roots.push(d);
            }
            if let Ok(wt) = crate::core::contrib_worktree::resolve_agent_contrib_dir(
                sb,
                &root.sandbox_dir,
                &root.agent_id,
            )
            .canonicalize()
            {
                allowed_roots.push(wt);
            }
        }
    }

    if !allowed_roots.iter().any(|root| canon.starts_with(root)) {
        return Err("Access outside user/workspace directories is not allowed".to_string());
    }
    if is_sensitive_path(&canon) {
        return Err("Refusing to open sensitive credential directory".to_string());
    }
    if !allow_dirs && !canon.is_file() {
        return Err("Path is not a file".to_string());
    }
    Ok(canon)
}

pub fn resolve_safe_local_path(raw_path: &str, allow_dirs: bool) -> Result<std::path::PathBuf, String> {
    resolve_safe_local_path_with_sandboxes(raw_path, allow_dirs, &[])
}

pub fn resolve_safe_workspace_path(raw_path: &str) -> Result<std::path::PathBuf, String> {
    resolve_safe_local_path(raw_path, false)
}

pub fn read_workspace_file_with_sandboxes(
    path: &str,
    roots: &[SandboxLookupRoot],
) -> Result<WorkspaceFileContent, String> {
    let canon = resolve_safe_local_path_with_sandboxes(path, true, roots)?;
    let name = canon
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string());

    if canon.is_dir() {
        let mut entries: Vec<String> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&canon) {
            for e in rd.flatten().take(120) {
                let p = e.path();
                let fname = e.file_name().to_string_lossy().to_string();
                let is_d = p.is_dir();
                let display = if is_d { format!("{fname}/") } else { fname };
                entries.push(format!("- [{display}](subcore-file://{})", p.display()));
            }
        }
        entries.sort();
        let body = if entries.is_empty() {
            "*(Empty directory)*".to_string()
        } else {
            entries.join("\n")
        };
        return Ok(WorkspaceFileContent {
            path: canon.display().to_string(),
            name: format!("{name}/"),
            is_markdown: true,
            content: body,
        });
    }

    let meta = std::fs::metadata(&canon).map_err(|e| e.to_string())?;
    if meta.len() > 512 * 1024 {
        return Ok(WorkspaceFileContent {
            path: canon.display().to_string(),
            name,
            is_markdown: false,
            content: format!(
                "File is {:.1} KB (above 512 KB inline preview limit). Click Open to view it in macOS.",
                meta.len() as f64 / 1024.0
            ),
        });
    }
    let content = match std::fs::read_to_string(&canon) {
        Ok(text) => text,
        Err(_) => "Binary or non-UTF-8 file. Click Open to launch it in its default macOS app.".to_string(),
    };
    let is_markdown = name.to_ascii_lowercase().ends_with(".md")
        || name.to_ascii_lowercase().ends_with(".markdown");
    Ok(WorkspaceFileContent {
        path: canon.display().to_string(),
        name,
        is_markdown,
        content,
    })
}

pub fn read_workspace_file_inner(path: &str) -> Result<WorkspaceFileContent, String> {
    read_workspace_file_with_sandboxes(path, &[])
}

#[tauri::command]
pub async fn read_workspace_file(
    path: String,
    agent: Option<String>,
    hub: State<'_, Arc<crate::server::AgentHub>>,
) -> Result<WorkspaceFileContent, String> {
    let roots = hub.sandbox_lookup_roots(agent.as_deref());
    read_workspace_file_with_sandboxes(&path, &roots)
}

pub async fn open_local_path_with_sandboxes(
    path: &str,
    roots: &[SandboxLookupRoot],
) -> Result<(), String> {
    let canon = resolve_safe_local_path_with_sandboxes(path, true, roots)?;
    tokio::process::Command::new("open")
        .arg(&canon)
        .spawn()
        .map_err(|e| format!("Failed to open path: {e}"))?;
    Ok(())
}

pub async fn open_local_path_in_os(path: &str) -> Result<(), String> {
    open_local_path_with_sandboxes(path, &[]).await
}

pub async fn open_external_url_in_os(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    let allowed = [
        "http://",
        "https://",
        "mailto:",
        "music://",
        "vscode://",
        "cursor://",
        "obsidian://",
    ];
    if !allowed.iter().any(|p| trimmed.to_ascii_lowercase().starts_with(p)) {
        return Err("Unsupported URL scheme".to_string());
    }
    tokio::process::Command::new("open")
        .arg(trimmed)
        .spawn()
        .map_err(|e| format!("Failed to open URL: {e}"))?;
    Ok(())
}

#[tauri::command]
pub async fn open_workspace_file(
    path: String,
    agent: Option<String>,
    hub: State<'_, Arc<crate::server::AgentHub>>,
) -> Result<(), String> {
    let roots = hub.sandbox_lookup_roots(agent.as_deref());
    open_local_path_with_sandboxes(&path, &roots).await
}

#[tauri::command]
pub async fn open_external_url(url: String) -> Result<(), String> {
    open_external_url_in_os(&url).await
}

#[tauri::command]
pub async fn log_note(note: String, app_state: State<'_, Arc<AppState>>) -> Result<String, String> {
    app_state.log_user_note(&note).await
}

#[tauri::command]
pub async fn list_checkins(
    app_state: State<'_, Arc<AppState>>,
) -> Result<Vec<ScheduledCheckin>, String> {
    app_state.db.list_checkins()
}

#[tauri::command]
pub async fn upsert_checkin(
    checkin: ScheduledCheckin,
    app_state: State<'_, Arc<AppState>>,
) -> Result<ScheduledCheckin, String> {
    app_state.db.upsert_checkin(&checkin)
}

#[tauri::command]
pub async fn delete_checkin(id: i64, app_state: State<'_, Arc<AppState>>) -> Result<(), String> {
    app_state.db.delete_checkin(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SandboxAppConfig;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(tag: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let dir = std::env::temp_dir().join(format!("subcore_cmd_test_{}_{}_{}", tag, std::process::id(), nanos));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn resolves_virtual_sandbox_and_workspace_paths() {
        let base = make_temp_dir("virtual");
        let (agent_a_sb, agent_b_sb, shared_sb) = (base.join("agent_a_sb"), base.join("agent_b_sb"), base.join("shared_filter"));
        fs::create_dir_all(agent_a_sb.join("bench")).unwrap();
        fs::create_dir_all(&agent_b_sb).unwrap();
        fs::create_dir_all(&shared_sb).unwrap();
        fs::write(agent_a_sb.join("bench/notes.md"), "# Bench Notes").unwrap();
        fs::write(agent_b_sb.join("peer.txt"), "peer data").unwrap();
        fs::write(shared_sb.join("README.md"), "# Shared Filter").unwrap();

        let shared_cfg = SandboxAppConfig {
            id: "noise-filter".into(), name: "Noise Filter".into(), dir: "noise-filter".into(),
            shared_path: Some(shared_sb.display().to_string()), ..SandboxAppConfig::default()
        };
        let roots = vec![
            SandboxLookupRoot { agent_id: "alpha".into(), sandbox_dir: agent_a_sb, sandboxes: vec![shared_cfg] },
            SandboxLookupRoot { agent_id: "beta".into(), sandbox_dir: agent_b_sb, sandboxes: vec![] },
        ];

        let r1 = read_workspace_file_with_sandboxes("/workspace/bench/notes.md:12:4", &roots).unwrap();
        assert!(r1.is_markdown && r1.content == "# Bench Notes");
        assert_eq!(read_workspace_file_with_sandboxes("/sandbox/noise-filter/README.md#L1", &roots).unwrap().content, "# Shared Filter");
        assert_eq!(read_workspace_file_with_sandboxes("subcore-file:///workspace/peer.txt", &roots).unwrap().content, "peer data");
        assert_eq!(read_workspace_file_with_sandboxes("data/sandbox/noise-filter/README.md", &roots).unwrap().content, "# Shared Filter");
        let dir_listing = read_workspace_file_with_sandboxes("/workspace/bench/", &roots).unwrap();
        assert!(dir_listing.is_markdown && dir_listing.content.contains("subcore-file://") && dir_listing.content.contains("notes.md"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn rejects_sandbox_traversal_and_missing_virtual_paths() {
        let base = make_temp_dir("reject");
        let sb_dir = base.join("sandbox");
        fs::create_dir_all(&sb_dir).unwrap();
        fs::write(base.join("secret.txt"), "outside").unwrap();
        let roots = vec![SandboxLookupRoot { agent_id: "alpha".into(), sandbox_dir: sb_dir, sandboxes: vec![] }];
        assert!(resolve_safe_local_path_with_sandboxes("/workspace/../secret.txt", true, &roots).is_err());
        assert!(resolve_safe_local_path_with_sandboxes("/sandbox/../../etc/passwd", true, &roots).is_err());
        assert!(resolve_safe_local_path_with_sandboxes("/workspace/does-not-exist.md", true, &roots).is_err());
        let _ = fs::remove_dir_all(&base);
    }
}

