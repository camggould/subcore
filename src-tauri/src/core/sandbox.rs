use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::process::Command;
use tokio::time::timeout;

const MAX_SANDBOX_BYTES: usize = 64 * 1024;
const MAX_OUTPUT_CHARS: usize = 3000;
const ALLOWED_EXTS: &[&str] = &["html", "svg", "js", "py", "txt", "md"];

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
    pub filename: String,
    pub lang: String,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Strict filename sanitizer: prevents path traversal, hidden files, and unsupported file types.
pub fn sanitize_sandbox_filename(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('.')
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err(format!("Invalid sandbox filename: {raw:?}"));
    }
    let clean: String = trimmed
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    if clean.is_empty() || clean.starts_with('.') || clean.contains("..") {
        return Err(format!("Invalid sandbox filename after sanitization: {raw:?}"));
    }
    let ext = clean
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
    Ok(clean)
}

pub fn ensure_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("failed to create {}: {e}", dir.display()))
}

/// Write a self-contained creative experiment (HTML/Canvas/WebAudio toy, SVG, JS, or Python script)
/// inside the isolated `./data/sandbox/` playground.
pub fn write_sandbox_file(
    sandbox_dir: &Path,
    raw_filename: &str,
    content: &str,
) -> Result<SandboxArtifact, String> {
    ensure_dir(sandbox_dir)?;
    let filename = sanitize_sandbox_filename(raw_filename)?;
    if content.len() > MAX_SANDBOX_BYTES {
        return Err(format!(
            "Sandbox artifact exceeds {} KB cap",
            MAX_SANDBOX_BYTES / 1024
        ));
    }
    let path: PathBuf = sandbox_dir.join(&filename);
    fs::write(&path, content).map_err(|e| format!("failed to write sandbox file: {e}"))?;

    let is_playable = filename.ends_with(".html") || filename.ends_with(".svg");
    Ok(SandboxArtifact {
        preview_url: format!("/sandbox/{filename}"),
        filename,
        bytes: content.len(),
        is_playable,
        updated_at: Utc::now(),
    })
}

/// Run a tiny `.js` or `.py` experiment inside `./data/sandbox/` with:
/// - `env_clear()` + minimal `PATH` only (ZERO `.env` secrets, API keys, or tokens exposed)
/// - `cwd` locked to `./data/sandbox`
/// - hard 4-second wall-clock timeout
/// - stdout/stderr capped to 3 KB
pub async fn run_sandbox_script(
    sandbox_dir: &Path,
    lang: &str,
    raw_filename: &str,
    content: &str,
) -> Result<SandboxRunResult, String> {
    let artifact = write_sandbox_file(sandbox_dir, raw_filename, content)?;
    let lang_low = lang.trim().to_ascii_lowercase();
    let (bin, canonical_lang) = match lang_low.as_str() {
        "node" | "js" | "javascript" => ("node", "node"),
        "python" | "python3" | "py" => ("python3", "python3"),
        other => {
            return Err(format!(
                "Unsupported sandbox runner '{other}' (allowed: node, python3)"
            ))
        }
    };

    let mut cmd = Command::new(bin);
    cmd.arg(&artifact.filename)
        .current_dir(sandbox_dir)
        .env_clear()
        .env("PATH", "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .kill_on_drop(true);

    match timeout(Duration::from_secs(4), cmd.output()).await {
        Ok(Ok(out)) => {
            let stdout: String = String::from_utf8_lossy(&out.stdout)
                .trim()
                .chars()
                .take(MAX_OUTPUT_CHARS)
                .collect();
            let stderr: String = String::from_utf8_lossy(&out.stderr)
                .trim()
                .chars()
                .take(MAX_OUTPUT_CHARS)
                .collect();
            Ok(SandboxRunResult {
                filename: artifact.filename,
                lang: canonical_lang.to_string(),
                exit_code: out.status.code(),
                timed_out: false,
                stdout,
                stderr,
            })
        }
        Ok(Err(e)) => Err(format!("Failed to execute {bin} in sandbox: {e}")),
        Err(_) => Ok(SandboxRunResult {
            filename: artifact.filename,
            lang: canonical_lang.to_string(),
            exit_code: None,
            timed_out: true,
            stdout: String::new(),
            stderr: "Timed out after 4s sandbox limit".to_string(),
        }),
    }
}

pub fn list_sandbox_artifacts(sandbox_dir: &Path, limit: usize) -> Vec<SandboxArtifact> {
    let Ok(entries) = fs::read_dir(sandbox_dir) else {
        return Vec::new();
    };
    let mut items: Vec<SandboxArtifact> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                return None;
            }
            let modified = meta
                .modified()
                .ok()
                .map(DateTime::<Utc>::from)
                .unwrap_or_else(Utc::now);
            let is_playable = name.ends_with(".html") || name.ends_with(".svg");
            Some(SandboxArtifact {
                preview_url: format!("/sandbox/{name}"),
                filename: name,
                bytes: meta.len() as usize,
                is_playable,
                updated_at: modified,
            })
        })
        .collect();
    items.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    items.truncate(limit);
    items
}

/// Pure-Rust readable web page text extractor: removes `<script>`, `<style>`, `<nav>`, `<svg>`,
/// `<noscript>`, `<header>`, `<footer>`, and HTML comments, then strips tags and decodes entities
/// so Subcore can read actual essay prose instead of skimming headlines.
pub fn extract_readable_text_from_html(html: &str, max_chars: usize) -> String {
    let mut cleaned = String::with_capacity(html.len().min(64_000));
    let bytes = html.as_bytes();
    let lower = html.to_ascii_lowercase();
    let mut i = 0;

    // 1. Strip script/style/svg/nav/noscript/comment blocks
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
        for tag in ["<script", "<style", "<svg", "<noscript", "<nav", "<footer"] {
            if lower[i..].starts_with(tag) {
                let close = format!("</{}>", &tag[1..]);
                if let Some(end) = lower[i..].find(&close) {
                    i += end + close.len();
                    cleaned.push(' ');
                    skipped_block = true;
                    break;
                }
            }
        }
        if skipped_block {
            continue;
        }
        // Advance one UTF-8 char safely
        if let Some(ch) = html[i..].chars().next() {
            cleaned.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    // 2. Strip remaining HTML tags, inserting spaces on block boundaries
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

    // 3. Decode common HTML entities and collapse whitespace
    let decoded = plain
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_path_traversal_and_unsafe_extensions() {
        assert!(sanitize_sandbox_filename("../.env").is_err());
        assert!(sanitize_sandbox_filename("foo/bar.js").is_err());
        assert!(sanitize_sandbox_filename(".hidden.html").is_err());
        assert!(sanitize_sandbox_filename("exploit.sh").is_err());
        assert_eq!(
            sanitize_sandbox_filename("cellular-waves.html").unwrap(),
            "cellular-waves.html"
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

    #[tokio::test]
    async fn sandbox_runner_executes_isolated_js_with_cleared_env() {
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
        assert!(res.stdout.contains("4 SECRET=none"), "stdout was: {}", res.stdout);
        let _ = fs::remove_dir_all(dir);
    }
}
