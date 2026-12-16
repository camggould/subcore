use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::sensors::live_vision::ImuHeader;

pub const DEFAULT_VJEPA_URL: &str = "http://127.0.0.1:8091";
pub const MIN_VJEPA_CLIP_FRAMES: usize = 4;
pub const MAX_VJEPA_CLIP_FRAMES: usize = 8;
pub const VJEPA_PREDICT_TIMEOUT_MS: u64 = 2500;
pub const VJEPA_HEALTH_TIMEOUT_MS: u64 = 500;
pub const VJEPA_FAILURE_BACKOFF: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Serialize)]
pub struct VjepaPredictRequest {
    pub frames_b64: Vec<String>,
    pub imu_delta_rot: [f32; 3],
    pub imu_angular_vel: [f32; 3],
    pub panning: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct VjepaPredictResponse {
    pub ok: bool,
    #[serde(default)]
    pub engine: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub device: String,
    pub latent_surprise: f32,
    #[serde(default)]
    pub mean_latent_error: f32,
    #[serde(default)]
    pub peak_patch_error: f32,
    #[serde(default)]
    pub cosine_distance: f32,
    #[serde(default)]
    pub spatial_hotspot: Option<String>,
    #[serde(default)]
    pub hotspot_xy: Option<[f32; 2]>,
    #[serde(default)]
    pub clip_frames: usize,
    #[serde(default)]
    pub num_tubelets: usize,
    #[serde(default)]
    pub inference_ms: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct VjepaHealthResponse {
    pub status: String,
    pub engine: String,
    pub model: String,
    pub device: String,
    pub loaded: bool,
    #[serde(default)]
    pub tubelet_size: usize,
    #[serde(default)]
    pub patch_size: usize,
    #[serde(default)]
    pub crop_size: usize,
    #[serde(default)]
    pub requests_served: u64,
    #[serde(default)]
    pub last_latency_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VjepaStatusSnapshot {
    pub enabled: bool,
    pub url: String,
    pub reachable: bool,
    pub health: Option<VjepaHealthResponse>,
    pub predictions_served: u64,
    pub fallback_count: u64,
    pub last_latent_surprise: Option<f32>,
    pub last_spatial_hotspot: Option<String>,
    pub last_latency_ms: Option<u64>,
    pub last_error: Option<String>,
}

/// Optional local HTTP client for the V-JEPA 2 world-model sidecar (`scripts/vjepa_sidecar.py`).
/// Includes a tight timeout and failure circuit-breaker so unavailable sidecars add zero stall.
#[derive(Debug)]
pub struct VjepaClient {
    http: reqwest::Client,
    health_http: reqwest::Client,
    backoff_until: Option<Instant>,
    predictions_served: u64,
    fallback_count: u64,
    last_latent_surprise: Option<f32>,
    last_spatial_hotspot: Option<String>,
    last_latency_ms: Option<u64>,
    last_error: Option<String>,
}

impl Default for VjepaClient {
    fn default() -> Self { Self::new() }
}

impl VjepaClient {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_millis(VJEPA_PREDICT_TIMEOUT_MS))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let health_http = reqwest::Client::builder()
            .timeout(Duration::from_millis(VJEPA_HEALTH_TIMEOUT_MS))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            http, health_http, backoff_until: None, predictions_served: 0, fallback_count: 0,
            last_latent_surprise: None, last_spatial_hotspot: None, last_latency_ms: None, last_error: None,
        }
    }

    pub fn resolve_base_url(configured: Option<&str>) -> String {
        configured.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(DEFAULT_VJEPA_URL).trim_end_matches('/').to_string()
    }

    pub fn is_in_backoff(&self, now: Instant) -> bool {
        self.backoff_until.map(|until| now < until).unwrap_or(false)
    }

    pub async fn predict_surprise(
        &mut self,
        base_url: &str,
        frames_b64: Vec<String>,
        imu: ImuHeader,
        panning: bool,
        now: Instant,
    ) -> Option<VjepaPredictResponse> {
        if frames_b64.len() < MIN_VJEPA_CLIP_FRAMES || self.is_in_backoff(now) {
            return None;
        }
        let endpoint = format!("{}/predict-surprise", base_url.trim_end_matches('/'));
        let req = VjepaPredictRequest { frames_b64, imu_delta_rot: imu.delta_rot, imu_angular_vel: imu.angular_vel, panning };
        let resp = match self.http.post(&endpoint).json(&req).send().await {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => { self.record_failure(now, format!("sidecar HTTP {}", r.status())); return None; }
            Err(err) => { self.record_failure(now, format!("sidecar unreachable: {err}")); return None; }
        };
        match resp.json::<VjepaPredictResponse>().await {
            Ok(parsed) if parsed.ok && parsed.latent_surprise.is_finite() => {
                self.backoff_until = None;
                self.last_error = None;
                self.predictions_served += 1;
                self.last_latent_surprise = Some(parsed.latent_surprise);
                self.last_spatial_hotspot = parsed.spatial_hotspot.clone();
                self.last_latency_ms = Some(parsed.inference_ms);
                Some(parsed)
            }
            Ok(_) => { self.record_failure(now, "invalid surprise payload".to_string()); None }
            Err(err) => { self.record_failure(now, format!("invalid sidecar JSON: {err}")); None }
        }
    }

    pub async fn probe_status(&mut self, enabled: bool, configured_url: Option<&str>) -> VjepaStatusSnapshot {
        let url = Self::resolve_base_url(configured_url);
        let health = if enabled {
            match self.health_http.get(format!("{url}/health")).send().await {
                Ok(resp) if resp.status().is_success() => resp.json::<VjepaHealthResponse>().await.ok(),
                _ => None,
            }
        } else {
            None
        };
        if health.is_some() { self.backoff_until = None; }
        VjepaStatusSnapshot {
            enabled, url, reachable: health.is_some(), health,
            predictions_served: self.predictions_served, fallback_count: self.fallback_count,
            last_latent_surprise: self.last_latent_surprise, last_spatial_hotspot: self.last_spatial_hotspot.clone(),
            last_latency_ms: self.last_latency_ms, last_error: self.last_error.clone(),
        }
    }

    fn record_failure(&mut self, now: Instant, msg: String) {
        self.fallback_count += 1;
        self.backoff_until = Some(now + VJEPA_FAILURE_BACKOFF);
        self.last_error = Some(msg);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use axum::{extract::State, http::StatusCode, routing::{get, post}, Json, Router};
    use serde_json::{json, Value};
    use tokio::net::TcpListener;
    use super::*;

    #[derive(Clone)]
    struct MockSt { surprise: f32, hotspot: String, fail: bool, hits: Arc<Mutex<usize>> }

    async fn mock_health() -> Json<Value> {
        Json(json!({"status":"ok","engine":"vjepa2","model":"facebook/vjepa2-vitl-fpc64-256","device":"mps","loaded":true,"tubelet_size":2,"patch_size":16,"crop_size":256}))
    }

    async fn mock_predict(State(st): State<MockSt>, Json(body): Json<Value>) -> Result<Json<Value>, StatusCode> {
        *st.hits.lock().unwrap() += 1;
        if st.fail { return Err(StatusCode::INTERNAL_SERVER_ERROR); }
        let n = body["frames_b64"].as_array().map(|a| a.len()).unwrap_or(0);
        Ok(Json(json!({"ok":true,"engine":"vjepa2","model":"facebook/vjepa2-vitl-fpc64-256","device":"mps","latent_surprise":st.surprise,"spatial_hotspot":st.hotspot,"clip_frames":n,"num_tubelets":n/2,"inference_ms":44})))
    }

    async fn spawn_mock(surprise: f32, hotspot: &str, fail: bool) -> (String, Arc<Mutex<usize>>) {
        let hits = Arc::new(Mutex::new(0usize));
        let st = MockSt { surprise, hotspot: hotspot.to_string(), fail, hits: hits.clone() };
        let app = Router::new().route("/health", get(mock_health)).route("/predict-surprise", post(mock_predict)).with_state(st);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { let _ = axum::serve(listener, app).await; });
        (format!("http://{addr}"), hits)
    }

    #[tokio::test]
    async fn predicts_latent_surprise_and_reports_health_from_sidecar() {
        let (url, hits) = spawn_mock(0.84, "upper-left", false).await;
        let mut client = VjepaClient::new();
        let res = client.predict_surprise(&url, vec!["/9j/4AAQ".to_string(); 4], ImuHeader::default(), false, Instant::now()).await.unwrap();
        assert!(res.ok && res.engine == "vjepa2" && (res.latent_surprise - 0.84).abs() < 1e-5);
        assert_eq!(res.spatial_hotspot.as_deref(), Some("upper-left"));
        assert_eq!(*hits.lock().unwrap(), 1);
        let snap = client.probe_status(true, Some(&url)).await;
        assert!(snap.reachable && snap.predictions_served == 1 && snap.fallback_count == 0);
        assert_eq!(snap.health.as_ref().map(|h| h.device.as_str()), Some("mps"));
    }

    #[tokio::test]
    async fn enforces_circuit_breaker_backoff_on_sidecar_failure() {
        let (url, hits) = spawn_mock(0.0, "center", true).await;
        let mut client = VjepaClient::new();
        let frames = vec!["/9j/4AAQ".to_string(); 4];
        let t0 = Instant::now();
        assert!(client.predict_surprise(&url, frames.clone(), ImuHeader::default(), false, t0).await.is_none());
        assert_eq!(*hits.lock().unwrap(), 1);
        assert!(client.predict_surprise(&url, frames.clone(), ImuHeader::default(), false, t0 + Duration::from_secs(5)).await.is_none());
        assert_eq!(*hits.lock().unwrap(), 1);
        assert!(client.predict_surprise(&url, frames, ImuHeader::default(), false, t0 + VJEPA_FAILURE_BACKOFF + Duration::from_secs(1)).await.is_none());
        assert_eq!(*hits.lock().unwrap(), 2);
    }

    #[tokio::test]
    async fn skips_http_when_clip_has_fewer_than_four_frames() {
        let (url, hits) = spawn_mock(0.5, "center", false).await;
        let mut client = VjepaClient::new();
        assert!(client.predict_surprise(&url, vec!["/9j/4AAQ".to_string(); 3], ImuHeader::default(), false, Instant::now()).await.is_none());
        assert_eq!(*hits.lock().unwrap(), 0);
    }
}
