use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use serde::{Deserialize, Serialize};
use tokio::process::Command;

use crate::schemas::{BrainActivationEvent, InsulaSnapshot, SpeakerMatchResult};

/// 100% Local Voice Turn Request (Zero Cloud Audio Billing).
///
/// The client (Mac Web / iOS) captures speech audio + transcript locally (`SFSpeechRecognizer` /
/// Web Speech API) and optionally sends raw 16kHz mono signed little-endian PCM16 (`pcm16_base64`)
/// so the brain can extract a 64-D pure-Rust acoustic voiceprint and recognize who is speaking
/// automatically before generating and synthesizing a local voice reply.
#[derive(Debug, Clone, Deserialize)]
pub struct VoiceTurnRequest {
    pub transcript: String,
    #[serde(default)]
    pub pcm16_base64: Option<String>,
    #[serde(default = "default_sample_rate")]
    pub sample_rate: u32,
    #[serde(default)]
    pub speaker_name_hint: Option<String>,
    #[serde(default)]
    pub voice: Option<String>,
    #[serde(default)]
    pub skip_tts: bool,
}

fn default_sample_rate() -> u32 {
    16000
}

#[derive(Debug, Clone, Serialize)]
pub struct VoiceTurnResponse {
    pub reply_text: String,
    pub audio_base64: Option<String>,
    pub audio_mime: Option<String>,
    pub voice_name: String,
    pub speech_rate_wpm: u32,
    pub speaker: Option<SpeakerMatchResult>,
    pub activations: Vec<BrainActivationEvent>,
}

/// Decode base64 little-endian signed 16-bit PCM into `Vec<i16>`.
pub fn decode_pcm16_base64(encoded: &str) -> Result<Vec<i16>, String> {
    let bytes = B64
        .decode(encoded.trim())
        .map_err(|e| format!("Invalid pcm16_base64: {e}"))?;
    if bytes.len() < 4 {
        return Err("PCM16 payload too small".to_string());
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for chunk in bytes.chunks_exact(2) {
        out.push(i16::from_le_bytes([chunk[0], chunk[1]]));
    }
    Ok(out)
}

/// Strip markdown formatting and control tags so spoken audio sounds natural and conversational.
pub fn clean_for_speech(text: &str) -> String {
    let mut stripped = text.to_string();
    for prefix in ["[[action_card:", "[[bsky_post:", "[[image:"] {
        while let Some(start) = stripped.find(prefix) {
            if let Some(rel_end) = stripped[start..].find("]]") {
                stripped.replace_range(start..start + rel_end + 2, " ");
            } else {
                break;
            }
        }
    }
    let mut s = stripped
        .replace("```", " ")
        .replace("**", "")
        .replace("__", "")
        .replace('`', "")
        .replace('#', "")
        .replace(" — ", ", ")
        .replace(" -- ", ", ")
        .replace("—", ", ")
        .replace("--", ", ");
    // Collapse whitespace
    s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    // Cap length for snappy conversational turns
    if s.chars().count() > 620 {
        s = format!("{}...", s.chars().take(617).collect::<String>());
    }
    s
}

/// Compute local speech cadence (WPM) modulated by the agent's live Insula state:
/// excited/curious = brisker; calm/saturated = gentler.
pub fn insula_speech_rate_wpm(insula: &InsulaSnapshot) -> u32 {
    let base = 184.0_f64;
    let excitement = (insula.creative_itch * 0.5 + insula.curiosity_debt * 0.5 - insula.social_saturation * 0.35)
        .clamp(-0.5, 0.8);
    (base + excitement * 24.0).round().clamp(162.0, 212.0) as u32
}

/// Compute Kokoro-82M neural speech speed multiplier (`0.94..1.12`) modulated by Insula.
pub fn insula_kokoro_speed(insula: &InsulaSnapshot) -> f64 {
    let excitement = (insula.creative_itch * 0.5 + insula.curiosity_debt * 0.5
        - insula.social_saturation * 0.35)
        .clamp(-0.5, 0.8);
    ((1.02 + excitement * 0.12) * 100.0).round() / 100.0
}

/// Try local **Kokoro-82M** neural TTS first (warm daemon on `127.0.0.1:8089`, or one-shot
/// `./data/tts-venv/bin/python scripts/kokoro_tts.py`), converting the 24kHz WAV to compact
/// AAC M4A for Safari/iOS. Falls back to macOS `say` only if Kokoro isn't installed.
pub async fn synthesize_local_speech_m4a(
    text: &str,
    insula: &InsulaSnapshot,
    requested_voice: Option<&str>,
) -> Result<(String, String, String, u32), String> {
    let spoken = clean_for_speech(text);
    if spoken.is_empty() {
        return Err("Empty speech text".to_string());
    }

    let rate = insula_speech_rate_wpm(insula);
    let kokoro_voice = requested_voice
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .or_else(|| {
            std::env::var("SUBCORE_KOKORO_VOICE")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "am_michael".to_string());
    let kokoro_speed = insula_kokoro_speed(insula);

    // 1. Try warm local Kokoro-82M HTTP daemon (127.0.0.1:8089, ~150-350ms latency, 0 cloud cost)
    let kokoro_url = std::env::var("SUBCORE_KOKORO_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "http://127.0.0.1:8089/synthesize".to_string());

    let wav_bytes_opt: Option<Vec<u8>> = if let Ok(client) = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
    {
        match client
            .post(&kokoro_url)
            .json(&serde_json::json!({
                "text": spoken,
                "voice": kokoro_voice,
                "speed": kokoro_speed,
            }))
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => resp.bytes().await.ok().map(|b| b.to_vec()),
            _ => None,
        }
    } else {
        None
    };

    // 2. Fallback: one-shot local Kokoro-82M CLI if venv + weights exist locally
    let wav_bytes_opt = match wav_bytes_opt {
        Some(b) if b.len() > 100 => Some(b),
        _ => {
            let py = std::path::Path::new("./data/tts-venv/bin/python");
            let script = std::path::Path::new("./scripts/kokoro_tts.py");
            let model = std::path::Path::new("./data/tts-models/kokoro-v1.0.onnx");
            if py.is_file() && script.is_file() && model.is_file() {
                let stamp = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0);
                let wav_tmp = std::env::temp_dir().join(format!("subcore_kokoro_{stamp}.wav"));
                let out = Command::new(py)
                    .arg(script)
                    .arg("--text")
                    .arg(&spoken)
                    .arg("--voice")
                    .arg(&kokoro_voice)
                    .arg("--speed")
                    .arg(format!("{kokoro_speed:.2}"))
                    .arg("--out")
                    .arg(&wav_tmp)
                    .output()
                    .await;
                if matches!(out, Ok(ref o) if o.status.success()) {
                    let bytes = tokio::fs::read(&wav_tmp).await.ok();
                    let _ = tokio::fs::remove_file(&wav_tmp).await;
                    bytes.filter(|b| b.len() > 100)
                } else {
                    let _ = tokio::fs::remove_file(&wav_tmp).await;
                    None
                }
            } else {
                None
            }
        }
    };

    if let Some(wav_bytes) = wav_bytes_opt {
        // Fast path: for snappy 1-15s voice replies (<= 750KB WAV), return 24kHz WAV directly!
        // Both iOS AVAudioPlayer and Safari/WebAudio decode audio/wav natively with zero transcode latency.
        if wav_bytes.len() <= 750_000 {
            return Ok((
                B64.encode(wav_bytes),
                "audio/wav".to_string(),
                format!("kokoro:{kokoro_voice}"),
                rate,
            ));
        }
        // Longer clips: convert 24kHz WAV -> compact AAC M4A for lighter transfer
        let stamp = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0);
        let wav_path = std::env::temp_dir().join(format!("subcore_k_{stamp}.wav"));
        let m4a_path = std::env::temp_dir().join(format!("subcore_k_{stamp}.m4a"));
        if tokio::fs::write(&wav_path, &wav_bytes).await.is_ok() {
            // Prefer macOS native afconvert; fall back to cross-platform ffmpeg on Linux containers
            let conv = if std::path::Path::new("/usr/bin/afconvert").is_file() {
                Command::new("/usr/bin/afconvert")
                    .args(["-f", "m4af", "-d", "aac"])
                    .arg(&wav_path)
                    .arg(&m4a_path)
                    .output()
                    .await
            } else {
                Command::new("ffmpeg")
                    .args(["-y", "-loglevel", "error", "-i"])
                    .arg(&wav_path)
                    .args(["-c:a", "aac", "-b:a", "96k"])
                    .arg(&m4a_path)
                    .output()
                    .await
            };
            let _ = tokio::fs::remove_file(&wav_path).await;
            if matches!(conv, Ok(ref o) if o.status.success()) {
                if let Ok(m4a_bytes) = tokio::fs::read(&m4a_path).await {
                    let _ = tokio::fs::remove_file(&m4a_path).await;
                    return Ok((
                        B64.encode(m4a_bytes),
                        "audio/mp4".to_string(),
                        format!("kokoro:{kokoro_voice}"),
                        rate,
                    ));
                }
            }
            let _ = tokio::fs::remove_file(&m4a_path).await;
        }
        // If afconvert ever failed, serve WAV directly
        return Ok((
            B64.encode(wav_bytes),
            "audio/wav".to_string(),
            format!("kokoro:{kokoro_voice}"),
            rate,
        ));
    }

    // 3. Last-resort fallback: macOS `say` -> `afconvert` M4A
    let voice = std::env::var("SUBCORE_LOCAL_VOICE")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Samantha".to_string());

    let stamp = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0);
    let aiff_path = std::env::temp_dir().join(format!("subcore_tts_{stamp}.aiff"));
    let m4a_path = std::env::temp_dir().join(format!("subcore_tts_{stamp}.m4a"));

    let say_out = Command::new("/usr/bin/say")
        .arg("-v")
        .arg(&voice)
        .arg("-r")
        .arg(rate.to_string())
        .arg("-o")
        .arg(&aiff_path)
        .arg(&spoken)
        .output()
        .await
        .map_err(|e| format!("say spawn failed: {e}"))?;

    if !say_out.status.success() {
        let _ = tokio::fs::remove_file(&aiff_path).await;
        let fallback_out = Command::new("/usr/bin/say")
            .arg("-r")
            .arg(rate.to_string())
            .arg("-o")
            .arg(&aiff_path)
            .arg(&spoken)
            .output()
            .await
            .map_err(|e| format!("say fallback failed: {e}"))?;
        if !fallback_out.status.success() {
            let _ = tokio::fs::remove_file(&aiff_path).await;
            return Err(format!(
                "say exited {}: {}",
                fallback_out.status,
                String::from_utf8_lossy(&fallback_out.stderr)
            ));
        }
    }

    let conv_out = Command::new("/usr/bin/afconvert")
        .arg("-f")
        .arg("m4af")
        .arg("-d")
        .arg("aac")
        .arg(&aiff_path)
        .arg(&m4a_path)
        .output()
        .await
        .map_err(|e| format!("afconvert failed: {e}"))?;

    let _ = tokio::fs::remove_file(&aiff_path).await;

    if !conv_out.status.success() {
        let _ = tokio::fs::remove_file(&m4a_path).await;
        return Err(format!(
            "afconvert exited {}: {}",
            conv_out.status,
            String::from_utf8_lossy(&conv_out.stderr)
        ));
    }

    let bytes = tokio::fs::read(&m4a_path)
        .await
        .map_err(|e| format!("read m4a failed: {e}"))?;
    let _ = tokio::fs::remove_file(&m4a_path).await;

    Ok((B64.encode(bytes), "audio/mp4".to_string(), voice, rate))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_markdown_and_decodes_pcm16() {
        let cleaned = clean_for_speech("**Hello** `world` — check #1!");
        assert_eq!(cleaned, "Hello world, check 1!");

        let samples: Vec<i16> = vec![0, 1024, -1024, 32767, -32768];
        let mut raw = Vec::new();
        for s in &samples {
            raw.extend_from_slice(&s.to_le_bytes());
        }
        let b64 = B64.encode(raw);
        let decoded = decode_pcm16_base64(&b64).unwrap();
        assert_eq!(decoded, samples);
    }
}
