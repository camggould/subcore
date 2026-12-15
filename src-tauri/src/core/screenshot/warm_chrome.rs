use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use chrono::Utc;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;
use tokio::time::timeout;

use super::cdp_ws::{extract_devtools_ws_url, CdpWs};
use super::{CapturedScreenshot, ViewportSpec, CAPTURE_TIMEOUT, CHROME_COMMON_FLAGS};

const BROWSER_BOOT_TIMEOUT: Duration = Duration::from_secs(10);
const POST_LOAD_NETWORK_SETTLE: Duration = Duration::from_millis(1200);
const FONTS_AND_PAINT_TIMEOUT: Duration = Duration::from_millis(600);
const RESIZE_PAINT_TIMEOUT: Duration = Duration::from_millis(150);
const IDLE_BROWSER_TTL: Duration = Duration::from_secs(120);
const IDLE_REAPER_POLL: Duration = Duration::from_secs(30);

fn str_field<'a>(v: Option<&'a Value>, key: &str) -> Option<&'a str> {
    v.and_then(|obj| obj.get(key)).and_then(Value::as_str)
}

fn cleanup_profile_dir_best_effort(dir: PathBuf) {
    if !dir.exists() || fs::remove_dir_all(&dir).is_ok() {
        return;
    }
    // Chrome child processes may still flush files into Default/ for ~20-100ms after SIGKILL.
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(async move {
            for delay_ms in [80_u64, 250] {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                if !dir.exists() || fs::remove_dir_all(&dir).is_ok() {
                    break;
                }
            }
        });
    }
}

struct WarmChrome {
    child: Child,
    user_data_dir: PathBuf,
    chrome_path: PathBuf,
    ws: CdpWs,
    session_id: String,
    current_viewport: Option<ViewportSpec>,
    last_loader_id: Option<String>,
    next_id: u64,
    last_used: Instant,
}

impl Drop for WarmChrome {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
        cleanup_profile_dir_best_effort(self.user_data_dir.clone());
    }
}

impl WarmChrome {
    async fn spawn(chrome_path: &Path) -> Result<Self, String> {
        static PROFILE_SEQ: AtomicU64 = AtomicU64::new(1);
        let seq = PROFILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let user_data_dir = std::env::temp_dir().join(format!(
            "subcore-chrome-{}-{}-{seq}",
            std::process::id(),
            Utc::now().timestamp_millis()
        ));
        fs::create_dir_all(&user_data_dir)
            .map_err(|e| format!("Failed to create Chrome profile dir: {e}"))?;

        let mut child = Command::new(chrome_path)
            .args(CHROME_COMMON_FLAGS)
            .args([
                "--disable-background-timer-throttling",
                "--disable-backgrounding-occluded-windows",
                "--disable-renderer-backgrounding",
                "--remote-debugging-port=0",
                &format!("--user-data-dir={}", user_data_dir.display()),
                "about:blank",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| {
                let _ = fs::remove_dir_all(&user_data_dir);
                format!("Failed to spawn warm headless Chrome: {e}")
            })?;

        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| "Chrome stderr pipe unavailable".to_string())?;
        let mut reader = BufReader::new(stderr);
        let ws_url = timeout(BROWSER_BOOT_TIMEOUT, async {
            let mut line = String::new();
            loop {
                line.clear();
                let n = reader
                    .read_line(&mut line)
                    .await
                    .map_err(|e| format!("Failed reading Chrome stderr: {e}"))?;
                if n == 0 {
                    return Err("Chrome exited before exposing DevTools endpoint".to_string());
                }
                if let Some(url) = extract_devtools_ws_url(&line) {
                    return Ok(url);
                }
            }
        })
        .await
        .map_err(|_| "Timed out waiting for Chrome DevTools endpoint".to_string())??;

        // Keep draining Chrome stderr so the OS pipe buffer never stalls the browser process.
        tokio::spawn(async move {
            let mut sink = [0u8; 4096];
            while let Ok(n) = reader.read(&mut sink).await {
                if n == 0 {
                    break;
                }
            }
        });

        let ws = CdpWs::connect(&ws_url).await?;
        let mut browser = Self {
            child,
            user_data_dir,
            chrome_path: chrome_path.to_path_buf(),
            ws,
            session_id: String::new(),
            current_viewport: None,
            last_loader_id: None,
            next_id: 1,
            last_used: Instant::now(),
        };
        browser.init_page_session().await?;
        Ok(browser)
    }

    fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    async fn shutdown(mut self) {
        let _ = self.child.kill().await;
        cleanup_profile_dir_best_effort(self.user_data_dir.clone());
    }

    async fn call(
        &mut self,
        method: &str,
        params: Value,
        session_id: Option<&str>,
    ) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let mut msg = json!({ "id": id, "method": method });
        if !params.is_null() {
            msg["params"] = params;
        }
        if let Some(sid) = session_id {
            msg["sessionId"] = Value::String(sid.to_string());
        }
        self.ws.send_json(&msg).await?;
        loop {
            let ev = self.ws.recv_json().await?;
            if ev.get("id").and_then(Value::as_u64) == Some(id) {
                if let Some(err) = ev.get("error") {
                    return Err(format!("CDP {method} failed: {err}"));
                }
                return Ok(ev.get("result").cloned().unwrap_or(Value::Null));
            }
        }
    }

    async fn init_page_session(&mut self) -> Result<(), String> {
        let targets = self.call("Target.getTargets", Value::Null, None).await?;
        let mut page_id = targets
            .get("targetInfos")
            .and_then(Value::as_array)
            .and_then(|arr| {
                arr.iter().find_map(|t| {
                    (str_field(Some(t), "type") == Some("page"))
                        .then(|| str_field(Some(t), "targetId").map(str::to_string))
                        .flatten()
                })
            });

        if page_id.is_none() {
            let created = self
                .call("Target.createTarget", json!({ "url": "about:blank" }), None)
                .await?;
            page_id = str_field(Some(&created), "targetId").map(str::to_string);
        }
        let target_id =
            page_id.ok_or_else(|| "Unable to acquire headless Chrome page target".to_string())?;
        let attached = self
            .call(
                "Target.attachToTarget",
                json!({ "targetId": target_id, "flatten": true }),
                None,
            )
            .await?;
        let sid = str_field(Some(&attached), "sessionId")
            .ok_or_else(|| "CDP Target.attachToTarget returned no sessionId".to_string())?
            .to_string();

        self.call("Page.enable", Value::Null, Some(&sid)).await?;
        self.call("Page.setLifecycleEventsEnabled", json!({ "enabled": true }), Some(&sid))
            .await?;
        self.call("Network.enable", Value::Null, Some(&sid)).await?;
        self.call("Network.setCacheDisabled", json!({ "cacheDisabled": true }), Some(&sid))
            .await?;
        self.session_id = sid;
        Ok(())
    }

    async fn set_viewport(&mut self, vp: ViewportSpec) -> Result<(), String> {
        if self.current_viewport == Some(vp) {
            return Ok(());
        }
        let sid = self.session_id.clone();
        self.call(
            "Emulation.setDeviceMetricsOverride",
            json!({ "width": vp.width, "height": vp.height, "deviceScaleFactor": 1, "mobile": false }),
            Some(&sid),
        )
        .await?;
        self.current_viewport = Some(vp);
        Ok(())
    }

    async fn wait_eval(&mut self, expr: &str, cap: Duration) {
        let sid = self.session_id.clone();
        let _ = timeout(
            cap,
            self.call(
                "Runtime.evaluate",
                json!({ "expression": expr, "awaitPromise": true, "returnByValue": true }),
                Some(&sid),
            ),
        )
        .await;
    }

    async fn navigate_and_settle(&mut self, url: &str) -> Result<(), String> {
        let sid = self.session_id.clone();
        let prev_loader = self.last_loader_id.clone();
        let nav_id = self.next_id;
        self.next_id += 1;
        self.ws
            .send_json(&json!({
                "id": nav_id,
                "method": "Page.navigate",
                "params": { "url": url },
                "sessionId": sid,
            }))
            .await?;

        let mut loader_id: Option<String> = None;
        let mut seen_load_loaders: HashSet<String> = HashSet::new();
        let mut nav_acked = false;
        let mut loaded = false;
        let mut load_at: Option<Instant> = None;
        let mut in_flight: HashMap<String, Option<String>> = HashMap::new();

        loop {
            let active_requests = in_flight.values().any(|req_loader| {
                prev_loader.is_none() || req_loader.as_deref() != prev_loader.as_deref()
            });
            if nav_acked && loaded && !active_requests {
                break;
            }
            let ev = if let Some(t_load) = load_at {
                let remaining = POST_LOAD_NETWORK_SETTLE.saturating_sub(t_load.elapsed());
                if remaining.is_zero() {
                    break;
                }
                match timeout(remaining, self.ws.recv_json()).await {
                    Ok(res) => res?,
                    Err(_) => break,
                }
            } else {
                self.ws.recv_json().await?
            };

            if ev.get("id").and_then(Value::as_u64) == Some(nav_id) {
                if let Some(err) = ev.get("error") {
                    return Err(format!("CDP Page.navigate failed: {err}"));
                }
                let result = ev.get("result");
                if let Some(err_txt) = str_field(result, "errorText") {
                    return Err(format!("Navigation failed for {url}: {err_txt}"));
                }
                loader_id = str_field(result, "loaderId").map(str::to_string);
                nav_acked = true;
                let already_loaded = match loader_id.as_deref() {
                    None => true,
                    Some(lid) => seen_load_loaders.contains(lid),
                };
                if already_loaded {
                    loaded = true;
                    load_at.get_or_insert_with(Instant::now);
                }
                continue;
            }

            if str_field(Some(&ev), "sessionId") != Some(sid.as_str()) {
                continue;
            }
            let params = ev.get("params");
            match str_field(Some(&ev), "method").unwrap_or("") {
                "Network.requestWillBeSent" => {
                    let rtype = str_field(params, "type").unwrap_or("");
                    let req_url = str_field(params.and_then(|p| p.get("request")), "url")
                        .unwrap_or("");
                    if matches!(rtype, "EventSource" | "WebSocket")
                        || req_url.starts_with("data:")
                        || req_url.starts_with("about:")
                    {
                        continue;
                    }
                    if let Some(rid) = str_field(params, "requestId") {
                        in_flight.insert(
                            rid.to_string(),
                            str_field(params, "loaderId").map(str::to_string),
                        );
                    }
                }
                "Network.loadingFinished" | "Network.loadingFailed" => {
                    if let Some(rid) = str_field(params, "requestId") {
                        in_flight.remove(rid);
                    }
                }
                "Page.lifecycleEvent" if str_field(params, "name") == Some("load") => {
                    let ev_loader = str_field(params, "loaderId");
                    if let Some(el) = ev_loader {
                        seen_load_loaders.insert(el.to_string());
                    }
                    if nav_acked && loader_id.is_some() && ev_loader == loader_id.as_deref() {
                        loaded = true;
                        load_at.get_or_insert_with(Instant::now);
                    }
                }
                _ => {}
            }
        }

        self.last_loader_id = loader_id;
        // Wait for web fonts plus one animation frame so fetch/DOM updates commit before capture.
        self.wait_eval(
            "(document.fonts ? document.fonts.ready : Promise.resolve()).then(() => new Promise(r => requestAnimationFrame(() => r(true))))",
            FONTS_AND_PAINT_TIMEOUT,
        )
        .await;
        Ok(())
    }

    async fn capture_png(&mut self) -> Result<Vec<u8>, String> {
        let sid = self.session_id.clone();
        let res = self
            .call(
                "Page.captureScreenshot",
                json!({ "format": "png", "optimizeForSpeed": true }),
                Some(&sid),
            )
            .await?;
        let b64 = str_field(Some(&res), "data")
            .ok_or_else(|| "CDP Page.captureScreenshot returned no image data".to_string())?;
        BASE64
            .decode(b64)
            .map_err(|e| format!("Failed to decode screenshot PNG base64: {e}"))
    }

    async fn reset_tab_idle(&mut self) {
        let sid = self.session_id.clone();
        let _ = self.call("Network.clearBrowserCookies", Value::Null, Some(&sid)).await;
        if let Ok(res) = self
            .call("Page.navigate", json!({ "url": "about:blank" }), Some(&sid))
            .await
        {
            if let Some(lid) = str_field(Some(&res), "loaderId") {
                self.last_loader_id = Some(lid.to_string());
            }
        }
    }

    async fn capture_viewports(
        &mut self,
        gallery_dir: &Path,
        url: &str,
        targets: &[ViewportSpec],
        ts: i64,
    ) -> Result<Vec<CapturedScreenshot>, String> {
        if targets.is_empty() {
            return Ok(Vec::new());
        }
        self.set_viewport(targets[0]).await?;
        self.navigate_and_settle(url).await?;

        let mut shots = Vec::with_capacity(targets.len());
        for (idx, vp) in targets.iter().enumerate() {
            if idx > 0 {
                self.set_viewport(*vp).await?;
                self.wait_eval(
                    "new Promise(r => requestAnimationFrame(() => r(true)))",
                    RESIZE_PAINT_TIMEOUT,
                )
                .await;
            }
            let png_bytes = self.capture_png().await?;
            let fname = format!("deploy-{}-{ts}.png", vp.label);
            let dest = gallery_dir.join(&fname);
            tokio::fs::write(&dest, &png_bytes)
                .await
                .map_err(|e| format!("Failed to write screenshot {}: {e}", dest.display()))?;
            let abs = dest.canonicalize().unwrap_or(dest);
            shots.push(CapturedScreenshot {
                viewport: vp.label.to_string(),
                url: url.to_string(),
                local_path: abs,
                gallery_url: format!("/gallery/{fname}"),
            });
        }

        self.reset_tab_idle().await;
        self.last_used = Instant::now();
        Ok(shots)
    }
}

fn warm_browser_slot() -> &'static Arc<Mutex<Option<WarmChrome>>> {
    static SLOT: OnceLock<Arc<Mutex<Option<WarmChrome>>>> = OnceLock::new();
    SLOT.get_or_init(|| Arc::new(Mutex::new(None)))
}

fn ensure_idle_reaper_started() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
    {
        let slot = Arc::clone(warm_browser_slot());
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(IDLE_REAPER_POLL);
            ticker.tick().await;
            loop {
                ticker.tick().await;
                let stale = slot.try_lock().ok().and_then(|mut guard| {
                    let expired = guard
                        .as_ref()
                        .map(|b| b.last_used.elapsed() >= IDLE_BROWSER_TTL)
                        .unwrap_or(false);
                    expired.then(|| guard.take()).flatten()
                });
                if let Some(browser) = stale {
                    browser.shutdown().await;
                }
            }
        });
    }
}

/// Gracefully shuts down the persistent headless Chrome screenshot daemon (if running).
pub async fn shutdown_screenshot_browser() {
    let browser = {
        let mut guard = warm_browser_slot().lock().await;
        guard.take()
    };
    if let Some(browser) = browser {
        browser.shutdown().await;
    }
}

pub(super) async fn capture_via_warm_chrome(
    chrome: &Path,
    gallery_dir: &Path,
    url: &str,
    targets: &[ViewportSpec],
    ts: i64,
) -> Result<Vec<CapturedScreenshot>, String> {
    ensure_idle_reaper_started();
    let mut guard = warm_browser_slot().lock().await;

    for attempt in 0..2 {
        let needs_spawn = match guard.as_mut() {
            Some(existing) => !existing.is_alive() || existing.chrome_path != chrome,
            None => true,
        };
        if needs_spawn {
            if let Some(old) = guard.take() {
                old.shutdown().await;
            }
            *guard = Some(WarmChrome::spawn(chrome).await?);
        }

        let browser = guard.as_mut().expect("warm Chrome initialized");
        match timeout(
            CAPTURE_TIMEOUT,
            browser.capture_viewports(gallery_dir, url, targets, ts),
        )
        .await
        {
            Ok(Ok(shots)) => return Ok(shots),
            Ok(Err(err)) => {
                // Navigation errors (e.g. connection refused) are page errors, not browser crashes.
                if err.starts_with("Navigation failed for ") {
                    browser.reset_tab_idle().await;
                    browser.last_used = Instant::now();
                    return Err(err);
                }
                if let Some(dead) = guard.take() {
                    dead.shutdown().await;
                }
                if attempt == 1 {
                    return Err(err);
                }
            }
            Err(_) => {
                if let Some(hung) = guard.take() {
                    hung.shutdown().await;
                }
                return Err(format!("Chrome screenshot timed out for {url}"));
            }
        }
    }
    Err(format!("Chrome screenshot failed for {url}"))
}
