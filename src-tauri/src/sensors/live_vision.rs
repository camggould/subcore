use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use serde::{Deserialize, Serialize};

pub const DEFAULT_RING_CAPACITY: usize = 16;
pub const MAX_LIVE_FRAME_BYTES: usize = 256 * 1024;
pub const SURPRISE_Z_THRESHOLD: f32 = 3.5;
pub const REACTION_COOLDOWN: Duration = Duration::from_secs(4);
const WARMUP_FRAMES: usize = 4;
const VJEPA_WARMUP_FRAMES: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurpriseBackend { Vjepa2, LumaHeuristic }

impl SurpriseBackend {
    pub fn as_str(self) -> &'static str {
        match self { Self::Vjepa2 => "vjepa2", Self::LumaHeuristic => "luma_heuristic" }
    }
}

#[derive(Debug, Clone)]
pub struct ExternalSurprise {
    pub backend: SurpriseBackend, pub raw_error: f32,
    pub spatial_hotspot: Option<String>, pub inference_ms: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct PreparedLiveFrame {
    pub imu: ImuHeader, pub fallback_error: f32, pub motion_penalty: f32,
    pub panning: bool, pub audio_only: bool,
}

/// 32-byte little-endian IMU ego-motion header attached to each live camera frame:
/// `[delta_rx, delta_ry, delta_rz, omega_x, omega_y, omega_z, accel_x, accel_y]`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ImuHeader {
    pub delta_rot: [f32; 3],
    pub angular_vel: [f32; 3],
    pub linear_accel: [f32; 2],
}

impl ImuHeader {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() != 32 {
            return Err(format!("IMU header must be 32 bytes, got {}", bytes.len()));
        }
        let mut f = [0.0f32; 8];
        for (i, c) in bytes.chunks_exact(4).enumerate() {
            let v = f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
            f[i] = if v.is_finite() { v } else { 0.0 };
        }
        Ok(Self {
            delta_rot: [f[0], f[1], f[2]],
            angular_vel: [f[3], f[4], f[5]],
            linear_accel: [f[6], f[7]],
        })
    }

    pub fn angular_speed(&self) -> f32 {
        let [x, y, z] = self.angular_vel;
        (x * x + y * y + z * z).sqrt()
    }

    pub fn delta_rotation_norm(&self) -> f32 {
        let [x, y, z] = self.delta_rot;
        (x * x + y * y + z * z).sqrt()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct LiveVisionFrameRequest {
    pub jpeg_base64: String,
    #[serde(default)]
    pub imu_header_base64: Option<String>,
    #[serde(default)]
    pub luma_grid: Vec<f32>,
    #[serde(default)]
    pub tier1_score: f32,
    #[serde(default)]
    pub panning: bool,
    #[serde(default)]
    pub thermal_mode: Option<String>,
    #[serde(default)]
    pub voice: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LiveVisionFrameResponse {
    pub ok: bool,
    pub buffered_frames: usize,
    pub surprise_z: f32,
    pub triggered: bool,
    pub cooldown_remaining_ms: u64,
    pub surprise_backend: String,
    #[serde(skip_serializing_if = "Option::is_none")] pub latent_error: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")] pub spatial_hotspot: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] pub vjepa_latency_ms: Option<u64>,
    pub reply_text: Option<String>,
    pub audio_base64: Option<String>,
    pub audio_mime: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LiveVisionSnapshotRequest {
    #[serde(default)] pub jpeg_base64: Option<String>,
    #[serde(default)] pub prompt: Option<String>,
    #[serde(default)] pub voice: Option<String>,
    #[serde(default)] pub skip_tts: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct LiveVisionSnapshotResponse {
    pub ok: bool, pub captured_from: String, pub surprise_backend: String,
    #[serde(skip_serializing_if = "Option::is_none")] pub spatial_hotspot: Option<String>,
    pub reply_text: Option<String>, pub audio_base64: Option<String>, pub audio_mime: Option<String>,
}

#[derive(Debug, Clone)]
pub struct IngestOutcome {
    pub buffered_frames: usize,
    pub surprise_z: f32,
    pub triggered: bool,
    pub cooldown_remaining_ms: u64,
    pub backend: SurpriseBackend, pub latent_error: Option<f32>,
    pub spatial_hotspot: Option<String>, pub vjepa_latency_ms: Option<u64>,
}

#[derive(Debug, Clone)]
struct VolatileFrame {
    jpeg_bytes: Vec<u8>,
    received_at: Instant,
}

/// Strictly volatile in-RAM ring buffer + ego-motion-compensated Tier-2 surprise gate.
/// Frames are overwritten continuously in memory and never persisted to disk.
#[derive(Debug)]
pub struct LiveVisionRingBuffer {
    capacity: usize,
    frames: VecDeque<VolatileFrame>,
    prev_grid: Option<Vec<f32>>,
    active_backend: Option<SurpriseBackend>,
    last_spatial_hotspot: Option<String>,
    last_hotspot_at: Option<Instant>,
    mu_ema: f32,
    var_ema: f32,
    samples_seen: usize,
    last_reaction_at: Option<Instant>,
}

impl Default for LiveVisionRingBuffer {
    fn default() -> Self {
        Self::new(DEFAULT_RING_CAPACITY)
    }
}

impl LiveVisionRingBuffer {
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            capacity: cap, frames: VecDeque::with_capacity(cap), prev_grid: None,
            active_backend: None, last_spatial_hotspot: None, last_hotspot_at: None,
            mu_ema: 0.0, var_ema: 0.01, samples_seen: 0, last_reaction_at: None,
        }
    }

    fn decode_and_push_jpeg(&mut self, jpeg_base64: &str, now: Instant) -> Result<(), String> {
        let raw_b64 = jpeg_base64.trim();
        if raw_b64.is_empty() { return Err("Live vision frame payload cannot be empty".to_string()); }
        let jpeg_bytes = B64.decode(raw_b64).map_err(|e| format!("Invalid jpeg_base64: {e}"))?;
        if jpeg_bytes.len() > MAX_LIVE_FRAME_BYTES {
            return Err(format!("Live vision frame exceeds {} byte cap", MAX_LIVE_FRAME_BYTES));
        }
        if self.frames.len() >= self.capacity {
            if let Some(mut old) = self.frames.pop_front() { old.jpeg_bytes.fill(0); }
        }
        self.frames.push_back(VolatileFrame { jpeg_bytes, received_at: now });
        Ok(())
    }

    pub fn push_frame(&mut self, req: &LiveVisionFrameRequest, now: Instant) -> Result<PreparedLiveFrame, String> {
        let imu = match req.imu_header_base64.as_deref().map(str::trim) {
            Some(h) if !h.is_empty() => {
                let raw = B64.decode(h).map_err(|e| format!("Invalid imu_header_base64: {e}"))?;
                ImuHeader::from_bytes(&raw)?
            }
            _ => ImuHeader::default(),
        };
        self.decode_and_push_jpeg(&req.jpeg_base64, now)?;
        let fallback_error = self.compute_prediction_error(&req.luma_grid, req.tier1_score);
        let motion_penalty = 1.0 + 0.9 * imu.angular_speed() + 1.2 * imu.delta_rotation_norm() + if req.panning { 0.45 } else { 0.0 };
        Ok(PreparedLiveFrame { imu, fallback_error, motion_penalty, panning: req.panning, audio_only: matches!(req.thermal_mode.as_deref(), Some("audio_only")) })
    }

    /// Return the newest even-length slice of volatile RAM frames as base64 JPEGs (zero disk I/O).
    pub fn recent_jpegs_base64(&self, max_frames: usize) -> Vec<String> {
        let usable = self.frames.len().min(max_frames);
        let even = usable - (usable % 2);
        if even < 2 { return Vec::new(); }
        self.frames.iter().skip(self.frames.len() - even).map(|f| B64.encode(&f.jpeg_bytes)).collect()
    }

    pub fn score_frame(&mut self, prepared: &PreparedLiveFrame, external: Option<ExternalSurprise>, now: Instant) -> IngestOutcome {
        let (backend, raw_error, latent_error, spatial_hotspot, vjepa_latency_ms) = match external {
            Some(ext) if ext.raw_error.is_finite() => (ext.backend, ext.raw_error.max(0.0), Some(ext.raw_error.max(0.0)), ext.spatial_hotspot, ext.inference_ms),
            _ => (SurpriseBackend::LumaHeuristic, prepared.fallback_error, None, None, None),
        };
        // Isolate z-score baselines across incompatible error scales (luma L1 vs V-JEPA latent L1).
        if self.active_backend != Some(backend) {
            self.active_backend = Some(backend); self.mu_ema = 0.0; self.var_ema = 0.01; self.samples_seen = 0;
        }
        let warmup = match backend { SurpriseBackend::Vjepa2 => VJEPA_WARMUP_FRAMES, SurpriseBackend::LumaHeuristic => WARMUP_FRAMES };
        let surprise_z = self.update_surprise_stats(raw_error / prepared.motion_penalty);
        let cooldown_remaining = self.cooldown_remaining(now);
        let triggered = self.samples_seen >= warmup && surprise_z > SURPRISE_Z_THRESHOLD && cooldown_remaining.is_zero() && !prepared.audio_only;
        if let Some(ref spot) = spatial_hotspot {
            self.last_spatial_hotspot = Some(spot.clone());
            self.last_hotspot_at = Some(now);
        }
        if triggered { self.last_reaction_at = Some(now); }
        IngestOutcome {
            buffered_frames: self.frames.len(), surprise_z, triggered,
            cooldown_remaining_ms: if triggered { REACTION_COOLDOWN.as_millis() as u64 } else { cooldown_remaining.as_millis() as u64 },
            backend, latent_error, spatial_hotspot, vjepa_latency_ms,
        }
    }

    pub fn ingest(&mut self, req: &LiveVisionFrameRequest, now: Instant) -> Result<IngestOutcome, String> {
        let prepared = self.push_frame(req, now)?;
        Ok(self.score_frame(&prepared, None, now))
    }

    pub fn note_user_speech(&mut self, now: Instant) { self.last_reaction_at = Some(now); }

    /// Push a single on-demand snapshot JPEG into volatile RAM without disturbing EMA surprise stats.
    pub fn push_snapshot_jpeg(&mut self, jpeg_base64: &str, now: Instant) -> Result<(), String> {
        self.decode_and_push_jpeg(jpeg_base64, now)?;
        self.last_reaction_at = Some(now);
        Ok(())
    }

    pub fn recent_spatial_hotspot(&self, max_age: Duration, now: Instant) -> Option<String> {
        (now.saturating_duration_since(self.last_hotspot_at?) <= max_age).then(|| self.last_spatial_hotspot.clone()).flatten()
    }

    pub fn active_backend_str(&self) -> &'static str { self.active_backend.unwrap_or(SurpriseBackend::LumaHeuristic).as_str() }

    pub fn latest_jpeg_bytes(&self, max_age: Duration, now: Instant) -> Option<Vec<u8>> {
        let latest = self.frames.back()?;
        (now.saturating_duration_since(latest.received_at) <= max_age).then(|| latest.jpeg_bytes.clone())
    }

    pub fn len(&self) -> usize { self.frames.len() }
    pub fn is_empty(&self) -> bool { self.frames.is_empty() }

    pub fn clear(&mut self) {
        for frame in &mut self.frames { frame.jpeg_bytes.fill(0); }
        self.frames.clear();
        self.prev_grid = None;
        self.active_backend = None;
        self.last_spatial_hotspot = None;
        self.last_hotspot_at = None;
        self.mu_ema = 0.0;
        self.var_ema = 0.01;
        self.samples_seen = 0;
        self.last_reaction_at = None;
    }

    fn compute_prediction_error(&mut self, grid: &[f32], fallback_tier1: f32) -> f32 {
        if grid.is_empty() {
            return fallback_tier1.max(0.0);
        }
        let err = match &self.prev_grid {
            Some(prev) if prev.len() == grid.len() => {
                prev.iter().zip(grid.iter()).map(|(a, b)| (a - b).abs()).sum::<f32>() / (grid.len() as f32)
            }
            Some(_) => fallback_tier1.max(0.0),
            None => 0.0,
        };
        self.prev_grid = Some(grid.to_vec());
        err
    }

    fn update_surprise_stats(&mut self, error: f32) -> f32 {
        self.samples_seen += 1;
        if self.samples_seen == 1 {
            self.mu_ema = error;
            self.var_ema = 0.01;
            return 0.0;
        }
        let sigma = self.var_ema.sqrt().max(0.02);
        let z = (error - self.mu_ema) / sigma;
        let alpha = if z > SURPRISE_Z_THRESHOLD { 0.04 } else { 0.15 };
        let delta = error - self.mu_ema;
        self.mu_ema += alpha * delta;
        self.var_ema = (1.0 - alpha) * self.var_ema + alpha * (delta * delta);
        z
    }

    fn cooldown_remaining(&self, now: Instant) -> Duration {
        match self.last_reaction_at {
            Some(last) => REACTION_COOLDOWN.saturating_sub(now.saturating_duration_since(last)),
            None => Duration::ZERO,
        }
    }
}

/// Ephemeral RAII scratch file for passing a volatile RAM frame to a single vision turn.
/// Guaranteed deleted on Drop so live call frames never persist on disk.
pub struct VolatileTempFrameGuard {
    path: PathBuf,
}

impl VolatileTempFrameGuard {
    pub fn write_ephemeral(jpeg_bytes: &[u8]) -> Result<Self, String> {
        let name = format!("subcore_live_frame_{}_{}.jpg", std::process::id(), chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0));
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, jpeg_bytes).map_err(|e| format!("Failed writing ephemeral live frame: {e}"))?;
        Ok(Self { path })
    }
    pub fn path(&self) -> &Path { &self.path }
}

impl Drop for VolatileTempFrameGuard {
    fn drop(&mut self) { let _ = std::fs::remove_file(&self.path); }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_imu(h: ImuHeader) -> String {
        let vals = [
            h.delta_rot[0], h.delta_rot[1], h.delta_rot[2],
            h.angular_vel[0], h.angular_vel[1], h.angular_vel[2],
            h.linear_accel[0], h.linear_accel[1],
        ];
        let mut bytes = Vec::with_capacity(32);
        for v in vals {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        B64.encode(bytes)
    }

    fn sample_req(grid_val: f32, panning: bool, imu: ImuHeader) -> LiveVisionFrameRequest {
        LiveVisionFrameRequest {
            jpeg_base64: B64.encode([0xFFu8, 0xD8, 0xFF, 0xD9]),
            imu_header_base64: Some(encode_imu(imu)),
            luma_grid: vec![grid_val; 64],
            tier1_score: 0.1,
            panning,
            thermal_mode: Some("8hz".to_string()),
            voice: None,
        }
    }

    #[test]
    fn parse_imu_header_reads_32_byte_little_endian_floats() {
        let expected = ImuHeader {
            delta_rot: [0.05, -0.02, 0.11],
            angular_vel: [0.3, 0.4, 0.0],
            linear_accel: [0.12, -0.08],
        };
        let raw = B64.decode(encode_imu(expected)).unwrap();
        let parsed = ImuHeader::from_bytes(&raw).unwrap();
        assert_eq!(parsed, expected);
        assert!((parsed.angular_speed() - 0.5).abs() < 1e-5);
        assert!(ImuHeader::from_bytes(&[0u8; 16]).is_err());
    }

    #[test]
    fn volatile_ring_buffer_caps_capacity_and_clears_completely() {
        let mut ring = LiveVisionRingBuffer::new(3);
        let t0 = Instant::now();
        for i in 0..5 {
            let out = ring.ingest(&sample_req(0.1, false, ImuHeader::default()), t0 + Duration::from_millis(i * 150)).unwrap();
            assert!(out.buffered_frames <= 3);
        }
        assert_eq!(ring.len(), 3);
        assert!(ring.latest_jpeg_bytes(Duration::from_secs(5), t0 + Duration::from_secs(1)).is_some());
        ring.clear();
        assert!(ring.is_empty());
        assert!(ring.latest_jpeg_bytes(Duration::from_secs(5), t0 + Duration::from_secs(1)).is_none());
    }

    #[test]
    fn ego_motion_dampens_panning_surprise_and_enforces_4s_cooldown() {
        let mut ring = LiveVisionRingBuffer::new(8);
        let t0 = Instant::now();
        for i in 0..5 {
            let out = ring.ingest(&sample_req(0.0, false, ImuHeader::default()), t0 + Duration::from_millis(i * 125)).unwrap();
            assert!(!out.triggered);
        }
        let pan_imu = ImuHeader { delta_rot: [0.8, 0.6, 0.0], angular_vel: [2.2, 1.8, 0.5], linear_accel: [0.4, 0.2] };
        let pan_out = ring.ingest(&sample_req(0.42, true, pan_imu), t0 + Duration::from_millis(800)).unwrap();
        assert!(pan_out.surprise_z < SURPRISE_Z_THRESHOLD && !pan_out.triggered);

        let spike_t = t0 + Duration::from_secs(2);
        let still_out = ring.ingest(&sample_req(1.6, false, ImuHeader::default()), spike_t).unwrap();
        assert!(still_out.triggered && still_out.cooldown_remaining_ms == 4000);

        let muted_out = ring.ingest(&sample_req(0.0, false, ImuHeader::default()), spike_t + Duration::from_secs(2)).unwrap();
        assert!(!muted_out.triggered && muted_out.cooldown_remaining_ms > 0);
    }

    #[test]
    fn user_speech_hard_resets_unsolicited_cooldown() {
        let mut ring = LiveVisionRingBuffer::new(8);
        let t0 = Instant::now();
        for i in 0..5 {
            let _ = ring.ingest(&sample_req(0.0, false, ImuHeader::default()), t0 + Duration::from_millis(i * 125)).unwrap();
        }
        ring.note_user_speech(t0 + Duration::from_secs(2));
        let out = ring.ingest(&sample_req(2.0, false, ImuHeader::default()), t0 + Duration::from_secs(4)).unwrap();
        assert!(!out.triggered && out.cooldown_remaining_ms >= 1900);
    }

    #[test]
    fn vjepa_backend_isolates_z_stats_triggers_on_latent_spike_and_tracks_hotspot() {
        let mut ring = LiveVisionRingBuffer::new(10);
        let t0 = Instant::now();
        for i in 0..3 {
            let out = ring.ingest(&sample_req(0.2, false, ImuHeader::default()), t0 + Duration::from_millis(i * 125)).unwrap();
            assert_eq!(out.backend, SurpriseBackend::LumaHeuristic);
            assert!(out.latent_error.is_none());
        }
        assert_eq!(ring.recent_jpegs_base64(8).len(), 2);

        for i in 3..5 {
            let t = t0 + Duration::from_millis(i * 125);
            let prep = ring.push_frame(&sample_req(0.2, false, ImuHeader::default()), t).unwrap();
            let out = ring.score_frame(&prep, Some(ExternalSurprise { backend: SurpriseBackend::Vjepa2, raw_error: 0.18, spatial_hotspot: Some("center".into()), inference_ms: Some(42) }), t);
            assert_eq!(out.backend, SurpriseBackend::Vjepa2);
            assert!(!out.triggered);
        }
        assert_eq!(ring.recent_jpegs_base64(8).len(), 4);

        let spike_t = t0 + Duration::from_secs(2);
        let prep = ring.push_frame(&sample_req(0.2, false, ImuHeader::default()), spike_t).unwrap();
        let spike = ring.score_frame(&prep, Some(ExternalSurprise { backend: SurpriseBackend::Vjepa2, raw_error: 0.95, spatial_hotspot: Some("upper-left".into()), inference_ms: Some(45) }), spike_t);
        assert!(spike.triggered && spike.backend == SurpriseBackend::Vjepa2 && spike.spatial_hotspot.as_deref() == Some("upper-left") && spike.vjepa_latency_ms == Some(45));
        assert_eq!(ring.recent_spatial_hotspot(Duration::from_secs(5), spike_t + Duration::from_secs(1)).as_deref(), Some("upper-left"));
        assert!(ring.recent_spatial_hotspot(Duration::from_secs(5), spike_t + Duration::from_secs(7)).is_none());
        ring.push_snapshot_jpeg(&B64.encode([0xFFu8, 0xD8, 0xFF, 0xD9]), spike_t + Duration::from_secs(3)).unwrap();
        assert!(ring.latest_jpeg_bytes(Duration::from_secs(2), spike_t + Duration::from_secs(4)).is_some());
    }
}
