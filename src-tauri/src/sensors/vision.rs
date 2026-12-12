use std::path::Path;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::process::Command;

use crate::db::EpisodicDb;

pub const VISION_STATE_KV_KEY: &str = "ambient_vision_v1";
const FRAME_W: usize = 160;
const FRAME_H: usize = 90;
/// Number of 30fps frames to warm up macOS AVFoundation auto-exposure/AWB (~0.9s) before sampling.
const WARMUP_FRAMES: usize = 26;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CameraDeviceInfo {
    pub index: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisionState {
    #[serde(default)]
    pub enabled: bool,
    /// Allow the agent's language model to visually inspect a single rolling ephemeral JPEG (`data/latest_glance.jpg`)
    /// when enabled (deleted immediately when vision or visual sharing is turned off).
    #[serde(default = "default_allow_llm_glances")]
    pub allow_llm_glances: bool,
    /// Periodic background glance interval in seconds (`0` = on-demand only, never auto-blinks LED).
    #[serde(default = "default_interval_sec")]
    pub interval_sec: u64,
    /// Optional AVFoundation camera index ("0" = built-in / primary USB webcam).
    #[serde(default = "default_device_index")]
    pub device_index: String,
    pub last_glance_at: Option<DateTime<Utc>>,
    pub last_luma: Option<f64>,
    pub last_warmth: Option<f64>,
    pub last_motion: Option<f64>,
    pub last_scene_cue: Option<String>,
    pub last_error: Option<String>,
    /// Single rolling ephemeral JPEG path (overwritten in-place, deleted when disabled).
    #[serde(default)]
    pub last_frame_path: Option<String>,
    /// Compact 16x9 grayscale signature in-memory/KV ONLY for motion delta (non-recoverable).
    #[serde(default)]
    pub prev_luma_grid: Vec<f32>,
}

impl Default for VisionState {
    fn default() -> Self {
        Self {
            enabled: false,
            allow_llm_glances: default_allow_llm_glances(),
            interval_sec: default_interval_sec(),
            device_index: default_device_index(),
            last_glance_at: None,
            last_luma: None,
            last_warmth: None,
            last_motion: None,
            last_scene_cue: None,
            last_error: None,
            last_frame_path: None,
            prev_luma_grid: Vec::new(),
        }
    }
}

fn default_device_index() -> String {
    "0".to_string()
}

fn default_allow_llm_glances() -> bool {
    true
}

fn default_interval_sec() -> u64 {
    300
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisionGlance {
    pub timestamp: DateTime<Utc>,
    pub mean_luma: f64,
    pub warmth_ratio: f64,
    pub motion_delta: f64,
    pub scene_cue: String,
}

/// **Opt-In 100% Local Ambient Eyes (`AVFoundation` via `ffmpeg`, zero cloud upload, zero saved photos)**.
///
/// Captures a tiny 160x90 RGB24 frame directly into RAM via stdout pipe, immediately computes
/// room brightness, color warmth (golden-hour sunset vs cool daylight vs warm lamp), and
/// frame-to-frame motion delta (detecting presence/movement), then discards the raw pixels.
pub struct AmbientVision {
    pub state: VisionState,
}

impl AmbientVision {
    pub fn new(db: &EpisodicDb) -> Self {
        let mut state = db
            .get_kv(VISION_STATE_KV_KEY)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<VisionState>(&raw).ok())
            .unwrap_or_default();
        if state.device_index.trim().is_empty() {
            state.device_index = default_device_index();
        }
        Self { state }
    }

    pub fn save(&self, db: &EpisodicDb) {
        if let Ok(json) = serde_json::to_string(&self.state) {
            let _ = db.set_kv(VISION_STATE_KV_KEY, &json);
        }
    }

    pub fn set_config(
        &mut self,
        enabled: bool,
        device_index: Option<String>,
        allow_llm_glances: Option<bool>,
        interval_sec: Option<u64>,
        ephemeral_frame_path: Option<&Path>,
        db: &EpisodicDb,
    ) {
        self.state.enabled = enabled;
        if let Some(idx) = device_index {
            if !idx.trim().is_empty() {
                self.state.device_index = idx.trim().to_string();
            }
        }
        if let Some(allow) = allow_llm_glances {
            self.state.allow_llm_glances = allow;
        }
        if let Some(iv) = interval_sec {
            // 0 = on-demand only; otherwise clamp between 60s and 3600s
            self.state.interval_sec = if iv == 0 { 0 } else { iv.clamp(60, 3600) };
        }
        if !self.state.enabled || !self.state.allow_llm_glances {
            if let Some(p) = ephemeral_frame_path {
                let _ = std::fs::remove_file(p);
            }
            if let Some(ref existing) = self.state.last_frame_path {
                let _ = std::fs::remove_file(existing);
            }
            self.state.last_frame_path = None;
        }
        self.save(db);
    }

    pub fn set_enabled(&mut self, enabled: bool, device_index: Option<String>, db: &EpisodicDb) {
        self.set_config(enabled, device_index, None, None, None, db);
    }

    /// List local macOS AVFoundation video cameras via `ffmpeg`.
    pub async fn list_available_cameras() -> Vec<CameraDeviceInfo> {
        let out = tokio::time::timeout(
            std::time::Duration::from_secs(4),
            Command::new("ffmpeg")
                .args(["-hide_banner", "-f", "avfoundation", "-list_devices", "true", "-i", ""])
                .output(),
        )
        .await;
        let Ok(Ok(output)) = out else {
            return vec![CameraDeviceInfo {
                index: "0".to_string(),
                name: "Default Camera".to_string(),
            }];
        };
        let stderr = String::from_utf8_lossy(&output.stderr);
        let mut in_video = false;
        let mut devices = Vec::new();
        for line in stderr.lines() {
            if line.contains("AVFoundation video devices:") {
                in_video = true;
                continue;
            }
            if line.contains("AVFoundation audio devices:") {
                break;
            }
            if !in_video {
                continue;
            }
            if let Some(bracket_pos) = line.rfind("] [") {
                let rest = &line[bracket_pos + 3..];
                if let Some(end_idx) = rest.find(']') {
                    let idx = rest[..end_idx].trim().to_string();
                    let raw_name = rest[end_idx + 1..].trim();
                    let clean_name = raw_name
                        .split("[uid:")
                        .next()
                        .unwrap_or(raw_name)
                        .trim()
                        .to_string();
                    if !idx.is_empty()
                        && !clean_name.is_empty()
                        && !clean_name.to_ascii_lowercase().starts_with("capture screen")
                    {
                        devices.push(CameraDeviceInfo {
                            index: idx,
                            name: clean_name,
                        });
                    }
                }
            }
        }
        if devices.is_empty() {
            devices.push(CameraDeviceInfo {
                index: "0".to_string(),
                name: "Default Camera".to_string(),
            });
        }
        devices
    }

    /// Analyze an in-memory 160x90 RGB24 buffer into continuous physical room cues (0 tokens).
    pub fn analyze_rgb24(rgb: &[u8], prev_grid: &[f32]) -> (VisionGlance, Vec<f32>) {
        let pixels = rgb.len() / 3;
        if pixels == 0 {
            return (
                VisionGlance {
                    timestamp: Utc::now(),
                    mean_luma: 0.0,
                    warmth_ratio: 0.0,
                    motion_delta: 0.0,
                    scene_cue: "pitch dark / lens covered".to_string(),
                },
                Vec::new(),
            );
        }

        let mut sum_luma = 0.0_f64;
        let mut sum_r = 0.0_f64;
        let mut sum_g = 0.0_f64;
        let mut sum_b = 0.0_f64;

        // Downsample into 16x9 coarse luminance grid for motion detection (144 floats, non-recoverable)
        let gw = 16usize;
        let gh = 9usize;
        let mut grid_acc = vec![0.0_f32; gw * gh];
        let mut grid_cnt = vec![0u32; gw * gh];

        for i in 0..pixels {
            let r = rgb[i * 3] as f64 / 255.0;
            let g = rgb[i * 3 + 1] as f64 / 255.0;
            let b = rgb[i * 3 + 2] as f64 / 255.0;
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            sum_luma += luma;
            sum_r += r;
            sum_g += g;
            sum_b += b;

            let x = i % FRAME_W;
            let y = (i / FRAME_W).min(FRAME_H - 1);
            let gx = (x * gw / FRAME_W).min(gw - 1);
            let gy = (y * gh / FRAME_H).min(gh - 1);
            let gi = gy * gw + gx;
            grid_acc[gi] += luma as f32;
            grid_cnt[gi] += 1;
        }

        let mean_luma = (sum_luma / pixels as f64).clamp(0.0, 1.0);
        let rgb_total = (sum_r + sum_g + sum_b).max(1e-6);
        let warmth_ratio = ((sum_r - sum_b) / rgb_total).clamp(-1.0, 1.0);

        let next_grid: Vec<f32> = grid_acc
            .iter()
            .zip(grid_cnt.iter())
            .map(|(acc, &c)| if c > 0 { acc / c as f32 } else { 0.0 })
            .collect();

        let motion_delta = if prev_grid.len() == next_grid.len() && !prev_grid.is_empty() {
            let diff: f64 = prev_grid
                .iter()
                .zip(next_grid.iter())
                .map(|(a, b)| (*a - *b).abs() as f64)
                .sum();
            ((diff / next_grid.len() as f64) * 6.0).clamp(0.0, 1.0)
        } else {
            0.0
        };

        let light_desc = if mean_luma < 0.08 {
            "dark room"
        } else if mean_luma < 0.28 {
            if warmth_ratio > 0.07 {
                "dim warm lamp glow"
            } else {
                "dim cool room"
            }
        } else if mean_luma < 0.62 {
            if warmth_ratio > 0.08 {
                "warm afternoon or golden-hour light"
            } else {
                "soft even daylight"
            }
        } else if warmth_ratio > 0.07 {
            "bright warm sunlit room"
        } else {
            "bright crisp daylight"
        };

        let motion_desc = if motion_delta >= 0.35 {
            "noticeable movement in the room"
        } else if motion_delta >= 0.14 {
            "gentle activity nearby"
        } else {
            "still and quiet"
        };

        let round3 = |v: f64| (v * 1000.0).round() / 1000.0;
        (
            VisionGlance {
                timestamp: Utc::now(),
                mean_luma: round3(mean_luma),
                warmth_ratio: round3(warmth_ratio),
                motion_delta: round3(motion_delta),
                scene_cue: format!("{light_desc}, {motion_desc}"),
            },
            next_grid,
        )
    }

    /// Capture one warmed-up local camera glance via macOS AVFoundation (`ffmpeg`).
    /// Discards initial black auto-exposure warmup frames (~0.85s at 30fps) so real light & scene
    /// cues are captured cleanly. When `ephemeral_jpeg_path` is supplied and `allow_llm_glances`
    /// is enabled, saves ONLY the final warmed-up 640x480 frame to that single rolling file in the
    /// exact same camera wake so the LM can visually inspect it on demand.
    pub async fn glance_once(
        &mut self,
        db: &EpisodicDb,
        ephemeral_jpeg_path: Option<&Path>,
    ) -> Result<VisionGlance, String> {
        let dev = self.state.device_index.clone();
        let save_jpeg = ephemeral_jpeg_path.filter(|_| self.state.allow_llm_glances);
        if let Some(p) = save_jpeg {
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
        }

        let frames_str = WARMUP_FRAMES.to_string();
        let last_idx = WARMUP_FRAMES.saturating_sub(1);
        let mut cmd = Command::new("ffmpeg");
        cmd.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "avfoundation",
            "-pixel_format",
            "nv12",
            "-framerate",
            "30",
            "-video_size",
            "640x480",
            "-i",
            &dev,
            // Output 1: warmed-up 160x90 RGB24 stream to stdout (we sample the final settled frame)
            "-frames:v",
            &frames_str,
            "-vf",
            &format!("scale={FRAME_W}:{FRAME_H}"),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "pipe:1",
        ]);
        if let Some(jpeg_path) = save_jpeg {
            cmd.args([
                "-map",
                "0:v:0",
                "-vf",
                &format!("select=eq(n\\,{last_idx})"),
                "-frames:v",
                "1",
                "-q:v",
                "4",
                "-y",
            ])
            .arg(jpeg_path);
        }

        let output = tokio::time::timeout(std::time::Duration::from_secs(10), cmd.output())
            .await
            .map_err(|_| "Camera glance timed out (check macOS Camera permission)".to_string())?
            .map_err(|e| format!("ffmpeg camera capture failed: {e}"))?;

        let frame_bytes = FRAME_W * FRAME_H * 3;
        if !output.status.success() || output.stdout.len() < frame_bytes {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let err = if stderr.is_empty() {
                "Camera returned no frame (grant Subcore macOS Camera permission)".to_string()
            } else {
                format!("Camera unavailable: {stderr}")
            };
            self.state.last_error = Some(err.clone());
            self.save(db);
            return Err(err);
        }

        // Extract the final warmed-up frame (discarding initial black auto-exposure frames!)
        let frame_count = output.stdout.len() / frame_bytes;
        let last_start = (frame_count - 1) * frame_bytes;
        let last_frame = &output.stdout[last_start..last_start + frame_bytes];
        let max_channel = last_frame.iter().copied().max().unwrap_or(0);

        if max_channel <= 2 {
            // Solid-black frame even after warmup: lid closed, lens covered, or camera permission denied
            if let Some(p) = save_jpeg {
                let _ = std::fs::remove_file(p);
            }
            self.state.last_frame_path = None;
            let glance = VisionGlance {
                timestamp: Utc::now(),
                mean_luma: 0.0,
                warmth_ratio: 0.0,
                motion_delta: 0.0,
                scene_cue: "camera dark (lid closed or lens covered)".to_string(),
            };
            self.state.last_glance_at = Some(glance.timestamp);
            self.state.last_luma = Some(0.0);
            self.state.last_warmth = Some(0.0);
            self.state.last_motion = Some(0.0);
            self.state.last_scene_cue = Some(glance.scene_cue.clone());
            self.state.last_error = Some(
                "Captured frame was solid black (lid closed, shutter covered, or camera busy)"
                    .to_string(),
            );
            self.save(db);
            return Ok(glance);
        }

        let (glance, next_grid) = Self::analyze_rgb24(last_frame, &self.state.prev_luma_grid);
        self.state.last_glance_at = Some(glance.timestamp);
        self.state.last_luma = Some(glance.mean_luma);
        self.state.last_warmth = Some(glance.warmth_ratio);
        self.state.last_motion = Some(glance.motion_delta);
        self.state.last_scene_cue = Some(glance.scene_cue.clone());
        self.state.last_error = None;
        self.state.prev_luma_grid = next_grid;
        if let Some(p) = save_jpeg {
            if p.is_file() {
                self.state.last_frame_path = Some(p.to_string_lossy().to_string());
            }
        }
        self.save(db);
        Ok(glance)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyzes_warm_sunset_and_room_motion_in_memory() {
        let mut warm_frame = vec![0u8; FRAME_W * FRAME_H * 3];
        for px in warm_frame.chunks_exact_mut(3) {
            px[0] = 210; // warm R
            px[1] = 140; // G
            px[2] = 70;  // low B
        }
        let (g1, grid1) = AmbientVision::analyze_rgb24(&warm_frame, &[]);
        assert!(g1.mean_luma > 0.45);
        assert!(g1.warmth_ratio > 0.15);
        assert!(g1.scene_cue.contains("warm"));

        // Shift half the frame darker -> noticeable motion delta
        let mut moved_frame = warm_frame.clone();
        for px in moved_frame[..(FRAME_W * FRAME_H * 3 / 2)].chunks_exact_mut(3) {
            px[0] = 30;
            px[1] = 30;
            px[2] = 30;
        }
        let (g2, _) = AmbientVision::analyze_rgb24(&moved_frame, &grid1);
        assert!(g2.motion_delta > 0.35);
    }
}
