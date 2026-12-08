use std::env;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Settings {
    pub mock_hardware: bool,
    pub db_path: PathBuf,
    pub dreams_path: PathBuf,
    pub scratchpad_path: PathBuf,
    pub api_port: u16,
    pub tick_interval_sec: u64,
    pub coros_poll_interval_min: u64,
    pub wiz_bulb_ips: Vec<String>,
    pub agy_bin: String,
    pub agy_model: String,
    pub agy_effort: String,
    pub agy_timeout_sec: u64,
    pub ema_alpha: f64,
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

        Self {
            mock_hardware,
            db_path,
            dreams_path,
            scratchpad_path,
            api_port,
            tick_interval_sec,
            coros_poll_interval_min,
            wiz_bulb_ips,
            agy_bin,
            agy_model,
            agy_effort,
            agy_timeout_sec,
            ema_alpha,
        }
    }
}
