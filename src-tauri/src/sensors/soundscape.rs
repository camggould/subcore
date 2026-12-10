use std::f32::consts::PI;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::process::Command;

use crate::db::EpisodicDb;

pub const SOUNDSCAPE_STATE_KV_KEY: &str = "ambient_soundscape_v1";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SoundscapeState {
    /// Strict opt-in: off by default. Captures only spectral texture in RAM — zero speech/STT, zero saved audio.
    #[serde(default)]
    pub enabled: bool,
    /// Periodic sampling interval in seconds (`0` = on-demand only).
    #[serde(default = "default_interval_sec")]
    pub interval_sec: u64,
    /// AVFoundation audio input index (`"0"` = default microphone).
    #[serde(default = "default_device_index")]
    pub device_index: String,
    pub last_sample_at: Option<DateTime<Utc>>,
    pub energy_norm: f64,
    pub band_low: f64,
    pub band_mid: f64,
    pub band_high: f64,
    pub spectral_flatness: f64,
    pub transient_rate: f64,
    pub texture_cue: String,
    pub last_error: Option<String>,
}

fn default_interval_sec() -> u64 {
    240
}

fn default_device_index() -> String {
    "0".to_string()
}

impl Default for SoundscapeState {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_sec: default_interval_sec(),
            device_index: default_device_index(),
            last_sample_at: None,
            energy_norm: 0.0,
            band_low: 0.0,
            band_mid: 0.0,
            band_high: 0.0,
            spectral_flatness: 0.0,
            transient_rate: 0.0,
            texture_cue: "sensor resting".to_string(),
            last_error: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SoundscapeSample {
    pub timestamp: DateTime<Utc>,
    pub energy_norm: f64,
    pub band_low: f64,
    pub band_mid: f64,
    pub band_high: f64,
    pub spectral_flatness: f64,
    pub transient_rate: f64,
    pub texture_cue: String,
}

/// **Zero-Word Ambient Soundscape Sensor (100% Local, Pure-Rust Spectral FFT)**
///
/// Captures a 1.5-second 16kHz PCM16 window strictly in RAM via `ffmpeg`, computes only
/// non-recoverable macro acoustic descriptors (overall quietness, 3-band spectral tilt,
/// spectral flatness, transient onset rate), and discards the raw audio immediately.
/// Never writes audio to disk and never transcribes words.
pub struct AmbientSoundscape {
    pub state: SoundscapeState,
}

impl AmbientSoundscape {
    pub fn new(db: &EpisodicDb) -> Self {
        let mut state = db
            .get_kv(SOUNDSCAPE_STATE_KV_KEY)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<SoundscapeState>(&raw).ok())
            .unwrap_or_default();
        if state.device_index.trim().is_empty() {
            state.device_index = default_device_index();
        }
        Self { state }
    }

    pub fn save(&self, db: &EpisodicDb) {
        if let Ok(json) = serde_json::to_string(&self.state) {
            let _ = db.set_kv(SOUNDSCAPE_STATE_KV_KEY, &json);
        }
    }

    pub fn set_config(
        &mut self,
        enabled: bool,
        interval_sec: Option<u64>,
        device_index: Option<String>,
    ) {
        self.state.enabled = enabled;
        if let Some(iv) = interval_sec {
            self.state.interval_sec = if iv == 0 { 0 } else { iv.clamp(60, 3600) };
        }
        if let Some(idx) = device_index.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
            self.state.device_index = idx;
        }
        if !enabled {
            self.state.last_error = None;
            self.state.texture_cue = "sensor resting".to_string();
        }
    }

    pub fn should_auto_sample(&self, now: DateTime<Utc>) -> bool {
        if !self.state.enabled || self.state.interval_sec == 0 {
            return false;
        }
        match self.state.last_sample_at {
            None => true,
            Some(prev) => (now - prev).num_seconds() >= self.state.interval_sec as i64,
        }
    }

    /// Pure-Rust spectral texture analysis directly on 16kHz mono PCM16 samples (0 external deps, <2ms).
    pub fn analyze_pcm16(samples: &[i16], sample_rate: u32, now: DateTime<Utc>) -> SoundscapeSample {
        let sr = sample_rate.max(8000) as f32;
        if samples.len() < 512 {
            return SoundscapeSample {
                timestamp: now,
                energy_norm: 0.0,
                band_low: 0.0,
                band_mid: 0.0,
                band_high: 0.0,
                spectral_flatness: 0.0,
                transient_rate: 0.0,
                texture_cue: "dead silent room".to_string(),
            };
        }

        let floats: Vec<f32> = samples.iter().map(|&s| (s as f32) / 32768.0).collect();
        let frame_len = 512usize;
        let hop = 256usize;

        // 12 log-spaced Goertzel probe frequencies across low/mid/high room bands
        const PROBE_FREQS: [f32; 12] = [
            80.0, 140.0, 240.0, // low (hum, bass, rain rumble)
            420.0, 720.0, 1200.0, 1950.0, // mid (room tone, music, voices)
            2900.0, 3900.0, 4900.0, 5800.0, 6600.0, // high (typing clicks, rain patter, hiss)
        ];

        let mut band_acc = [0.0_f64; 12];
        let mut frame_rms_list = Vec::<f32>::new();
        let mut pos = 0usize;
        let mut frames = 0usize;

        while pos + frame_len <= floats.len() && frames < 120 {
            let frame = &floats[pos..pos + frame_len];
            pos += hop;
            frames += 1;

            let rms = (frame.iter().map(|x| x * x).sum::<f32>() / frame_len as f32).sqrt();
            frame_rms_list.push(rms);

            for (bi, &freq) in PROBE_FREQS.iter().enumerate() {
                let omega = 2.0 * PI * freq / sr;
                let coeff = 2.0 * omega.cos();
                let mut s_prev = 0.0_f32;
                let mut s_prev2 = 0.0_f32;
                for &x in frame {
                    let s = x + coeff * s_prev - s_prev2;
                    s_prev2 = s_prev;
                    s_prev = s;
                }
                let power = (s_prev2 * s_prev2 + s_prev * s_prev - coeff * s_prev * s_prev2).max(0.0);
                band_acc[bi] += (power as f64).sqrt() / frame_len as f64;
            }
        }

        let n_f = (frames.max(1)) as f64;
        for b in &mut band_acc {
            *b /= n_f;
        }

        let mean_rms = if frame_rms_list.is_empty() {
            0.0_f64
        } else {
            frame_rms_list.iter().map(|&x| x as f64).sum::<f64>() / frame_rms_list.len() as f64
        };
        // Perceptual log-compressed loudness `0.0..1.0` (~-65dB -> 0, ~-10dB -> 1)
        let db = 20.0 * (mean_rms.max(1e-5)).log10();
        let energy_norm = ((db + 62.0) / 50.0).clamp(0.0, 1.0);

        let raw_low: f64 = band_acc[0..3].iter().sum::<f64>() / 3.0;
        let raw_mid: f64 = band_acc[3..7].iter().sum::<f64>() / 4.0;
        let raw_high: f64 = band_acc[7..12].iter().sum::<f64>() / 5.0;
        let band_sum = (raw_low + raw_mid + raw_high).max(1e-9);
        let band_low = (raw_low / band_sum).clamp(0.0, 1.0);
        let band_mid = (raw_mid / band_sum).clamp(0.0, 1.0);
        let band_high = (raw_high / band_sum).clamp(0.0, 1.0);

        // Spectral flatness = geometric mean / arithmetic mean across probes (1.0 = broadband noise/rain, 0.1 = pure tonal music)
        let arith = (band_acc.iter().sum::<f64>() / 12.0).max(1e-9);
        let log_sum: f64 = band_acc.iter().map(|&v| v.max(1e-9).ln()).sum();
        let geom = (log_sum / 12.0).exp();
        let spectral_flatness = (geom / arith).clamp(0.0, 1.0);

        // Transient onset rate: fraction of frames spiking >= 1.55x over the prior frame
        let mut spikes = 0usize;
        for i in 1..frame_rms_list.len() {
            let prev = frame_rms_list[i - 1].max(0.002);
            if frame_rms_list[i] > prev * 1.55 && frame_rms_list[i] > 0.008 {
                spikes += 1;
            }
        }
        let transient_rate = if frame_rms_list.len() > 1 {
            ((spikes as f64) / ((frame_rms_list.len() - 1) as f64) * 3.5).clamp(0.0, 1.0)
        } else {
            0.0
        };

        let texture_cue = if energy_norm < 0.16 {
            "dead silent room"
        } else if spectral_flatness >= 0.62 && transient_rate < 0.25 {
            if band_high >= 0.24 {
                "steady rain or soft air texture"
            } else {
                "quiet steady ambient hum"
            }
        } else if transient_rate >= 0.34 && band_high >= 0.22 {
            "rhythmic typing or tactile room activity"
        } else if spectral_flatness < 0.45 && energy_norm >= 0.28 && (band_low + band_mid) > 0.72 {
            "warm musical or harmonic room"
        } else if energy_norm >= 0.56 {
            "lively active room"
        } else {
            "calm lived-in room murmur"
        }
        .to_string();

        SoundscapeSample {
            timestamp: now,
            energy_norm: (energy_norm * 100.0).round() / 100.0,
            band_low: (band_low * 100.0).round() / 100.0,
            band_mid: (band_mid * 100.0).round() / 100.0,
            band_high: (band_high * 100.0).round() / 100.0,
            spectral_flatness: (spectral_flatness * 100.0).round() / 100.0,
            transient_rate: (transient_rate * 100.0).round() / 100.0,
            texture_cue,
        }
    }

    /// Capture a 1.5-second PCM16 window strictly in RAM via `ffmpeg` and compute spectral texture.
    pub async fn sample_once(&mut self, now: DateTime<Utc>) -> Result<SoundscapeSample, String> {
        let dev = format!(":{}", self.state.device_index.trim());
        let output = tokio::time::timeout(
            std::time::Duration::from_secs(6),
            Command::new("ffmpeg")
                .args([
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-f",
                    "avfoundation",
                    "-i",
                    &dev,
                    "-t",
                    "1.5",
                    "-ac",
                    "1",
                    "-ar",
                    "16000",
                    "-f",
                    "s16le",
                    "pipe:1",
                ])
                .output(),
        )
        .await
        .map_err(|_| "Soundscape mic capture timed out".to_string())?
        .map_err(|e| format!("ffmpeg soundscape failed: {e}"))?;

        if !output.status.success() || output.stdout.len() < 1024 {
            let err_txt = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let msg = if err_txt.is_empty() {
                "Microphone unavailable or permission not granted".to_string()
            } else {
                err_txt.chars().take(160).collect()
            };
            self.state.last_error = Some(msg.clone());
            return Err(msg);
        }

        let mut samples = Vec::with_capacity(output.stdout.len() / 2);
        for chunk in output.stdout.chunks_exact(2) {
            samples.push(i16::from_le_bytes([chunk[0], chunk[1]]));
        }

        let sample = Self::analyze_pcm16(&samples, 16000, now);
        self.state.last_sample_at = Some(now);
        self.state.energy_norm = sample.energy_norm;
        self.state.band_low = sample.band_low;
        self.state.band_mid = sample.band_mid;
        self.state.band_high = sample.band_high;
        self.state.spectral_flatness = sample.spectral_flatness;
        self.state.transient_rate = sample.transient_rate;
        self.state.texture_cue = sample.texture_cue.clone();
        self.state.last_error = None;
        Ok(sample)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_silence_harmonic_music_and_broadband_rain() {
        let now = Utc::now();

        // 1. Silence
        let silent = vec![0_i16; 16000];
        let s_sil = AmbientSoundscape::analyze_pcm16(&silent, 16000, now);
        assert!(s_sil.energy_norm < 0.16);
        assert!(s_sil.texture_cue.contains("silent"));

        // 2. Tonal music chord (low spectral flatness, strong low+mid)
        let music: Vec<i16> = (0..16000)
            .map(|i| {
                let t = i as f32 / 16000.0;
                let v = 0.25 * (2.0 * PI * 220.0 * t).sin()
                    + 0.22 * (2.0 * PI * 440.0 * t).sin()
                    + 0.16 * (2.0 * PI * 660.0 * t).sin();
                (v * 20000.0) as i16
            })
            .collect();
        let s_mus = AmbientSoundscape::analyze_pcm16(&music, 16000, now);
        assert!(s_mus.energy_norm > 0.35);
        assert!(
            s_mus.spectral_flatness < 0.45,
            "tonal chord should have low flatness, got {}",
            s_mus.spectral_flatness
        );

        // 3. Steady broadband rain / noise (high spectral flatness, low transient spikes)
        let mut rng: u64 = 0x1234_5678_9ABC_DEF0;
        let rain: Vec<i16> = (0..16000)
            .map(|_| {
                rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
                let f = ((rng >> 33) as f32 / (u32::MAX as f32) - 0.5) * 2.0;
                (f * 3500.0) as i16
            })
            .collect();
        let s_rain = AmbientSoundscape::analyze_pcm16(&rain, 16000, now);
        assert!(
            s_rain.spectral_flatness >= 0.62,
            "broadband rain should have high spectral flatness, got {}",
            s_rain.spectral_flatness
        );
    }
}
