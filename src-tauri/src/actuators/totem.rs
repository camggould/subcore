use std::path::PathBuf;
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::process::{Child, Command};
use tokio::sync::Mutex;
use tokio::time::timeout;
use tracing::{info, warn};

use crate::config::Settings;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TotemDevice {
    pub name: String,
    #[serde(default)]
    pub display_name: Option<String>,
    pub room: Option<String>,
    pub state: String,
    pub kind: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub on: Option<bool>,
    #[serde(default)]
    pub brightness: Option<u8>,
    #[serde(default)]
    pub color_temp_kelvin: Option<u32>,
    #[serde(default)]
    pub hue: Option<f64>,
    #[serde(default)]
    pub saturation: Option<f64>,
    #[serde(default)]
    pub capabilities: Vec<String>,
}

const TOTEM_ALIASES_KV_KEY: &str = "totem_device_aliases_v1";

pub fn load_totem_aliases(db: &crate::db::EpisodicDb) -> std::collections::HashMap<String, String> {
    db.get_kv(TOTEM_ALIASES_KV_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn save_totem_alias(
    db: &crate::db::EpisodicDb,
    device_name: &str,
    alias: &str,
) -> Result<(), String> {
    let mut map = load_totem_aliases(db);
    let trimmed = alias.trim();
    if trimmed.is_empty() {
        map.remove(device_name);
    } else {
        map.insert(device_name.to_string(), trimmed.chars().take(48).collect());
    }
    let json = serde_json::to_string(&map).map_err(|e| e.to_string())?;
    db.set_kv(TOTEM_ALIASES_KV_KEY, &json)
}

pub fn apply_totem_aliases(snap: &mut TotemHubSnapshot, db: &crate::db::EpisodicDb) {
    let map = load_totem_aliases(db);
    for dev in &mut snap.devices {
        dev.display_name = map.get(&dev.name).cloned();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TotemHubSnapshot {
    pub installed: bool,
    pub running: bool,
    pub hub_url: String,
    pub version: Option<String>,
    pub device_count: usize,
    pub room_count: usize,
    pub integrations_running: usize,
    pub approvals_waiting: usize,
    pub devices: Vec<TotemDevice>,
    pub scenes: Vec<String>,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TotemExecResult {
    /// "executed" | "simulated" | "staged_pending_approval" | "skipped" | "error"
    pub status: String,
    pub detail: String,
    pub raw_json: Option<Value>,
}

const ALLOWED_SET_SETTINGS: &[&str] = &[
    "brightness",
    "color-temp",
    "colortemp",
    "color",
    "temperature",
    "position",
    "volume",
    "speed",
    "mode",
    "value",
    "option",
    "count",
    "timer",
];

/// Convert RGB `(0..255)` into HSV `(hue_deg 0..360, saturation 0..1)` for Totem `color@1`.
pub fn rgb_to_hs(r: u8, g: u8, b: u8) -> (f64, f64) {
    let rf = r as f64 / 255.0;
    let gf = g as f64 / 255.0;
    let bf = b as f64 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;
    let saturation = if max <= 1e-6 { 0.0 } else { (delta / max).clamp(0.0, 1.0) };
    let hue = if delta <= 1e-6 {
        0.0
    } else if (max - rf).abs() <= 1e-6 {
        60.0 * (((gf - bf) / delta).rem_euclid(6.0))
    } else if (max - gf).abs() <= 1e-6 {
        60.0 * (((bf - rf) / delta) + 2.0)
    } else {
        60.0 * (((rf - gf) / delta) + 4.0)
    };
    (((hue * 100.0).round() / 100.0).clamp(0.0, 360.0), ((saturation * 1000.0).round() / 1000.0).clamp(0.0, 1.0))
}

/// Parse `#RRGGBB`, `r,g,b`, or named ambient color presets into `(r, g, b)`.
pub fn parse_color_value(raw: &str) -> Option<(u8, u8, u8)> {
    let s = raw.trim().to_ascii_lowercase();
    if let Some(hex) = s.strip_prefix('#') {
        if hex.len() == 6 {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            return Some((r, g, b));
        }
        if hex.len() == 3 {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            return Some((r, g, b));
        }
    }
    if s.contains(',') {
        let parts: Vec<&str> = s.split(',').map(str::trim).collect();
        if parts.len() == 3 {
            let r = parts[0].parse::<u8>().ok()?;
            let g = parts[1].parse::<u8>().ok()?;
            let b = parts[2].parse::<u8>().ok()?;
            return Some((r, g, b));
        }
    }
    match s.as_str() {
        "warm" | "candle" | "amber" => Some((255, 166, 77)),
        "sunset" | "orange" | "peach" => Some((255, 118, 64)),
        "coral" | "salmon" => Some((255, 96, 92)),
        "red" | "crimson" => Some((235, 58, 68)),
        "rose" | "pink" | "blush" => Some((244, 114, 182)),
        "magenta" | "fuchsia" => Some((217, 70, 239)),
        "violet" | "purple" | "lavender" => Some((139, 92, 246)),
        "indigo" => Some((99, 102, 241)),
        "blue" | "cobalt" => Some((59, 130, 246)),
        "sky" | "ice" => Some((56, 189, 248)),
        "cyan" | "teal" | "aqua" => Some((34, 211, 238)),
        "mint" | "emerald" | "green" => Some((52, 211, 153)),
        "gold" | "yellow" => Some((250, 204, 21)),
        "white" | "daylight" | "cool" => Some((240, 246, 255)),
        _ => None,
    }
}

/// Produce a clean human-readable `(title, subtitle)` for inline chat action cards.
pub fn format_totem_card_copy(
    action: &str,
    target_label: &str,
    setting: Option<&str>,
    value: Option<&str>,
    status: &str,
) -> (String, String) {
    if status == "blocked_quiet_hours" {
        return (
            format!("Held {target_label} (quiet hours)"),
            "Smart Home — Quiet Hours".to_string(),
        );
    }
    let act = action.trim().to_ascii_lowercase();
    let title = match act.as_str() {
        "on" => format!("Turned on {target_label}"),
        "off" => format!("Turned off {target_label}"),
        "toggle" => format!("Toggled {target_label}"),
        "scene" | "scene_activate" => format!("Activated scene {target_label}"),
        "routine" | "routine_run" => format!("Ran routine {target_label}"),
        "set" => {
            let s = setting.unwrap_or("").trim().to_ascii_lowercase();
            let v = value.unwrap_or("").trim();
            match s.as_str() {
                "brightness" => {
                    let clean = v.trim_end_matches('%');
                    format!("Dimmed {target_label} to {clean}%")
                }
                "color-temp" | "colortemp" => {
                    let clean = v.trim_end_matches(['K', 'k']);
                    let warmth = clean.parse::<u32>().ok().map(|k| {
                        if k <= 2700 {
                            "warm "
                        } else if k >= 4500 {
                            "crisp "
                        } else {
                            "neutral "
                        }
                    }).unwrap_or("");
                    format!("Set {target_label} to {warmth}{clean}K")
                }
                "color" => format!("Set {target_label} color to {v}"),
                other if !other.is_empty() => format!("Set {target_label} {other} to {v}"),
                _ => format!("Adjusted {target_label}"),
            }
        }
        _ => format!("Adjusted {target_label}"),
    };
    let subtitle = match status {
        "executed" => "Smart Home".to_string(),
        "simulated" => "Smart Home (Simulated)".to_string(),
        "staged_pending_approval" => "Smart Home — Pending Approval".to_string(),
        "error" => "Smart Home — Failed".to_string(),
        other => format!("Smart Home ({other})"),
    };
    (title, subtitle)
}

/// Security-sensitive physical actions that MUST NEVER auto-execute without explicit approval.
pub fn is_sensitive_totem_action(action: &str) -> bool {
    matches!(
        action.trim().to_ascii_lowercase().as_str(),
        "lock" | "unlock" | "open" | "close" | "arm" | "disarm"
    )
}

/// Resolve a bundled sidecar binary sitting right next to `current_exe()` (e.g. `Subcore.app/Contents/MacOS/<name>`).
fn resolve_bundled_binary(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let direct = dir.join(name);
    if direct.is_file() {
        return Some(direct);
    }
    let triple_name = format!("{name}-aarch64-apple-darwin");
    let triple_direct = dir.join(&triple_name);
    if triple_direct.is_file() {
        return Some(triple_direct);
    }
    // Also check Contents/Resources/bin/<name>
    if let Some(contents) = dir.parent() {
        let res_bin = contents.join("Resources").join("bin").join(name);
        if res_bin.is_file() {
            return Some(res_bin);
        }
    }
    None
}

/// Resolve the `totem` CLI binary from `TOTEM_BIN`, `$PATH`, bundled sidecar, or `~/.totem/bin/totem`.
pub fn resolve_totem_binary(configured: &str) -> Option<PathBuf> {
    let trimmed = configured.trim();
    let candidate = if trimmed.is_empty() { "totem" } else { trimmed };

    let direct = PathBuf::from(candidate);
    if direct.is_file() {
        return Some(direct);
    }
    if candidate == "totem" {
        if let Some(bundled) = resolve_bundled_binary("totem") {
            return Some(bundled);
        }
    }
    if let Ok(found) = which::which(candidate) {
        return Some(found);
    }
    if let Ok(home) = std::env::var("HOME") {
        let home_bin = PathBuf::from(home).join(".totem/bin/totem");
        if home_bin.is_file() {
            return Some(home_bin);
        }
    }
    for fallback in ["/opt/homebrew/bin/totem", "/usr/local/bin/totem"] {
        let p = PathBuf::from(fallback);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// Resolve the `totemd` hub daemon binary (bundled sidecar, sibling of `totem`, `$PATH`, or `~/.totem/bin/totemd`).
pub fn resolve_totemd_binary(configured_totem_bin: &str) -> Option<PathBuf> {
    if let Some(bundled) = resolve_bundled_binary("totemd") {
        return Some(bundled);
    }
    if let Some(totem_path) = resolve_totem_binary(configured_totem_bin) {
        if let Some(parent) = totem_path.parent() {
            let sibling = parent.join("totemd");
            if sibling.is_file() {
                return Some(sibling);
            }
        }
    }
    if let Ok(found) = which::which("totemd") {
        return Some(found);
    }
    if let Ok(home) = std::env::var("HOME") {
        let home_bin = PathBuf::from(home).join(".totem/bin/totemd");
        if home_bin.is_file() {
            return Some(home_bin);
        }
    }
    for fallback in ["/opt/homebrew/bin/totemd", "/usr/local/bin/totemd"] {
        let p = PathBuf::from(fallback);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// True when `totem_url` is unset or targets the local machine (so Subcore should supervise `totemd`).
pub fn is_local_totem_url(url: Option<&str>) -> bool {
    let Some(raw) = url.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    let lower = raw.to_ascii_lowercase();
    lower.contains("://127.0.0.1")
        || lower.contains("://localhost")
        || lower.contains("://[::1]")
        || lower.starts_with("127.0.0.1")
        || lower.starts_with("localhost")
}

#[derive(Default)]
struct TotemSupervisor {
    child: Option<Child>,
    last_spawn_attempt: Option<Instant>,
    consecutive_failures: u32,
}

fn supervisor() -> &'static Mutex<TotemSupervisor> {
    static SUP: OnceLock<Mutex<TotemSupervisor>> = OnceLock::new();
    SUP.get_or_init(|| Mutex::new(TotemSupervisor::default()))
}

fn totem_config_exists() -> bool {
    if let Ok(custom) = std::env::var("TOTEM_CONFIG") {
        if !custom.trim().is_empty() && PathBuf::from(custom.trim()).is_file() {
            return true;
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if PathBuf::from(home).join(".config/totem/totem.toml").is_file() {
            return true;
        }
    }
    PathBuf::from("/etc/totem/totem.toml").is_file()
}

fn open_totemd_log_file() -> Option<std::fs::File> {
    let log_path = std::env::var("HOME")
        .ok()
        .map(|h| PathBuf::from(h).join("Library/Logs/totem/totemd.log"))
        .unwrap_or_else(|| PathBuf::from("/tmp/subcore-totemd.log"));
    if let Some(parent) = log_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .ok()
}

/// Ensure the local `totemd` hub is running when Room Lights is enabled.
/// Probes first so an externally running `totemd` is reused; spawns & auto-heals on crash with backoff.
pub async fn ensure_totemd_running(settings: &Settings, force: bool) -> Result<bool, String> {
    if settings.mock_hardware
        || !settings.connections.room_lights.can_read()
        || !is_local_totem_url(settings.totem_url.as_deref())
    {
        return Ok(false);
    }

    // Fast path: already reachable (either managed by us or started externally).
    if run_totem_json(settings, &["status".to_string()], 2).await.is_ok() {
        let mut sup = supervisor().lock().await;
        sup.consecutive_failures = 0;
        return Ok(true);
    }

    let mut sup = supervisor().lock().await;

    // Reap exited child if it crashed.
    if let Some(child) = sup.child.as_mut() {
        match child.try_wait() {
            Ok(Some(status)) => {
                warn!("Managed totemd exited unexpectedly ({status}); scheduling recovery");
                sup.child = None;
            }
            Ok(None) => {
                // Child is still alive (maybe still booting or hung). If force, kill and respawn.
                if force {
                    let _ = child.start_kill();
                    let _ = timeout(Duration::from_secs(2), child.wait()).await;
                    sup.child = None;
                }
            }
            Err(_) => {
                sup.child = None;
            }
        }
    }

    // Backoff guard so we never tight-loop spawns if config or port binding fails.
    if !force {
        let cooldown_sec = match sup.consecutive_failures {
            0 => 0,
            1 => 10,
            2 => 30,
            3 => 60,
            _ => 120,
        };
        if let Some(last) = sup.last_spawn_attempt {
            if last.elapsed() < Duration::from_secs(cooldown_sec) {
                return Err("totemd offline (awaiting restart backoff)".to_string());
            }
        }
    }

    let Some(totemd_bin) = resolve_totemd_binary(&settings.totem_bin) else {
        return Err("totemd binary not found".to_string());
    };

    // Auto-create starter ~/.config/totem/totem.toml on first run so totemd boots cleanly.
    if !totem_config_exists() {
        let mut init_cmd = Command::new(&totemd_bin);
        init_cmd
            .arg("init")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let _ = timeout(Duration::from_secs(5), init_cmd.status()).await;
    }

    if sup.child.is_none() {
        sup.last_spawn_attempt = Some(Instant::now());
        let mut cmd = Command::new(&totemd_bin);
        cmd.arg("run").stdin(Stdio::null()).kill_on_drop(true);
        if let Some(log_file) = open_totemd_log_file() {
            if let Ok(err_file) = log_file.try_clone() {
                cmd.stdout(Stdio::from(log_file)).stderr(Stdio::from(err_file));
            } else {
                cmd.stdout(Stdio::null()).stderr(Stdio::null());
            }
        } else {
            cmd.stdout(Stdio::null()).stderr(Stdio::null());
        }

        match cmd.spawn() {
            Ok(child) => {
                info!("Started managed totemd ({})", totemd_bin.display());
                sup.child = Some(child);
            }
            Err(err) => {
                sup.consecutive_failures = sup.consecutive_failures.saturating_add(1);
                return Err(format!("failed to start totemd: {err}"));
            }
        }
    }

    // Release supervisor lock while polling readiness so concurrent readers don't block.
    drop(sup);

    for _ in 0..16 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if run_totem_json(settings, &["status".to_string()], 2).await.is_ok() {
            let mut sup = supervisor().lock().await;
            sup.consecutive_failures = 0;
            info!("Managed totemd is ready");
            return Ok(true);
        }
    }

    let mut sup = supervisor().lock().await;
    sup.consecutive_failures = sup.consecutive_failures.saturating_add(1);
    Err("totemd started but did not become ready in time".to_string())
}

/// Stop any `totemd` process spawned by Subcore (called on shutdown or when Room Lights is disabled).
pub async fn stop_managed_totemd() {
    let mut sup = supervisor().lock().await;
    if let Some(mut child) = sup.child.take() {
        info!("Stopping managed totemd");
        let _ = child.start_kill();
        let _ = timeout(Duration::from_secs(2), child.wait()).await;
    }
    sup.consecutive_failures = 0;
    sup.last_spawn_attempt = None;
}

/// Explicitly restart the managed local `totemd` daemon and return a fresh snapshot.
pub async fn restart_totemd(settings: &Settings) -> TotemHubSnapshot {
    stop_managed_totemd().await;
    let _ = ensure_totemd_running(settings, true).await;
    read_totem_snapshot(settings).await
}

async fn run_totem_json(settings: &Settings, args: &[String], timeout_sec: u64) -> Result<Value, String> {
    let bin = resolve_totem_binary(&settings.totem_bin)
        .ok_or_else(|| "totem CLI not installed (~/.totem/bin/totem not found)".to_string())?;

    let mut cmd = Command::new(&bin);
    cmd.arg("--json");
    if let Some(url) = settings.totem_url.as_deref() {
        cmd.arg("--url").arg(url);
    }
    if let Some(tok) = settings.totem_token.as_deref() {
        cmd.arg("--token").arg(tok);
    }
    for a in args {
        cmd.arg(a);
    }

    let output = timeout(Duration::from_secs(timeout_sec), cmd.output())
        .await
        .map_err(|_| format!("totem CLI timed out after {timeout_sec}s"))?
        .map_err(|e| format!("failed to launch totem CLI: {e}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

    if !output.status.success() {
        // Parse structured JSON error if present
        if let Ok(val) = serde_json::from_str::<Value>(&stdout) {
            let msg = val
                .get("error")
                .or_else(|| val.get("message"))
                .and_then(|v| v.as_str())
                .unwrap_or(&stdout);
            return Err(msg.to_string());
        }
        return Err(if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            format!("totem exited with status {}", output.status)
        });
    }

    if stdout.is_empty() {
        return Ok(serde_json::json!({ "ok": true }));
    }
    serde_json::from_str::<Value>(&stdout)
        .or_else(|_| Ok(serde_json::json!({ "output": stdout })))
}

fn parse_devices_json(val: &Value) -> Vec<TotemDevice> {
    let Some(arr) = val.get("devices").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in arr {
        let name = item
            .get("name")
            .or_else(|| item.get("display_name"))
            .or_else(|| item.get("id"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if name.is_empty() {
            continue;
        }
        let room = item
            .get("room")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("no room"));
        let state = item
            .get("summary")
            .and_then(|v| v.as_str())
            .or_else(|| item.get("state").and_then(|v| v.as_str()))
            .map(|s| s.to_string())
            .or_else(|| {
                item.get("state")
                    .and_then(|s| s.get("on"))
                    .or_else(|| item.get("on"))
                    .and_then(|v| v.as_bool())
                    .map(|b| if b { "On".to_string() } else { "Off".to_string() })
            })
            .unwrap_or_else(|| "Ready".to_string());
        let kind = item
            .get("kind")
            .or_else(|| item.get("domain"))
            .or_else(|| item.get("type"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let path = item
            .get("path")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let st_obj = item.get("state");
        let on = st_obj
            .and_then(|s| s.get("on"))
            .or_else(|| item.get("on"))
            .and_then(|v| v.as_bool());
        let brightness = st_obj
            .and_then(|s| s.get("brightness"))
            .and_then(|v| v.as_f64())
            .map(|b| {
                let pct = if b <= 1.0 { b * 100.0 } else { b };
                pct.round().clamp(0.0, 100.0) as u8
            });
        let color_temp_kelvin = st_obj
            .and_then(|s| s.get("color_temp_kelvin"))
            .and_then(|v| v.as_f64())
            .map(|k| k.round().clamp(1500.0, 9000.0) as u32);
        let hue = st_obj.and_then(|s| s.get("hue")).and_then(|v| v.as_f64());
        let saturation = st_obj
            .and_then(|s| s.get("saturation"))
            .and_then(|v| v.as_f64());
        let capabilities = item
            .get("capabilities")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        out.push(TotemDevice {
            name,
            display_name: None,
            room,
            state,
            kind,
            path,
            on,
            brightness,
            color_temp_kelvin,
            hue,
            saturation,
            capabilities,
        });
    }
    out
}

fn parse_scenes_json(val: &Value) -> Vec<String> {
    let Some(arr) = val.get("scenes").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            item.as_str()
                .map(|s| s.to_string())
                .or_else(|| {
                    item.get("name")
                        .or_else(|| item.get("title"))
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                })
        })
        .filter(|s| !s.trim().is_empty())
        .collect()
}

/// Read live status, devices, and scenes from the local Anomaly Totem hub (`totemd`).
pub async fn read_totem_snapshot(settings: &Settings) -> TotemHubSnapshot {
    if settings.mock_hardware {
        return TotemHubSnapshot {
            installed: true,
            running: true,
            hub_url: settings
                .totem_url
                .clone()
                .unwrap_or_else(|| "http://127.0.0.1:8787".to_string()),
            version: Some("0.1.0-sim".to_string()),
            device_count: 2,
            room_count: 2,
            integrations_running: 1,
            approvals_waiting: 0,
            devices: vec![
                TotemDevice {
                    name: "Desk Lamp".to_string(),
                    display_name: None,
                    room: Some("Office".to_string()),
                    state: "On, 85%".to_string(),
                    kind: Some("light".to_string()),
                    path: Some("/sim/desk-lamp".to_string()),
                    on: Some(true),
                    brightness: Some(85),
                    color_temp_kelvin: Some(3200),
                    hue: Some(34.0),
                    saturation: Some(0.6),
                    capabilities: vec![
                        "switch@1".to_string(),
                        "brightness@1".to_string(),
                        "color@1".to_string(),
                        "color_temp@1".to_string(),
                    ],
                },
                TotemDevice {
                    name: "Living Room Lamp".to_string(),
                    display_name: None,
                    room: Some("Living Room".to_string()),
                    state: "Off".to_string(),
                    kind: Some("light".to_string()),
                    path: Some("/sim/living-room-lamp".to_string()),
                    on: Some(false),
                    brightness: Some(40),
                    color_temp_kelvin: Some(2700),
                    hue: Some(28.0),
                    saturation: Some(0.8),
                    capabilities: vec![
                        "switch@1".to_string(),
                        "brightness@1".to_string(),
                        "color@1".to_string(),
                        "color_temp@1".to_string(),
                    ],
                },
            ],
            scenes: vec!["Evening Wind-Down".to_string(), "Deep Focus".to_string()],
            detail: "Simulated Totem smart-home hub".to_string(),
        };
    }

    let installed = resolve_totem_binary(&settings.totem_bin).is_some();
    let fallback_url = settings
        .totem_url
        .clone()
        .unwrap_or_else(|| "http://127.0.0.1:8787".to_string());

    if !installed {
        return TotemHubSnapshot {
            installed: false,
            running: false,
            hub_url: fallback_url,
            version: None,
            device_count: 0,
            room_count: 0,
            integrations_running: 0,
            approvals_waiting: 0,
            devices: Vec::new(),
            scenes: Vec::new(),
            detail: "totem CLI not found".to_string(),
        };
    }

    let mut status_res = run_totem_json(settings, &["status".to_string()], 4).await;
    if status_res.is_err()
        && settings.connections.room_lights.can_read()
        && is_local_totem_url(settings.totem_url.as_deref())
    {
        if matches!(ensure_totemd_running(settings, false).await, Ok(true)) {
            status_res = run_totem_json(settings, &["status".to_string()], 4).await;
        }
    }
    match status_res {
        Ok(st) => {
            let hub_url = st
                .get("hub")
                .and_then(|h| h.get("address"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or(fallback_url);
            let version = st
                .get("hub")
                .and_then(|h| h.get("version"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let device_count = st.get("devices").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let room_count = st.get("rooms").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let integrations_running = st
                .get("integrations")
                .and_then(|i| i.get("running"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as usize;
            let approvals_waiting = st
                .get("approvals")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as usize;

            let dev_args = vec!["devices".to_string()];
            let scn_args = vec!["scenes".to_string()];
            let (dev_res, scn_res) = tokio::join!(
                run_totem_json(settings, &dev_args, 4),
                run_totem_json(settings, &scn_args, 4),
            );
            let devices = dev_res
                .ok()
                .map(|v| parse_devices_json(&v))
                .unwrap_or_default();
            let scenes = scn_res
                .ok()
                .map(|v| parse_scenes_json(&v))
                .unwrap_or_default();

            TotemHubSnapshot {
                installed: true,
                running: true,
                hub_url,
                version,
                device_count: device_count.max(devices.len()),
                room_count,
                integrations_running,
                approvals_waiting,
                devices,
                scenes,
                detail: "Connected to local Totem hub".to_string(),
            }
        }
        Err(err) => TotemHubSnapshot {
            installed: true,
            running: false,
            hub_url: fallback_url,
            version: None,
            device_count: 0,
            room_count: 0,
            integrations_running: 0,
            approvals_waiting: 0,
            devices: Vec::new(),
            scenes: Vec::new(),
            detail: format!("totemd not reachable ({err})"),
        },
    }
}

/// Execute an allowlisted Totem smart-home command safely via `totem --json`.
/// Security-sensitive actions (lock/unlock/open/close/arm/disarm) are strictly staged (never executed).
pub async fn execute_totem_action(
    settings: &Settings,
    action: &str,
    target: &str,
    setting: Option<&str>,
    value: Option<&str>,
) -> TotemExecResult {
    let act = action.trim().to_ascii_lowercase();
    let tgt = target.trim();

    if tgt.is_empty() {
        return TotemExecResult {
            status: "error".to_string(),
            detail: "Totem target device/scene/routine cannot be empty".to_string(),
            raw_json: None,
        };
    }

    // Hard safety invariant: never auto-execute locks, garage doors, covers, valves, or alarm changes
    if is_sensitive_totem_action(&act) {
        return TotemExecResult {
            status: "staged_pending_approval".to_string(),
            detail: format!(
                "Sensitive smart-home action '{act} {tgt}' held for explicit approval (Tier 2 guardrail)"
            ),
            raw_json: None,
        };
    }

    let args: Vec<String> = match act.as_str() {
        "on" => vec!["on".to_string(), tgt.to_string()],
        "off" => vec!["off".to_string(), tgt.to_string()],
        "toggle" => vec!["toggle".to_string(), tgt.to_string()],
        "scene" | "scene_activate" => vec![
            "scenes".to_string(),
            "activate".to_string(),
            tgt.to_string(),
        ],
        "routine" | "routine_run" => {
            vec!["routines".to_string(), "run".to_string(), tgt.to_string()]
        }
        "set" => {
            let Some(s) = setting.map(str::trim).filter(|s| !s.is_empty()) else {
                return TotemExecResult {
                    status: "error".to_string(),
                    detail: "totem set requires 'setting' (e.g. brightness, color-temp, volume)"
                        .to_string(),
                    raw_json: None,
                };
            };
            let s_low = s.to_ascii_lowercase();
            if !ALLOWED_SET_SETTINGS.contains(&s_low.as_str()) {
                return TotemExecResult {
                    status: "error".to_string(),
                    detail: format!("Setting '{s}' is not in the Totem allowlist"),
                    raw_json: None,
                };
            }
            let Some(v) = value.map(str::trim).filter(|v| !v.is_empty()) else {
                return TotemExecResult {
                    status: "error".to_string(),
                    detail: "totem set requires 'value'".to_string(),
                    raw_json: None,
                };
            };
            if s_low == "color" {
                let Some((r, g, b)) = parse_color_value(v) else {
                    return TotemExecResult {
                        status: "error".to_string(),
                        detail: format!(
                            "Unrecognized color '{v}' (use #RRGGBB, r,g,b, or a name like coral/amber/cobalt/violet)"
                        ),
                        raw_json: None,
                    };
                };
                if settings.mock_hardware {
                    return TotemExecResult {
                        status: "simulated".to_string(),
                        detail: format!("Simulated: color {tgt} rgb({r},{g},{b})"),
                        raw_json: Some(serde_json::json!({ "simulated": true, "r": r, "g": g, "b": b })),
                    };
                }
                let dev_path = if tgt.starts_with('/') {
                    tgt.to_string()
                } else {
                    let devs_val = match run_totem_json(settings, &["devices".to_string()], 5).await {
                        Ok(v) => v,
                        Err(err) => {
                            return TotemExecResult {
                                status: "error".to_string(),
                                detail: format!("Failed to resolve device path for '{tgt}': {err}"),
                                raw_json: None,
                            };
                        }
                    };
                    let devs = parse_devices_json(&devs_val);
                    let tgt_low = tgt.to_ascii_lowercase();
                    let matched = devs.iter().find(|d| {
                        let name_low = d.name.to_ascii_lowercase();
                        let room_name = d
                            .room
                            .as_deref()
                            .map(|rm| format!("{}/{}", rm.to_ascii_lowercase(), name_low))
                            .unwrap_or_default();
                        name_low == tgt_low || room_name == tgt_low
                    });
                    match matched.and_then(|d| d.path.clone()) {
                        Some(p) => p,
                        None => {
                            return TotemExecResult {
                                status: "error".to_string(),
                                detail: format!("Could not find Totem path for device '{tgt}'"),
                                raw_json: None,
                            };
                        }
                    }
                };
                let (hue, saturation) = rgb_to_hs(r, g, b);
                let payload = serde_json::json!({
                    "hue": hue,
                    "saturation": saturation,
                    "r": r,
                    "g": g,
                    "b": b
                })
                .to_string();
                let color_args = vec![
                    "dev".to_string(),
                    "request".to_string(),
                    "--path".to_string(),
                    dev_path,
                    "--schema".to_string(),
                    "color@1".to_string(),
                    "--payload".to_string(),
                    payload,
                ];
                return match run_totem_json(settings, &color_args, 15).await {
                    Ok(val) => TotemExecResult {
                        status: "executed".to_string(),
                        detail: format!("Set {tgt} color to #{r:02x}{g:02x}{b:02x}"),
                        raw_json: Some(val),
                    },
                    Err(err) => TotemExecResult {
                        status: "error".to_string(),
                        detail: err,
                        raw_json: None,
                    },
                };
            }
            let norm_setting = if s_low == "colortemp" {
                "color-temp".to_string()
            } else {
                s_low.clone()
            };
            let norm_val = if norm_setting == "brightness" {
                v.trim_end_matches('%')
                    .parse::<f64>()
                    .map(|n| n.round().clamp(0.0, 100.0) as u8)
                    .map(|n| n.to_string())
                    .unwrap_or_else(|_| v.to_string())
            } else if norm_setting == "color-temp" {
                v.trim_end_matches(['K', 'k'])
                    .parse::<f64>()
                    .map(|n| n.round().clamp(2000.0, 6500.0) as u32)
                    .map(|n| n.to_string())
                    .unwrap_or_else(|_| v.to_string())
            } else {
                v.to_string()
            };
            vec![
                "set".to_string(),
                tgt.to_string(),
                norm_setting,
                norm_val,
            ]
        }
        other => {
            return TotemExecResult {
                status: "error".to_string(),
                detail: format!(
                    "Unsupported Totem action '{other}' (allowed: on, off, toggle, set, scene, routine)"
                ),
                raw_json: None,
            };
        }
    };

    if settings.mock_hardware {
        return TotemExecResult {
            status: "simulated".to_string(),
            detail: format!("Simulated: totem {}", args.join(" ")),
            raw_json: Some(serde_json::json!({ "simulated": true, "args": args })),
        };
    }

    let first = run_totem_json(settings, &args, 15).await;
    let final_res = match first {
        Ok(val) => Ok(val),
        Err(err)
            if settings.connections.room_lights.can_read()
                && is_local_totem_url(settings.totem_url.as_deref()) =>
        {
            if matches!(ensure_totemd_running(settings, false).await, Ok(true)) {
                run_totem_json(settings, &args, 15).await
            } else {
                Err(err)
            }
        }
        Err(err) => Err(err),
    };
    match final_res {
        Ok(val) => TotemExecResult {
            status: "executed".to_string(),
            detail: format!("Executed: totem {}", args.join(" ")),
            raw_json: Some(val),
        },
        Err(err) => TotemExecResult {
            status: "error".to_string(),
            detail: err,
            raw_json: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sensitive_totem_actions_always_stage_and_never_auto_execute() {
        let mut settings = Settings::for_test_ephemeral();
        settings.mock_hardware = true;

        let res = execute_totem_action(&settings, "unlock", "Front Door", None, None).await;
        assert_eq!(res.status, "staged_pending_approval");

        let safe = execute_totem_action(
            &settings,
            "set",
            "Desk Lamp",
            Some("brightness"),
            Some("40"),
        )
        .await;
        assert_eq!(safe.status, "simulated");

        let bad_setting = execute_totem_action(
            &settings,
            "set",
            "Desk Lamp",
            Some("shell_exec"),
            Some("bad"),
        )
        .await;
        assert_eq!(bad_setting.status, "error");
    }
}
