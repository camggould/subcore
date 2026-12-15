use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use axum::http::StatusCode;
use axum::Json;

fn parse_semver_triple(raw: &str) -> Option<(u64, u64, u64)> {
    let core = raw.trim().trim_start_matches(['v', 'V']).split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let patch = parts.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    Some((major, minor, patch))
}

fn is_newer_semver(current: &str, latest: &str) -> bool {
    matches!((parse_semver_triple(current), parse_semver_triple(latest)), (Some(c), Some(l)) if l > c)
}

fn extract_github_repo_slug(repo_url: &str) -> Option<String> {
    let clean = repo_url.trim().trim_end_matches('/').trim_end_matches(".git");
    let rest = clean
        .strip_prefix("https://github.com/")
        .or_else(|| clean.strip_prefix("http://github.com/"))
        .or_else(|| clean.strip_prefix("git@github.com:"))?;
    let mut segs = rest.split('/').filter(|s| !s.is_empty());
    Some(format!("{}/{}", segs.next()?, segs.next()?))
}

fn update_check_error(
    current: &str,
    error: impl Into<String>,
    release_url: Option<String>,
) -> Json<serde_json::Value> {
    let mut obj = serde_json::json!({
        "ok": false,
        "current_version": current,
        "update_available": false,
        "error": error.into(),
    });
    if let Some(url) = release_url {
        obj["release_url"] = serde_json::Value::String(url);
    }
    Json(obj)
}

pub(super) async fn api_check_app_update() -> Json<serde_json::Value> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let repo_src = std::env::var("SUBCORE_UPDATE_REPO")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| option_env!("CARGO_PKG_REPOSITORY").map(str::to_string).filter(|s| !s.trim().is_empty()))
        .unwrap_or_default();

    let Some(slug) = extract_github_repo_slug(&repo_src).or_else(|| {
        let t = repo_src.trim();
        (t.contains('/') && !t.contains("://") && !t.contains(' ')).then(|| t.to_string())
    }) else {
        return update_check_error(&current, "No release repository configured", None);
    };

    let api_url = format!("https://api.github.com/repos/{slug}/releases/latest");
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .user_agent(format!("Subcore/{current}"))
        .build()
    {
        Ok(c) => c,
        Err(e) => return update_check_error(&current, format!("HTTP client error: {e}"), None),
    };

    let resp = match client
        .get(&api_url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => return update_check_error(&current, format!("Could not reach GitHub Releases: {e}"), None),
    };

    if !resp.status().is_success() {
        let code = resp.status().as_u16();
        return update_check_error(
            &current,
            format!("GitHub Releases returned HTTP {code}"),
            Some(format!("https://github.com/{slug}/releases")),
        );
    }

    let payload: serde_json::Value = match resp.json().await {
        Ok(v) => v,
        Err(e) => return update_check_error(&current, format!("Invalid release response: {e}"), None),
    };

    let latest_tag = payload.get("tag_name").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let latest_version = latest_tag.trim_start_matches(['v', 'V']).to_string();
    let update_available = is_newer_semver(&current, &latest_version);
    let release_url = payload
        .get("html_url")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| format!("https://github.com/{slug}/releases"));
    let published_at = payload.get("published_at").and_then(|v| v.as_str()).map(str::to_string);
    let find_asset = |suffix: &str| {
        payload.get("assets")?.as_array()?.iter().find_map(|a| {
            let name = a.get("name")?.as_str()?;
            name.to_ascii_lowercase()
                .ends_with(suffix)
                .then(|| a.get("browser_download_url")?.as_str().map(str::to_string))
                .flatten()
        })
    };
    let dmg_url = find_asset(".dmg");
    let tarball_url = find_asset(".app.tar.gz");

    let app_bundle = detect_running_app_bundle();
    let in_place_supported = app_bundle.as_deref().is_some_and(is_app_bundle_writable) && tarball_url.is_some();

    Json(serde_json::json!({
        "ok": true,
        "current_version": current,
        "latest_version": latest_version,
        "latest_tag": latest_tag,
        "update_available": update_available,
        "release_url": release_url,
        "dmg_url": dmg_url,
        "tarball_url": tarball_url,
        "in_place_supported": in_place_supported,
        "published_at": published_at
    }))
}

#[derive(Debug, Clone, serde::Serialize)]
struct UpdateInstallState {
    phase: String, // "idle" | "downloading" | "extracting" | "verifying" | "restarting" | "error"
    progress_pct: u8,
    detail: String,
    target_version: Option<String>,
}

impl Default for UpdateInstallState {
    fn default() -> Self {
        Self {
            phase: "idle".to_string(),
            progress_pct: 0,
            detail: String::new(),
            target_version: None,
        }
    }
}

fn update_install_state() -> &'static Mutex<UpdateInstallState> {
    static STATE: OnceLock<Mutex<UpdateInstallState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(UpdateInstallState::default()))
}

fn set_update_state(phase: &str, progress_pct: u8, detail: impl Into<String>, target: Option<String>) {
    if let Ok(mut st) = update_install_state().lock() {
        st.phase = phase.to_string();
        st.progress_pct = progress_pct;
        st.detail = detail.into();
        if target.is_some() {
            st.target_version = target;
        }
    }
}

fn detect_running_app_bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    exe.ancestors()
        .find(|anc| anc.extension().and_then(|e| e.to_str()) == Some("app") && anc.is_dir())
        .map(Path::to_path_buf)
}

fn is_app_bundle_writable(bundle: &Path) -> bool {
    let Some(parent) = bundle.parent() else {
        return false;
    };
    let probe = parent.join(format!(".subcore-write-probe-{}", std::process::id()));
    match std::fs::OpenOptions::new().create_new(true).write(true).open(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn extract_codesign_team_id(app_path: &Path) -> Option<String> {
    let out = Command::new("codesign")
        .args(["-dv", "--verbose=2"])
        .arg(app_path)
        .output()
        .ok()?;
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    combined.lines().find_map(|line| {
        let id = line.trim().strip_prefix("TeamIdentifier=")?.trim();
        (!id.is_empty() && id != "not set").then(|| id.to_string())
    })
}

fn verify_downloaded_app_bundle(candidate: &Path, running_bundle: &Path) -> Result<(), String> {
    // 1. Strict cryptographic signature check on macOS
    let sig = Command::new("codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(candidate)
        .output()
        .map_err(|e| format!("Failed running codesign verify: {e}"))?;
    if !sig.status.success() {
        let stderr = String::from_utf8_lossy(&sig.stderr).trim().to_string();
        return Err(format!("Downloaded app failed signature verification: {stderr}"));
    }

    // 2. Ensure signing TeamIdentifier matches the currently running app bundle
    if let Some(cur_team) = extract_codesign_team_id(running_bundle) {
        let new_team = extract_codesign_team_id(candidate);
        if new_team.as_deref() != Some(cur_team.as_str()) {
            return Err(format!(
                "Signing team mismatch (expected {cur_team}, got {:?})",
                new_team
            ));
        }
    }

    // 3. Confirm bundle identifier matches com.subcore.desktop
    let plist_path = candidate.join("Contents/Info.plist");
    let bid_out = Command::new("/usr/libexec/PlistBuddy")
        .args(["-c", "Print :CFBundleIdentifier"])
        .arg(&plist_path)
        .output()
        .map_err(|e| format!("Failed reading bundle Info.plist: {e}"))?;
    let bid = String::from_utf8_lossy(&bid_out.stdout).trim().to_string();
    if bid != "com.subcore.desktop" {
        return Err(format!("Unexpected bundle identifier: {bid}"));
    }
    Ok(())
}

pub(super) async fn api_app_update_status() -> Json<serde_json::Value> {
    let st = update_install_state().lock().map(|s| s.clone()).unwrap_or_default();
    Json(serde_json::json!({
        "phase": st.phase,
        "progress_pct": st.progress_pct,
        "detail": st.detail,
        "target_version": st.target_version,
    }))
}

pub(super) async fn api_install_app_update() -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    // Prevent duplicate concurrent installs
    if let Ok(st) = update_install_state().lock() {
        if matches!(st.phase.as_str(), "downloading" | "extracting" | "verifying" | "restarting") {
            return Ok(Json(serde_json::json!({
                "ok": true,
                "already_running": true,
                "phase": st.phase,
                "progress_pct": st.progress_pct,
                "detail": st.detail,
            })));
        }
    }

    let Some(running_bundle) = detect_running_app_bundle() else {
        return Err((
            StatusCode::BAD_REQUEST,
            "In-place update requires running from Subcore.app".to_string(),
        ));
    };
    if !is_app_bundle_writable(&running_bundle) {
        return Err((
            StatusCode::FORBIDDEN,
            format!(
                "{} is not writable by the current user; download the .dmg instead.",
                running_bundle.display()
            ),
        ));
    }

    let check = api_check_app_update().await.0;
    if !check.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
        let err = check.get("error").and_then(|v| v.as_str()).unwrap_or("Failed to query latest release");
        return Err((StatusCode::BAD_GATEWAY, err.to_string()));
    }
    let tarball_url = check
        .get("tarball_url")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| (StatusCode::NOT_FOUND, "Latest release has no macOS .app.tar.gz archive".to_string()))?;
    let target_version = check.get("latest_version").and_then(|v| v.as_str()).map(str::to_string);

    if !(tarball_url.starts_with("https://github.com/")
        || tarball_url.starts_with("https://objects.githubusercontent.com/"))
    {
        return Err((
            StatusCode::BAD_REQUEST,
            "Refusing to download update from untrusted host".to_string(),
        ));
    }

    set_update_state(
        "downloading",
        2,
        format!("Downloading Subcore {}…", target_version.as_deref().unwrap_or("update")),
        target_version.clone(),
    );

    tokio::spawn(async move {
        if let Err(err) =
            run_in_place_update_task(tarball_url, running_bundle, target_version.clone()).await
        {
            set_update_state("error", 0, err, target_version);
        }
    });

    Ok(Json(serde_json::json!({
        "ok": true,
        "phase": "downloading",
        "progress_pct": 2,
    })))
}

async fn run_in_place_update_task(
    tarball_url: String,
    running_bundle: PathBuf,
    target_version: Option<String>,
) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;

    let stage_dir = std::env::temp_dir().join(format!(
        "subcore-update-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp()
    ));
    std::fs::create_dir_all(&stage_dir)
        .map_err(|e| format!("Failed creating update staging dir: {e}"))?;
    let archive_path = stage_dir.join("Subcore.app.tar.gz");

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(300))
        .user_agent(format!("Subcore/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let mut resp = client
        .get(&tarball_url)
        .send()
        .await
        .map_err(|e| format!("Download failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Download returned HTTP {}", resp.status()));
    }

    let total_bytes = resp.content_length().unwrap_or(0);
    let mut downloaded: u64 = 0;
    let mut file = tokio::fs::File::create(&archive_path)
        .await
        .map_err(|e| format!("Failed creating temp archive: {e}"))?;
    while let Some(chunk) = resp.chunk().await.map_err(|e| format!("Download stream interrupted: {e}"))? {
        file.write_all(&chunk)
            .await
            .map_err(|e| format!("Failed writing archive: {e}"))?;
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        let pct = if total_bytes > 0 {
            ((downloaded as f64 / total_bytes as f64) * 78.0).round() as u8 + 2
        } else {
            35
        };
        let mb = downloaded as f64 / (1024.0 * 1024.0);
        set_update_state(
            "downloading",
            pct.min(80),
            format!("Downloading… {mb:.1} MB"),
            target_version.clone(),
        );
    }
    file.flush().await.ok();
    drop(file);

    set_update_state("extracting", 84, "Extracting app bundle…", target_version.clone());
    let extract_dir = stage_dir.join("extracted");
    std::fs::create_dir_all(&extract_dir)
        .map_err(|e| format!("Failed creating extract dir: {e}"))?;
    let tar_out = tokio::process::Command::new("tar")
        .arg("-xzf")
        .arg(&archive_path)
        .arg("-C")
        .arg(&extract_dir)
        .output()
        .await
        .map_err(|e| format!("Failed extracting archive: {e}"))?;
    if !tar_out.status.success() {
        return Err(format!(
            "Archive extraction failed: {}",
            String::from_utf8_lossy(&tar_out.stderr).trim()
        ));
    }

    let new_app = extract_dir.join("Subcore.app");
    if !new_app.is_dir() {
        return Err("Archive did not contain Subcore.app".to_string());
    }

    set_update_state("verifying", 92, "Verifying Apple signature…", target_version.clone());
    let (verify_candidate, verify_running) = (new_app.clone(), running_bundle.clone());
    tokio::task::spawn_blocking(move || verify_downloaded_app_bundle(&verify_candidate, &verify_running))
        .await
        .map_err(|e| format!("Verification task failed: {e}"))??;

    // Clear quarantine xattr just in case before swapping
    let _ = tokio::process::Command::new("xattr")
        .args(["-dr", "com.apple.quarantine"])
        .arg(&new_app)
        .output()
        .await;

    set_update_state("restarting", 98, "Installing and relaunching Subcore…", target_version.clone());

    // Stop any managed totemd child cleanly before swapping binaries
    crate::actuators::totem::stop_managed_totemd().await;

    let parent_dir = running_bundle
        .parent()
        .ok_or_else(|| "Invalid app bundle parent directory".to_string())?;
    let backup_bundle = parent_dir.join(format!(".Subcore.app.prev-{}", std::process::id()));
    let old_pid = std::process::id();

    // Give the UI one beat to receive the "restarting" status before exiting.
    tokio::time::sleep(Duration::from_millis(600)).await;

    // Detached POSIX shell helper: wait for this PID to exit, atomically swap the .app bundle
    // (rolling back if anything fails), clean temp staging, and relaunch natively via `open -a`.
    let swap_script = r#"
trap '' HUP
OLD_PID="$1"; TARGET="$2"; NEW_APP="$3"; BACKUP="$4"; STAGE="$5"
for _ in $(seq 1 60); do
  kill -0 "$OLD_PID" 2>/dev/null || break
  sleep 0.2
done
rm -rf "$BACKUP"
if mv "$TARGET" "$BACKUP"; then
  if mv "$NEW_APP" "$TARGET"; then
    rm -rf "$BACKUP" "$STAGE"
  else
    mv "$BACKUP" "$TARGET"; rm -rf "$STAGE"; exit 1
  fi
else
  rm -rf "$STAGE"; exit 1
fi
sleep 0.4
open -a "$TARGET"
"#;

    Command::new("/bin/sh")
        .args(["-c", swap_script, "subcore-updater"])
        .arg(old_pid.to_string())
        .arg(&running_bundle)
        .arg(&new_app)
        .arg(&backup_bundle)
        .arg(&stage_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed launching swap helper: {e}"))?;

    // Exit cleanly so the swap script replaces the bundle and relaunches the new version.
    std::process::exit(0);
}

#[cfg(test)]
mod update_tests {
    use super::*;

    #[test]
    fn semver_comparison_detects_newer_releases() {
        assert!(is_newer_semver("0.3.0", "0.3.1"));
        assert!(is_newer_semver("0.3.1", "v0.4.0"));
        assert!(is_newer_semver("0.9.9", "1.0.0"));
        assert!(!is_newer_semver("0.3.1", "0.3.1"));
        assert!(!is_newer_semver("0.3.2", "0.3.1"));
        assert_eq!(
            extract_github_repo_slug("https://github.com/org/subcore.git").as_deref(),
            Some("org/subcore")
        );
    }
}
