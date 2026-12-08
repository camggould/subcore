use std::time::Duration;

use tokio::process::Command;
use tokio::time::timeout;

use crate::schemas::TelemetryTick;

const IDLE_THRESHOLD_SEC: f64 = 300.0;

pub fn classify_app(app_name: Option<&str>, idle_sec: Option<f64>) -> String {
    if let Some(idle) = idle_sec {
        if idle >= IDLE_THRESHOLD_SEC {
            return "idle".to_string();
        }
    }
    let Some(raw) = app_name else {
        return "other".to_string();
    };
    let lower = raw.trim().to_ascii_lowercase();
    let coding = [
        "xcode", "code", "visual studio code", "cursor", "pycharm", "intellij", "terminal",
        "iterm2", "warp", "ghostty", "zed", "alacritty", "kitty", "neovide", "sublime text",
        "antigravity",
    ];
    let comms = [
        "slack", "messages", "mail", "discord", "telegram", "zoom", "microsoft teams",
        "facetime", "signal", "whatsapp",
    ];
    let reading = [
        "safari", "google chrome", "arc", "firefox", "preview", "books", "obsidian", "notion",
        "kindle", "zotero", "reeder",
    ];
    let media = [
        "spotify", "music", "tv", "vlc", "iina", "quicktime player", "podcasts", "photos",
    ];

    if coding.iter().any(|k| lower.contains(k)) {
        "coding".to_string()
    } else if comms.iter().any(|k| lower.contains(k)) {
        "comms".to_string()
    } else if reading.iter().any(|k| lower.contains(k)) {
        "reading".to_string()
    } else if media.iter().any(|k| lower.contains(k)) {
        "media".to_string()
    } else {
        "other".to_string()
    }
}

pub fn parse_hid_idle_seconds(output: &str) -> Option<f64> {
    for line in output.lines() {
        if let Some(idx) = line.find("\"HIDIdleTime\"") {
            let rest = &line[idx..];
            if let Some(eq_idx) = rest.find('=') {
                let num_str: String = rest[eq_idx + 1..]
                    .chars()
                    .skip_while(|c| !c.is_ascii_digit())
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(nanos) = num_str.parse::<u64>() {
                    return Some(((nanos as f64) / 1_000_000_000.0 * 100.0).round() / 100.0);
                }
            }
        }
    }
    None
}

async fn run_cmd(program: &str, args: &[&str]) -> Option<String> {
    let fut = Command::new(program).args(args).output();
    let out = timeout(Duration::from_secs(3), fut).await.ok()?.ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

pub async fn sample_mac_telemetry(mock_hardware: bool) -> TelemetryTick {
    let mut tick = TelemetryTick::empty("mac");
    if mock_hardware {
        tick.mac_idle_sec = Some(12.0);
        tick.mac_app_category = Some("coding".to_string());
        return tick;
    }

    let (ioreg_out, app_name) = tokio::join!(
        run_cmd("ioreg", &["-c", "IOHIDSystem"]),
        run_cmd(
            "osascript",
            &[
                "-e",
                "tell application \"System Events\" to get name of first application process whose frontmost is true"
            ]
        )
    );

    let idle_sec = ioreg_out.as_deref().and_then(parse_hid_idle_seconds);
    let category = classify_app(app_name.as_deref(), idle_sec);
    // Raw app name is intentionally discarded here and never persisted.
    tick.mac_idle_sec = idle_sec;
    tick.mac_app_category = Some(category);
    tick
}
