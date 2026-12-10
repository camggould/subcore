use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::time::timeout;

use crate::config::Settings;

#[derive(Debug, Clone, Serialize)]
pub struct AgentProgressEvent {
    pub kind: String,  // "thinking" | "tool" | "delta" | "done"
    pub label: String, // e.g. "Thinking…", "Using coros:queryDailyHealthData…"
}

pub fn resolve_agy_binary(configured: &str) -> Option<PathBuf> {
    let trimmed = configured.trim();
    let candidate = if trimmed.is_empty() { "agy" } else { trimmed };

    if let Ok(found) = which::which(candidate) {
        return Some(found);
    }

    let direct = PathBuf::from(candidate);
    if direct.is_file() {
        return Some(direct);
    }

    if let Ok(home) = std::env::var("HOME") {
        let local_bin = PathBuf::from(home).join(".local/bin/agy");
        if local_bin.is_file() {
            return Some(local_bin);
        }
    }

    for fallback in ["/opt/homebrew/bin/agy", "/usr/local/bin/agy"] {
        let p = PathBuf::from(fallback);
        if p.is_file() {
            return Some(p);
        }
    }

    None
}

pub async fn generate_with_agy(
    prompt: &str,
    settings: &Settings,
    allow_mcp_tools: bool,
    effort_override: Option<&str>,
) -> Result<String, String> {
    generate_with_agy_custom(prompt, settings, allow_mcp_tools, effort_override, None).await
}

/// Fire-and-forget cleanup of the exact one-shot `agy` conversation UUID that Subcore just spawned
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

pub async fn generate_with_agy_custom(
    prompt: &str,
    settings: &Settings,
    allow_mcp_tools: bool,
    effort_override: Option<&str>,
    timeout_override_sec: Option<u64>,
) -> Result<String, String> {
    let agy_path = resolve_agy_binary(&settings.agy_bin).ok_or_else(|| {
        format!(
            "Antigravity CLI binary not found (configured AGY_BIN={:?})",
            settings.agy_bin
        )
    })?;

    let timeout_sec = timeout_override_sec.unwrap_or(settings.agy_timeout_sec);
    let mut cmd = Command::new(&agy_path);
    cmd.arg("-p")
        .arg(prompt)
        .arg("--disable-slash-commands")
        .arg("--output-format")
        .arg("json")
        .arg("--print-timeout")
        .arg(format!("{timeout_sec}s"));

    if !settings.agy_model.trim().is_empty() {
        cmd.arg("--model").arg(settings.agy_model.trim());
    }
    let effort = effort_override
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| settings.agy_effort.trim());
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

    // Parse JSON payload so we extract both the clean reply AND the exact `conversation_id` to prune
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

    if let Some(cid) = conv_id {
        spawn_cleanup_agy_conversation(agy_path, cid);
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
    Ok(stdout)
}

pub async fn generate_with_agy_streaming<F>(
    prompt: &str,
    settings: &Settings,
    allow_mcp_tools: bool,
    effort_override: Option<&str>,
    on_progress: F,
) -> Result<String, String>
where
    F: FnMut(AgentProgressEvent),
{
    generate_with_agy_streaming_custom(prompt, settings, allow_mcp_tools, effort_override, None, on_progress).await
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
    let agy_path = resolve_agy_binary(&settings.agy_bin).ok_or_else(|| {
        format!(
            "Antigravity CLI binary not found (configured AGY_BIN={:?})",
            settings.agy_bin
        )
    })?;

    let timeout_sec = timeout_override_sec.unwrap_or(settings.agy_timeout_sec);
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

    if !settings.agy_model.trim().is_empty() {
        cmd.arg("--model").arg(settings.agy_model.trim());
    }
    let effort = effort_override
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| settings.agy_effort.trim());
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
