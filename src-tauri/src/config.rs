use std::env;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Settings {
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
}

fn non_empty_env(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

impl Settings {
    pub fn load() -> Self {
        let _ = dotenvy::dotenv();

        let mock_hardware = env::var("MOCK_HARDWARE")
            .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            .unwrap_or(false);

        let db_path = PathBuf::from(
            env::var("DB_PATH").unwrap_or_else(|_| "./data/subcortical.db".to_string()),
        );
        let dreams_path = PathBuf::from(
            env::var("DREAMS_PATH").unwrap_or_else(|_| "./data/dreams.md".to_string()),
        );
        let scratchpad_path = PathBuf::from(
            env::var("SCRATCHPAD_PATH").unwrap_or_else(|_| "./data/scratchpad.md".to_string()),
        );
        let persona_memory_path = PathBuf::from(
            env::var("PERSONA_MEMORY_PATH")
                .unwrap_or_else(|_| "./data/persona_memory.md".to_string()),
        );
        let inner_notebook_path = PathBuf::from(
            env::var("INNER_NOTEBOOK_PATH")
                .unwrap_or_else(|_| "./data/inner_notebook.md".to_string()),
        );
        let sandbox_dir = PathBuf::from(
            env::var("SANDBOX_DIR").unwrap_or_else(|_| "./data/sandbox".to_string()),
        );
        let gallery_dir = PathBuf::from(
            env::var("GALLERY_DIR").unwrap_or_else(|_| "./data/gallery".to_string()),
        );
        let local_cpu_watts = env::var("LOCAL_CPU_WATTS")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|&v| v > 0.05 && v < 100.0)
            .unwrap_or(0.6);
        let api_port = env::var("API_PORT")
            .ok()
            .and_then(|v| v.parse::<u16>().ok())
            .filter(|&v| v > 0)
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

        let wiz_bulb_ips = env::var("WIZ_BULB_IPS")
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        let agy_bin = env::var("AGY_BIN").unwrap_or_else(|_| "agy".to_string());
        let agy_model = env::var("AGY_MODEL").unwrap_or_default();
        let agy_effort = env::var("AGY_EFFORT").unwrap_or_else(|_| "low".to_string());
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

        let ios_ingest_token = non_empty_env("IOS_INGEST_TOKEN");
        let ntfy_topic_url = non_empty_env("NTFY_TOPIC_URL");
        let ntfy_token = non_empty_env("NTFY_TOKEN");
        let apns_key_path = non_empty_env("APNS_KEY_PATH").map(PathBuf::from);
        let apns_key_id = non_empty_env("APNS_KEY_ID");
        let apns_team_id = non_empty_env("APNS_TEAM_ID");
        let apns_bundle_id = non_empty_env("APNS_BUNDLE_ID")
            .unwrap_or_else(|| "com.camggould.subcore".to_string());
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
        let latitude = env::var("LATITUDE")
            .ok()
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|v| (-90.0..=90.0).contains(v));
        let longitude = env::var("LONGITUDE")
            .ok()
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|v| (-180.0..=180.0).contains(v));

        let totem_bin = non_empty_env("TOTEM_BIN").unwrap_or_else(|| "totem".to_string());
        let totem_url = non_empty_env("TOTEM_URL");
        let totem_token = non_empty_env("TOTEM_TOKEN");
        let totem_arrival_scene = non_empty_env("TOTEM_ARRIVAL_SCENE");
        let sandbox_github_repo = non_empty_env("SANDBOX_GITHUB_REPO");
        let sandbox_deploy_url = non_empty_env("SANDBOX_DEPLOY_URL");
        let creative_effort = non_empty_env("CREATIVE_EFFORT").unwrap_or_else(|| "high".to_string());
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
        let small_llm_url = non_empty_env("SMALL_LLM_URL");
        let small_llm_model =
            non_empty_env("SMALL_LLM_MODEL").unwrap_or_else(|| "qwen2.5:3b".to_string());
        let small_llm_api_key = non_empty_env("SMALL_LLM_API_KEY");
        let bsky_handle = non_empty_env("BSKY_HANDLE");
        let bsky_app_password = non_empty_env("BSKY_APP_PASSWORD");
        let bsky_pds_url =
            non_empty_env("BSKY_PDS_URL").unwrap_or_else(|| "https://bsky.social".to_string());
        let bsky_enabled = env::var("BSKY_ENABLED")
            .map(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "false" | "no"))
            .unwrap_or(true);

        Self {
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
        }
    }

    pub fn bluesky_configured(&self) -> bool {
        self.bsky_handle.as_deref().is_some_and(|s| !s.is_empty())
            && self
                .bsky_app_password
                .as_deref()
                .is_some_and(|s| !s.is_empty())
    }
}
