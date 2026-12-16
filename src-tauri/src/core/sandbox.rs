use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::process::Command;
use tokio::time::timeout;

const MAX_SANDBOX_BYTES: usize = 256 * 1024;
const MAX_OUTPUT_CHARS: usize = 4000;
const SANDBOX_IMAGE: &str = "subcore-sandbox:latest";
const PERSISTENT_CONTAINER_NAME: &str = "subcore-playground";
const ALLOWED_EXTS: &[&str] = &[
    "html", "svg", "js", "mjs", "cjs", "ts", "glsl", "wgsl", "vert", "frag", "py", "sh", "json",
    "css", "txt", "md", "csv", "toml", "yaml", "yml", "png", "jpg", "wav",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SandboxBackend {
    /// Apple open-source `container` CLI (Virtualization.framework dedicated microVM per run)
    AppleContainer,
    /// Docker / OrbStack Linux microVM container (--network=none, --cap-drop=ALL, 512MB/2CPU)
    DockerMicroVm,
    /// macOS kernel Seatbelt (`sandbox-exec`) fallback when no container daemon is running
    MacSeatbelt,
}

impl SandboxBackend {
    pub fn as_str(&self) -> &'static str {
        match self {
            SandboxBackend::AppleContainer => "apple-container-microvm",
            SandboxBackend::DockerMicroVm => "docker-microvm",
            SandboxBackend::MacSeatbelt => "macos-seatbelt",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxArtifact {
    pub filename: String,
    pub preview_url: String,
    pub bytes: usize,
    pub is_playable: bool,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxRunResult {
    pub backend: String,
    pub filename: String,
    pub lang: String,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Strict relative path sanitizer: supports multi-file project subdirectories like
/// `ricochet/index.html` or `ricochet/shaders/smoke.glsl` while rejecting path traversal,
/// absolute paths, hidden dotfiles, or unsupported extensions.
pub fn sanitize_sandbox_filename(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_start_matches("./");
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err(format!("Invalid sandbox path: {raw:?}"));
    }
    let segments: Vec<&str> = trimmed.split('/').collect();
    if segments.is_empty() || segments.len() > 4 {
        return Err(format!("Sandbox path too deep or empty: {raw:?}"));
    }
    let mut clean_segments = Vec::with_capacity(segments.len());
    for seg in segments {
        if seg.is_empty() || seg.starts_with('.') || seg.contains("..") {
            return Err(format!("Invalid sandbox path segment: {raw:?}"));
        }
        let clean: String = seg
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            .collect();
        if clean.is_empty() || clean.starts_with('.') || clean.contains("..") {
            return Err(format!("Invalid sandbox path segment: {raw:?}"));
        }
        clean_segments.push(clean);
    }
    let last = clean_segments.last().unwrap();
    let ext = last
        .rsplit('.')
        .next()
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !ALLOWED_EXTS.contains(&ext.as_str()) {
        return Err(format!(
            "Unsupported sandbox extension '.{ext}' (allowed: {})",
            ALLOWED_EXTS.join(", ")
        ));
    }
    Ok(clean_segments.join("/"))
}

pub fn ensure_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("failed to create {}: {e}", dir.display()))
}

/// Write a creative project file (supports multi-file subdirectories like `ricochet/worklet.js`,
/// `ricochet/shaders/smoke.glsl`, `ricochet/index.html`) inside `./data/sandbox/`.
pub fn write_sandbox_file(
    sandbox_dir: &Path,
    raw_filename: &str,
    content: &str,
) -> Result<SandboxArtifact, String> {
    ensure_dir(sandbox_dir)?;
    let rel_path = sanitize_sandbox_filename(raw_filename)?;
    if content.len() > MAX_SANDBOX_BYTES {
        return Err(format!(
            "Sandbox artifact exceeds {} KB cap",
            MAX_SANDBOX_BYTES / 1024
        ));
    }
    let path: PathBuf = sandbox_dir.join(&rel_path);
    if let Some(parent) = path.parent() {
        ensure_dir(parent)?;
    }
    fs::write(&path, content).map_err(|e| format!("failed to write sandbox file: {e}"))?;

    let is_playable = rel_path.ends_with(".html") || rel_path.ends_with(".svg");
    Ok(SandboxArtifact {
        preview_url: format!("/sandbox/{rel_path}"),
        filename: rel_path,
        bytes: content.len(),
        is_playable,
        updated_at: Utc::now(),
    })
}

/// Detect the strongest available OS/hardware-isolated sandbox runtime on this Mac:
/// 1. Apple open-source `container` (Virtualization.framework microVM)
/// 2. Docker / OrbStack microVM container (`subcore-sandbox:latest`)
/// 3. macOS kernel Seatbelt (`sandbox-exec`) fallback
pub async fn detect_sandbox_backend() -> SandboxBackend {
    // 1. Check Apple open-source `container` microVM runtime
    if which::which("container").is_ok() {
        let ok = timeout(
            Duration::from_secs(2),
            Command::new("container").args(["system", "status"]).output(),
        )
        .await
        .ok()
        .and_then(|r| r.ok())
        .map(|o| o.status.success())
        .unwrap_or(false);
        if ok {
            let has_img = timeout(
                Duration::from_secs(2),
                Command::new("container")
                    .args(["image", "inspect", SANDBOX_IMAGE])
                    .output(),
            )
            .await
            .ok()
            .and_then(|r| r.ok())
            .map(|o| o.status.success())
            .unwrap_or(false);
            if has_img {
                return SandboxBackend::AppleContainer;
            }
        }
    }

    // 2. Check Docker / OrbStack with `subcore-sandbox:latest`
    if which::which("docker").is_ok() {
        let has_img = timeout(
            Duration::from_secs(2),
            Command::new("docker")
                .args(["image", "inspect", SANDBOX_IMAGE])
                .output(),
        )
        .await
        .ok()
        .and_then(|r| r.ok())
        .map(|o| o.status.success())
        .unwrap_or(false);
        if has_img {
            return SandboxBackend::DockerMicroVm;
        }
    }

    // 3. Fallback: macOS kernel Seatbelt (`sandbox-exec`)
    SandboxBackend::MacSeatbelt
}

async fn ensure_persistent_docker_playground(abs_dir: &Path, force_recreate: bool) -> bool {
    // Only reuse the shared persistent container for the real workspace sandbox (never ephemeral temp tests)
    let path_str = abs_dir.to_string_lossy();
    if path_str.contains("/tmp/")
        || path_str.contains("/var/folders/")
        || path_str.contains("/T/subcore_")
        || path_str.contains("subcore_brain_")
        || path_str.contains("subcore_sb_")
    {
        return false;
    }
    if !force_recreate {
        let inspect_out = timeout(
            Duration::from_secs(3),
            Command::new("docker")
                .args([
                    "inspect",
                    "-f",
                    "{{.State.Running}}|{{range .Mounts}}{{if eq .Destination \"/workspace\"}}{{.Source}}{{end}}{{end}}|{{with index .NetworkSettings.Ports \"9000/tcp\"}}ok{{end}}|{{.HostConfig.Init}}|{{.HostConfig.PidsLimit}}",
                    PERSISTENT_CONTAINER_NAME,
                ])
                .output(),
        )
        .await
        .ok()
        .and_then(|r| r.ok());

        if let Some(o) = inspect_out {
            let info = String::from_utf8_lossy(&o.stdout).trim().to_string();
            let parts: Vec<&str> = info.split('|').collect();
            let init_ok = parts.get(3).copied() == Some("true");
            let pids_ok = parts
                .get(4)
                .and_then(|s| s.parse::<i64>().ok())
                .map(|n| n >= 512)
                .unwrap_or(false);
            if parts.len() >= 5
                && parts[0] == "true"
                && parts[1] == path_str
                && parts[2] == "ok"
                && init_ok
                && pids_ok
            {
                return true;
            }
        }
    }

    // Remove stale, stopped, un-inited, or PID-exhausted container, then start fresh persistent playground
    let _ = timeout(
        Duration::from_secs(4),
        Command::new("docker")
            .args(["rm", "-f", PERSISTENT_CONTAINER_NAME])
            .output(),
    )
    .await;

    let started = timeout(
        Duration::from_secs(8),
        Command::new("docker")
            .args([
                "run",
                "-d",
                "--init",
                "--name",
                PERSISTENT_CONTAINER_NAME,
                "--restart",
                "unless-stopped",
                "--cpus=2",
                "--memory=1536m",
                "--pids-limit=512",
                "--cap-drop=ALL",
                "--security-opt=no-new-privileges",
                "-p",
                "127.0.0.1:9000-9009:9000-9009",
                "-v",
                &format!("{}:/workspace", abs_dir.display()),
                "-w",
                "/workspace",
                SANDBOX_IMAGE,
                "sleep",
                "infinity",
            ])
            .output(),
    )
    .await
    .ok()
    .and_then(|r| r.ok())
    .map(|o| o.status.success())
    .unwrap_or(false);

    if started {
        install_repo_scoped_deploy_key(abs_dir).await;
    }
    started
}

fn is_container_pid_exhaustion_error(stderr: &str) -> bool {
    let low = stderr.to_lowercase();
    low.contains("procready not received")
        || low.contains("cannot fork")
        || low.contains("resource temporarily unavailable")
        || low.contains("pthread_create")
        || low.contains("unable to start container process")
}

/// Copies ONLY the dedicated repo-scoped SSH deploy key (`./data/sandbox-ssh/id_ed25519`, if present)
/// into the container at `/home/sandbox/.ssh/id_ed25519` (mode 600). Host `~/.ssh` and `gh` tokens
/// are NEVER exposed to the sandbox.
async fn install_repo_scoped_deploy_key(abs_sandbox_dir: &Path) {
    let Some(data_dir) = abs_sandbox_dir.parent() else {
        return;
    };
    let key_path = data_dir.join("sandbox-ssh").join("id_ed25519");
    if !key_path.exists() {
        return;
    }
    let Ok(key_bytes) = fs::read(&key_path) else {
        return;
    };
    use tokio::io::AsyncWriteExt;
    if let Ok(mut child) = Command::new("docker")
        .args([
            "exec",
            "-i",
            PERSISTENT_CONTAINER_NAME,
            "sh",
            "-lc",
            "umask 077 && cat > /home/sandbox/.ssh/id_ed25519 && chmod 600 /home/sandbox/.ssh/id_ed25519",
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(&key_bytes).await;
            let _ = stdin.shutdown().await;
        }
        let _ = timeout(Duration::from_secs(4), child.wait()).await;
    }
    let _ = timeout(
        Duration::from_secs(4),
        Command::new("docker")
            .args([
                "exec",
                PERSISTENT_CONTAINER_NAME,
                "git",
                "config",
                "--global",
                "core.sshCommand",
                "ssh -i /home/sandbox/.ssh/id_ed25519 -o IdentitiesOnly=yes -o StrictHostKeyChecking=accept-new",
            ])
            .output(),
    )
    .await;
}

/// Execute an arbitrary shell command inside Subcore's persistent hardware/OS-isolated playground.
/// Only `./data/sandbox/` is mounted writable at `/workspace`; state, installed npm/pip packages,
/// multi-file projects, and background experiments persist between runs with zero host secrets.
pub async fn exec_in_sandbox(
    sandbox_dir: &Path,
    shell_command: &str,
    label_filename: &str,
    lang: &str,
    timeout_sec: u64,
) -> Result<SandboxRunResult, String> {
    exec_in_sandbox_with_policy(
        sandbox_dir,
        shell_command,
        label_filename,
        lang,
        timeout_sec,
        crate::core::sandbox_seatbelt::SeatbeltPolicy::default(),
    )
    .await
}

/// Execute a shell command inside the sandbox with an explicit macOS Seatbelt policy.
/// Non-contribution callers should use `exec_in_sandbox` (which defaults to strict isolation).
pub async fn exec_in_sandbox_with_policy(
    sandbox_dir: &Path,
    shell_command: &str,
    label_filename: &str,
    lang: &str,
    timeout_sec: u64,
    seatbelt_policy: crate::core::sandbox_seatbelt::SeatbeltPolicy,
) -> Result<SandboxRunResult, String> {
    ensure_dir(sandbox_dir)?;
    let abs_dir = sandbox_dir
        .canonicalize()
        .unwrap_or_else(|_| sandbox_dir.to_path_buf());
    let backend = detect_sandbox_backend().await;
    let clamped_timeout = timeout_sec.clamp(2, 45);

    let mut used_persistent_docker = false;
    let build_persistent_exec = |clamped_s: u64, cmd_str: &str| {
        let mut c = Command::new("docker");
        // Run with GNU `timeout -k 2` inside the container so hung builds/Node trees are actually
        // reaped inside the container on timeout rather than leaking threads/PIDs forever.
        c.args([
            "exec",
            "-w",
            "/workspace",
            PERSISTENT_CONTAINER_NAME,
            "timeout",
            "-k",
            "2",
            &clamped_s.to_string(),
            "sh",
            "-lc",
            cmd_str,
        ]);
        c.kill_on_drop(true);
        c
    };

    let mut cmd = match backend {
        SandboxBackend::AppleContainer => {
            let mut c = Command::new("container");
            c.args([
                "run",
                "--rm",
                "--cpus",
                "2",
                "--memory",
                "1G",
                "--volume",
                &format!("{}:/workspace", abs_dir.display()),
                "--workdir",
                "/workspace",
                SANDBOX_IMAGE,
                "sh",
                "-lc",
                shell_command,
            ]);
            c
        }
        SandboxBackend::DockerMicroVm => {
            if ensure_persistent_docker_playground(&abs_dir, false).await {
                used_persistent_docker = true;
                build_persistent_exec(clamped_timeout, shell_command)
            } else {
                let mut c = Command::new("docker");
                c.args([
                    "run",
                    "--rm",
                    "--init",
                    "--network=none",
                    "--cpus=2",
                    "--memory=512m",
                    "--pids-limit=256",
                    "--cap-drop=ALL",
                    "--security-opt=no-new-privileges",
                    "-v",
                    &format!("{}:/workspace", abs_dir.display()),
                    "-w",
                    "/workspace",
                    SANDBOX_IMAGE,
                    "sh",
                    "-lc",
                    shell_command,
                ]);
                c
            }
        }
        SandboxBackend::MacSeatbelt => {
            let ctx = crate::core::sandbox_seatbelt::collect_host_context(
                &abs_dir,
                &seatbelt_policy,
            );
            crate::core::sandbox_seatbelt::prepare_seatbelt_dirs(
                &abs_dir,
                &seatbelt_policy,
                &ctx,
            );
            let spec = crate::core::sandbox_seatbelt::build_seatbelt_spec(
                &abs_dir,
                &seatbelt_policy,
                &ctx,
            );
            let mut c = Command::new("/usr/bin/sandbox-exec");
            c.args(["-p", &spec.profile, "/bin/sh", "-lc", shell_command])
                .current_dir(&abs_dir)
                .env_clear();
            for (k, v) in spec.env_vars {
                c.env(k, v);
            }
            c
        }
    };
    cmd.kill_on_drop(true);

    let host_timeout = if used_persistent_docker {
        // Give in-container GNU `timeout -k 2` a 3s grace margin to cleanly reap children first
        clamped_timeout + 3
    } else {
        clamped_timeout
    };

    match timeout(Duration::from_secs(host_timeout), cmd.output()).await {
        Ok(Ok(mut out)) => {
            let mut stderr: String = String::from_utf8_lossy(&out.stderr)
                .trim()
                .chars()
                .take(MAX_OUTPUT_CHARS)
                .collect();
            // Self-heal once if persistent container hit PID/thread exhaustion (`procReady not received`)
            if used_persistent_docker
                && !out.status.success()
                && is_container_pid_exhaustion_error(&stderr)
                && ensure_persistent_docker_playground(&abs_dir, true).await
            {
                let mut retry_cmd = build_persistent_exec(clamped_timeout, shell_command);
                if let Ok(Ok(retry_out)) =
                    timeout(Duration::from_secs(host_timeout), retry_cmd.output()).await
                {
                    out = retry_out;
                    stderr = String::from_utf8_lossy(&out.stderr)
                        .trim()
                        .chars()
                        .take(MAX_OUTPUT_CHARS)
                        .collect();
                }
            }
            let stdout: String = String::from_utf8_lossy(&out.stdout)
                .trim()
                .chars()
                .take(MAX_OUTPUT_CHARS)
                .collect();
            let exit_code = out.status.code();
            let timed_out = used_persistent_docker && exit_code == Some(124);
            Ok(SandboxRunResult {
                backend: backend.as_str().to_string(),
                filename: label_filename.to_string(),
                lang: lang.to_string(),
                exit_code: if timed_out { None } else { exit_code },
                timed_out,
                stdout,
                stderr: if timed_out && stderr.is_empty() {
                    format!("Timed out after {clamped_timeout}s sandbox limit")
                } else {
                    stderr
                },
            })
        }
        Ok(Err(e)) => Err(format!(
            "Failed to run sandbox command ({}): {e}",
            backend.as_str()
        )),
        Err(_) => Ok(SandboxRunResult {
            backend: backend.as_str().to_string(),
            filename: label_filename.to_string(),
            lang: lang.to_string(),
            exit_code: None,
            timed_out: true,
            stdout: String::new(),
            stderr: format!("Timed out after {clamped_timeout}s sandbox limit"),
        }),
    }
}

/// Write and run a script (`.js`, `.py`, or `.sh`) inside the isolated agent sandbox.
pub async fn run_sandbox_script(
    sandbox_dir: &Path,
    lang: &str,
    raw_filename: &str,
    content: &str,
) -> Result<SandboxRunResult, String> {
    let artifact = write_sandbox_file(sandbox_dir, raw_filename, content)?;
    let lang_low = lang.trim().to_ascii_lowercase();
    let (shell_cmd, canonical_lang) = match lang_low.as_str() {
        "node" | "js" | "javascript" => (format!("node '{}'", artifact.filename), "node"),
        "python" | "python3" | "py" => (format!("python3 '{}'", artifact.filename), "python3"),
        "sh" | "bash" | "shell" => (format!("bash '{}'", artifact.filename), "bash"),
        other => {
            return Err(format!(
                "Unsupported sandbox runner '{other}' (allowed: node, python3, bash)"
            ))
        }
    };
    exec_in_sandbox(sandbox_dir, &shell_cmd, &artifact.filename, canonical_lang, 30).await
}

/// Start a truly detached background daemon or HTTP server inside the persistent `subcore-playground`
/// container using `docker exec -d` (returns immediately, never hangs stdout/stderr pipes).
pub async fn exec_bg_in_sandbox(
    sandbox_dir: &Path,
    shell_command: &str,
) -> Result<SandboxRunResult, String> {
    ensure_dir(sandbox_dir)?;
    let abs_dir = sandbox_dir
        .canonicalize()
        .unwrap_or_else(|_| sandbox_dir.to_path_buf());
    let backend = detect_sandbox_backend().await;

    if matches!(backend, SandboxBackend::DockerMicroVm)
        && ensure_persistent_docker_playground(&abs_dir, false).await
    {
        let run_bg = || {
            Command::new("docker")
                .args([
                    "exec",
                    "-d",
                    "-w",
                    "/workspace",
                    PERSISTENT_CONTAINER_NAME,
                    "sh",
                    "-lc",
                    shell_command,
                ])
                .output()
        };
        let mut out = timeout(Duration::from_secs(6), run_bg())
            .await
            .map_err(|_| "Timed out launching background daemon in sandbox".to_string())?
            .map_err(|e| format!("Failed to start background daemon: {e}"))?;
        let err_s = String::from_utf8_lossy(&out.stderr);
        if !out.status.success()
            && is_container_pid_exhaustion_error(&err_s)
            && ensure_persistent_docker_playground(&abs_dir, true).await
        {
            out = timeout(Duration::from_secs(6), run_bg())
                .await
                .map_err(|_| "Timed out launching background daemon in sandbox".to_string())?
                .map_err(|e| format!("Failed to start background daemon: {e}"))?;
        }

        return Ok(SandboxRunResult {
            backend: backend.as_str().to_string(),
            filename: "background".to_string(),
            lang: "sh".to_string(),
            exit_code: out.status.code(),
            timed_out: false,
            stdout: if out.status.success() {
                "started detached inside subcore-playground".to_string()
            } else {
                String::from_utf8_lossy(&out.stdout).trim().to_string()
            },
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        });
    }

    Err(format!(
        "Detached background daemons require the persistent Docker/OrbStack sandbox (active: {})",
        backend.as_str()
    ))
}

const SANDBOX_ARTIFACTS_CACHE_TTL: Duration = Duration::from_secs(15);

struct SandboxArtifactsCacheEntry {
    fetched_at: std::time::Instant,
    items: Vec<SandboxArtifact>,
}

fn sandbox_artifacts_cache() -> &'static std::sync::Mutex<std::collections::HashMap<(PathBuf, usize), SandboxArtifactsCacheEntry>> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<(PathBuf, usize), SandboxArtifactsCacheEntry>>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn collect_artifacts_recursive(
    root: &Path,
    dir: &Path,
    depth: usize,
    out: &mut Vec<SandboxArtifact>,
) {
    if depth > 2 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.')
            || matches!(
                name.as_str(),
                "node_modules" | "__pycache__" | ".venv" | "target" | "dist" | "build"
            )
        {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            collect_artifacts_recursive(root, &path, depth + 1, out);
        } else if meta.is_file() {
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            let modified = meta
                .modified()
                .ok()
                .map(DateTime::<Utc>::from)
                .unwrap_or_else(Utc::now);
            let is_playable = rel_str.ends_with(".html") || rel_str.ends_with(".svg");
            out.push(SandboxArtifact {
                preview_url: format!("/sandbox/{rel_str}"),
                filename: rel_str,
                bytes: meta.len() as usize,
                is_playable,
                updated_at: modified,
            });
        }
    }
}

pub fn list_sandbox_artifacts(sandbox_dir: &Path, limit: usize) -> Vec<SandboxArtifact> {
    let key = (sandbox_dir.to_path_buf(), limit);
    let now = std::time::Instant::now();
    if let Ok(cache) = sandbox_artifacts_cache().lock() {
        if let Some(entry) = cache.get(&key) {
            if now.saturating_duration_since(entry.fetched_at) < SANDBOX_ARTIFACTS_CACHE_TTL {
                return entry.items.clone();
            }
        }
    }
    let mut items = Vec::new();
    collect_artifacts_recursive(sandbox_dir, sandbox_dir, 0, &mut items);
    items.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    items.truncate(limit);
    if let Ok(mut cache) = sandbox_artifacts_cache().lock() {
        if cache.len() > 32 {
            cache.retain(|_, v| {
                now.saturating_duration_since(v.fetched_at) < SANDBOX_ARTIFACTS_CACHE_TTL
            });
        }
        cache.insert(
            key,
            SandboxArtifactsCacheEntry {
                fetched_at: now,
                items: items.clone(),
            },
        );
    }
    items
}

/// Extract the inner HTML slice of a semantic landmark (`article` or `main`) if present.
fn extract_landmark_inner<'a>(html: &'a str, lower: &str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut search = 0usize;
    while let Some(rel) = lower[search..].find(&open) {
        let start = search + rel;
        let after = lower.as_bytes().get(start + open.len()).copied();
        let is_boundary = after.map_or(true, |b| b == b'>' || b == b'/' || b.is_ascii_whitespace());
        if !is_boundary {
            search = start + open.len();
            continue;
        }
        let gt = lower[start + open.len()..].find('>')? + start + open.len() + 1;
        let end = lower[gt..].find(&close)? + gt;
        return Some(&html[gt..end]);
    }
    None
}

fn strip_html_to_plain_text(html: &str, max_chars: usize, strip_header: bool) -> String {
    let mut cleaned = String::with_capacity(html.len().min(64_000));
    let bytes = html.as_bytes();
    let lower = html.to_ascii_lowercase();
    let mut i = 0;

    let base_tags: &[&str] = if strip_header {
        &[
            "<head", "<script", "<style", "<svg", "<noscript", "<template", "<iframe",
            "<nav", "<footer", "<header", "<aside", "<form", "<select", "<menu", "<dialog",
        ]
    } else {
        &[
            "<head", "<script", "<style", "<svg", "<noscript", "<template", "<iframe",
            "<nav", "<footer", "<aside", "<form", "<select", "<menu", "<dialog",
        ]
    };

    while i < bytes.len() && cleaned.len() < max_chars * 4 {
        if lower[i..].starts_with("<!--") {
            if let Some(end) = lower[i + 4..].find("-->") {
                i += 4 + end + 3;
                continue;
            } else {
                break;
            }
        }
        let mut skipped_block = false;
        for tag in base_tags {
            if lower[i..].starts_with(tag) {
                let after = lower.as_bytes().get(i + tag.len()).copied();
                let is_tag_boundary = after.map_or(true, |b| b == b'>' || b == b'/' || b.is_ascii_whitespace());
                if !is_tag_boundary {
                    continue;
                }
                let close_prefix = format!("</{}", &tag[1..]);
                if let Some(rel_close) = lower[i + tag.len()..].find(&close_prefix) {
                    let close_start = i + tag.len() + rel_close;
                    if let Some(gt) = lower[close_start..].find('>') {
                        i = close_start + gt + 1;
                    } else {
                        i = bytes.len();
                    }
                    cleaned.push(' ');
                    skipped_block = true;
                    break;
                } else {
                    // Unclosed non-prose block (e.g. truncated <style>/<script> at byte cap):
                    // drop the remainder instead of leaking raw CSS/JS into prose.
                    i = bytes.len();
                    skipped_block = true;
                    break;
                }
            }
        }
        if skipped_block {
            continue;
        }
        if let Some(ch) = html[i..].chars().next() {
            cleaned.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    let mut plain = String::with_capacity(cleaned.len().min(max_chars * 2));
    let mut in_tag = false;
    for ch in cleaned.chars() {
        match ch {
            '<' => {
                in_tag = true;
                plain.push(' ');
            }
            '>' => {
                in_tag = false;
            }
            _ if !in_tag => plain.push(ch),
            _ => {}
        }
    }

    let decoded = plain
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&#038;", "&")
        .replace("&#38;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&#8217;", "'")
        .replace("&#8216;", "'")
        .replace("&#8220;", "\"")
        .replace("&#8221;", "\"")
        .replace("&#8211;", " - ")
        .replace("&#8212;", " — ")
        .replace("&hellip;", "...")
        .replace("&rsquo;", "'")
        .replace("&lsquo;", "'")
        .replace("&rdquo;", "\"")
        .replace("&ldquo;", "\"")
        .replace("&mdash;", " — ")
        .replace("&ndash;", " - ")
        .replace("&lt;", "<")
        .replace("&gt;", ">");

    let collapsed = decoded.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(max_chars).collect()
}

/// Pure-Rust readable web page text extractor: prefers `<article>` / `<main>` landmarks when
/// substantive, removes `<script>`, `<style>`, `<nav>`, `<header>`, `<aside>`, `<form>`,
/// `<svg>`, `<noscript>`, `<footer>`, and HTML comments, then strips tags and decodes entities.
pub fn extract_readable_text_from_html(html: &str, max_chars: usize) -> String {
    let lower = html.to_ascii_lowercase();
    for landmark in ["article", "main"] {
        if let Some(inner) = extract_landmark_inner(html, &lower, landmark) {
            let text = strip_html_to_plain_text(inner, max_chars, false);
            if text.len() >= 220 {
                return text;
            }
        }
    }
    strip_html_to_plain_text(html, max_chars, true)
}

pub use crate::core::screenshot::{capture_webpage_screenshot, CapturedScreenshot};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_path_traversal_and_unsafe_extensions() {
        assert!(sanitize_sandbox_filename("../.env").is_err());
        assert!(sanitize_sandbox_filename("/etc/passwd").is_err());
        assert!(sanitize_sandbox_filename(".hidden.html").is_err());
        assert!(sanitize_sandbox_filename("exploit.exe").is_err());
        assert_eq!(
            sanitize_sandbox_filename("cellular-waves.html").unwrap(),
            "cellular-waves.html"
        );
        // Multi-file project subdirectories are allowed
        assert_eq!(
            sanitize_sandbox_filename("ricochet/shaders/smoke.glsl").unwrap(),
            "ricochet/shaders/smoke.glsl"
        );
    }

    #[test]
    fn strips_scripts_nav_and_tags_to_extract_clean_essay_prose() {
        let html = r#"
            <html><head><style>body { color: red; }</style><script>alert(1);</script></head>
            <body>
              <nav>Home About Contact</nav>
              <article><h1>Why Small Tools Win</h1><p>Real craft happens when software stays small &amp; sharp.</p></article>
              <footer>Copyright 2026</footer>
            </body></html>
        "#;
        let text = extract_readable_text_from_html(html, 500);
        assert!(text.contains("Why Small Tools Win"));
        assert!(text.contains("small & sharp."));
        assert!(!text.contains("alert(1)"));
        assert!(!text.contains("Copyright"));
    }

    #[test]
    fn prefers_article_landmark_over_mega_menu_header_and_strips_chrome_only_shell() {
        let html = r#"
            <html><body>
              <header>Topics Data, AI, &#038; Machine Learning Innovation Leadership Managing Technology Marketing Operations Strategy All Topics</header>
              <aside>Subscribe to our newsletter</aside>
              <article>
                <h1>Learning for a Living</h1>
                <p>Organizations treat learning as an optional perk rather than core work, pushing reflection to nights and weekends.</p>
                <p>When teams carve out protected space to test assumptions and debrief failures, collective competence compounds instead of eroding.</p>
              </article>
            </body></html>
        "#;
        let text = extract_readable_text_from_html(html, 500);
        assert!(text.contains("Learning for a Living"));
        assert!(text.contains("Organizations treat learning"));
        assert!(!text.contains("Marketing Operations"));
        assert!(!text.contains("newsletter"));

        let chrome_only = r#"
            <html><body>
              <header>Skip to main content Support Microsoft 365 Office Outlook Teams OneDrive Copilot</header>
              <nav>Surface Xbox HoloLens Account &amp; billing Community forums</nav>
              <main></main>
            </body></html>
        "#;
        let empty = extract_readable_text_from_html(chrome_only, 500);
        assert!(empty.is_empty(), "expected chrome-only HTML to yield empty text, got: {empty}");
    }

    #[tokio::test]
    async fn sandbox_runner_executes_isolated_js_with_no_host_secrets() {
        let dir = std::env::temp_dir().join(format!(
            "subcore_sb_{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let res = run_sandbox_script(
            &dir,
            "node",
            "hello.js",
            "console.log(2 + 2, 'SECRET=' + (process.env.IOS_INGEST_TOKEN || 'none'));",
        )
        .await
        .unwrap();
        assert!(!res.timed_out);
        assert_eq!(res.exit_code, Some(0));
        assert!(
            res.stdout.contains("4 SECRET=none"),
            "backend={} stdout={} stderr={}",
            res.backend,
            res.stdout,
            res.stderr
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn screenshot_rejects_non_http_schemes() {
        let dir = std::env::temp_dir().join("subcore_ss_test");
        let err = capture_webpage_screenshot(&dir, "file:///etc/passwd", "desktop")
            .await
            .unwrap_err();
        assert!(err.contains("http://") || err.contains("https://"));
    }

    #[test]
    fn list_sandbox_artifacts_skips_build_dirs_and_caches_within_ttl() {
        let dir = std::env::temp_dir().join(format!(
            "subcore_art_cache_{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        fs::create_dir_all(dir.join("target")).unwrap();
        fs::create_dir_all(dir.join("dist")).unwrap();
        fs::write(dir.join("demo.html"), "<h1>hi</h1>").unwrap();
        fs::write(dir.join("target/ignored.html"), "nope").unwrap();
        fs::write(dir.join("dist/ignored.js"), "nope").unwrap();

        let first = list_sandbox_artifacts(&dir, 8);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].filename, "demo.html");

        // Adding another file within TTL returns cached slice without re-walking disk
        fs::write(dir.join("second.html"), "<h1>2</h1>").unwrap();
        let cached = list_sandbox_artifacts(&dir, 8);
        assert_eq!(cached.len(), 1);

        let _ = fs::remove_dir_all(dir);
    }
}
