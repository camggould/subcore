use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

use serde::{Deserialize, Serialize};

/// User-configurable interactive sandbox / co-dev lab registered in `data/subcore.config.json`
/// (gitignored). Keeps the open-source repo free of any hardcoded personal projects while letting
/// users (or the companion, strictly on explicit user request) attach as many interactive sandboxes
/// as they want.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct SandboxAppConfig {
    /// Safe URL/directory slug, e.g. `"organism"` or `"synth-lab"`.
    pub id: String,
    /// Human display name shown in the Sandboxes tab & iOS switcher.
    pub name: String,
    /// Short 1-line description of what lives in this sandbox.
    pub description: Option<String>,
    /// Optional git repo (e.g. `"owner/repo"`).
    pub repo: Option<String>,
    /// Subdirectory inside `data/sandbox/` (mounted at `/workspace/<dir>`).
    pub dir: String,
    /// Relative hub URL to embed/open, e.g. `"/sandbox/my-lab/index.html"` or `"/sandbox-api/9008/"`.
    pub entry_url: String,
    /// Optional verification/benchmark shell command run inside `data/sandbox/<dir>` (e.g. `"node bench.mjs"`).
    pub bench_cmd: Option<String>,
    /// Optional lightweight headless tick command run periodically when UI is closed (e.g. `"node step_headless.mjs"`).
    pub tick_cmd: Option<String>,
    /// Optional project protocol / rules shown to the companion when working in this sandbox.
    pub instructions: Option<String>,
}

pub fn sanitize_sandbox_slug(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.trim().to_ascii_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_dash = false;
        } else if (ch == '-' || ch == '_' || ch.is_whitespace()) && !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    trimmed.chars().take(48).collect()
}

pub fn sanitize_sandbox_entry_url(dir: &str, raw: Option<&str>) -> String {
    let fallback = format!("/sandbox/{dir}/index.html");
    let Some(s) = raw.map(str::trim).filter(|v| !v.is_empty()) else {
        return fallback;
    };
    if s.starts_with("/sandbox/") || s.starts_with("/sandbox-api/") {
        if s.contains("..") {
            return fallback;
        }
        return s.to_string();
    }
    if s.starts_with("http://") || s.starts_with("https://") {
        return s.to_string();
    }
    let rel = s.trim_start_matches('/');
    if rel.is_empty() || rel.contains("..") {
        fallback
    } else {
        format!("/sandbox/{dir}/{rel}")
    }
}

/// Persistent JSON configuration saved at `./data/subcore.config.json` (gitignored)
/// and editable directly through the Mac app onboarding flow & Hub Settings.
///
/// Precedence:
/// 1. Explicit runtime changes saved via the Mac app (`subcore.config.json`)
/// 2. Environment variables / `.env`
/// 3. Clean, generic defaults (safe for any fresh install)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SubcoreFileConfig {
    #[serde(default)]
    pub onboarding_completed: bool,
    #[serde(default)]
    pub user_name: Option<String>,
    #[serde(default)]
    pub agent_name: Option<String>,
    #[serde(default)]
    pub agent_tagline: Option<String>,
    /// Cortical LLM backend: "auto" | "agy" | "openai_compat" | "anthropic"
    #[serde(default)]
    pub cortex_provider: Option<String>,
    /// Base URL for OpenAI-compatible cortex (OpenAI, OpenRouter, Ollama, LM Studio, MLX)
    #[serde(default)]
    pub cortex_api_url: Option<String>,
    #[serde(default)]
    pub cortex_api_key: Option<String>,
    #[serde(default)]
    pub cortex_model: Option<String>,
    #[serde(default)]
    pub agy_bin: Option<String>,
    #[serde(default)]
    pub agy_model: Option<String>,
    #[serde(default)]
    pub agy_effort: Option<String>,
    /// Local Layer-2 reflex model (blank = Apple ~3B FoundationModel on macOS)
    #[serde(default)]
    pub small_llm_url: Option<String>,
    #[serde(default)]
    pub small_llm_model: Option<String>,
    #[serde(default)]
    pub small_llm_api_key: Option<String>,
    #[serde(default)]
    pub mock_hardware: Option<bool>,
    #[serde(default)]
    pub api_port: Option<u16>,
    #[serde(default)]
    pub latitude: Option<f64>,
    #[serde(default)]
    pub longitude: Option<f64>,
    #[serde(default)]
    pub bsky_handle: Option<String>,
    #[serde(default)]
    pub bsky_app_password: Option<String>,
    #[serde(default)]
    pub bsky_pds_url: Option<String>,
    #[serde(default)]
    pub bsky_enabled: Option<bool>,
    #[serde(default)]
    pub totem_url: Option<String>,
    #[serde(default)]
    pub totem_token: Option<String>,
    #[serde(default)]
    pub totem_arrival_scene: Option<String>,
    #[serde(default)]
    pub wiz_bulb_ips: Option<Vec<String>>,
    #[serde(default)]
    pub sandbox_github_repo: Option<String>,
    #[serde(default)]
    pub sandbox_deploy_url: Option<String>,
    #[serde(default)]
    pub ntfy_topic_url: Option<String>,
    #[serde(default)]
    pub ios_ingest_token: Option<String>,
    #[serde(default)]
    pub apns_bundle_id: Option<String>,
    #[serde(default)]
    pub sandboxes: Vec<SandboxAppConfig>,
}

static RUNTIME_CONFIG: OnceLock<RwLock<SubcoreFileConfig>> = OnceLock::new();

fn runtime_lock() -> &'static RwLock<SubcoreFileConfig> {
    RUNTIME_CONFIG.get_or_init(|| RwLock::new(SubcoreFileConfig::default()))
}

pub fn current_runtime_config() -> SubcoreFileConfig {
    runtime_lock()
        .read()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub fn set_runtime_config(cfg: SubcoreFileConfig) {
    if let Ok(mut g) = runtime_lock().write() {
        *g = cfg;
    }
}

pub fn current_user_name() -> String {
    let rt = current_runtime_config();
    clean_opt(&rt.user_name)
        .or_else(|| non_empty_env("USER_NAME"))
        .unwrap_or_else(|| "User".to_string())
}

pub fn current_agent_name() -> String {
    let rt = current_runtime_config();
    clean_opt(&rt.agent_name)
        .or_else(|| non_empty_env("AGENT_NAME"))
        .unwrap_or_else(|| "Subcore".to_string())
}

pub fn load_file_config(path: &Path) -> SubcoreFileConfig {
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<SubcoreFileConfig>(&raw).ok())
        .unwrap_or_default()
}

pub fn save_file_config(path: &Path, cfg: &SubcoreFileConfig) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create config directory: {e}"))?;
    }
    let json = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("failed to serialize config: {e}"))?;
    fs::write(path, json).map_err(|e| format!("failed to write {}: {e}", path.display()))?;
    set_runtime_config(cfg.clone());
    Ok(())
}

pub fn upsert_sandbox_config(
    config_path: &Path,
    sandbox_root: &Path,
    mut entry: SandboxAppConfig,
) -> Result<SandboxAppConfig, String> {
    let slug = sanitize_sandbox_slug(if entry.id.trim().is_empty() {
        &entry.name
    } else {
        &entry.id
    });
    if slug.is_empty() {
        return Err("Sandbox id/name must contain at least one letter or digit.".to_string());
    }
    let dir = sanitize_sandbox_slug(if entry.dir.trim().is_empty() {
        &slug
    } else {
        &entry.dir
    });
    if dir.is_empty() || dir == "site" || dir == "studies" {
        return Err(format!("Reserved or invalid sandbox directory: {dir:?}"));
    }
    let name = if entry.name.trim().is_empty() {
        slug.clone()
    } else {
        entry.name.trim().chars().take(64).collect()
    };
    entry.id = slug.clone();
    entry.name = name;
    entry.dir = dir.clone();
    entry.entry_url = sanitize_sandbox_entry_url(&dir, Some(&entry.entry_url));
    entry.description = clean_opt(&entry.description);
    entry.repo = clean_opt(&entry.repo);
    entry.bench_cmd = clean_opt(&entry.bench_cmd);
    entry.tick_cmd = clean_opt(&entry.tick_cmd);
    entry.instructions = clean_opt(&entry.instructions);

    let target_dir = sandbox_root.join(&dir);
    let _ = fs::create_dir_all(&target_dir);

    let mut cfg = load_file_config(config_path);
    if let Some(existing) = cfg.sandboxes.iter_mut().find(|s| s.id == slug) {
        *existing = entry.clone();
    } else {
        cfg.sandboxes.push(entry.clone());
    }
    save_file_config(config_path, &cfg)?;
    Ok(entry)
}

pub fn remove_sandbox_config(config_path: &Path, id: &str) -> Result<bool, String> {
    let slug = sanitize_sandbox_slug(id);
    let mut cfg = load_file_config(config_path);
    let before = cfg.sandboxes.len();
    cfg.sandboxes.retain(|s| s.id != slug);
    let removed = cfg.sandboxes.len() != before;
    if removed {
        save_file_config(config_path, &cfg)?;
    }
    Ok(removed)
}

fn clean_opt(s: &Option<String>) -> Option<String> {
    s.as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(String::from)
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub config_path: PathBuf,
    pub user_name: String,
    pub default_agent_name: String,
    pub cortex_provider: String,
    pub cortex_api_url: Option<String>,
    pub cortex_api_key: Option<String>,
    pub cortex_model: Option<String>,
    pub mock_hardware: bool,
    pub db_path: PathBuf,
    pub dreams_path: PathBuf,
    pub scratchpad_path: PathBuf,
    pub persona_memory_path: PathBuf,
    pub inner_notebook_path: PathBuf,
    pub sandbox_dir: PathBuf,
    pub gallery_dir: PathBuf,
    pub local_cpu_watts: f64,
    pub api_port: u16,
    pub tick_interval_sec: u64,
    pub coros_poll_interval_min: u64,
    pub wiz_bulb_ips: Vec<String>,
    pub agy_bin: String,
    pub agy_model: String,
    pub agy_effort: String,
    pub agy_timeout_sec: u64,
    pub ema_alpha: f64,
    // Stage 1: Phone-first ingest, solar anchoring, and Motor Cortex actuators
    pub ios_ingest_token: Option<String>,
    pub ntfy_topic_url: Option<String>,
    pub ntfy_token: Option<String>,
    // Native Apple Push Notification service (APNs)
    pub apns_key_path: Option<PathBuf>,
    pub apns_key_id: Option<String>,
    pub apns_team_id: Option<String>,
    pub apns_bundle_id: String,
    pub focus_shortcut_on: String,
    pub focus_shortcut_off: String,
    pub home_arrival_wiz_brightness: i64,
    pub home_arrival_wiz_temp: i64,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    // Anomaly Totem Smart Home Hub (local Rust CLI + daemon)
    pub totem_bin: String,
    pub totem_url: Option<String>,
    pub totem_token: Option<String>,
    pub totem_arrival_scene: Option<String>,
    // Repo-scoped GitHub / Vercel deploy repo mounted inside sandbox
    pub sandbox_github_repo: Option<String>,
    pub sandbox_deploy_url: Option<String>,
    // Autonomous Creative Studio Loop (higher effort + multi-step self-iteration)
    pub creative_effort: String,
    pub creative_timeout_sec: u64,
    pub creative_max_steps: usize,
    // Pluggable Local Small Reflex Model (Linux/Docker Ollama or llama.cpp OpenAI-compatible
    // endpoint; defaults to macOS Apple ~3B FoundationModel when unset)
    pub small_llm_url: Option<String>,
    pub small_llm_model: String,
    pub small_llm_api_key: Option<String>,
    // Dedicated Bluesky (AT Protocol) independent social life
    pub bsky_handle: Option<String>,
    pub bsky_app_password: Option<String>,
    pub bsky_pds_url: String,
    pub bsky_enabled: bool,
    // Extensible user-registered sandboxes / interactive co-dev labs
    pub sandboxes: Vec<SandboxAppConfig>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            config_path: PathBuf::from("./data/subcore.config.json"),
            user_name: "User".to_string(),
            default_agent_name: "Subcore".to_string(),
            cortex_provider: "auto".to_string(),
            cortex_api_url: None,
            cortex_api_key: None,
            cortex_model: None,
            mock_hardware: true,
            db_path: PathBuf::from("./data/subcortical.db"),
            dreams_path: PathBuf::from("./data/dreams.md"),
            scratchpad_path: PathBuf::from("./data/scratchpad.md"),
            persona_memory_path: PathBuf::from("./data/persona_memory.md"),
            inner_notebook_path: PathBuf::from("./data/inner_notebook.md"),
            sandbox_dir: PathBuf::from("./data/sandbox"),
            gallery_dir: PathBuf::from("./data/gallery"),
            local_cpu_watts: 0.6,
            api_port: 8080,
            tick_interval_sec: 30,
            coros_poll_interval_min: 15,
            wiz_bulb_ips: Vec::new(),
            agy_bin: "agy".to_string(),
            agy_model: String::new(),
            agy_effort: "low".to_string(),
            agy_timeout_sec: 60,
            ema_alpha: 0.15,
            ios_ingest_token: None,
            ntfy_topic_url: None,
            ntfy_token: None,
            apns_key_path: None,
            apns_key_id: None,
            apns_team_id: None,
            apns_bundle_id: "com.subcore.companion".to_string(),
            focus_shortcut_on: "Subcore Evening DND".to_string(),
            focus_shortcut_off: "Subcore Focus Off".to_string(),
            home_arrival_wiz_brightness: 120,
            home_arrival_wiz_temp: 2700,
            latitude: None,
            longitude: None,
            totem_bin: "totem".to_string(),
            totem_url: None,
            totem_token: None,
            totem_arrival_scene: None,
            sandbox_github_repo: None,
            sandbox_deploy_url: None,
            creative_effort: "high".to_string(),
            creative_timeout_sec: 300,
            creative_max_steps: 40,
            small_llm_url: None,
            small_llm_model: "qwen2.5:3b".to_string(),
            small_llm_api_key: None,
            bsky_handle: None,
            bsky_app_password: None,
            bsky_pds_url: "https://bsky.social".to_string(),
            bsky_enabled: true,
            sandboxes: Vec::new(),
        }
    }
}

fn non_empty_env(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn default_data_dir() -> PathBuf {
    if let Some(dir) = non_empty_env("SUBCORE_DATA_DIR") {
        let p = PathBuf::from(dir);
        let _ = fs::create_dir_all(&p);
        return p;
    }
    // In a source checkout, keep local ./data right beside the repo
    if Path::new("./web/index.html").is_file() || Path::new("./src-tauri/Cargo.toml").is_file() {
        return PathBuf::from("./data");
    }
    // When launched as a packaged macOS .app bundle (/Applications/Subcore.app),
    // store all private companion state inside ~/Library/Application Support/Subcore
    if let Ok(home) = env::var("HOME") {
        let dir = if cfg!(target_os = "macos") {
            PathBuf::from(home).join("Library/Application Support/Subcore")
        } else {
            PathBuf::from(home).join(".local/share/subcore")
        };
        let _ = fs::create_dir_all(&dir);
        return dir;
    }
    PathBuf::from("./data")
}

/// Resolves the `web/` frontend directory for the Axum companion HTTP server (`:8080`),
/// working identically in both source checkouts (`./web`) and packaged macOS `.app` bundles.
pub fn resolve_web_dir() -> PathBuf {
    if Path::new("./web/index.html").is_file() {
        return PathBuf::from("./web");
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(macos_dir) = exe.parent() {
            let candidates = [
                macos_dir.join("../Resources/_up_/web"),
                macos_dir.join("../Resources/web"),
                macos_dir.join("web"),
            ];
            for c in candidates {
                if c.join("index.html").is_file() {
                    return c;
                }
            }
        }
    }
    PathBuf::from("./web")
}

impl Settings {
    pub fn load() -> Self {
        let _ = dotenvy::dotenv();
        let data_dir = default_data_dir();
        let _ = dotenvy::from_path(data_dir.join(".env"));

        let config_path = PathBuf::from(
            non_empty_env("SUBCORE_CONFIG_PATH")
                .unwrap_or_else(|| data_dir.join("subcore.config.json").to_string_lossy().into_owned()),
        );
        let file_cfg = load_file_config(&config_path);
        set_runtime_config(file_cfg.clone());

        let user_name = clean_opt(&file_cfg.user_name)
            .or_else(|| non_empty_env("USER_NAME"))
            .unwrap_or_else(|| "User".to_string());
        let default_agent_name = clean_opt(&file_cfg.agent_name)
            .or_else(|| non_empty_env("AGENT_NAME"))
            .unwrap_or_else(|| "Subcore".to_string());

        let cortex_provider = clean_opt(&file_cfg.cortex_provider)
            .or_else(|| non_empty_env("CORTEX_PROVIDER"))
            .unwrap_or_else(|| "auto".to_string());
        let cortex_api_url =
            clean_opt(&file_cfg.cortex_api_url).or_else(|| non_empty_env("CORTEX_API_URL"));
        let cortex_api_key = clean_opt(&file_cfg.cortex_api_key)
            .or_else(|| non_empty_env("CORTEX_API_KEY"))
            .or_else(|| non_empty_env("OPENAI_API_KEY"))
            .or_else(|| non_empty_env("ANTHROPIC_API_KEY"));
        let cortex_model =
            clean_opt(&file_cfg.cortex_model).or_else(|| non_empty_env("CORTEX_MODEL"));

        let mock_hardware = file_cfg
            .mock_hardware
            .or_else(|| {
                env::var("MOCK_HARDWARE")
                    .ok()
                    .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            })
            .unwrap_or(true);

        let db_path = env::var("DB_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|_| data_dir.join("subcortical.db"));
        let dreams_path = env::var("DREAMS_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|_| data_dir.join("dreams.md"));
        let scratchpad_path = env::var("SCRATCHPAD_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|_| data_dir.join("scratchpad.md"));
        let persona_memory_path = env::var("PERSONA_MEMORY_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|_| data_dir.join("persona_memory.md"));
        let inner_notebook_path = env::var("INNER_NOTEBOOK_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|_| data_dir.join("inner_notebook.md"));
        let sandbox_dir = env::var("SANDBOX_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| data_dir.join("sandbox"));
        let gallery_dir = env::var("GALLERY_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| data_dir.join("gallery"));
        let local_cpu_watts = env::var("LOCAL_CPU_WATTS")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|&v| v > 0.05 && v < 100.0)
            .unwrap_or(0.6);
        let api_port = file_cfg
            .api_port
            .filter(|&v| v > 0)
            .or_else(|| {
                env::var("API_PORT")
                    .ok()
                    .and_then(|v| v.parse::<u16>().ok())
                    .filter(|&v| v > 0)
            })
            .unwrap_or(8080);
        let tick_interval_sec = env::var("TICK_INTERVAL_SEC")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|&v| v > 0)
            .unwrap_or(30);
        let coros_poll_interval_min = env::var("COROS_POLL_INTERVAL_MIN")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|&v| v > 0)
            .unwrap_or(15);

        let wiz_bulb_ips = file_cfg
            .wiz_bulb_ips
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| {
                env::var("WIZ_BULB_IPS")
                    .unwrap_or_default()
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            });

        let agy_bin = clean_opt(&file_cfg.agy_bin)
            .or_else(|| non_empty_env("AGY_BIN"))
            .unwrap_or_else(|| "agy".to_string());
        let agy_model = clean_opt(&file_cfg.agy_model)
            .or_else(|| non_empty_env("AGY_MODEL"))
            .unwrap_or_default();
        let agy_effort = clean_opt(&file_cfg.agy_effort)
            .or_else(|| non_empty_env("AGY_EFFORT"))
            .unwrap_or_else(|| "low".to_string());
        let agy_timeout_sec = env::var("AGY_TIMEOUT_SEC")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|&v| v >= 5)
            .unwrap_or(60);
        let ema_alpha = env::var("EMA_ALPHA")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .map(|v| v.clamp(0.01, 1.0))
            .unwrap_or(0.15);

        let ios_ingest_token =
            clean_opt(&file_cfg.ios_ingest_token).or_else(|| non_empty_env("IOS_INGEST_TOKEN"));
        let ntfy_topic_url =
            clean_opt(&file_cfg.ntfy_topic_url).or_else(|| non_empty_env("NTFY_TOPIC_URL"));
        let ntfy_token = non_empty_env("NTFY_TOKEN");
        let apns_key_path = non_empty_env("APNS_KEY_PATH").map(PathBuf::from);
        let apns_key_id = non_empty_env("APNS_KEY_ID");
        let apns_team_id = non_empty_env("APNS_TEAM_ID");
        let apns_bundle_id = clean_opt(&file_cfg.apns_bundle_id)
            .or_else(|| non_empty_env("APNS_BUNDLE_ID"))
            .unwrap_or_else(|| "com.subcore.companion".to_string());
        let focus_shortcut_on = non_empty_env("FOCUS_SHORTCUT_ON")
            .unwrap_or_else(|| "Subcore Evening DND".to_string());
        let focus_shortcut_off = non_empty_env("FOCUS_SHORTCUT_OFF")
            .unwrap_or_else(|| "Subcore Focus Off".to_string());
        let home_arrival_wiz_brightness = env::var("HOME_ARRIVAL_WIZ_BRIGHTNESS")
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
            .map(|v| v.clamp(10, 255))
            .unwrap_or(120);
        let home_arrival_wiz_temp = env::var("HOME_ARRIVAL_WIZ_TEMP")
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
            .map(|v| v.clamp(2200, 6500))
            .unwrap_or(2700);
        let latitude = file_cfg
            .latitude
            .filter(|v| (-90.0..=90.0).contains(v))
            .or_else(|| {
                env::var("LATITUDE")
                    .ok()
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .filter(|v| (-90.0..=90.0).contains(v))
            });
        let longitude = file_cfg
            .longitude
            .filter(|v| (-180.0..=180.0).contains(v))
            .or_else(|| {
                env::var("LONGITUDE")
                    .ok()
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .filter(|v| (-180.0..=180.0).contains(v))
            });

        let totem_bin = non_empty_env("TOTEM_BIN").unwrap_or_else(|| "totem".to_string());
        let totem_url = clean_opt(&file_cfg.totem_url).or_else(|| non_empty_env("TOTEM_URL"));
        let totem_token =
            clean_opt(&file_cfg.totem_token).or_else(|| non_empty_env("TOTEM_TOKEN"));
        let totem_arrival_scene = clean_opt(&file_cfg.totem_arrival_scene)
            .or_else(|| non_empty_env("TOTEM_ARRIVAL_SCENE"));
        let sandbox_github_repo = clean_opt(&file_cfg.sandbox_github_repo)
            .or_else(|| non_empty_env("SANDBOX_GITHUB_REPO"));
        let sandbox_deploy_url = clean_opt(&file_cfg.sandbox_deploy_url)
            .or_else(|| non_empty_env("SANDBOX_DEPLOY_URL"));
        let creative_effort =
            non_empty_env("CREATIVE_EFFORT").unwrap_or_else(|| "high".to_string());
        let creative_timeout_sec = env::var("CREATIVE_TIMEOUT_SEC")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|&v| v >= 30)
            .unwrap_or(300);
        let creative_max_steps = env::var("CREATIVE_MAX_STEPS")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .map(|v| v.clamp(1, 100))
            .unwrap_or(40);
        let small_llm_url =
            clean_opt(&file_cfg.small_llm_url).or_else(|| non_empty_env("SMALL_LLM_URL"));
        let small_llm_model = clean_opt(&file_cfg.small_llm_model)
            .or_else(|| non_empty_env("SMALL_LLM_MODEL"))
            .unwrap_or_else(|| "qwen2.5:3b".to_string());
        let small_llm_api_key = clean_opt(&file_cfg.small_llm_api_key)
            .or_else(|| non_empty_env("SMALL_LLM_API_KEY"));
        let bsky_handle =
            clean_opt(&file_cfg.bsky_handle).or_else(|| non_empty_env("BSKY_HANDLE"));
        let bsky_app_password =
            clean_opt(&file_cfg.bsky_app_password).or_else(|| non_empty_env("BSKY_APP_PASSWORD"));
        let bsky_pds_url = clean_opt(&file_cfg.bsky_pds_url)
            .or_else(|| non_empty_env("BSKY_PDS_URL"))
            .unwrap_or_else(|| "https://bsky.social".to_string());
        let bsky_enabled = file_cfg
            .bsky_enabled
            .or_else(|| {
                env::var("BSKY_ENABLED")
                    .ok()
                    .map(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "false" | "no"))
            })
            .unwrap_or(true);

        Self {
            config_path,
            user_name,
            default_agent_name,
            cortex_provider,
            cortex_api_url,
            cortex_api_key,
            cortex_model,
            mock_hardware,
            db_path,
            dreams_path,
            scratchpad_path,
            persona_memory_path,
            inner_notebook_path,
            sandbox_dir,
            gallery_dir,
            local_cpu_watts,
            api_port,
            tick_interval_sec,
            coros_poll_interval_min,
            wiz_bulb_ips,
            agy_bin,
            agy_model,
            agy_effort,
            agy_timeout_sec,
            ema_alpha,
            ios_ingest_token,
            ntfy_topic_url,
            ntfy_token,
            apns_key_path,
            apns_key_id,
            apns_team_id,
            apns_bundle_id,
            focus_shortcut_on,
            focus_shortcut_off,
            home_arrival_wiz_brightness,
            home_arrival_wiz_temp,
            latitude,
            longitude,
            totem_bin,
            totem_url,
            totem_token,
            totem_arrival_scene,
            sandbox_github_repo,
            sandbox_deploy_url,
            creative_effort,
            creative_timeout_sec,
            creative_max_steps,
            small_llm_url,
            small_llm_model,
            small_llm_api_key,
            bsky_handle,
            bsky_app_password,
            bsky_pds_url,
            bsky_enabled,
            sandboxes: file_cfg.sandboxes,
        }
    }

    /// Returns a snapshot of `Settings` merged with any live edits saved from the Mac app UI
    /// so onboarding & config changes take effect immediately without restarting the hub.
    pub fn effective(&self) -> Self {
        let rt = current_runtime_config();
        let mut s = self.clone();
        if let Some(v) = clean_opt(&rt.user_name) {
            s.user_name = v;
        }
        if let Some(v) = clean_opt(&rt.agent_name) {
            s.default_agent_name = v;
        }
        if let Some(v) = clean_opt(&rt.cortex_provider) {
            s.cortex_provider = v;
        }
        if let Some(v) = clean_opt(&rt.cortex_api_url) {
            s.cortex_api_url = Some(v);
        }
        if let Some(v) = clean_opt(&rt.cortex_api_key) {
            s.cortex_api_key = Some(v);
        }
        if let Some(v) = clean_opt(&rt.cortex_model) {
            s.cortex_model = Some(v);
        }
        if let Some(v) = clean_opt(&rt.agy_bin) {
            s.agy_bin = v;
        }
        if let Some(v) = clean_opt(&rt.agy_model) {
            s.agy_model = v;
        }
        if let Some(v) = clean_opt(&rt.agy_effort) {
            s.agy_effort = v;
        }
        if let Some(v) = clean_opt(&rt.small_llm_url) {
            s.small_llm_url = Some(v);
        }
        if let Some(v) = clean_opt(&rt.small_llm_model) {
            s.small_llm_model = v;
        }
        if let Some(v) = clean_opt(&rt.small_llm_api_key) {
            s.small_llm_api_key = Some(v);
        }
        if let Some(v) = rt.mock_hardware {
            s.mock_hardware = v;
        }
        if let Some(v) = rt.latitude.filter(|v| (-90.0..=90.0).contains(v)) {
            s.latitude = Some(v);
        }
        if let Some(v) = rt.longitude.filter(|v| (-180.0..=180.0).contains(v)) {
            s.longitude = Some(v);
        }
        if let Some(v) = clean_opt(&rt.bsky_handle) {
            s.bsky_handle = Some(v);
        }
        if let Some(v) = clean_opt(&rt.bsky_app_password) {
            s.bsky_app_password = Some(v);
        }
        if let Some(v) = clean_opt(&rt.bsky_pds_url) {
            s.bsky_pds_url = v;
        }
        if let Some(v) = rt.bsky_enabled {
            s.bsky_enabled = v;
        }
        if let Some(v) = clean_opt(&rt.totem_url) {
            s.totem_url = Some(v);
        }
        if let Some(v) = clean_opt(&rt.totem_token) {
            s.totem_token = Some(v);
        }
        if let Some(v) = clean_opt(&rt.totem_arrival_scene) {
            s.totem_arrival_scene = Some(v);
        }
        if let Some(v) = rt.wiz_bulb_ips.filter(|v| !v.is_empty()) {
            s.wiz_bulb_ips = v;
        }
        if let Some(v) = clean_opt(&rt.sandbox_github_repo) {
            s.sandbox_github_repo = Some(v);
        }
        if let Some(v) = clean_opt(&rt.sandbox_deploy_url) {
            s.sandbox_deploy_url = Some(v);
        }
        if let Some(v) = clean_opt(&rt.ntfy_topic_url) {
            s.ntfy_topic_url = Some(v);
        }
        if let Some(v) = clean_opt(&rt.ios_ingest_token) {
            s.ios_ingest_token = Some(v);
        }
        if let Some(v) = clean_opt(&rt.apns_bundle_id) {
            s.apns_bundle_id = v;
        }
        s.sandboxes = rt.sandboxes;
        s
    }

    pub fn effective_user_name(&self) -> String {
        let rt = current_runtime_config();
        clean_opt(&rt.user_name)
            .unwrap_or_else(|| self.user_name.clone())
    }

    pub fn bluesky_configured(&self) -> bool {
        let eff = self.effective();
        eff.bsky_enabled
            && eff.bsky_handle.as_deref().is_some_and(|s| !s.is_empty())
            && eff
                .bsky_app_password
                .as_deref()
                .is_some_and(|s| !s.is_empty())
    }

    /// Derive a short repo label (e.g. `"my-site"` from `"user/my-site"`) if configured.
    pub fn sandbox_repo_short_name(&self) -> Option<String> {
        let eff = self.effective();
        eff.sandbox_github_repo
            .as_deref()
            .and_then(|r| r.split('/').next_back())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn json_config_roundtrips_and_applies_live_runtime_overrides() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("subcore_cfg_{nanos}"));
        let cfg_path = dir.join("subcore.config.json");

        let cfg = SubcoreFileConfig {
            onboarding_completed: true,
            user_name: Some("Alex".to_string()),
            agent_name: Some("Kestrel".to_string()),
            cortex_provider: Some("openai_compat".to_string()),
            cortex_api_url: Some("http://127.0.0.1:11434/v1".to_string()),
            cortex_model: Some("qwen2.5:7b".to_string()),
            mock_hardware: Some(false),
            ..SubcoreFileConfig::default()
        };
        save_file_config(&cfg_path, &cfg).expect("save config");
        let loaded = load_file_config(&cfg_path);
        assert!(loaded.onboarding_completed);
        assert_eq!(loaded.user_name.as_deref(), Some("Alex"));
        assert_eq!(loaded.agent_name.as_deref(), Some("Kestrel"));

        let base = Settings::default();
        let eff = base.effective();
        assert_eq!(eff.user_name, "Alex");
        assert_eq!(eff.cortex_provider, "openai_compat");
        assert_eq!(eff.cortex_model.as_deref(), Some("qwen2.5:7b"));
        assert!(!eff.mock_hardware);

        // Reset global runtime override so other tests stay isolated
        set_runtime_config(SubcoreFileConfig::default());
        let _ = fs::remove_dir_all(dir);
    }
}
