use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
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

async fn generate_with_codex_cli(
    prompt: &str,
    settings: &Settings,
    timeout_sec: u64,
) -> Result<String, String> {
    let bin = resolve_codex_binary().ok_or_else(|| {
        "OpenAI Codex CLI (`codex`) not found on PATH. Install Codex CLI or choose OpenAI API in Setup.".to_string()
    })?;
    let out_file = std::env::temp_dir().join(format!(
        "subcore_codex_{}_{}.txt",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    let mut cmd = Command::new(&bin);
    cmd.arg("exec")
        .arg("--ephemeral")
        .arg("--skip-git-repo-check")
        .arg("--output-last-message")
        .arg(&out_file);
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
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn codex CLI: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(prompt.as_bytes()).await;
    }
    let output = timeout(
        Duration::from_secs(timeout_sec.max(15)),
        child.wait_with_output(),
    )
    .await
    .map_err(|_| format!("Codex CLI timed out after {timeout_sec}s"))?
    .map_err(|e| format!("Codex CLI execution failed: {e}"))?;

    let from_file = std::fs::read_to_string(&out_file).ok();
    let _ = std::fs::remove_file(&out_file);
    if let Some(text) = from_file.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        return Ok(text);
    }
    if output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !stdout.is_empty() {
            return Ok(stdout);
        }
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(if stderr.is_empty() {
        format!("Codex CLI exited with status {}", output.status)
    } else {
        format!("Codex CLI failed: {stderr}")
    })
}

async fn generate_with_claude_cli(
    prompt: &str,
    settings: &Settings,
    allow_mcp_tools: bool,
    timeout_sec: u64,
) -> Result<String, String> {
    let bin = resolve_claude_binary().ok_or_else(|| {
        "Claude Code CLI (`claude`) not found on PATH. Install Claude Code or choose Anthropic API in Setup.".to_string()
    })?;
    let mut cmd = Command::new(&bin);
    cmd.arg("-p")
        .arg("--output-format")
        .arg("text")
        .arg("--no-session-persistence");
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
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn claude CLI: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(prompt.as_bytes()).await;
    }
    let output = timeout(
        Duration::from_secs(timeout_sec.max(15)),
        child.wait_with_output(),
    )
    .await
    .map_err(|_| format!("Claude Code CLI timed out after {timeout_sec}s"))?
    .map_err(|e| format!("Claude Code CLI execution failed: {e}"))?;

    if output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !stdout.is_empty() {
            return Ok(stdout);
        }
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(if stderr.is_empty() {
        format!("Claude Code CLI exited with status {}", output.status)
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

/// Multi-turn `agy` session helper:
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
            return generate_with_codex_cli(prompt, &eff, timeout_sec)
                .await
                .map(|r| (r, None));
        }
        "claude_cli" => {
            return generate_with_claude_cli(prompt, &eff, allow_mcp_tools, timeout_sec)
                .await
                .map(|r| (r, None));
        }
        _ => {}
    }

    let agy_path = resolve_agy_binary(&eff.agy_bin).ok_or_else(|| {
        format!(
            "No cortical backend configured: Antigravity CLI ({:?}) not found on PATH. Open Hub Settings → Setup to configure OpenAI, Anthropic, OpenRouter, Ollama, or agy.",
            eff.agy_bin
        )
    })?;

    let mut cmd = Command::new(&agy_path);
    cmd.arg("-p")
        .arg(prompt)
        .arg("--disable-slash-commands")
        .arg("--output-format")
        .arg("json")
        .arg("--print-timeout")
        .arg(format!("{timeout_sec}s"));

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

    let output = timeout(
        Duration::from_secs(timeout_sec + 15),
        cmd.output(),
    )
    .await
    .map_err(|_| format!("Antigravity CLI timed out after {timeout_sec}s"))?
    .map_err(|e| format!("Failed to launch agy CLI: {e}"))?;

    let raw_stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

    // Parse JSON payload so we extract both the clean reply AND the exact `conversation_id`
    let (stdout, conv_id) = if let Ok(val) = serde_json::from_str::<Value>(&raw_stdout) {
        let cid = val
            .get("conversation_id")
            .and_then(|v| v.as_str())
            .map(String::from);
        let resp = val
            .get("response")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| raw_stdout.clone());
        (resp, cid)
    } else {
        (raw_stdout, None)
    };

    if auto_cleanup {
        if let Some(ref cid) = conv_id {
            spawn_cleanup_agy_conversation(agy_path, cid.clone());
        }
    }

    if !output.status.success() {
        return Err(format!(
            "agy exited with status {}: {}",
            output.status,
            if stderr.is_empty() { &stdout } else { &stderr }
        ));
    }
    if stdout.is_empty() {
        return Err(format!("agy returned empty output (stderr={stderr:?})"));
    }
    Ok((stdout, conv_id))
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
                label: "Thinking (Codex)…".to_string(),
            });
            let res = generate_with_codex_cli(prompt, &eff, timeout_sec).await;
            on_progress(AgentProgressEvent {
                kind: "done".to_string(),
                label: "Done".to_string(),
            });
            return res;
        }
        "claude_cli" => {
            on_progress(AgentProgressEvent {
                kind: "thinking".to_string(),
                label: "Thinking (Claude Code)…".to_string(),
            });
            let res = generate_with_claude_cli(prompt, &eff, allow_mcp_tools, timeout_sec).await;
            on_progress(AgentProgressEvent {
                kind: "done".to_string(),
                label: "Done".to_string(),
            });
            return res;
        }
        _ => {}
    }

    let agy_path = resolve_agy_binary(&eff.agy_bin).ok_or_else(|| {
        format!(
            "No cortical backend configured: Antigravity CLI ({:?}) not found on PATH. Open Hub Settings → Setup to configure OpenAI, Anthropic, OpenRouter, Ollama, or agy.",
            eff.agy_bin
        )
    })?;

    let mut cmd = Command::new(&agy_path);
    cmd.arg("-p")
        .arg(prompt)
        .arg("--disable-slash-commands")
        .arg("--output-format")
        .arg("stream-json")
        .arg("--print-timeout")
        .arg(format!("{timeout_sec}s"))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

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

    let read_fut = async {
        while let Ok(Some(line)) = lines.next_line().await {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            if captured_conv_id.is_none() {
                if let Some(cid) = val
                    .get("conversation_id")
                    .or_else(|| val.pointer("/result/conversation_id"))
                    .and_then(|v| v.as_str())
                {
                    captured_conv_id = Some(cid.to_string());
                }
            }
            let ev_type = val.get("event").and_then(|v| v.as_str()).unwrap_or("");
            match ev_type {
                "step_update" => {
                    if let Some(su) = val.get("step_update") {
                        let step_type = su.get("step_type").and_then(|v| v.as_str()).unwrap_or("");
                        let state = su.get("state").and_then(|v| v.as_str()).unwrap_or("");

                        if let Some(delta) = su.get("text_delta").and_then(|v| v.as_str()) {
                            accumulated.push_str(delta);
                            on_progress(AgentProgressEvent {
                                kind: "delta".to_string(),
                                label: "Writing reply…".to_string(),
                            });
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
                            on_progress(AgentProgressEvent {
                                kind: "tool".to_string(),
                                label,
                            });
                        } else if step_type == "agent_response" && state == "ACTIVE" {
                            on_progress(AgentProgressEvent {
                                kind: "thinking".to_string(),
                                label: "Thinking…".to_string(),
                            });
                        }
                    }
                }
                "result" => {
                    if let Some(resp) = val
                        .get("result")
                        .and_then(|r| r.get("response"))
                        .and_then(|v| v.as_str())
                    {
                        final_response = Some(resp.trim().to_string());
                    }
                }
                _ => {}
            }
        }
    };

    if timeout(Duration::from_secs(timeout_sec + 15), read_fut)
        .await
        .is_err()
    {
        let _ = child.kill().await;
        return Err(format!(
            "Antigravity CLI timed out after {timeout_sec}s"
        ));
    }

    let status = child
        .wait()
        .await
        .map_err(|e| format!("Failed waiting for agy CLI: {e}"))?;

    if let Some(cid) = captured_conv_id {
        spawn_cleanup_agy_conversation(agy_path, cid);
    }

    on_progress(AgentProgressEvent {
        kind: "done".to_string(),
        label: "Done".to_string(),
    });

    let text = final_response
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| accumulated.trim().to_string());

    if !status.success() && text.is_empty() {
        return Err(format!("agy exited with status {status}"));
    }
    if text.is_empty() {
        return Err("agy returned empty output".to_string());
    }
    Ok(text)
}
