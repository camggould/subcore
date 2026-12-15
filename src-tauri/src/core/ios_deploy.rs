use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use crate::core::local_rebuild::{expanded_dev_path, AGENT_REBUILD_COOLDOWN_SECS};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairedIosDevice {
    pub udid: String,
    pub name: String,
    pub model: String,
    pub pairing_state: String,
    pub tunnel_state: String,
    pub transport: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IosDeployProgress {
    pub phase: String,
    pub progress_pct: u8,
    pub detail: String,
    pub target_sha: Option<String>,
    pub triggered_by: Option<String>,
}

impl Default for IosDeployProgress {
    fn default() -> Self {
        Self {
            phase: "idle".to_string(),
            progress_pct: 0,
            detail: String::new(),
            target_sha: None,
            triggered_by: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IosPersistedState {
    #[serde(default)]
    pub last_deployed_sha: Option<String>,
    #[serde(default)]
    pub pending_sha: Option<String>,
    #[serde(default)]
    pub last_deployed_at: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub last_attempt_ts: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IosDeployStatus {
    pub configured: bool,
    pub device_id: Option<String>,
    pub auto_deploy_on_rebuild: bool,
    pub signing_configured: bool,
    pub main_ios_sha: Option<String>,
    pub last_deployed_sha: Option<String>,
    pub pending_sha: Option<String>,
    pub behind_count: usize,
    pub recent_ios_commits: Vec<String>,
    pub cooldown_remaining_secs: i64,
    pub progress: IosDeployProgress,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IosDeployRequest {
    pub triggered_by: String,
    pub triggered_by_agent_id: Option<String>,
    pub channel: String,
    pub reason: String,
    pub force: bool,
}

#[derive(Debug, Clone)]
pub struct ValidatedIosDeploy {
    pub repo_dir: PathBuf,
    pub root_data_dir: PathBuf,
    pub device_id: String,
    pub target_ios_sha: String,
    pub commits_summary: Vec<String>,
}

static IOS_DEPLOY_PROGRESS: OnceLock<Mutex<IosDeployProgress>> = OnceLock::new();
static IOS_DEPLOY_BUS: OnceLock<broadcast::Sender<IosDeployRequest>> = OnceLock::new();

pub fn ios_deploy_bus() -> &'static broadcast::Sender<IosDeployRequest> {
    IOS_DEPLOY_BUS.get_or_init(|| {
        let (tx, _rx) = broadcast::channel(8);
        tx
    })
}

fn progress_lock() -> &'static Mutex<IosDeployProgress> {
    IOS_DEPLOY_PROGRESS.get_or_init(|| Mutex::new(IosDeployProgress::default()))
}

pub fn current_ios_progress() -> IosDeployProgress {
    progress_lock()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub fn is_ios_deploy_in_progress() -> bool {
    matches!(
        current_ios_progress().phase.as_str(),
        "checking" | "pulling" | "building" | "installing"
    )
}

pub fn set_ios_progress(
    phase: &str,
    progress_pct: u8,
    detail: impl Into<String>,
    triggered_by: Option<String>,
    target_sha: Option<String>,
) {
    if let Ok(mut g) = progress_lock().lock() {
        g.phase = phase.to_string();
        g.progress_pct = progress_pct;
        g.detail = detail.into();
        if triggered_by.is_some() {
            g.triggered_by = triggered_by;
        }
        if target_sha.is_some() {
            g.target_sha = target_sha;
        }
    }
}

fn state_path(root_data_dir: &Path) -> PathBuf {
    root_data_dir.join("ios_deploy_state.json")
}

pub fn load_ios_state(root_data_dir: &Path) -> IosPersistedState {
    std::fs::read_to_string(state_path(root_data_dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_ios_state(root_data_dir: &Path, st: &IosPersistedState) {
    let _ = std::fs::create_dir_all(root_data_dir);
    if let Ok(json) = serde_json::to_string_pretty(st) {
        let _ = std::fs::write(state_path(root_data_dir), json);
    }
}

pub fn ios_cooldown_remaining_secs(root_data_dir: &Path) -> i64 {
    let st = load_ios_state(root_data_dir);
    let Some(ts) = st.last_attempt_ts else {
        return 0;
    };
    let elapsed = Utc::now().timestamp() - ts;
    (AGENT_REBUILD_COOLDOWN_SECS - elapsed).max(0)
}

fn run_git_sync(repo_dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(repo_dir)
        .env("PATH", expanded_dev_path())
        .output()
        .map_err(|e| format!("git {} failed: {e}", args.join(" ")))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Returns true when any commit between `from_sha` and `to_sha` modified files under `ios/`.
pub fn ios_changed_between(repo_dir: &Path, from_sha: &str, to_sha: &str) -> bool {
    if from_sha.is_empty() || from_sha == "unknown" || from_sha == to_sha {
        return false;
    }
    let range = format!("{from_sha}..{to_sha}");
    run_git_sync(repo_dir, &["diff", "--name-only", &range, "--", "ios/"])
        .map(|out| !out.trim().is_empty())
        .unwrap_or(false)
}

/// Parse `xcrun devicectl list devices --json-output` into physical paired iOS/iPadOS devices.
pub fn parse_devicectl_devices_json(raw: &str) -> Vec<PairedIosDevice> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    let Some(list) = val
        .get("result")
        .and_then(|r| r.get("devices"))
        .and_then(|d| d.as_array())
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in list {
        let hw = item.get("hardwareProperties");
        let conn = item.get("connectionProperties");
        let props = item.get("deviceProperties");
        let reality = hw.and_then(|h| h.get("reality")).and_then(|v| v.as_str());
        let platform = hw.and_then(|h| h.get("platform")).and_then(|v| v.as_str());
        if reality != Some("physical") {
            continue;
        }
        if !matches!(platform, Some("iOS") | Some("iPadOS")) {
            continue;
        }
        let udid = hw
            .and_then(|h| h.get("udid"))
            .and_then(|v| v.as_str())
            .or_else(|| item.get("identifier").and_then(|v| v.as_str()))
            .unwrap_or("")
            .trim()
            .to_string();
        if udid.is_empty() {
            continue;
        }
        let model = hw
            .and_then(|h| h.get("marketingName"))
            .and_then(|v| v.as_str())
            .unwrap_or("iPhone")
            .to_string();
        let raw_name = props
            .and_then(|p| p.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        let name = if raw_name.is_empty() || raw_name.eq_ignore_ascii_case("null") {
            model.clone()
        } else {
            raw_name.to_string()
        };
        out.push(PairedIosDevice {
            udid,
            name,
            model,
            pairing_state: conn
                .and_then(|c| c.get("pairingState"))
                .and_then(|v| v.as_str())
                .unwrap_or("unknown")
                .to_string(),
            tunnel_state: conn
                .and_then(|c| c.get("tunnelState"))
                .and_then(|v| v.as_str())
                .unwrap_or("unknown")
                .to_string(),
            transport: conn
                .and_then(|c| c.get("transportType"))
                .and_then(|v| v.as_str())
                .unwrap_or("unknown")
                .to_string(),
        });
    }
    out
}

pub fn list_paired_ios_devices() -> Result<Vec<PairedIosDevice>, String> {
    if !cfg!(target_os = "macos") {
        return Ok(Vec::new());
    }
    let tmp = std::env::temp_dir().join(format!(
        "subcore-devicectl-{}-{}.json",
        std::process::id(),
        Utc::now().timestamp_millis()
    ));
    let out = std::process::Command::new("xcrun")
        .args(["devicectl", "list", "devices", "--json-output"])
        .arg(&tmp)
        .env("PATH", expanded_dev_path())
        .output()
        .map_err(|e| format!("xcrun devicectl failed to launch: {e}"))?;
    let raw = std::fs::read_to_string(&tmp).unwrap_or_default();
    let _ = std::fs::remove_file(&tmp);
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "xcrun devicectl returned an error (is Xcode installed?)".to_string()
        } else {
            stderr
        });
    }
    Ok(parse_devicectl_devices_json(&raw))
}

pub fn check_ios_deploy_status(config_path: &Path) -> IosDeployStatus {
    let cfg = crate::config::load_file_config(config_path);
    let root_data_dir = config_path
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(crate::config::default_data_dir);
    let device_id = cfg
        .ios_device_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let repo_dir = cfg
        .local_repo_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let persisted = load_ios_state(&root_data_dir);
    let cooldown_remaining_secs = ios_cooldown_remaining_secs(&root_data_dir);
    let progress = current_ios_progress();

    let Some(repo) = repo_dir else {
        return IosDeployStatus {
            configured: false,
            device_id,
            auto_deploy_on_rebuild: cfg.auto_deploy_ios_on_rebuild.unwrap_or(false),
            signing_configured: false,
            main_ios_sha: None,
            last_deployed_sha: persisted.last_deployed_sha,
            pending_sha: persisted.pending_sha,
            behind_count: 0,
            recent_ios_commits: Vec::new(),
            cooldown_remaining_secs,
            progress,
            error: None,
        };
    };

    let proj_exists = repo.join("ios/Subcore.xcodeproj").is_dir();
    let signing_configured = repo.join("ios/LocalSigning.xcconfig").is_file();
    let configured = device_id.is_some() && proj_exists;
    let target_ref = if run_git_sync(&repo, &["rev-parse", "--verify", "origin/main"]).is_ok() {
        "origin/main"
    } else {
        "HEAD"
    };
    let main_ios_sha =
        run_git_sync(&repo, &["log", "-1", "--format=%h", target_ref, "--", "ios/"]).ok();

    let mut behind_count = 0usize;
    let mut recent_ios_commits = Vec::new();
    if let (Some(deployed), Some(latest)) = (&persisted.last_deployed_sha, &main_ios_sha) {
        if deployed != latest {
            let range = format!("{deployed}..{target_ref}");
            if let Ok(cnt) = run_git_sync(&repo, &["rev-list", "--count", &range, "--", "ios/"]) {
                behind_count = cnt.trim().parse::<usize>().unwrap_or(0);
            } else {
                behind_count = 1;
            }
            if behind_count > 0 {
                if let Ok(log) =
                    run_git_sync(&repo, &["log", "--oneline", "-n", "5", &range, "--", "ios/"])
                {
                    recent_ios_commits = log
                        .lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .map(str::to_string)
                        .collect();
                }
            }
        }
    } else if persisted.pending_sha.is_some() {
        behind_count = 1;
    }

    IosDeployStatus {
        configured,
        device_id,
        auto_deploy_on_rebuild: cfg.auto_deploy_ios_on_rebuild.unwrap_or(false),
        signing_configured,
        main_ios_sha,
        last_deployed_sha: persisted.last_deployed_sha,
        pending_sha: persisted.pending_sha,
        behind_count,
        recent_ios_commits,
        cooldown_remaining_secs,
        progress,
        error: persisted.last_error,
    }
}

pub fn validate_ios_deploy_request(
    config_path: &Path,
    req: &IosDeployRequest,
) -> Result<ValidatedIosDeploy, String> {
    if !cfg!(target_os = "macos") {
        return Err("iOS deployment requires macOS with Xcode installed.".to_string());
    }
    if is_ios_deploy_in_progress() {
        return Err("An iOS build & deploy is already in progress.".to_string());
    }
    let cfg = crate::config::load_file_config(config_path);
    let root_data_dir = config_path
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(crate::config::default_data_dir);
    let repo_dir = cfg
        .local_repo_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| "Local dev repo path is not configured in Preferences.".to_string())?;
    let device_id = cfg
        .ios_device_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| {
            "No iOS device selected. Pick your paired iPhone under Preferences → Local Dev Build."
                .to_string()
        })?;
    if !repo_dir.join("ios/Subcore.xcodeproj").is_dir() {
        return Err(format!(
            "ios/Subcore.xcodeproj not found in {}",
            repo_dir.display()
        ));
    }
    if !repo_dir.join("ios/LocalSigning.xcconfig").is_file() {
        return Err(
            "Missing ios/LocalSigning.xcconfig — copy ios/LocalSigning.xcconfig.example and set your Apple DEVELOPMENT_TEAM."
                .to_string(),
        );
    }

    let is_agent = req.triggered_by_agent_id.is_some();
    if is_agent {
        if !cfg.allow_agent_rebuild.unwrap_or(false) {
            return Err(
                "Agent-triggered deploys are disabled in Preferences → Local Dev Build.".to_string(),
            );
        }
        let cd = ios_cooldown_remaining_secs(&root_data_dir);
        if cd > 0 {
            return Err(format!(
                "iOS deploy cooldown active ({cd}s remaining)."
            ));
        }
    }

    let branch = run_git_sync(&repo_dir, &["rev-parse", "--abbrev-ref", "HEAD"])
        .unwrap_or_else(|_| "unknown".to_string());
    if branch != "main" {
        return Err(format!(
            "Local repo must be on branch `main` (currently on `{branch}`)."
        ));
    }
    let clean = run_git_sync(&repo_dir, &["status", "--porcelain", "--untracked-files=no"])
        .map(|s| s.is_empty())
        .unwrap_or(false);
    if !clean {
        return Err("Local repo has uncommitted tracked changes — commit or stash before deploying iOS.".to_string());
    }

    let _ = run_git_sync(&repo_dir, &["fetch", "origin", "main", "--quiet"]);
    let status = check_ios_deploy_status(config_path);
    if is_agent && !req.force && status.behind_count == 0 && status.pending_sha.is_none() {
        return Err(format!(
            "iOS app is already up to date with merged main ({}).",
            status.main_ios_sha.as_deref().unwrap_or("current")
        ));
    }

    Ok(ValidatedIosDeploy {
        repo_dir,
        root_data_dir,
        device_id,
        target_ios_sha: status
            .main_ios_sha
            .unwrap_or_else(|| "main".to_string()),
        commits_summary: status.recent_ios_commits,
    })
}

async fn run_cmd_tail(
    program: &str,
    args: &[&str],
    cwd: Option<&Path>,
    label: &str,
) -> Result<String, String> {
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args).env("PATH", expanded_dev_path());
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let out = cmd
        .output()
        .await
        .map_err(|e| format!("{label} failed to launch ({program}): {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let err_lines: Vec<&str> = stderr
            .lines()
            .chain(stdout.lines())
            .filter(|l| {
                let low = l.to_ascii_lowercase();
                low.contains("error:") || low.contains("error ") || low.contains("failed")
            })
            .collect();
        let tail = if !err_lines.is_empty() {
            err_lines
                .into_iter()
                .rev()
                .take(4)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join(" | ")
        } else {
            stderr
                .lines()
                .chain(stdout.lines())
                .rev()
                .filter(|l| !l.trim().is_empty())
                .take(5)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join(" | ")
        };
        return Err(format!("{label} failed: {tail}"));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IosDeployOutcome {
    pub sha: String,
    pub lan_installed: bool,
    pub ota_page_url: Option<String>,
    pub ota_install_url: Option<String>,
}

/// Optional external `tailwind` CLI discovery for Tailscale HTTPS OTA fallback.
/// Returns `None` if the user has not installed Tailwind, preserving pure-Xcode LAN installs.
pub fn resolve_tailwind_bin() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    for dir in std::env::split_paths(&expanded_dev_path()) {
        candidates.push(dir.join("tailwind"));
    }
    if let Ok(home) = std::env::var("HOME") {
        candidates.push(PathBuf::from(home).join(".local/bin/tailwind"));
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Fast-forward pull `origin/main`, compile `ios/Subcore.xcodeproj` for the paired iPhone,
/// and install via `xcrun devicectl` (or hand the `.xcarchive` to `tailwind push` when installed
/// so away-from-home installs work over Tailscale HTTPS OTA).
pub async fn run_ios_build_and_install(
    validated: ValidatedIosDeploy,
    triggered_by: String,
) -> Result<IosDeployOutcome, String> {
    let repo = validated.repo_dir;
    let who = Some(triggered_by);

    let mut persisted = load_ios_state(&validated.root_data_dir);
    persisted.last_attempt_ts = Some(Utc::now().timestamp());
    save_ios_state(&validated.root_data_dir, &persisted);

    set_ios_progress(
        "pulling",
        10,
        "Pulling latest origin/main…",
        who.clone(),
        Some(validated.target_ios_sha.clone()),
    );
    run_cmd_tail("git", &["fetch", "origin", "main", "--quiet"], Some(&repo), "git fetch").await?;
    run_cmd_tail(
        "git",
        &["pull", "--ff-only", "origin", "main"],
        Some(&repo),
        "git pull --ff-only",
    )
    .await?;

    let ios_sha = run_cmd_tail(
        "git",
        &["log", "-1", "--format=%h", "HEAD", "--", "ios/"],
        Some(&repo),
        "git log ios",
    )
    .await
    .unwrap_or_else(|_| validated.target_ios_sha.clone());
    let ios_subject = run_cmd_tail(
        "git",
        &["log", "-1", "--format=%s", "HEAD", "--", "ios/"],
        Some(&repo),
        "git log ios subject",
    )
    .await
    .unwrap_or_else(|_| format!("iOS build {ios_sha}"));

    set_ios_progress(
        "building",
        35,
        format!("Building iOS app ({ios_sha})…"),
        who.clone(),
        Some(ios_sha.clone()),
    );

    let derived = std::env::temp_dir().join("subcore-ios-derived");
    let derived_s = derived.to_string_lossy().to_string();
    let proj_s = repo.join("ios/Subcore.xcodeproj").to_string_lossy().to_string();
    let xcconfig_s = repo.join("ios/Signing.xcconfig").to_string_lossy().to_string();

    // Optional Tailwind handoff: archive once and delegate both LAN devicectl + Tailscale OTA.
    if let Some(tailwind_bin) = resolve_tailwind_bin() {
        let archive_path = std::env::temp_dir().join("subcore-ios-archive.xcarchive");
        let _ = std::fs::remove_dir_all(&archive_path);
        let archive_s = archive_path.to_string_lossy().to_string();
        let mut xb_args = vec![
            "-project",
            &proj_s,
            "-scheme",
            "Subcore",
            "-configuration",
            "Release",
            "-destination",
            "generic/platform=iOS",
            "-derivedDataPath",
            &derived_s,
            "-archivePath",
            &archive_s,
            "-allowProvisioningUpdates",
        ];
        if repo.join("ios/Signing.xcconfig").is_file() {
            xb_args.extend(["-xcconfig", &xcconfig_s]);
        }
        xb_args.push("archive");

        if let Err(err) = run_cmd_tail("xcodebuild", &xb_args, Some(&repo), "xcodebuild archive").await {
            persisted.last_error = Some(err.clone());
            save_ios_state(&validated.root_data_dir, &persisted);
            set_ios_progress("error", 0, err.clone(), who, Some(ios_sha));
            return Err(err);
        }

        set_ios_progress(
            "installing",
            78,
            format!("Publishing {ios_sha} via Tailwind (LAN + Tailscale OTA)…"),
            who.clone(),
            Some(ios_sha.clone()),
        );

        let tw_bin_s = tailwind_bin.to_string_lossy().to_string();
        let tw_args = [
            "push",
            &archive_s,
            "-app",
            "subcore",
            "-name",
            "Subcore",
            "-commit",
            &ios_sha,
            "-branch",
            "main",
            "-notes",
            ios_subject.trim(),
            "-device",
            &validated.device_id,
            "-json",
        ];
        let push_res = run_cmd_tail(&tw_bin_s, &tw_args, Some(&repo), "tailwind push").await;
        let _ = std::fs::remove_dir_all(&archive_path);

        match push_res {
            Ok(raw) => {
                let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap_or_default();
                let lan_installed = parsed.get("lan_installed").and_then(|v| v.as_bool()).unwrap_or(false);
                let page_url = parsed.get("page_url").and_then(|v| v.as_str()).map(String::from);
                let install_url = parsed.get("install_url").and_then(|v| v.as_str()).map(String::from);
                persisted.last_deployed_sha = Some(ios_sha.clone());
                persisted.pending_sha = None;
                persisted.last_deployed_at = Some(Utc::now().to_rfc3339());
                persisted.last_error = None;
                save_ios_state(&validated.root_data_dir, &persisted);
                let detail = if lan_installed {
                    format!("Installed iOS {ios_sha} on iPhone (and published OTA).")
                } else if let Some(ref url) = page_url {
                    format!("Published iOS {ios_sha} over Tailscale OTA: {url}")
                } else {
                    format!("Published iOS {ios_sha} over Tailscale OTA.")
                };
                set_ios_progress("done", 100, detail, who, Some(ios_sha.clone()));
                return Ok(IosDeployOutcome {
                    sha: ios_sha,
                    lan_installed,
                    ota_page_url: page_url,
                    ota_install_url: install_url,
                });
            }
            Err(err) => {
                persisted.pending_sha = Some(ios_sha.clone());
                persisted.last_error = Some(err.clone());
                save_ios_state(&validated.root_data_dir, &persisted);
                set_ios_progress("error", 0, err.clone(), who, Some(ios_sha));
                return Err(err);
            }
        }
    }

    // Standard LAN-only path (no external Tailwind binary installed):
    // Build against generic/platform=iOS, wake CoreDevice tunnel, and install via devicectl.
    let mut xb_args = vec![
        "-project",
        &proj_s,
        "-scheme",
        "Subcore",
        "-configuration",
        "Release",
        "-destination",
        "generic/platform=iOS",
        "-derivedDataPath",
        &derived_s,
        "-allowProvisioningUpdates",
    ];
    if repo.join("ios/Signing.xcconfig").is_file() {
        xb_args.extend(["-xcconfig", &xcconfig_s]);
    }
    xb_args.push("build");

    if let Err(err) = run_cmd_tail("xcodebuild", &xb_args, Some(&repo), "xcodebuild").await {
        persisted.last_error = Some(err.clone());
        save_ios_state(&validated.root_data_dir, &persisted);
        set_ios_progress("error", 0, err.clone(), who, Some(ios_sha));
        return Err(err);
    }

    let app_bundle = derived.join("Build/Products/Release-iphoneos/Subcore.app");
    if !app_bundle.is_dir() {
        let err = "Built iOS Subcore.app bundle not found in DerivedData".to_string();
        persisted.last_error = Some(err.clone());
        save_ios_state(&validated.root_data_dir, &persisted);
        set_ios_progress("error", 0, err.clone(), who, Some(ios_sha));
        return Err(err);
    }

    set_ios_progress(
        "installing",
        78,
        format!("Installing {ios_sha} onto iPhone…"),
        who.clone(),
        Some(ios_sha.clone()),
    );

    // Wake sleeping wireless CoreDevice tunnel before invoking install.
    let _ = run_cmd_tail(
        "xcrun",
        &["devicectl", "list", "devices", "--timeout", "6"],
        None,
        "devicectl wake",
    )
    .await;

    let app_s = app_bundle.to_string_lossy().to_string();
    match run_cmd_tail(
        "xcrun",
        &[
            "devicectl",
            "device",
            "install",
            "app",
            "--device",
            &validated.device_id,
            &app_s,
        ],
        None,
        "devicectl install",
    )
    .await
    {
        Ok(_) => {
            persisted.last_deployed_sha = Some(ios_sha.clone());
            persisted.pending_sha = None;
            persisted.last_deployed_at = Some(Utc::now().to_rfc3339());
            persisted.last_error = None;
            save_ios_state(&validated.root_data_dir, &persisted);
            set_ios_progress(
                "done",
                100,
                format!("Installed iOS {ios_sha} on iPhone."),
                who,
                Some(ios_sha.clone()),
            );
            Ok(IosDeployOutcome {
                sha: ios_sha,
                lan_installed: true,
                ota_page_url: None,
                ota_install_url: None,
            })
        }
        Err(err) => {
            let low = err.to_ascii_lowercase();
            let friendly = if low.contains("locked")
                || low.contains("passcode")
                || low.contains("unavailable")
                || low.contains("timed out")
                || low.contains("could not connect")
                || low.contains("4016")
                || low.contains("assertion requirements")
            {
                format!(
                    "Built iOS {ios_sha}, but iPhone is locked or unreachable — unlock on Wi-Fi (or connect USB) and click Deploy iOS."
                )
            } else {
                err
            };
            persisted.pending_sha = Some(ios_sha.clone());
            persisted.last_error = Some(friendly.clone());
            save_ios_state(&validated.root_data_dir, &persisted);
            set_ios_progress("error", 0, friendly.clone(), who, Some(ios_sha));
            Err(friendly)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_devicectl_json_and_filters_simulators() {
        let sample = r#"{
          "result": {
            "devices": [
              {
                "identifier": "SIM-1",
                "deviceProperties": { "name": "Sim iPhone" },
                "hardwareProperties": { "udid": "SIM-1", "marketingName": "iPhone 17", "platform": "iOS", "reality": "simulated" },
                "connectionProperties": { "pairingState": "paired", "tunnelState": "disconnected", "transportType": "localNetwork" }
              },
              {
                "identifier": "DEV-UUID",
                "deviceProperties": { "name": "null" },
                "hardwareProperties": { "udid": "00001234-ABCD", "marketingName": "iPhone 18 Pro", "platform": "iOS", "reality": "physical" },
                "connectionProperties": { "pairingState": "paired", "tunnelState": "connected", "transportType": "localNetwork" }
              }
            ]
          }
        }"#;
        let devices = parse_devicectl_devices_json(sample);
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].udid, "00001234-ABCD");
        assert_eq!(devices[0].name, "iPhone 18 Pro");
        assert_eq!(devices[0].transport, "localNetwork");
    }

    #[test]
    fn unconfigured_ios_deploy_returns_clean_error() {
        let dir = std::env::temp_dir().join(format!(
            "subcore-ios-deploy-test-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("subcore.config.json");
        std::fs::write(&cfg_path, "{}").unwrap();

        let st = check_ios_deploy_status(&cfg_path);
        assert!(!st.configured);
        assert!(!st.auto_deploy_on_rebuild);

        let err = validate_ios_deploy_request(
            &cfg_path,
            &IosDeployRequest {
                triggered_by: "Tester".into(),
                triggered_by_agent_id: Some("primary".into()),
                channel: "backchannel".into(),
                reason: "test".into(),
                force: false,
            },
        )
        .unwrap_err();
        assert!(err.contains("not configured"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
