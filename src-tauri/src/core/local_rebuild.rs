use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

/// Short Git SHA baked into the running binary at compile time by `src-tauri/build.rs`.
pub const RUNNING_GIT_SHA: &str = env!("SUBCORE_GIT_SHA");

/// Cooldown enforced on agent-triggered rebuilds so agents can never enter a restart loop.
pub const AGENT_REBUILD_COOLDOWN_SECS: i64 = 180;

const FETCH_THROTTLE_SECS: u64 = 60;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalBuildProgress {
    pub phase: String,
    pub progress_pct: u8,
    pub detail: String,
    pub triggered_by: Option<String>,
    pub target_sha: Option<String>,
}

impl Default for LocalBuildProgress {
    fn default() -> Self {
        Self {
            phase: "idle".to_string(),
            progress_pct: 0,
            detail: String::new(),
            triggered_by: None,
            target_sha: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalBuildStatus {
    pub configured: bool,
    pub local_repo_path: Option<String>,
    pub codesign_identity: Option<String>,
    pub allow_agent_rebuild: bool,
    pub running_sha: String,
    pub main_sha: Option<String>,
    pub current_branch: Option<String>,
    pub working_tree_clean: bool,
    pub behind_count: usize,
    pub recent_commits: Vec<String>,
    pub app_bundle_writable: bool,
    pub cooldown_remaining_secs: i64,
    pub progress: LocalBuildProgress,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RebuildRequest {
    pub triggered_by: String,
    pub triggered_by_agent_id: Option<String>,
    pub channel: String,
    pub reason: String,
    pub force: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InterruptedStudio {
    pub agent_id: String,
    pub agent_name: String,
    pub title: String,
    pub goal: String,
    pub step: usize,
    pub max_steps: usize,
    pub last_note: Option<String>,
    #[serde(default)]
    pub origin: Option<crate::core::studio_origin::StudioOrigin>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestartHandoff {
    pub triggered_by: String,
    pub triggered_by_agent_id: Option<String>,
    pub channel: String,
    pub reason: String,
    pub from_sha: String,
    pub target_sha: String,
    pub commits_summary: Vec<String>,
    pub interrupted_studios: Vec<InterruptedStudio>,
    #[serde(default)]
    pub ios_changed: bool,
    pub initiated_at: String,
}

#[derive(Debug, Clone)]
pub struct ValidatedRebuild {
    pub repo_dir: PathBuf,
    pub running_bundle: PathBuf,
    pub codesign_identity: Option<String>,
    pub target_sha: String,
    pub commits_summary: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct StagedRebuild {
    pub running_bundle: PathBuf,
    pub staged_app: PathBuf,
    pub stage_dir: PathBuf,
    pub target_sha: String,
    pub commits_summary: Vec<String>,
    pub ios_changed: bool,
}

static LOCAL_BUILD_PROGRESS: OnceLock<Mutex<LocalBuildProgress>> = OnceLock::new();
static LAST_FETCH_INSTANT: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
static REBUILD_BUS: OnceLock<broadcast::Sender<RebuildRequest>> = OnceLock::new();

pub fn rebuild_bus() -> &'static broadcast::Sender<RebuildRequest> {
    REBUILD_BUS.get_or_init(|| {
        let (tx, _rx) = broadcast::channel(8);
        tx
    })
}

fn progress_lock() -> &'static Mutex<LocalBuildProgress> {
    LOCAL_BUILD_PROGRESS.get_or_init(|| Mutex::new(LocalBuildProgress::default()))
}

pub fn current_progress() -> LocalBuildProgress {
    progress_lock()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub fn is_rebuild_in_progress() -> bool {
    matches!(
        current_progress().phase.as_str(),
        "checking" | "pulling" | "testing" | "building" | "signing" | "restarting"
    )
}

pub fn set_progress(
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

/// Construct a developer-friendly PATH that works even when Subcore.app is launched from
/// Finder / LaunchServices (where `~/.cargo/bin` and `/opt/homebrew/bin` are absent).
pub fn expanded_dev_path() -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            parts.push(format!("{home}/.cargo/bin"));
        }
    }
    for p in [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/usr/bin",
        "/bin",
        "/usr/sbin",
        "/sbin",
    ] {
        parts.push(p.to_string());
    }
    if let Ok(existing) = std::env::var("PATH") {
        for seg in existing.split(':') {
            let trimmed = seg.trim();
            if !trimmed.is_empty() && !parts.iter().any(|p| p == trimmed) {
                parts.push(trimmed.to_string());
            }
        }
    }
    parts.join(":")
}

pub fn detect_running_app_bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    for anc in exe.ancestors() {
        if anc.extension().and_then(|e| e.to_str()) == Some("app") && anc.is_dir() {
            return Some(anc.to_path_buf());
        }
    }
    None
}

pub fn is_app_bundle_writable(bundle: &Path) -> bool {
    let Some(parent) = bundle.parent() else {
        return false;
    };
    let probe = parent.join(format!(".subcore-write-probe-{}", std::process::id()));
    match std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn handoff_path(root_data_dir: &Path) -> PathBuf {
    root_data_dir.join("restart_handoff.json")
}

fn last_rebuild_ts_path(root_data_dir: &Path) -> PathBuf {
    root_data_dir.join("last_rebuild_ts.txt")
}

pub fn agent_cooldown_remaining_secs(root_data_dir: &Path) -> i64 {
    let Ok(raw) = std::fs::read_to_string(last_rebuild_ts_path(root_data_dir)) else {
        return 0;
    };
    let Ok(ts) = raw.trim().parse::<i64>() else {
        return 0;
    };
    let elapsed = Utc::now().timestamp() - ts;
    (AGENT_REBUILD_COOLDOWN_SECS - elapsed).max(0)
}

pub fn record_rebuild_completed_timestamp(root_data_dir: &Path) {
    let _ = std::fs::create_dir_all(root_data_dir);
    let _ = std::fs::write(
        last_rebuild_ts_path(root_data_dir),
        Utc::now().timestamp().to_string(),
    );
}

pub fn write_restart_handoff(root_data_dir: &Path, handoff: &RestartHandoff) -> Result<(), String> {
    std::fs::create_dir_all(root_data_dir)
        .map_err(|e| format!("Failed to create data dir for handoff: {e}"))?;
    let path = handoff_path(root_data_dir);
    let tmp = root_data_dir.join(format!(".restart_handoff.{}.tmp", std::process::id()));
    let json = serde_json::to_string_pretty(handoff)
        .map_err(|e| format!("Failed to serialize restart handoff: {e}"))?;
    std::fs::write(&tmp, json).map_err(|e| format!("Failed to write temp handoff: {e}"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("Failed to commit restart handoff: {e}"))?;
    record_rebuild_completed_timestamp(root_data_dir);
    Ok(())
}

/// Atomically consume a pending restart handoff on startup so recovery runs at most once.
pub fn take_restart_handoff(root_data_dir: &Path) -> Option<RestartHandoff> {
    let path = handoff_path(root_data_dir);
    let raw = std::fs::read_to_string(&path).ok()?;
    let _ = std::fs::remove_file(&path);
    record_rebuild_completed_timestamp(root_data_dir);
    serde_json::from_str(&raw).ok()
}

pub(crate) fn run_git_sync(repo_dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = std::process::Command::new("git");
    cmd.args(args).current_dir(repo_dir).env("PATH", expanded_dev_path());
    for var in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES"] {
        cmd.env_remove(var);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("git {} failed to launch: {e}", args.join(" ")))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("git {} exited with {}", args.join(" "), out.status)
        } else {
            stderr
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn should_fetch_now(force: bool) -> bool {
    if force {
        return true;
    }
    let lock = LAST_FETCH_INSTANT.get_or_init(|| Mutex::new(None));
    if let Ok(g) = lock.lock() {
        if let Some(prev) = *g {
            return prev.elapsed() >= Duration::from_secs(FETCH_THROTTLE_SECS);
        }
    }
    true
}

fn mark_fetched_now() {
    let lock = LAST_FETCH_INSTANT.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = lock.lock() {
        *g = Some(Instant::now());
    }
}

/// Inspect the configured local git checkout vs the running binary's compile-time Git SHA.
/// Performs a throttled `git fetch origin main --quiet` (~0W idle) so merged PRs surface cleanly.
pub fn check_local_build_status(config_path: &Path, force_fetch: bool) -> LocalBuildStatus {
    let cfg = crate::config::load_file_config(config_path);
    let root_data_dir = config_path
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(crate::config::default_data_dir);
    let repo_str = cfg
        .local_repo_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let codesign_identity = cfg
        .codesign_identity
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let allow_agent_rebuild = cfg.allow_agent_rebuild.unwrap_or(false);
    let app_bundle_writable =
        detect_running_app_bundle().is_some_and(|b| is_app_bundle_writable(&b));
    let cooldown_remaining_secs = agent_cooldown_remaining_secs(&root_data_dir);
    let progress = current_progress();

    let Some(repo_path_str) = repo_str.clone() else {
        return LocalBuildStatus {
            configured: false,
            local_repo_path: None,
            codesign_identity,
            allow_agent_rebuild,
            running_sha: RUNNING_GIT_SHA.to_string(),
            main_sha: None,
            current_branch: None,
            working_tree_clean: false,
            behind_count: 0,
            recent_commits: Vec::new(),
            app_bundle_writable,
            cooldown_remaining_secs,
            progress,
            error: None,
        };
    };

    let repo_dir = PathBuf::from(&repo_path_str);
    if !repo_dir.is_dir() || !repo_dir.join("src-tauri/Cargo.toml").is_file() {
        return LocalBuildStatus {
            configured: true,
            local_repo_path: repo_str,
            codesign_identity,
            allow_agent_rebuild,
            running_sha: RUNNING_GIT_SHA.to_string(),
            main_sha: None,
            current_branch: None,
            working_tree_clean: false,
            behind_count: 0,
            recent_commits: Vec::new(),
            app_bundle_writable,
            cooldown_remaining_secs,
            progress,
            error: Some(format!(
                "Not a Subcore checkout (missing src-tauri/Cargo.toml): {}",
                repo_dir.display()
            )),
        };
    }

    let mut fetch_err: Option<String> = None;
    if should_fetch_now(force_fetch) {
        match run_git_sync(&repo_dir, &["fetch", "origin", "main", "--quiet"]) {
            Ok(_) => mark_fetched_now(),
            Err(e) => fetch_err = Some(e),
        }
    }

    let current_branch = run_git_sync(&repo_dir, &["rev-parse", "--abbrev-ref", "HEAD"]).ok();
    let working_tree_clean = run_git_sync(&repo_dir, &["status", "--porcelain", "--untracked-files=no"])
        .map(|s| s.is_empty())
        .unwrap_or(false);

    let target_ref = if run_git_sync(&repo_dir, &["rev-parse", "--verify", "origin/main"]).is_ok() {
        "origin/main"
    } else {
        "HEAD"
    };
    let main_sha = run_git_sync(&repo_dir, &["rev-parse", "--short", target_ref]).ok();

    let mut behind_count = 0usize;
    let mut recent_commits = Vec::new();
    if RUNNING_GIT_SHA != "unknown" {
        let range = format!("{RUNNING_GIT_SHA}..{target_ref}");
        if let Ok(cnt_str) = run_git_sync(&repo_dir, &["rev-list", "--count", &range]) {
            behind_count = cnt_str.trim().parse::<usize>().unwrap_or(0);
        } else if main_sha.as_deref().is_some_and(|m| m != RUNNING_GIT_SHA) {
            behind_count = 1;
        }
        if behind_count > 0 {
            if let Ok(log) = run_git_sync(&repo_dir, &["log", "--oneline", "-n", "5", &range]) {
                recent_commits = log
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(str::to_string)
                    .collect();
            }
        }
    }

    LocalBuildStatus {
        configured: true,
        local_repo_path: repo_str,
        codesign_identity,
        allow_agent_rebuild,
        running_sha: RUNNING_GIT_SHA.to_string(),
        main_sha,
        current_branch,
        working_tree_clean,
        behind_count,
        recent_commits,
        app_bundle_writable,
        cooldown_remaining_secs,
        progress,
        error: fetch_err,
    }
}

/// Strictly validate whether a rebuild request is safe to start right now.
pub fn validate_rebuild_request(
    config_path: &Path,
    req: &RebuildRequest,
) -> Result<ValidatedRebuild, String> {
    if is_rebuild_in_progress() {
        return Err("A local rebuild is already in progress.".to_string());
    }
    let status = check_local_build_status(config_path, true);
    if !status.configured {
        return Err("Local dev repo path is not configured in Preferences.".to_string());
    }
    if let Some(err) = status.error {
        return Err(err);
    }
    let is_agent = req.triggered_by_agent_id.is_some();
    if is_agent {
        if !status.allow_agent_rebuild {
            return Err(
                "Agent-triggered rebuilds are disabled. Enable 'Allow agents to trigger rebuild from merged main' in Preferences."
                    .to_string(),
            );
        }
        if !req.force && status.cooldown_remaining_secs > 0 {
            return Err(format!(
                "Rebuild cooldown active ({}s remaining) to prevent restart loops.",
                status.cooldown_remaining_secs
            ));
        }
        if !req.force && status.behind_count == 0 {
            return Err(format!(
                "Running build ({}) is already up to date with origin/main — nothing new to rebuild.",
                status.running_sha
            ));
        }
    }
    let Some(running_bundle) = detect_running_app_bundle() else {
        return Err("Pull, Rebuild & Relaunch requires running from Subcore.app.".to_string());
    };
    if !is_app_bundle_writable(&running_bundle) {
        return Err(format!(
            "{} is not writable by the current user.",
            running_bundle.display()
        ));
    }
    if status.current_branch.as_deref() != Some("main") {
        return Err(format!(
            "Local repo must be on branch `main` (currently on `{}`).",
            status.current_branch.as_deref().unwrap_or("unknown")
        ));
    }
    if !status.working_tree_clean {
        return Err(
            "Local repo has uncommitted tracked changes — commit or stash them before rebuilding."
                .to_string(),
        );
    }
    if !req.force && status.behind_count == 0 {
        return Err(format!(
            "Already running latest main ({}).",
            status.running_sha
        ));
    }

    let repo_dir = PathBuf::from(status.local_repo_path.unwrap_or_default());
    let target_sha = status
        .main_sha
        .unwrap_or_else(|| RUNNING_GIT_SHA.to_string());
    Ok(ValidatedRebuild {
        repo_dir,
        running_bundle,
        codesign_identity: status.codesign_identity,
        target_sha,
        commits_summary: status.recent_commits,
    })
}

pub(crate) async fn run_cmd_checked(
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
        let chosen: Vec<&str> = if !err_lines.is_empty() {
            err_lines.into_iter().rev().take(4).collect()
        } else {
            stderr
                .lines()
                .chain(stdout.lines())
                .rev()
                .filter(|l| !l.trim().is_empty())
                .take(5)
                .collect()
        };
        let tail = chosen.into_iter().rev().collect::<Vec<_>>().join(" | ");
        return Err(format!("{label} failed: {tail}"));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Merge every top-level key from `overlay_plist` (e.g. `src-tauri/Info.plist`) into
/// `bundle_plist` (`Subcore.app/Contents/Info.plist`), adding missing keys and updating
/// existing ones while preserving unrelated bundle metadata (`CFBundle*`, etc.).
pub(crate) async fn sync_bundle_info_plist(
    overlay_plist: &Path,
    bundle_plist: &Path,
) -> Result<(), String> {
    if !overlay_plist.is_file() || !bundle_plist.is_file() {
        return Ok(());
    }
    let overlay_s = overlay_plist.to_string_lossy().to_string();
    let bundle_s = bundle_plist.to_string_lossy().to_string();
    let json_raw = run_cmd_checked(
        "plutil",
        &["-convert", "json", "-o", "-", &overlay_s],
        None,
        "Read overlay Info.plist",
    )
    .await?;
    let map: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&json_raw)
        .map_err(|e| format!("Failed parsing overlay Info.plist JSON: {e}"))?;
    for (key, value) in map {
        let val_json = serde_json::to_string(&value)
            .map_err(|e| format!("Failed serializing Info.plist key {key}: {e}"))?;
        run_cmd_checked(
            "plutil",
            &["-replace", &key, "-json", &val_json, &bundle_s],
            None,
            &format!("Sync Info.plist key {key}"),
        )
        .await?;
    }
    Ok(())
}

fn read_cargo_pkg_version(repo_dir: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(repo_dir.join("src-tauri/Cargo.toml")).ok()?;
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("version") {
            let rest = rest.trim_start();
            if let Some(val) = rest.strip_prefix('=') {
                let ver = val.trim().trim_matches('"').trim_matches('\'');
                if !ver.is_empty() && ver.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                    return Some(ver.to_string());
                }
            }
        }
    }
    None
}

/// Pull fast-forward from `origin/main`, run unit tests, compile release binary, stage an APFS
/// copy of `Subcore.app` with the new binary + `web/`, codesign it, and verify the signature.
/// Leaves the running `.app` completely untouched until every check succeeds!
pub async fn build_and_stage_local_app(
    validated: ValidatedRebuild,
    triggered_by: String,
) -> Result<StagedRebuild, String> {
    let repo = validated.repo_dir;
    let target_sha = Some(validated.target_sha.clone());
    let who = Some(triggered_by);

    set_progress(
        "pulling",
        8,
        "Pulling latest origin/main (fast-forward)…",
        who.clone(),
        target_sha.clone(),
    );
    run_cmd_checked("git", &["fetch", "origin", "main", "--quiet"], Some(&repo), "git fetch").await?;
    run_cmd_checked(
        "git",
        &["pull", "--ff-only", "origin", "main"],
        Some(&repo),
        "git pull --ff-only",
    )
    .await?;

    let pulled_sha = run_cmd_checked("git", &["rev-parse", "--short", "HEAD"], Some(&repo), "git rev-parse")
        .await
        .unwrap_or_else(|_| validated.target_sha.clone());
    let ios_changed = crate::core::ios_deploy::ios_changed_between(&repo, RUNNING_GIT_SHA, &pulled_sha);

    set_progress(
        "testing",
        24,
        format!("Running Rust test suite on {pulled_sha}…"),
        who.clone(),
        Some(pulled_sha.clone()),
    );
    run_cmd_checked(
        "cargo",
        &[
            "test",
            "--lib",
            "--manifest-path",
            "src-tauri/Cargo.toml",
            "--",
            "--test-threads=1",
        ],
        Some(&repo),
        "cargo test",
    )
    .await?;

    set_progress(
        "building",
        52,
        format!("Building release binary ({pulled_sha})…"),
        who.clone(),
        Some(pulled_sha.clone()),
    );
    run_cmd_checked(
        "cargo",
        &["build", "--release", "--manifest-path", "src-tauri/Cargo.toml"],
        Some(&repo),
        "cargo build --release",
    )
    .await?;

    let built_bin = {
        let ws_bin = repo.join("target/release/subcore");
        let pkg_bin = repo.join("src-tauri/target/release/subcore");
        if ws_bin.is_file() {
            ws_bin
        } else if pkg_bin.is_file() {
            pkg_bin
        } else {
            return Err("Release binary not found after cargo build".to_string());
        }
    };

    set_progress(
        "signing",
        82,
        "Staging & signing Subcore.app…",
        who.clone(),
        Some(pulled_sha.clone()),
    );
    let stage_dir = std::env::temp_dir().join(format!(
        "subcore-local-build-{}-{}",
        std::process::id(),
        Utc::now().timestamp()
    ));
    std::fs::create_dir_all(&stage_dir)
        .map_err(|e| format!("Failed to create staging dir: {e}"))?;
    let staged_app = stage_dir.join("Subcore.app");

    let bundle_str = validated.running_bundle.to_string_lossy().to_string();
    let staged_str = staged_app.to_string_lossy().to_string();
    run_cmd_checked("ditto", &[&bundle_str, &staged_str], None, "Stage Subcore.app").await?;

    let staged_bin = staged_app.join("Contents/MacOS/subcore");
    std::fs::copy(&built_bin, &staged_bin)
        .map_err(|e| format!("Failed copying release binary into bundle: {e}"))?;

    let web_src = repo.join("web");
    let web_dst = staged_app.join("Contents/Resources/_up_/web");
    if web_src.is_dir() {
        std::fs::create_dir_all(&web_dst)
            .map_err(|e| format!("Failed creating bundled web dir: {e}"))?;
        let src_arg = format!("{}/", web_src.display());
        let dst_arg = format!("{}/", web_dst.display());
        run_cmd_checked("rsync", &["-a", "--delete", &src_arg, &dst_arg], None, "Sync web assets").await?;
    }

    let staged_plist = staged_app.join("Contents/Info.plist");
    sync_bundle_info_plist(&repo.join("src-tauri/Info.plist"), &staged_plist).await?;

    if let Some(new_ver) = read_cargo_pkg_version(&repo) {
        if staged_plist.is_file() {
            let plist_s = staged_plist.to_string_lossy().to_string();
            let _ = run_cmd_checked(
                "/usr/libexec/PlistBuddy",
                &["-c", &format!("Set :CFBundleShortVersionString {new_ver}"), &plist_s],
                None,
                "Update Info.plist short version",
            )
            .await;
            let _ = run_cmd_checked(
                "/usr/libexec/PlistBuddy",
                &["-c", &format!("Set :CFBundleVersion {new_ver}"), &plist_s],
                None,
                "Update Info.plist bundle version",
            )
            .await;
        }
    }

    let entitlements = repo.join("src-tauri/Entitlements.plist");
    let ent_str = entitlements.to_string_lossy().to_string();
    let bin_str = staged_bin.to_string_lossy().to_string();

    if let Some(identity) = validated.codesign_identity.as_deref() {
        let mut bin_args = vec!["--force", "--options", "runtime", "--timestamp"];
        let mut app_args = vec!["--force", "--options", "runtime", "--timestamp"];
        if entitlements.is_file() {
            bin_args.extend(["--entitlements", &ent_str]);
            app_args.extend(["--entitlements", &ent_str]);
        }
        bin_args.extend(["--sign", identity, &bin_str]);
        app_args.extend(["--sign", identity, &staged_str]);
        run_cmd_checked("codesign", &bin_args, None, "Codesign binary").await?;
        run_cmd_checked("codesign", &app_args, None, "Codesign app bundle").await?;
    } else {
        // Open-source fallback: ad-hoc sign when no Developer ID identity is configured
        let mut bin_args = vec!["--force"];
        let mut app_args = vec!["--force"];
        if entitlements.is_file() {
            bin_args.extend(["--entitlements", &ent_str]);
            app_args.extend(["--entitlements", &ent_str]);
        }
        bin_args.extend(["--sign", "-", &bin_str]);
        app_args.extend(["--sign", "-", &staged_str]);
        run_cmd_checked("codesign", &bin_args, None, "Ad-hoc sign binary").await?;
        run_cmd_checked("codesign", &app_args, None, "Ad-hoc sign app bundle").await?;
    }

    run_cmd_checked(
        "codesign",
        &["--verify", "--deep", "--strict", &staged_str],
        None,
        "Verify signature",
    )
    .await?;

    Ok(StagedRebuild {
        running_bundle: validated.running_bundle,
        staged_app,
        stage_dir,
        target_sha: pulled_sha,
        commits_summary: validated.commits_summary,
        ios_changed,
    })
}

/// Atomically swap the running `.app` bundle with the verified staged build and relaunch.
/// Mirrors the proven atomic rollback swap from `config_api.rs`.
pub fn spawn_atomic_swap_and_exit(staged: &StagedRebuild) -> Result<(), String> {
    let parent_dir = staged
        .running_bundle
        .parent()
        .ok_or_else(|| "Invalid app bundle parent directory".to_string())?;
    let backup_bundle = parent_dir.join(format!(".Subcore.app.prev-{}", std::process::id()));
    let old_pid = std::process::id();

    let swap_script = r#"
trap '' HUP
OLD_PID="$1"
TARGET="$2"
NEW_APP="$3"
BACKUP="$4"
STAGE="$5"
for _ in $(seq 1 60); do
  kill -0 "$OLD_PID" 2>/dev/null || break
  sleep 0.2
done
rm -rf "$BACKUP"
if mv "$TARGET" "$BACKUP"; then
  if mv "$NEW_APP" "$TARGET"; then
    rm -rf "$BACKUP" "$STAGE"
  else
    mv "$BACKUP" "$TARGET"
    rm -rf "$STAGE"
    exit 1
  fi
else
  rm -rf "$STAGE"
  exit 1
fi
sleep 0.4
open -a "$TARGET"
"#;

    let mut cmd = std::process::Command::new("/bin/sh");
    cmd.arg("-c")
        .arg(swap_script)
        .arg("subcore-local-rebuilder")
        .arg(old_pid.to_string())
        .arg(&staged.running_bundle)
        .arg(&staged.staged_app)
        .arg(&backup_bundle)
        .arg(&staged.stage_dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    cmd.spawn()
        .map_err(|e| format!("Failed launching swap helper: {e}"))?;

    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unconfigured_repo_reports_cleanly_and_blocks_agent_rebuild() {
        let dir = std::env::temp_dir().join(format!(
            "subcore-local-rebuild-test-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("subcore.config.json");
        std::fs::write(&cfg_path, "{}").unwrap();

        let st = check_local_build_status(&cfg_path, false);
        assert!(!st.configured);
        assert!(!st.allow_agent_rebuild);
        assert_eq!(st.behind_count, 0);

        let err = validate_rebuild_request(
            &cfg_path,
            &RebuildRequest {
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

    #[test]
    fn restart_handoff_round_trip_is_consumed_once_and_sets_cooldown() {
        let dir = std::env::temp_dir().join(format!(
            "subcore-handoff-test-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let h = RestartHandoff {
            triggered_by: "Mote".into(),
            triggered_by_agent_id: Some("primary".into()),
            channel: "backchannel".into(),
            reason: "Merged PR #12".into(),
            from_sha: "aaaa111".into(),
            target_sha: "bbbb222".into(),
            commits_summary: vec!["bbbb222 fix thing".into()],
            interrupted_studios: vec![InterruptedStudio {
                agent_id: "primary".into(),
                agent_name: "Alpha".into(),
                title: "UI polish".into(),
                goal: "Tighten spacing".into(),
                step: 2,
                max_steps: 6,
                last_note: Some("testing layout".into()),
                origin: Some(crate::core::studio_origin::StudioOrigin::backchannel(
                    "design-critique",
                )),
            }],
            ios_changed: false,
            initiated_at: Utc::now().to_rfc3339(),
        };
        write_restart_handoff(&dir, &h).unwrap();
        let loaded = take_restart_handoff(&dir).expect("handoff should exist");
        assert_eq!(loaded.target_sha, "bbbb222");
        assert_eq!(loaded.interrupted_studios.len(), 1);
        assert_eq!(
            loaded.interrupted_studios[0].origin,
            Some(crate::core::studio_origin::StudioOrigin::backchannel(
                "design-critique"
            ))
        );
        assert!(take_restart_handoff(&dir).is_none(), "handoff must be single-use");
        assert!(agent_cooldown_remaining_secs(&dir) > 0, "cooldown must activate");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn active_cooldown_blocks_agent_rebuild_but_human_force_bypasses_cooldown() {
        let dir = std::env::temp_dir().join(format!(
            "subcore-cooldown-bypass-test-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let bare = dir.join("origin.git");
        let repo = dir.join("repo");
        std::fs::create_dir_all(repo.join("src-tauri")).unwrap();
        std::fs::write(repo.join("src-tauri/Cargo.toml"), "[package]\nname=\"t\"\n").unwrap();
        assert!(run_git_sync(&dir, &["init", "--bare", bare.to_str().unwrap()]).is_ok());
        assert!(run_git_sync(&repo, &["init", "-b", "main"]).is_ok());
        assert!(run_git_sync(&repo, &["config", "user.email", "test@example.com"]).is_ok());
        assert!(run_git_sync(&repo, &["config", "user.name", "Test"]).is_ok());
        assert!(run_git_sync(&repo, &["add", "."]).is_ok());
        assert!(run_git_sync(&repo, &["commit", "-m", "init"]).is_ok());
        assert!(run_git_sync(&repo, &["remote", "add", "origin", bare.to_str().unwrap()]).is_ok());
        assert!(run_git_sync(&repo, &["push", "-u", "origin", "main"]).is_ok());

        let cfg_path = dir.join("subcore.config.json");
        let cfg = serde_json::json!({
            "local_repo_path": repo.to_string_lossy(),
            "allow_agent_rebuild": true,
        });
        std::fs::write(&cfg_path, cfg.to_string()).unwrap();
        record_rebuild_completed_timestamp(&dir);
        assert!(agent_cooldown_remaining_secs(&dir) > 0);

        let agent_err = validate_rebuild_request(
            &cfg_path,
            &RebuildRequest {
                triggered_by: "Agent".into(),
                triggered_by_agent_id: Some("primary".into()),
                channel: "backchannel".into(),
                reason: "Merged PR".into(),
                force: false,
            },
        )
        .unwrap_err();
        assert!(
            agent_err.contains("Rebuild cooldown active"),
            "expected cooldown rejection for agent, got: {agent_err}"
        );

        let forced_err = validate_rebuild_request(
            &cfg_path,
            &RebuildRequest {
                triggered_by: "Agent".into(),
                triggered_by_agent_id: Some("primary".into()),
                channel: "backchannel".into(),
                reason: "Forced rebuild (cooldown bypassed)".into(),
                force: true,
            },
        )
        .unwrap_err();
        assert!(
            !forced_err.contains("cooldown") && forced_err.contains("Subcore.app"),
            "force=true must bypass cooldown check, got: {forced_err}"
        );

        let human_err = validate_rebuild_request(
            &cfg_path,
            &RebuildRequest {
                triggered_by: "human".into(),
                triggered_by_agent_id: None,
                channel: "ui".into(),
                reason: "Human force-rebuild (cooldown bypassed)".into(),
                force: true,
            },
        )
        .unwrap_err();
        assert!(
            !human_err.contains("cooldown"),
            "human force-rebuild must bypass cooldown, got: {human_err}"
        );
        assert!(
            human_err.contains("Subcore.app"),
            "expected unit test to proceed past cooldown to .app bundle check, got: {human_err}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn sync_bundle_info_plist_adds_updates_and_preserves_keys() {
        let dir = std::env::temp_dir().join(format!(
            "subcore-plist-sync-test-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let bundle_plist = dir.join("BundleInfo.plist");
        let overlay_plist = dir.join("OverlayInfo.plist");

        std::fs::write(
            &bundle_plist,
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>com.subcore.desktop</string>
  <key>NSMicrophoneUsageDescription</key><string>Old mic copy</string>
</dict></plist>"#,
        )
        .unwrap();
        std::fs::write(
            &overlay_plist,
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>NSMicrophoneUsageDescription</key><string>Updated mic copy</string>
  <key>NSSpeechRecognitionUsageDescription</key><string>On-device speech copy</string>
</dict></plist>"#,
        )
        .unwrap();

        sync_bundle_info_plist(&overlay_plist, &bundle_plist)
            .await
            .expect("plist sync should succeed");

        let merged_json = run_cmd_checked(
            "plutil",
            &["-convert", "json", "-o", "-", &bundle_plist.to_string_lossy()],
            None,
            "Read merged plist",
        )
        .await
        .unwrap();
        let v: serde_json::Value = serde_json::from_str(&merged_json).unwrap();
        assert_eq!(v["CFBundleIdentifier"], "com.subcore.desktop");
        assert_eq!(v["NSMicrophoneUsageDescription"], "Updated mic copy");
        assert_eq!(v["NSSpeechRecognitionUsageDescription"], "On-device speech copy");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
