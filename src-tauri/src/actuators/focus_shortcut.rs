use std::time::Duration;

use tokio::process::Command;
use tokio::time::timeout;

use crate::config::Settings;

pub struct FocusActionResult {
    pub status: String,
    pub shortcut_name: String,
    pub detail: String,
}

/// Triggers a macOS Shortcut that toggles Focus / Do Not Disturb.
/// With macOS + iOS "Share Across Devices" enabled for Focus, toggling Focus on
/// the Mac Hub automatically toggles DND / Focus on the user's iPhone.
pub async fn trigger_focus_shortcut(settings: &Settings, enabled: bool) -> FocusActionResult {
    let shortcut_name = if enabled {
        settings.focus_shortcut_on.clone()
    } else {
        settings.focus_shortcut_off.clone()
    };

    if settings.mock_hardware {
        return FocusActionResult {
            status: "simulated".to_string(),
            shortcut_name: shortcut_name.clone(),
            detail: format!("Simulated macOS→iPhone Focus shortcut \"{shortcut_name}\""),
        };
    }

    let fut = Command::new("shortcuts")
        .arg("run")
        .arg(&shortcut_name)
        .output();

    match timeout(Duration::from_secs(6), fut).await {
        Ok(Ok(out)) if out.status.success() => FocusActionResult {
            status: "executed".to_string(),
            shortcut_name: shortcut_name.clone(),
            detail: format!("Ran Focus shortcut \"{shortcut_name}\" (syncs to iPhone via iCloud)"),
        },
        Ok(Ok(out)) => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            FocusActionResult {
                status: "error".to_string(),
                shortcut_name: shortcut_name.clone(),
                detail: if stderr.is_empty() {
                    format!("Shortcut \"{shortcut_name}\" exited with {}", out.status)
                } else {
                    format!("Shortcut \"{shortcut_name}\" failed: {stderr}")
                },
            }
        }
        Ok(Err(err)) => FocusActionResult {
            status: "error".to_string(),
            shortcut_name,
            detail: format!("Could not invoke macOS shortcuts CLI: {err}"),
        },
        Err(_) => FocusActionResult {
            status: "error".to_string(),
            shortcut_name,
            detail: "macOS shortcuts CLI timed out after 6s".to_string(),
        },
    }
}
