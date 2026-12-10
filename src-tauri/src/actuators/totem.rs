use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::process::Command;
use tokio::time::timeout;

use crate::config::Settings;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TotemDevice {
    pub name: String,
    #[serde(default)]
    pub display_name: Option<String>,
    pub room: Option<String>,
    pub state: String,
    pub kind: Option<String>,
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

/// Security-sensitive physical actions that MUST NEVER auto-execute without explicit approval.
pub fn is_sensitive_totem_action(action: &str) -> bool {
    matches!(
        action.trim().to_ascii_lowercase().as_str(),
        "lock" | "unlock" | "open" | "close" | "arm" | "disarm"
    )
}

/// Resolve the `totem` binary from `TOTEM_BIN`, `$PATH`, or `~/.totem/bin/totem`.
pub fn resolve_totem_binary(configured: &str) -> Option<PathBuf> {
    let trimmed = configured.trim();
    let candidate = if trimmed.is_empty() { "totem" } else { trimmed };

    if let Ok(found) = which::which(candidate) {
        return Some(found);
    }
    let direct = PathBuf::from(candidate);
    if direct.is_file() {
        return Some(direct);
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
        out.push(TotemDevice {
            name,
            display_name: None,
            room,
            state,
            kind,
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
                    state: "On".to_string(),
                    kind: Some("light".to_string()),
                },
                TotemDevice {
                    name: "Living Room Lamp".to_string(),
                    display_name: None,
                    room: Some("Living Room".to_string()),
                    state: "Off".to_string(),
                    kind: Some("light".to_string()),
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

    let status_res = run_totem_json(settings, &["status".to_string()], 4).await;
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
            vec![
                "set".to_string(),
                tgt.to_string(),
                s_low,
                v.to_string(),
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

    match run_totem_json(settings, &args, 15).await {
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
        let mut settings = Settings::load();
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
