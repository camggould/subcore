mod cdp_ws;
mod warm_chrome;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::process::Command;
use tokio::task::JoinSet;
use tokio::time::timeout;

pub use self::warm_chrome::shutdown_screenshot_browser;

pub(super) const CAPTURE_TIMEOUT: Duration = Duration::from_secs(20);

pub(super) const CHROME_COMMON_FLAGS: &[&str] = &[
    "--headless=new",
    "--disable-gpu",
    "--disable-dev-shm-usage",
    "--hide-scrollbars",
    "--no-first-run",
    "--no-default-browser-check",
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-extensions",
    "--disable-sync",
    "--disable-default-apps",
    "--metrics-recording-only",
    "--mute-audio",
    "--no-pings",
    "--password-store=basic",
    "--use-mock-keychain",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapturedScreenshot {
    pub viewport: String,
    pub url: String,
    pub local_path: PathBuf,
    pub gallery_url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ViewportSpec {
    pub(super) label: &'static str,
    pub(super) width: u32,
    pub(super) height: u32,
}

const DESKTOP_VP: ViewportSpec = ViewportSpec {
    label: "desktop",
    width: 1440,
    height: 900,
};
const MOBILE_VP: ViewportSpec = ViewportSpec {
    label: "mobile",
    width: 390,
    height: 844,
};

fn resolve_viewports(viewport: &str) -> Vec<ViewportSpec> {
    match viewport.trim().to_ascii_lowercase().as_str() {
        "mobile" | "phone" | "iphone" => vec![MOBILE_VP],
        "both" | "all" => vec![DESKTOP_VP, MOBILE_VP],
        _ => vec![DESKTOP_VP],
    }
}

pub(crate) fn resolve_chrome_binary() -> Option<PathBuf> {
    for candidate in [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
    ] {
        let p = PathBuf::from(candidate);
        if p.is_file() {
            return Some(p);
        }
    }
    for bin in ["google-chrome", "chromium", "chromium-browser"] {
        if let Ok(found) = which::which(bin) {
            return Some(found);
        }
    }
    None
}

async fn capture_via_cli_fallback(
    chrome: &Path,
    gallery_dir: &Path,
    clean_url: &str,
    targets: &[ViewportSpec],
    ts: i64,
) -> Result<Vec<CapturedScreenshot>, String> {
    let mut set = JoinSet::new();
    for (idx, vp) in targets.iter().copied().enumerate() {
        let chrome = chrome.to_path_buf();
        let gallery_dir = gallery_dir.to_path_buf();
        let url = clean_url.to_string();
        set.spawn(async move {
            let fname = format!("deploy-{}-{ts}.png", vp.label);
            let dest = gallery_dir.join(&fname);
            let out = timeout(
                CAPTURE_TIMEOUT,
                Command::new(&chrome)
                    .args(CHROME_COMMON_FLAGS)
                    .args([
                        &format!("--window-size={},{}", vp.width, vp.height),
                        &format!("--screenshot={}", dest.display()),
                        &url,
                    ])
                    .output(),
            )
            .await
            .map_err(|_| format!("Chrome screenshot timed out for {url} ({})", vp.label))?
            .map_err(|e| format!("Failed to spawn Chrome screenshot: {e}"))?;

            if !out.status.success() || !dest.is_file() {
                let err_txt = String::from_utf8_lossy(&out.stderr);
                return Err(format!(
                    "Chrome screenshot failed ({}, exit {:?}): {}",
                    vp.label,
                    out.status.code(),
                    err_txt.chars().take(300).collect::<String>()
                ));
            }
            let abs = dest.canonicalize().unwrap_or(dest);
            Ok::<(usize, CapturedScreenshot), String>((
                idx,
                CapturedScreenshot {
                    viewport: vp.label.to_string(),
                    url,
                    local_path: abs,
                    gallery_url: format!("/gallery/{fname}"),
                },
            ))
        });
    }

    let mut ordered: Vec<(usize, CapturedScreenshot)> = Vec::with_capacity(targets.len());
    while let Some(joined) = set.join_next().await {
        ordered.push(joined.map_err(|e| format!("Screenshot worker panicked: {e}"))??);
    }
    ordered.sort_by_key(|(idx, _)| *idx);
    Ok(ordered.into_iter().map(|(_, shot)| shot).collect())
}

/// Captures headless-Chrome screenshots of any `http://` or `https://` URL into `gallery_dir`.
///
/// Uses a persistent warm headless Chrome daemon over Chrome DevTools Protocol (CDP) so
/// desktop + mobile viewports share a single browser process and page load (~10x faster than
/// cold-spawning Chrome per viewport), falling back automatically to parallel one-shot CLI capture
/// if CDP is unavailable.
pub async fn capture_webpage_screenshot(
    gallery_dir: &Path,
    url: &str,
    viewport: &str,
) -> Result<Vec<CapturedScreenshot>, String> {
    let clean_url = url.trim();
    if !(clean_url.starts_with("http://") || clean_url.starts_with("https://")) {
        return Err(format!(
            "Screenshot URL must start with http:// or https:// (got {clean_url:?})"
        ));
    }
    let chrome = resolve_chrome_binary()
        .ok_or_else(|| "Headless Chrome/Chromium binary not found on Mac".to_string())?;
    fs::create_dir_all(gallery_dir)
        .map_err(|e| format!("Failed to create {}: {e}", gallery_dir.display()))?;

    let targets = resolve_viewports(viewport);
    let ts = Utc::now().timestamp_millis();

    match warm_chrome::capture_via_warm_chrome(&chrome, gallery_dir, clean_url, &targets, ts).await
    {
        Ok(shots) => Ok(shots),
        Err(cdp_err) if cdp_err.starts_with("Navigation failed for ") => Err(cdp_err),
        Err(cdp_err) => {
            tracing::warn!("Warm CDP screenshot failed ({cdp_err}); falling back to headless CLI");
            capture_via_cli_fallback(&chrome, gallery_dir, clean_url, &targets, ts).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn resolves_desktop_mobile_and_both_viewports() {
        assert_eq!(resolve_viewports("desktop"), vec![DESKTOP_VP]);
        assert_eq!(resolve_viewports("iPhone"), vec![MOBILE_VP]);
        assert_eq!(resolve_viewports("both"), vec![DESKTOP_VP, MOBILE_VP]);
    }

    fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
        if bytes.len() < 24 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
            return None;
        }
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        Some((w, h))
    }

    #[tokio::test]
    async fn warm_cdp_captures_both_viewports_with_exact_dimensions_and_reuses_browser() {
        if resolve_chrome_binary().is_none() {
            return;
        }

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let html = concat!(
                "<!doctype html><html><head><meta charset=utf-8><style>",
                "body{margin:0;background:#0f172a;color:#fff;font:20px sans-serif}",
                "@media(max-width:500px){body{background:#dc2626}}",
                "</style></head><body><div id=out>Loading...</div><script>",
                "fetch('/data').then(r=>r.text()).then(t=>{document.getElementById('out').textContent=t;});",
                "</script></body></html>"
            );
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut req_buf = [0u8; 2048];
                    let n = sock.read(&mut req_buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&req_buf[..n]);
                    let (ctype, body) = if req.starts_with("GET /data ") {
                        ("text/plain", "Hydrated OK")
                    } else {
                        ("text/html; charset=utf-8", html)
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });

        let dir = std::env::temp_dir().join(format!(
            "subcore_ss_e2e_{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let url = format!("http://{addr}/");

        // Capture #1 (cold browser boot)
        let first = capture_webpage_screenshot(&dir, &url, "both").await.unwrap();
        assert_eq!(first.len(), 2);
        assert_eq!((first[0].viewport.as_str(), first[1].viewport.as_str()), ("desktop", "mobile"));
        let desk_png = fs::read(&first[0].local_path).unwrap();
        let mob_png = fs::read(&first[1].local_path).unwrap();
        assert_eq!(png_dimensions(&desk_png), Some((1440, 900)));
        assert_eq!(png_dimensions(&mob_png), Some((390, 844)));
        assert_ne!(desk_png, mob_png);

        // Capture #2 (warm browser reuse after reset_tab_idle -> about:blank)
        let t_warm = Instant::now();
        let second = capture_webpage_screenshot(&dir, &url, "both").await.unwrap();
        let warm_ms = t_warm.elapsed().as_millis();
        assert_eq!(second.len(), 2);
        let desk_png2 = fs::read(&second[0].local_path).unwrap();
        let mob_png2 = fs::read(&second[1].local_path).unwrap();
        assert_eq!(png_dimensions(&desk_png2), Some((1440, 900)));
        assert_eq!(png_dimensions(&mob_png2), Some((390, 844)));
        // Warm capture must render the same hydrated page (not a stale about:blank frame).
        assert_eq!(desk_png, desk_png2);
        assert_eq!(mob_png, mob_png2);
        assert!(warm_ms < 2500, "warm CDP capture should be fast (got {warm_ms}ms)");

        // Navigation errors should return immediately without poisoning the warm browser.
        let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_port = closed.local_addr().unwrap().port();
        drop(closed);
        let nav_err = capture_webpage_screenshot(
            &dir,
            &format!("http://127.0.0.1:{closed_port}/"),
            "desktop",
        )
        .await
        .unwrap_err();
        assert!(nav_err.starts_with("Navigation failed for "), "got {nav_err}");
        let third = capture_webpage_screenshot(&dir, &url, "desktop").await.unwrap();
        assert_eq!(third.len(), 1);
        assert_eq!(fs::read(&third[0].local_path).unwrap(), desk_png);

        shutdown_screenshot_browser().await;
        server.abort();
        let _ = fs::remove_dir_all(&dir);
    }
}
