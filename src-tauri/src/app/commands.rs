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

pub fn resolve_safe_local_path(raw_path: &str, allow_dirs: bool) -> Result<std::path::PathBuf, String> {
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

pub fn resolve_safe_workspace_path(raw_path: &str) -> Result<std::path::PathBuf, String> {
    resolve_safe_local_path(raw_path, false)
}

pub fn read_workspace_file_inner(path: &str) -> Result<WorkspaceFileContent, String> {
    let canon = resolve_safe_local_path(path, true)?;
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

#[tauri::command]
pub async fn read_workspace_file(path: String) -> Result<WorkspaceFileContent, String> {
    read_workspace_file_inner(&path)
}

pub async fn open_local_path_in_os(path: &str) -> Result<(), String> {
    let canon = resolve_safe_local_path(path, true)?;
    tokio::process::Command::new("open")
        .arg(&canon)
        .spawn()
        .map_err(|e| format!("Failed to open path: {e}"))?;
    Ok(())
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
pub async fn open_workspace_file(path: String) -> Result<(), String> {
    open_local_path_in_os(&path).await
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

