use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::time::timeout;

/// Resolves or compiles the native macOS Apple FoundationModels (~3B on-device ANE) helper binary.
pub async fn resolve_or_build_apple_fm_helper() -> Option<PathBuf> {
    let data_bin = crate::config::default_data_dir().join("bin/apple-fm-helper");
    let mut candidates = vec![
        PathBuf::from("./target/apple-fm-helper"),
        PathBuf::from("../target/apple-fm-helper"),
        PathBuf::from("./src-tauri/target/apple-fm-helper"),
        data_bin.clone(),
    ];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("apple-fm-helper"));
            candidates.push(dir.join("../Resources/apple-fm-helper"));
        }
    }
    for c in &candidates {
        if c.is_file() {
            return Some(c.clone());
        }
    }

    // 2. Compile lazily once if Swift source & swiftc are available on macOS 26+
    let mut swift_sources = vec![
        PathBuf::from("./src-tauri/swift/apple_fm_helper.swift"),
        PathBuf::from("./swift/apple_fm_helper.swift"),
    ];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            swift_sources.push(dir.join("../Resources/swift/apple_fm_helper.swift"));
        }
    }
    let src = swift_sources.into_iter().find(|p| p.is_file())?;
    let dst = if PathBuf::from("./target").is_dir() {
        PathBuf::from("./target/apple-fm-helper")
    } else {
        data_bin
    };
    if let Some(parent) = dst.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let build = timeout(
        Duration::from_secs(20),
        Command::new("swiftc")
            .args(["-O", "-parse-as-library"])
            .arg(&src)
            .arg("-o")
            .arg(&dst)
            .output(),
    )
    .await
    .ok()?
    .ok()?;

    if build.status.success() && dst.is_file() {
        Some(dst)
    } else {
        None
    }
}

/// Checks whether Apple's on-device Foundation Model is available on this Mac.
pub async fn is_apple_fm_available() -> bool {
    let Some(bin) = resolve_or_build_apple_fm_helper().await else {
        return false;
    };
    let out = timeout(
        Duration::from_secs(5),
        Command::new(&bin).arg("--check").output(),
    )
    .await;
    matches!(out, Ok(Ok(o)) if o.status.success())
}

/// Runs fast, zero-cloud, Apple Neural Engine on-device inference via `FoundationModels`.
pub async fn generate_with_apple_fm(
    prompt: &str,
    instructions: &str,
    timeout_sec: u64,
) -> Result<String, String> {
    generate_with_apple_fm_mode(prompt, instructions, "text", timeout_sec).await
}

/// Runs native `@Generable` guided-decoding belief extraction on Apple's on-device ~3B model.
pub async fn extract_beliefs_with_apple_fm(
    prompt: &str,
    timeout_sec: u64,
) -> Result<String, String> {
    generate_with_apple_fm_mode(
        prompt,
        "Extract durable personal preferences, thought patterns, goals, or temporary physical constraints from the user's messages.",
        "extract-beliefs",
        timeout_sec,
    )
    .await
}

async fn generate_with_apple_fm_mode(
    prompt: &str,
    instructions: &str,
    mode: &str,
    timeout_sec: u64,
) -> Result<String, String> {
    let bin = resolve_or_build_apple_fm_helper()
        .await
        .ok_or_else(|| "Apple FoundationModels helper unavailable".to_string())?;

    let mut child = Command::new(&bin)
        .arg("--mode")
        .arg(mode)
        .arg("--instructions")
        .arg(instructions)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to spawn apple-fm-helper: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(prompt.as_bytes())
            .await
            .map_err(|e| format!("Failed writing prompt to apple-fm-helper: {e}"))?;
        drop(stdin);
    }

    let output = timeout(Duration::from_secs(timeout_sec.max(5)), child.wait_with_output())
        .await
        .map_err(|_| format!("apple-fm-helper timed out after {timeout_sec}s"))?
        .map_err(|e| format!("apple-fm-helper failed: {e}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

    if !output.status.success() {
        return Err(if stderr.is_empty() {
            format!("apple-fm-helper exited with {}", output.status)
        } else {
            stderr
        });
    }
    if stdout.is_empty() {
        return Err("apple-fm-helper returned empty output".to_string());
    }
    Ok(stdout)
}
