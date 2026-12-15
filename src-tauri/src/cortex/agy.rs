use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::time::timeout;

use crate::config::Settings;

#[derive(Debug, Clone, Serialize)]
pub struct AgentProgressEvent {
    pub kind: String,  // "thinking" | "tool" | "delta" | "done"
    pub label: String, // e.g. "Thinking…", "Using coros:queryDailyHealthData…"
}

pub fn resolve_cli_binary(name: &str) -> Option<PathBuf> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(found) = which::which(trimmed) {
        return Some(found);
    }
    let direct = PathBuf::from(trimmed);
    if direct.is_file() {
        return Some(direct);
    }
    if let Ok(home) = std::env::var("HOME") {
        let local_bin = PathBuf::from(home).join(".local/bin").join(trimmed);
        if local_bin.is_file() {
            return Some(local_bin);
        }
    }
    for prefix in ["/opt/homebrew/bin", "/usr/local/bin"] {
        let p = PathBuf::from(prefix).join(trimmed);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

pub fn resolve_agy_binary(configured: &str) -> Option<PathBuf> {
    let trimmed = configured.trim();
    let candidate = if trimmed.is_empty() { "agy" } else { trimmed };
    resolve_cli_binary(candidate)
}

pub fn resolve_codex_binary() -> Option<PathBuf> {
    resolve_cli_binary("codex")
}

pub fn resolve_claude_binary() -> Option<PathBuf> {
    resolve_cli_binary("claude")
}

pub async fn generate_with_agy(
    prompt: &str,
    settings: &Settings,
    allow_mcp_tools: bool,
    effort_override: Option<&str>,
) -> Result<String, String> {
    generate_with_agy_custom(prompt, settings, allow_mcp_tools, effort_override, None).await
}

/// Fire-and-forget cleanup of the exact `agy` conversation UUID that Subcore spawned
/// (Subcore persists all real history in SQLite + PatternFabric, so keeping duplicate `agy` session
/// archives on disk only wastes gigabytes of SSD space). Never touches user interactive sessions.
fn spawn_cleanup_agy_conversation(agy_path: std::path::PathBuf, conversation_id: String) {
    let cid = conversation_id.trim().to_string();
    if cid.len() < 16 || cid.contains(char::is_whitespace) {
        return;
    }
    tokio::spawn(async move {
        let _ = timeout(
            Duration::from_secs(12),
            Command::new(&agy_path)
                .args(["conversations", "clean", "--yes", &cid])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status(),
        )
        .await;
    });
}

/// Clean up a long-lived `agy` conversation (e.g. a Creative Studio worker session) once finished.
pub fn cleanup_agy_conversation(settings: &Settings, conversation_id: &str) {
    let eff = settings.effective();
    if let Some(agy_path) = resolve_agy_binary(&eff.agy_bin) {
        spawn_cleanup_agy_conversation(agy_path, conversation_id.to_string());
    }
}

pub fn resolve_cortex_provider(settings: &Settings) -> String {
    let eff = settings.effective();
    match eff.cortex_provider.trim().to_ascii_lowercase().as_str() {
        "openai_compat" | "openai" | "openrouter" | "ollama" | "local" => {
            "openai_compat".to_string()
        }
        "codex" | "codex_cli" | "chatgpt" => "codex_cli".to_string(),
        "claude_code" | "claude_cli" => "claude_cli".to_string(),
        "anthropic" | "claude" => "anthropic".to_string(),
        "agy" => "agy".to_string(),
        _ => {
            if resolve_agy_binary(&eff.agy_bin).is_some() {
                "agy".to_string()
            } else if resolve_codex_binary().is_some() {
                "codex_cli".to_string()
            } else if resolve_claude_binary().is_some() {
                "claude_cli".to_string()
            } else if eff.cortex_api_url.is_some()
                || std::env::var("OPENAI_API_KEY")
                    .ok()
                    .is_some_and(|v| !v.trim().is_empty())
            {
                "openai_compat".to_string()
            } else if std::env::var("ANTHROPIC_API_KEY")
                .ok()
                .is_some_and(|v| !v.trim().is_empty())
            {
                "anthropic".to_string()
            } else if eff.cortex_api_key.is_some() {
                "openai_compat".to_string()
            } else {
                "agy".to_string()
            }
        }
    }
}

/// Compute `(idle_timeout_sec, max_wall_sec)` for CLI backends.
/// Active streaming tool/MCP/filesystem turns reset the idle timer on every event up to `max_wall_sec`.
fn compute_cli_timeouts(timeout_sec: u64, allow_mcp_tools: bool) -> (u64, u64) {
    if timeout_sec <= 35 {
        return (timeout_sec.max(15), timeout_sec.max(25));
    }
    let idle = timeout_sec.max(120);
    let wall = if allow_mcp_tools {
        timeout_sec.max(600)
    } else {
        timeout_sec.max(300)
    };
    (idle, wall)
}

/// Resolve a writable working directory (avoiding macOS Finder's `/` default) plus
/// all registered sandbox & local repo directories to pass via `--add-dir`.
fn resolve_cli_workspace_dirs(settings: &Settings) -> (Option<PathBuf>, Vec<PathBuf>) {
    let cwd = std::env::current_dir().ok();
    let is_unwritable_root = cwd
        .as_deref()
        .map(|p| p == std::path::Path::new("/") || p == std::path::Path::new("/Applications"))
        .unwrap_or(true);

    let workdir = if !is_unwritable_root {
        cwd
    } else if settings.sandbox_dir.is_dir() {
        Some(settings.sandbox_dir.clone())
    } else {
        std::env::var("HOME").ok().map(PathBuf::from).filter(|p| p.is_dir())
    };

    let mut add_dirs: Vec<PathBuf> = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if p.is_dir() {
            let canon = p.canonicalize().unwrap_or(p);
            if workdir
                .as_ref()
                .and_then(|w| w.canonicalize().ok())
                .as_ref()
                == Some(&canon)
            {
                return;
            }
            if !add_dirs.iter().any(|existing| existing == &canon) {
                add_dirs.push(canon);
            }
        }
    };

    let eff = settings.effective();
    push_unique(eff.sandbox_dir.clone());
    for sb in &eff.sandboxes {
        if sb.is_contribution_mode() {
            if let Ok(paths) = crate::core::contrib_worktree::ensure_agent_contrib_worktree(
                sb,
                &eff.sandbox_dir,
                &eff.agent_id,
            ) {
                push_unique(paths.worktree_dir);
                push_unique(paths.cache_dir);
            } else {
                push_unique(sb.resolve_dir(&eff.sandbox_dir));
            }
        } else {
            push_unique(sb.resolve_dir(&eff.sandbox_dir));
        }
        for repo in sb.all_repos() {
            let expanded = if let Some(rest) = repo.strip_prefix("~/") {
                std::env::var("HOME")
                    .ok()
                    .map(|h| PathBuf::from(h).join(rest))
            } else if repo.starts_with('/') {
                Some(PathBuf::from(&repo))
            } else {
                None
            };
            if let Some(p) = expanded {
                push_unique(p);
            }
        }
    }

    (workdir, add_dirs)
}

fn apply_shared_build_cache_env(cmd: &mut Command, settings: &Settings) {
    let eff = settings.effective();
    for (k, v) in crate::core::contrib_worktree::collect_shared_cache_env_for_sandboxes(
        &eff.sandbox_dir,
        &eff.sandboxes,
    ) {
        cmd.env(k, v);
    }
}

fn spawn_stderr_drain(
    stderr: Option<tokio::process::ChildStderr>,
) -> tokio::task::JoinHandle<String> {
    tokio::spawn(async move {
        let Some(mut err) = stderr else {
            return String::new();
        };
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        while let Ok(n) = err.read(&mut chunk).await {
            if n == 0 {
                break;
            }
            if buf.len() < 16_384 {
                let take = (16_384 - buf.len()).min(n);
                buf.extend_from_slice(&chunk[..take]);
            }
        }
        String::from_utf8_lossy(&buf).trim().to_string()
    })
}

fn parse_codex_jsonl_progress(val: &Value) -> (Option<AgentProgressEvent>, Option<String>) {
    let ev_type = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let item = val.get("item");
    let item_type = item
        .and_then(|i| i.get("type"))
        .and_then(|v| v.as_str())
        .unwrap_or("");

    let mut extracted_text: Option<String> = None;
    if ev_type == "item.completed" && item_type == "agent_message" {
        if let Some(txt) = item
            .and_then(|i| i.get("text"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            extracted_text = Some(txt.to_string());
        }
    }

    let progress = match item_type {
        "mcp_tool_call" => {
            let server = item
                .and_then(|i| i.get("server"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let tool = item
                .and_then(|i| i.get("tool"))
                .and_then(|v| v.as_str())
                .unwrap_or("tool");
            let name = if server.is_empty() {
                tool.to_string()
            } else {
                format!("{server}:{tool}")
            };
            let label = if ev_type == "item.completed" {
                format!("Finished {name}")
            } else {
                format!("Using {name}…")
            };
            Some(AgentProgressEvent {
                kind: "tool".to_string(),
                label,
            })
        }
        "command_execution" => Some(AgentProgressEvent {
            kind: "tool".to_string(),
            label: if ev_type == "item.completed" {
                "Finished command".to_string()
            } else {
                "Running command…".to_string()
            },
        }),
        "file_change" => Some(AgentProgressEvent {
            kind: "tool".to_string(),
            label: "Updating files…".to_string(),
        }),
        "web_search" => Some(AgentProgressEvent {
            kind: "tool".to_string(),
            label: "Searching web…".to_string(),
        }),
        "reasoning" => Some(AgentProgressEvent {
            kind: "thinking".to_string(),
            label: "Reasoning…".to_string(),
        }),
        "agent_message" => Some(AgentProgressEvent {
            kind: "delta".to_string(),
            label: "Writing reply…".to_string(),
        }),
        _ => None,
    };

    (progress, extracted_text)
}

async fn generate_with_codex_cli_streaming<F>(
    prompt: &str,
    settings: &Settings,
    allow_mcp_tools: bool,
    timeout_sec: u64,
    mut on_progress: F,
) -> Result<String, String>
where
    F: FnMut(AgentProgressEvent),
{
    let bin = resolve_codex_binary().ok_or_else(|| {
        "OpenAI Codex CLI (`codex`) not found on PATH. Install Codex CLI or choose OpenAI API in Setup.".to_string()
    })?;
    let (idle_timeout_sec, max_wall_sec) = compute_cli_timeouts(timeout_sec, allow_mcp_tools);
    let (workdir, add_dirs) = resolve_cli_workspace_dirs(settings);

    let out_file = std::env::temp_dir().join(format!(
        "subcore_codex_{}_{}.txt",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    let mut cmd = Command::new(&bin);
    cmd.arg("exec")
        .arg("--ephemeral")
        .arg("--skip-git-repo-check")
        .arg("--json")
        .arg("--output-last-message")
        .arg(&out_file);
    if let Some(ref wd) = workdir {
        cmd.arg("-C").arg(wd);
    }
    for dir in add_dirs.iter().take(12) {
        cmd.arg("--add-dir").arg(dir);
    }
    apply_shared_build_cache_env(&mut cmd, settings);
    if let Some(m) = settings
        .cortex_model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        cmd.arg("-m").arg(m);
    }
    cmd.arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn Codex CLI: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(prompt.as_bytes()).await;
        drop(stdin);
    }

    let stderr_handle = spawn_stderr_drain(child.stderr.take());
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Failed to capture Codex CLI stdout".to_string())?;
    let mut lines = BufReader::new(stdout).lines();

    let started = Instant::now();
    let max_wall = Duration::from_secs(max_wall_sec);
    let idle_dur = Duration::from_secs(idle_timeout_sec);
    let mut last_agent_text: Option<String> = None;

    loop {
        let elapsed = started.elapsed();
        if elapsed >= max_wall {
            let _ = child.kill().await;
            let _ = std::fs::remove_file(&out_file);
            return Err(format!("Codex CLI exceeded {max_wall_sec}s total limit"));
        }
        let step_wait = idle_dur.min(max_wall.saturating_sub(elapsed));
        match timeout(step_wait, lines.next_line()).await {
            Ok(Ok(Some(line))) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
                    let (ev, txt) = parse_codex_jsonl_progress(&val);
                    if let Some(t) = txt {
                        last_agent_text = Some(t);
                    }
                    if let Some(p) = ev {
                        on_progress(p);
                    }
                }
            }
            Ok(Ok(None)) => break,
            Ok(Err(_)) => break,
            Err(_) => {
                let _ = child.kill().await;
                let _ = std::fs::remove_file(&out_file);
                return Err(format!(
                    "Codex CLI went idle for {idle_timeout_sec}s with no output"
                ));
            }
        }
    }

    let status = timeout(Duration::from_secs(15), child.wait())
        .await
        .map_err(|_| "Codex CLI did not exit cleanly".to_string())?
        .map_err(|e| format!("Codex CLI execution failed: {e}"))?;
    let stderr = stderr_handle.await.unwrap_or_default();

    let from_file = std::fs::read_to_string(&out_file).ok();
    let _ = std::fs::remove_file(&out_file);
    if let Some(text) = from_file.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        return Ok(text);
    }
    if let Some(text) = last_agent_text.filter(|s| !s.is_empty()) {
        return Ok(text);
    }
    Err(if stderr.is_empty() {
        format!("Codex CLI exited with status {status}")
    } else {
        format!("Codex CLI failed: {stderr}")
    })
}

fn parse_claude_jsonl_progress(val: &Value) -> (Option<AgentProgressEvent>, Option<String>) {
    let ev_type = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
    match ev_type {
        "result" => {
            let text = val
                .get("result")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            (None, text)
        }
        "assistant" => {
            let mut tool_name: Option<String> = None;
            let mut text_parts: Vec<String> = Vec::new();
            if let Some(blocks) = val.pointer("/message/content").and_then(|v| v.as_array()) {
                for b in blocks {
                    let btype = b.get("type").and_then(|v| v.as_str()).unwrap_or("");
                    if btype == "tool_use" {
                        if let Some(n) = b.get("name").and_then(|v| v.as_str()) {
                            tool_name = Some(n.to_string());
                        }
                    } else if btype == "text" {
                        if let Some(t) = b.get("text").and_then(|v| v.as_str()) {
                            if !t.trim().is_empty() {
                                text_parts.push(t.trim().to_string());
                            }
                        }
                    }
                }
            }
            let progress = if let Some(tn) = tool_name {
                Some(AgentProgressEvent {
                    kind: "tool".to_string(),
                    label: format!("Using {tn}…"),
                })
            } else if !text_parts.is_empty() {
                Some(AgentProgressEvent {
                    kind: "delta".to_string(),
                    label: "Writing reply…".to_string(),
                })
            } else {
                None
            };
            let text = if text_parts.is_empty() {
                None
            } else {
                Some(text_parts.join("\n"))
            };
            (progress, text)
        }
        _ => (None, None),
    }
}

async fn generate_with_claude_cli_streaming<F>(
    prompt: &str,
    settings: &Settings,
    allow_mcp_tools: bool,
    timeout_sec: u64,
    mut on_progress: F,
) -> Result<String, String>
where
    F: FnMut(AgentProgressEvent),
{
    let bin = resolve_claude_binary().ok_or_else(|| {
        "Claude Code CLI (`claude`) not found on PATH. Install Claude Code or choose Anthropic API in Setup.".to_string()
    })?;
    let (idle_timeout_sec, max_wall_sec) = compute_cli_timeouts(timeout_sec, allow_mcp_tools);
    let (workdir, add_dirs) = resolve_cli_workspace_dirs(settings);

    let mut cmd = Command::new(&bin);
    cmd.arg("-p")
        .arg("--output-format")
        .arg("stream-json")
        .arg("--verbose")
        .arg("--no-session-persistence");
    if let Some(ref wd) = workdir {
        cmd.current_dir(wd);
    }
    for dir in add_dirs.iter().take(12) {
        cmd.arg("--add-dir").arg(dir);
    }
    apply_shared_build_cache_env(&mut cmd, settings);
    if let Some(m) = settings
        .cortex_model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        cmd.arg("--model").arg(m);
    }
    if allow_mcp_tools {
        cmd.arg("--dangerously-skip-permissions");
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn Claude Code CLI: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(prompt.as_bytes()).await;
        drop(stdin);
    }

    let stderr_handle = spawn_stderr_drain(child.stderr.take());
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Failed to capture Claude Code CLI stdout".to_string())?;
    let mut lines = BufReader::new(stdout).lines();

    let started = Instant::now();
    let max_wall = Duration::from_secs(max_wall_sec);
    let idle_dur = Duration::from_secs(idle_timeout_sec);
    let mut final_result: Option<String> = None;
    let mut last_assistant_text: Option<String> = None;

    loop {
        let elapsed = started.elapsed();
        if elapsed >= max_wall {
            let _ = child.kill().await;
            return Err(format!("Claude Code CLI exceeded {max_wall_sec}s total limit"));
        }
        let step_wait = idle_dur.min(max_wall.saturating_sub(elapsed));
        match timeout(step_wait, lines.next_line()).await {
            Ok(Ok(Some(line))) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
                    let is_res = val.get("type").and_then(|v| v.as_str()) == Some("result");
                    let (ev, txt) = parse_claude_jsonl_progress(&val);
                    if let Some(t) = txt {
                        if is_res {
                            final_result = Some(t);
                        } else {
                            last_assistant_text = Some(t);
                        }
                    }
                    if let Some(p) = ev {
                        on_progress(p);
                    }
                }
            }
            Ok(Ok(None)) => break,
            Ok(Err(_)) => break,
            Err(_) => {
                let _ = child.kill().await;
                return Err(format!(
                    "Claude Code CLI went idle for {idle_timeout_sec}s with no output"
                ));
            }
        }
    }

    let status = timeout(Duration::from_secs(15), child.wait())
        .await
        .map_err(|_| "Claude Code CLI did not exit cleanly".to_string())?
        .map_err(|e| format!("Claude Code CLI execution failed: {e}"))?;
    let stderr = stderr_handle.await.unwrap_or_default();

    if let Some(text) = final_result.or(last_assistant_text).filter(|s| !s.is_empty()) {
        return Ok(text);
    }
    Err(if stderr.is_empty() {
        format!("Claude Code CLI exited with status {status}")
    } else {
        format!("Claude Code CLI failed: {stderr}")
    })
}

async fn generate_with_openai_compat(
    prompt: &str,
    settings: &Settings,
    timeout_sec: u64,
) -> Result<String, String> {
    let base = settings
        .cortex_api_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("https://api.openai.com/v1")
        .trim_end_matches('/');
    let endpoint = if base.ends_with("/chat/completions") {
        base.to_string()
    } else if base.ends_with("/v1") {
        format!("{base}/chat/completions")
    } else {
        format!("{base}/v1/chat/completions")
    };
    let model = settings
        .cortex_model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("gpt-4o-mini");

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_sec.max(10)))
        .build()
        .map_err(|e| format!("Failed to build cortex HTTP client: {e}"))?;

    let mut req = client.post(&endpoint).json(&serde_json::json!({
        "model": model,
        "messages": [
            { "role": "user", "content": prompt }
        ],
        "temperature": 0.7
    }));
    if let Some(ref key) = settings.cortex_api_key {
        let k = key.trim();
        if !k.is_empty() {
            req = req.bearer_auth(k);
        }
    }

    let resp = req
        .send()
        .await
        .map_err(|e| format!("Cortex API request failed ({endpoint}): {e}"))?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("Cortex API HTTP {status}: {body}"));
    }
    let json: Value = resp
        .json()
        .await
        .map_err(|e| format!("Cortex API JSON parse failed: {e}"))?;
    let text = json
        .pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Cortex API returned empty content".to_string())?;
    Ok(text.to_string())
}

async fn generate_with_anthropic(
    prompt: &str,
    settings: &Settings,
    timeout_sec: u64,
) -> Result<String, String> {
    let api_key = settings
        .cortex_api_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Anthropic API key not configured (set in Setup or ANTHROPIC_API_KEY)".to_string())?;
    let model = settings
        .cortex_model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("claude-sonnet-4-5");
    let endpoint = settings
        .cortex_api_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("https://api.anthropic.com/v1/messages");

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_sec.max(10)))
        .build()
        .map_err(|e| format!("Failed to build Anthropic HTTP client: {e}"))?;

    let resp = client
        .post(endpoint)
        .header("x-api-key", api_key)
        .header("anthropic-version", "2023-06-01")
        .json(&serde_json::json!({
            "model": model,
            "max_tokens": 2048,
            "messages": [
                { "role": "user", "content": prompt }
            ]
        }))
        .send()
        .await
        .map_err(|e| format!("Anthropic API request failed: {e}"))?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("Anthropic API HTTP {status}: {body}"));
    }
    let json: Value = resp
        .json()
        .await
        .map_err(|e| format!("Anthropic API JSON parse failed: {e}"))?;
    let text = json
        .pointer("/content/0/text")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Anthropic API returned empty content".to_string())?;
    Ok(text.to_string())
}

pub async fn generate_with_agy_custom(
    prompt: &str,
    settings: &Settings,
    allow_mcp_tools: bool,
    effort_override: Option<&str>,
    timeout_override_sec: Option<u64>,
) -> Result<String, String> {
    let (reply, _) = generate_with_agy_session(
        prompt,
        settings,
        allow_mcp_tools,
        effort_override,
        timeout_override_sec,
        None,
        true,
    )
    .await?;
    Ok(reply)
}

fn parse_agy_stream_json_event(
    val: &Value,
    captured_conv_id: &mut Option<String>,
    accumulated: &mut String,
    final_response: &mut Option<String>,
) -> Option<AgentProgressEvent> {
    if captured_conv_id.is_none() {
        if let Some(cid) = val
            .get("conversation_id")
            .or_else(|| val.pointer("/result/conversation_id"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            *captured_conv_id = Some(cid.to_string());
        }
    }

    let ev_type = val.get("event").and_then(|v| v.as_str()).unwrap_or("");
    match ev_type {
        "step_update" => {
            let su = val.get("step_update")?;
            let step_type = su.get("step_type").and_then(|v| v.as_str()).unwrap_or("");
            let state = su.get("state").and_then(|v| v.as_str()).unwrap_or("");

            if let Some(delta) = su.get("text_delta").and_then(|v| v.as_str()) {
                accumulated.push_str(delta);
                Some(AgentProgressEvent {
                    kind: "delta".to_string(),
                    label: "Writing reply…".to_string(),
                })
            } else if step_type != "user_input"
                && step_type != "agent_response"
                && !step_type.is_empty()
            {
                let tool_name = su
                    .get("tool_name")
                    .or_else(|| su.get("name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or(step_type);
                let label = if state == "DONE" {
                    format!("Finished {tool_name}")
                } else {
                    format!("Using {tool_name}…")
                };
                Some(AgentProgressEvent {
                    kind: "tool".to_string(),
                    label,
                })
            } else if step_type == "agent_response" && state == "ACTIVE" {
                Some(AgentProgressEvent {
                    kind: "thinking".to_string(),
                    label: "Thinking…".to_string(),
                })
            } else {
                None
            }
        }
        "result" => {
            if let Some(resp) = val
                .get("result")
                .and_then(|r| r.get("response"))
                .and_then(|v| v.as_str())
            {
                *final_response = Some(resp.trim().to_string());
            }
            None
        }
        "" => {
            if final_response.is_none() {
                if let Some(resp) = val.get("response").and_then(|v| v.as_str()) {
                    *final_response = Some(resp.trim().to_string());
                }
            }
            None
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_agy_cli_streaming<F>(
    prompt: &str,
    eff: &Settings,
    allow_mcp_tools: bool,
    effort_override: Option<&str>,
    timeout_sec: u64,
    resume_conversation_id: Option<&str>,
    auto_cleanup: bool,
    fail_on_nonzero_status: bool,
    mut on_progress: F,
) -> Result<(String, Option<String>), String>
where
    F: FnMut(AgentProgressEvent),
{
    let agy_path = resolve_agy_binary(&eff.agy_bin).ok_or_else(|| {
        "No reasoning backend is configured or reachable on PATH. Open Settings → Setup to connect a CLI or API provider.".to_string()
    })?;

    let (idle_timeout_sec, max_wall_sec) = compute_cli_timeouts(timeout_sec, allow_mcp_tools);
    let (workdir, _) = resolve_cli_workspace_dirs(eff);

    let mut cmd = Command::new(&agy_path);
    apply_shared_build_cache_env(&mut cmd, eff);
    cmd.arg("-p")
        .arg(prompt)
        .arg("--disable-slash-commands")
        .arg("--output-format")
        .arg("stream-json")
        .arg("--print-timeout")
        .arg(format!("{max_wall_sec}s"))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(ref wd) = workdir {
        cmd.current_dir(wd);
    }

    if let Some(cid) = resume_conversation_id
        .map(str::trim)
        .filter(|s| s.len() >= 16 && !s.contains(char::is_whitespace))
    {
        cmd.arg("--resume").arg(cid);
    }

    if !eff.agy_model.trim().is_empty() {
        cmd.arg("--model").arg(eff.agy_model.trim());
    }
    let effort = effort_override
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| eff.agy_effort.trim());
    if !effort.is_empty() {
        cmd.arg("--effort").arg(effort);
    }
    if allow_mcp_tools {
        cmd.arg("--dangerously-skip-permissions");
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to launch agy CLI: {e}"))?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Failed to capture agy stdout".to_string())?;
    let mut lines = BufReader::new(stdout).lines();

    let mut accumulated = String::new();
    let mut final_response: Option<String> = None;
    let mut captured_conv_id: Option<String> = None;

    on_progress(AgentProgressEvent {
        kind: "thinking".to_string(),
        label: "Thinking…".to_string(),
    });

    let stderr_handle = spawn_stderr_drain(child.stderr.take());
    let started = Instant::now();
    let max_wall = Duration::from_secs(max_wall_sec + 15);
    let idle_dur = Duration::from_secs(idle_timeout_sec);
    let cleanup_new_on_err = auto_cleanup || resume_conversation_id.is_none();

    loop {
        let elapsed = started.elapsed();
        if elapsed >= max_wall {
            let _ = child.kill().await;
            let _ = timeout(Duration::from_secs(5), child.wait()).await;
            if cleanup_new_on_err {
                if let Some(cid) = captured_conv_id.take() {
                    spawn_cleanup_agy_conversation(agy_path, cid);
                }
            }
            return Err(format!("Request exceeded {max_wall_sec}s total limit"));
        }
        let step_wait = idle_dur.min(max_wall.saturating_sub(elapsed));
        let line = match timeout(step_wait, lines.next_line()).await {
            Ok(Ok(Some(l))) => l,
            Ok(Ok(None)) => break,
            Ok(Err(_)) => break,
            Err(_) => {
                let _ = child.kill().await;
                let _ = timeout(Duration::from_secs(5), child.wait()).await;
                if cleanup_new_on_err {
                    if let Some(cid) = captured_conv_id.take() {
                        spawn_cleanup_agy_conversation(agy_path, cid);
                    }
                }
                return Err(format!(
                    "Request went idle for {idle_timeout_sec}s with no output"
                ));
            }
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        if let Some(ev) = parse_agy_stream_json_event(
            &val,
            &mut captured_conv_id,
            &mut accumulated,
            &mut final_response,
        ) {
            on_progress(ev);
        }
    }

    let status = match timeout(Duration::from_secs(15), child.wait()).await {
        Ok(Ok(st)) => st,
        Ok(Err(e)) => {
            if cleanup_new_on_err {
                if let Some(cid) = captured_conv_id.take() {
                    spawn_cleanup_agy_conversation(agy_path, cid);
                }
            }
            return Err(format!("Failed waiting for CLI backend: {e}"));
        }
        Err(_) => {
            let _ = child.kill().await;
            let _ = timeout(Duration::from_secs(5), child.wait()).await;
            if cleanup_new_on_err {
                if let Some(cid) = captured_conv_id.take() {
                    spawn_cleanup_agy_conversation(agy_path, cid);
                }
            }
            return Err("CLI backend did not exit cleanly (timed out waiting for exit)".to_string());
        }
    };
    let stderr = timeout(Duration::from_secs(3), stderr_handle)
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or_default();

    let text = final_response
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| accumulated.trim().to_string());

    let should_fail = !status.success() && (fail_on_nonzero_status || text.is_empty());
    if auto_cleanup || (should_fail && resume_conversation_id.is_none()) {
        if let Some(ref cid) = captured_conv_id {
            spawn_cleanup_agy_conversation(agy_path, cid.clone());
        }
    }

    on_progress(AgentProgressEvent {
        kind: "done".to_string(),
        label: "Done".to_string(),
    });

    if should_fail {
        let detail = if stderr.is_empty() { &text } else { &stderr };
        return Err(if detail.is_empty() {
            format!("agy exited with status {status}")
        } else {
            format!("agy exited with status {status}: {detail}")
        });
    }
    if text.is_empty() {
        return Err(format!("agy returned empty output (stderr={stderr:?})"));
    }
    Ok((text, captured_conv_id))
}

/// Multi-turn `agy` session helper:
/// - Streams `agy --output-format stream-json` with activity-aware idle and wall-clock timeouts
///   so active tool/build steps do not get cut off by a fixed 5m print timeout.
/// - When `resume_conversation_id` is `Some(cid)`, resumes that live conversation with `--resume <cid>`
///   so the worker retains full working memory of files read, edits made, and commands run.
/// - When `auto_cleanup` is `false`, keeps the conversation alive and returns `Some(conversation_id)`
///   so the caller can resume it across turns and call `cleanup_agy_conversation` once finished.
pub async fn generate_with_agy_session(
    prompt: &str,
    settings: &Settings,
    allow_mcp_tools: bool,
    effort_override: Option<&str>,
    timeout_override_sec: Option<u64>,
    resume_conversation_id: Option<&str>,
    auto_cleanup: bool,
) -> Result<(String, Option<String>), String> {
    let eff = settings.effective();
    let timeout_sec = timeout_override_sec.unwrap_or(eff.agy_timeout_sec);
    match resolve_cortex_provider(&eff).as_str() {
        "openai_compat" => {
            return generate_with_openai_compat(prompt, &eff, timeout_sec)
                .await
                .map(|r| (r, None));
        }
        "anthropic" => {
            return generate_with_anthropic(prompt, &eff, timeout_sec)
                .await
                .map(|r| (r, None));
        }
        "codex_cli" => {
            return generate_with_codex_cli_streaming(prompt, &eff, allow_mcp_tools, timeout_sec, |_| {})
                .await
                .map(|r| (r, None));
        }
        "claude_cli" => {
            return generate_with_claude_cli_streaming(prompt, &eff, allow_mcp_tools, timeout_sec, |_| {})
                .await
                .map(|r| (r, None));
        }
        _ => {}
    }

    run_agy_cli_streaming(
        prompt,
        &eff,
        allow_mcp_tools,
        effort_override,
        timeout_sec,
        resume_conversation_id,
        auto_cleanup,
        true,
        |_| {},
    )
    .await
}

pub async fn generate_with_agy_streaming_custom<F>(
    prompt: &str,
    settings: &Settings,
    allow_mcp_tools: bool,
    effort_override: Option<&str>,
    timeout_override_sec: Option<u64>,
    mut on_progress: F,
) -> Result<String, String>
where
    F: FnMut(AgentProgressEvent),
{
    let eff = settings.effective();
    let timeout_sec = timeout_override_sec.unwrap_or(eff.agy_timeout_sec);
    match resolve_cortex_provider(&eff).as_str() {
        "openai_compat" => {
            on_progress(AgentProgressEvent {
                kind: "thinking".to_string(),
                label: "Thinking…".to_string(),
            });
            let res = generate_with_openai_compat(prompt, &eff, timeout_sec).await;
            on_progress(AgentProgressEvent {
                kind: "done".to_string(),
                label: "Done".to_string(),
            });
            return res;
        }
        "anthropic" => {
            on_progress(AgentProgressEvent {
                kind: "thinking".to_string(),
                label: "Thinking…".to_string(),
            });
            let res = generate_with_anthropic(prompt, &eff, timeout_sec).await;
            on_progress(AgentProgressEvent {
                kind: "done".to_string(),
                label: "Done".to_string(),
            });
            return res;
        }
        "codex_cli" => {
            on_progress(AgentProgressEvent {
                kind: "thinking".to_string(),
                label: "Thinking…".to_string(),
            });
            let res = generate_with_codex_cli_streaming(
                prompt,
                &eff,
                allow_mcp_tools,
                timeout_sec,
                &mut on_progress,
            )
            .await;
            on_progress(AgentProgressEvent {
                kind: "done".to_string(),
                label: "Done".to_string(),
            });
            return res;
        }
        "claude_cli" => {
            on_progress(AgentProgressEvent {
                kind: "thinking".to_string(),
                label: "Thinking…".to_string(),
            });
            let res = generate_with_claude_cli_streaming(
                prompt,
                &eff,
                allow_mcp_tools,
                timeout_sec,
                &mut on_progress,
            )
            .await;
            on_progress(AgentProgressEvent {
                kind: "done".to_string(),
                label: "Done".to_string(),
            });
            return res;
        }
        _ => {}
    }

    let (text, _) = run_agy_cli_streaming(
        prompt,
        &eff,
        allow_mcp_tools,
        effort_override,
        timeout_sec,
        None,
        true,
        false,
        on_progress,
    )
    .await?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_timeouts_keep_voice_short_and_allow_long_active_tool_runs() {
        assert_eq!(compute_cli_timeouts(25, true), (25, 25));
        assert_eq!(compute_cli_timeouts(60, true), (120, 600));
        assert_eq!(compute_cli_timeouts(180, true), (180, 600));
        assert_eq!(compute_cli_timeouts(300, true), (300, 600));
        assert_eq!(compute_cli_timeouts(180, false), (180, 300));
    }

    #[test]
    fn agy_stream_json_parser_extracts_conversation_id_progress_and_result() {
        let mut conv_id = None;
        let mut acc = String::new();
        let mut final_resp = None;

        let tool_ev = serde_json::json!({
            "event": "step_update",
            "conversation_id": "conv-1234567890abcdef",
            "step_update": {
                "step_type": "tool_call",
                "tool_name": "run_command",
                "state": "ACTIVE"
            }
        });
        let p = parse_agy_stream_json_event(&tool_ev, &mut conv_id, &mut acc, &mut final_resp);
        assert_eq!(conv_id.as_deref(), Some("conv-1234567890abcdef"));
        assert_eq!(p.unwrap().label, "Using run_command…");

        let delta_ev = serde_json::json!({
            "event": "step_update",
            "step_update": {
                "step_type": "agent_response",
                "text_delta": "Working on fix"
            }
        });
        let p2 = parse_agy_stream_json_event(&delta_ev, &mut conv_id, &mut acc, &mut final_resp);
        assert_eq!(p2.unwrap().kind, "delta");
        assert_eq!(acc, "Working on fix");

        let res_ev = serde_json::json!({
            "event": "result",
            "result": {
                "conversation_id": "conv-1234567890abcdef",
                "response": "  Final verified output  "
            }
        });
        assert!(parse_agy_stream_json_event(&res_ev, &mut conv_id, &mut acc, &mut final_resp).is_none());
        assert_eq!(final_resp.as_deref(), Some("Final verified output"));
    }

    #[test]
    fn codex_jsonl_parser_extracts_mcp_tools_and_final_message() {
        let tool_ev = serde_json::json!({
            "type": "item.started",
            "item": { "type": "mcp_tool_call", "server": "confluence", "tool": "search_pages" }
        });
        let (p, txt) = parse_codex_jsonl_progress(&tool_ev);
        assert!(txt.is_none());
        assert_eq!(p.unwrap().label, "Using confluence:search_pages…");

        let msg_ev = serde_json::json!({
            "type": "item.completed",
            "item": { "type": "agent_message", "text": "Updated the Jira ticket." }
        });
        let (p2, txt2) = parse_codex_jsonl_progress(&msg_ev);
        assert_eq!(txt2.as_deref(), Some("Updated the Jira ticket."));
        assert_eq!(p2.unwrap().kind, "delta");
    }
}
