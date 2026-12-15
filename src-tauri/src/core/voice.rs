use std::path::{Path, PathBuf};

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
    #[serde(default)]
    pub include_live_frame: bool,
    /// Optional escape hatch to bypass the fast local voice reflex front-end and go straight to the main brain.
    #[serde(default)]
    pub bypass_reflex: bool,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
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

/// Strip all internal harness tool XML tags (both paired `<tag ...>...</tag>` and self-closing
/// `<tag .../>`, plus any truncated trailing `<tag ...` fragment) so raw tool syntax never
/// leaks into chat bubbles or spoken audio.
pub fn strip_internal_tool_tags(text: &str) -> String {
    const TOOL_TAGS: &[&str] = &[
        "totem_action",
        "bsky_post",
        "bsky_reply",
        "bsky_like",
        "bsky_repost",
        "bsky_follow",
        "bsky_unfollow",
        "bsky_profile",
        "bsky_search",
        "bsky_feed",
        "bsky_browse",
        "music_play",
        "music_queue",
        "music_action",
        "playlist_add",
        "playlist_remove",
        "send_image",
        "meme",
        "reaction_meme",
        "react",
        "camera_glance",
        "vision_glance",
        "sandbox_write",
        "sandbox_create",
        "sandbox_run",
        "sandbox_exec",
        "sandbox_bg",
        "sandbox_screenshot",
        "studio_start",
        "studio_delegate",
        "studio_status",
        "studio_steer",
        "studio_checkpoint",
        "studio_finish",
        "run_skill",
        "rebuild_app",
        "deploy_ios",
        "request_permission",
        "arc_create",
        "arc_update",
        "arc_complete",
        "craft_note",
        "private_note",
        "focus_interest",
        "drop_interest",
        "save_discovery",
        "remember",
        "set_identity",
        "set_avatar",
        "speaker_name",
        "schedule_checkin",
        "ping_later",
        "skill_create",
        "follow_pull",
        "next",
        "silent",
        "search_chat",
        "task",
    ];

    let mut out = text.to_string();
    for tag in TOOL_TAGS {
        let open_needle = format!("<{tag}");
        let close_needle = format!("</{tag}>");

        // Remove paired <tag ...>...</tag> or self-closing <tag ... /> blocks
        let mut guard = 0usize;
        while guard < 64 {
            guard += 1;
            let lower = out.to_ascii_lowercase();
            let Some(start) = lower.find(&open_needle) else {
                break;
            };
            // Ensure tag name boundary (space, '>', '/', or newline after `<tag`)
            let after_name = start + open_needle.len();
            if let Some(ch) = lower[after_name..].chars().next() {
                if !matches!(ch, ' ' | '\t' | '\n' | '\r' | '>' | '/') {
                    break;
                }
            }
            if let Some(rel_gt) = out[start..].find('>') {
                let open_end = start + rel_gt + 1;
                let is_self_closing = out[start..open_end].trim_end().ends_with("/>");
                if is_self_closing {
                    out.replace_range(start..open_end, " ");
                } else if let Some(rel_close) = lower[open_end..].find(&close_needle) {
                    let full_end = open_end + rel_close + close_needle.len();
                    out.replace_range(start..full_end, " ");
                } else {
                    // Unclosed opening tag: strip just the opening tag so human prose isn't lost
                    out.replace_range(start..open_end, " ");
                }
            } else {
                // Truncated tag fragment at end of string (`<totem_action action="set"...`)
                out.truncate(start);
                break;
            }
        }

        // Remove any stray orphan closing tags `</tag>`
        let mut close_guard = 0usize;
        while close_guard < 32 {
            close_guard += 1;
            let lower = out.to_ascii_lowercase();
            let Some(pos) = lower.find(&close_needle) else {
                break;
            };
            out.replace_range(pos..pos + close_needle.len(), " ");
        }
    }
    out
}

/// Strip markdown formatting, code blocks, action cards, URLs, and all tool XML tags
/// so spoken audio sounds natural and NEVER reads tool calls or code aloud.
pub fn clean_for_speech(text: &str) -> String {
    let mut stripped = strip_internal_tool_tags(text);

    // 1. Strip ALL bracketed inline UI tokens: [[action_card:...]], [[bsky_post:...]], [[image:...]], etc.
    let mut card_guard = 0usize;
    while card_guard < 64 {
        card_guard += 1;
        let Some(start) = stripped.find("[[") else {
            break;
        };
        if let Some(rel_end) = stripped[start..].find("]]") {
            stripped.replace_range(start..start + rel_end + 2, " ");
        } else {
            stripped.truncate(start);
            break;
        }
    }

    // 2. Strip fenced code blocks ```...``` completely (so code/JSON/XML is never read aloud)
    let mut fence_guard = 0usize;
    while fence_guard < 32 {
        fence_guard += 1;
        let Some(start) = stripped.find("```") else {
            break;
        };
        if let Some(rel_end) = stripped[start + 3..].find("```") {
            stripped.replace_range(start..start + 3 + rel_end + 3, " ");
        } else {
            stripped.truncate(start);
            break;
        }
    }

    // 3. Strip any remaining generic XML/HTML-like tags `<foo_bar attr="...">` so unknown tool tags stay silent
    let mut xml_guard = 0usize;
    while xml_guard < 64 {
        xml_guard += 1;
        let bytes = stripped.as_bytes();
        let mut found: Option<(usize, usize)> = None;
        for i in 0..bytes.len() {
            if bytes[i] == b'<' {
                let next = bytes.get(i + 1).copied();
                let looks_like_tag = matches!(next, Some(b'/') | Some(b'a'..=b'z') | Some(b'A'..=b'Z'));
                if looks_like_tag {
                    if let Some(rel_gt) = stripped[i..].find('>') {
                        let candidate = &stripped[i..i + rel_gt + 1];
                        // Heuristic: real tool/HTML tags have an identifier and either `/`, `=`, or known tag shape
                        if candidate.contains('_')
                            || candidate.contains('=')
                            || candidate.starts_with("</")
                            || candidate.ends_with("/>")
                        {
                            found = Some((i, i + rel_gt + 1));
                            break;
                        }
                    }
                }
            }
        }
        if let Some((a, b)) = found {
            stripped.replace_range(a..b, " ");
        } else {
            break;
        }
    }

    // 4. Convert markdown images `![alt](url)` -> "" and links `[label](url)` -> `label`
    let mut link_guard = 0usize;
    while link_guard < 32 {
        link_guard += 1;
        let Some(br_open) = stripped.find('[') else {
            break;
        };
        let Some(rel_br_close) = stripped[br_open..].find("](") else {
            break;
        };
        let br_close = br_open + rel_br_close;
        let Some(rel_paren_close) = stripped[br_close + 2..].find(')') else {
            break;
        };
        let paren_close = br_close + 2 + rel_paren_close;
        let is_img = br_open > 0 && stripped.as_bytes()[br_open - 1] == b'!';
        let label = if is_img {
            String::new()
        } else {
            stripped[br_open + 1..br_close].to_string()
        };
        let replace_start = if is_img { br_open - 1 } else { br_open };
        stripped.replace_range(replace_start..paren_close + 1, &label);
    }

    // 5. Drop bare URLs and `/sandbox/...` or `/gallery/...` paths so TTS never spells them out
    let mut tokens_clean = Vec::new();
    for tok in stripped.split_whitespace() {
        let trimmed = tok.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | '"' | '\'' | '<' | '>' | ',' | '.'));
        if trimmed.starts_with("http://")
            || trimmed.starts_with("https://")
            || trimmed.starts_with("/sandbox/")
            || trimmed.starts_with("/gallery/")
        {
            continue;
        }
        tokens_clean.push(tok);
    }
    stripped = tokens_clean.join(" ");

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

/// Compute local speech cadence (WPM) modulated by Insula + full Endocrine/PAD tide:
/// frustration/excitement/drive = brisker & sharper; melancholy/nocturnal quiet = gentler & slower.
pub fn insula_speech_rate_wpm(insula: &InsulaSnapshot) -> u32 {
    let base = 184.0_f64;
    let excitement = (insula.creative_itch * 0.5 + insula.curiosity_debt * 0.5 - insula.social_saturation * 0.35)
        .clamp(-0.5, 0.8);
    let endo_shift = (insula.endocrine.drive - 0.34) * 14.0
        + insula.endocrine.agitation * 16.0
        + (insula.endocrine.arousal - 0.36) * 12.0
        - (insula.endocrine.quiet - 0.14) * 18.0;
    (base + excitement * 22.0 + endo_shift)
        .round()
        .clamp(154.0, 218.0) as u32
}

/// Compute Kokoro-82M neural speech speed multiplier (`0.88..1.16`) modulated by Insula + Endocrine/PAD tide.
pub fn insula_kokoro_speed(insula: &InsulaSnapshot) -> f64 {
    let excitement = (insula.creative_itch * 0.5 + insula.curiosity_debt * 0.5
        - insula.social_saturation * 0.35)
        .clamp(-0.5, 0.8);
    let endo_delta = ((insula.endocrine.drive - 0.34) * 0.08
        + insula.endocrine.agitation * 0.06
        + (insula.endocrine.arousal - 0.36) * 0.05
        - (insula.endocrine.quiet - 0.14) * 0.09)
        .clamp(-0.08, 0.08);
    (((1.02 + excitement * 0.10 + endo_delta).clamp(0.88, 1.16)) * 100.0).round() / 100.0
}

/// Quick local reachability probe for the warm Kokoro-82M HTTP daemon.
pub async fn is_kokoro_reachable() -> bool {
    let base = std::env::var("SUBCORE_KOKORO_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "http://127.0.0.1:8089/synthesize".to_string());
    let health_url = base
        .strip_suffix("/synthesize")
        .map(|prefix| format!("{prefix}/health"))
        .unwrap_or_else(|| "http://127.0.0.1:8089/health".to_string());
    let Ok(client) = reqwest::Client::builder()
        .timeout(std::time::Duration::from_millis(350))
        .build()
    else {
        return false;
    };
    client
        .get(health_url)
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KokoroCliPaths {
    pub python: PathBuf,
    pub model: PathBuf,
    pub voices: PathBuf,
    pub script: Option<PathBuf>,
}

const INLINE_KOKORO_SYNTH_PY: &str = r#"
import sys, soundfile as sf
from kokoro_onnx import Kokoro
model, voices, text, voice, speed, out = sys.argv[1:7]
lang = "en-gb" if voice.startswith(("bf_", "bm_")) else "en-us"
k = Kokoro(model, voices)
samples, sr = k.create(text, voice=voice, speed=float(speed), lang=lang)
sf.write(out, samples, sr, format="WAV", subtype="PCM_16")
"#;

pub(crate) fn resolve_kokoro_cli_paths_in(
    data_roots: &[PathBuf],
    script_candidates: &[PathBuf],
) -> Option<KokoroCliPaths> {
    let env_py = std::env::var("SUBCORE_KOKORO_PYTHON")
        .ok()
        .map(|s| PathBuf::from(s.trim()))
        .filter(|p| p.is_file());
    let mut python = env_py;
    let mut model = None;
    let mut voices = None;

    for root in data_roots {
        if python.is_none() {
            let cand_py = root.join("tts-venv/bin/python");
            if cand_py.is_file() {
                python = Some(cand_py);
            }
        }
        if model.is_none() || voices.is_none() {
            let cand_model = root.join("tts-models/kokoro-v1.0.onnx");
            let cand_voices = root.join("tts-models/voices-v1.0.bin");
            if cand_model.is_file() && cand_voices.is_file() {
                model = Some(cand_model);
                voices = Some(cand_voices);
            }
        }
        if python.is_some() && model.is_some() && voices.is_some() {
            break;
        }
    }

    let (python, model, voices) = (python?, model?, voices?);
    let script = script_candidates.iter().find(|p| p.is_file()).cloned();
    Some(KokoroCliPaths { python, model, voices, script })
}

fn resolve_kokoro_cli_paths() -> Option<KokoroCliPaths> {
    let mut data_roots = vec![PathBuf::from("./data"), crate::config::default_data_dir()];
    let mut script_candidates = vec![
        PathBuf::from("./scripts/kokoro_tts.py"),
        crate::config::default_data_dir().join("scripts/kokoro_tts.py"),
    ];
    if let Some(repo) = crate::config::current_runtime_config()
        .local_repo_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let repo_path = Path::new(repo);
        data_roots.push(repo_path.join("data"));
        script_candidates.push(repo_path.join("scripts/kokoro_tts.py"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            script_candidates.push(dir.join("../Resources/scripts/kokoro_tts.py"));
            script_candidates.push(dir.join("../Resources/_up_/scripts/kokoro_tts.py"));
        }
    }
    resolve_kokoro_cli_paths_in(&data_roots, &script_candidates)
}

/// Map a Kokoro voice ID (or direct macOS voice name) to a distinct built-in macOS `say` voice
/// so previews and calls still reflect accent/gender selection when Kokoro is not installed.
pub fn map_kokoro_voice_to_macos_say(requested: Option<&str>) -> String {
    let trimmed = requested.map(str::trim).filter(|s| !s.is_empty());
    match trimmed {
        Some("am_puck") => "Eddy (English (US))".to_string(),
        Some("am_liam") => "Reed (English (US))".to_string(),
        Some("am_eric") => "Rocko (English (US))".to_string(),
        Some("am_echo") => "Fred".to_string(),
        Some("am_michael") => "Ralph".to_string(),
        Some("am_fenrir") => "Albert".to_string(),
        Some("af_heart") => "Samantha".to_string(),
        Some("af_bella") => "Flo (English (US))".to_string(),
        Some("af_nova") => "Shelley (English (US))".to_string(),
        Some("af_sarah") => "Sandy (English (US))".to_string(),
        Some("af_sky") => "Kathy".to_string(),
        Some("bm_fable") => "Daniel".to_string(),
        Some("bm_daniel") => "Reed (English (UK))".to_string(),
        Some("bm_george") => "Eddy (English (UK))".to_string(),
        Some("bf_emma") => "Shelley (English (UK))".to_string(),
        Some("bf_alice") => "Flo (English (UK))".to_string(),
        Some("bf_lily") => "Sandy (English (UK))".to_string(),
        Some(other) if other.starts_with("bm_") => "Daniel".to_string(),
        Some(other) if other.starts_with("bf_") => "Shelley (English (UK))".to_string(),
        Some(other) if other.starts_with("am_") => "Reed (English (US))".to_string(),
        Some(other) if other.starts_with("af_") => "Samantha".to_string(),
        Some(direct) => direct.to_string(),
        None => std::env::var("SUBCORE_LOCAL_VOICE")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Samantha".to_string()),
    }
}

/// Try local **Kokoro-82M** neural TTS first (warm daemon on `127.0.0.1:8089`, or one-shot
/// local Kokoro CLI), converting 24kHz WAV to compact AAC M4A when needed for Safari/iOS.
/// Falls back to macOS `say` (mapped to the requested voice) only if Kokoro isn't installed.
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

    // 2. Fallback: one-shot local Kokoro-82M CLI if venv + weights exist in ./data, App Support, or repo
    let wav_bytes_opt = match wav_bytes_opt {
        Some(b) if b.len() > 100 => Some(b),
        _ => {
            if let Some(paths) = resolve_kokoro_cli_paths() {
                let stamp = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0);
                let wav_tmp = std::env::temp_dir().join(format!("subcore_kokoro_{stamp}.wav"));
                let mut cmd = Command::new(&paths.python);
                if let Some(ref script) = paths.script {
                    cmd.arg(script)
                        .arg("--model")
                        .arg(&paths.model)
                        .arg("--voices")
                        .arg(&paths.voices)
                        .arg("--text")
                        .arg(&spoken)
                        .arg("--voice")
                        .arg(&kokoro_voice)
                        .arg("--speed")
                        .arg(format!("{kokoro_speed:.2}"))
                        .arg("--out")
                        .arg(&wav_tmp);
                } else {
                    cmd.arg("-c")
                        .arg(INLINE_KOKORO_SYNTH_PY)
                        .arg(&paths.model)
                        .arg(&paths.voices)
                        .arg(&spoken)
                        .arg(&kokoro_voice)
                        .arg(format!("{kokoro_speed:.2}"))
                        .arg(&wav_tmp);
                }
                let out = cmd.output().await;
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

    // 3. Last-resort fallback: macOS `say` -> `afconvert` M4A (honoring the requested voice)
    let voice = map_kokoro_voice_to_macos_say(Some(&kokoro_voice));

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

    #[test]
    fn silences_tool_tags_code_blocks_action_cards_and_urls() {
        let leaky = r###"Turning both office lights to red now.<totem_action action="set" target="Office/Office 1" setting="color" value="#FF0000" />
<totem_action action="set" target="Office/Office 2" setting="color" value="#FF0000" />
<bsky_post>secret draft</bsky_post>
<custom_tool foo="bar" />
```json
{"hue": 0, "saturation": 1}
```
Check out [my synth](https://subcore-art.vercel.app) or https://example.com/raw
[[action_card:{"kind":"totem_home","title":"Set Office 1"}]]"###;

        let spoken = clean_for_speech(leaky);
        assert_eq!(spoken, "Turning both office lights to red now. Check out my synth or");
        assert!(!spoken.contains("totem_action"));
        assert!(!spoken.contains("FF0000"));
        assert!(!spoken.contains("hue"));
        assert!(!spoken.contains("action_card"));
        assert!(!spoken.contains("https://"));
    }

    #[test]
    fn maps_curated_kokoro_voices_to_distinct_macos_say_fallbacks() {
        assert_ne!(
            map_kokoro_voice_to_macos_say(Some("am_michael")),
            map_kokoro_voice_to_macos_say(Some("af_heart"))
        );
        assert_ne!(
            map_kokoro_voice_to_macos_say(Some("am_puck")),
            map_kokoro_voice_to_macos_say(Some("bm_fable"))
        );
        assert_eq!(map_kokoro_voice_to_macos_say(Some("bm_fable")), "Daniel");
        assert_eq!(map_kokoro_voice_to_macos_say(Some("bf_emma")), "Shelley (English (UK))");
        assert_eq!(map_kokoro_voice_to_macos_say(Some("Karen")), "Karen");
    }

    #[test]
    fn resolves_kokoro_cli_paths_from_non_cwd_data_root() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("subcore_kokoro_paths_{nanos}"));
        let py = root.join("tts-venv/bin/python");
        let model = root.join("tts-models/kokoro-v1.0.onnx");
        let voices = root.join("tts-models/voices-v1.0.bin");
        std::fs::create_dir_all(py.parent().unwrap()).unwrap();
        std::fs::create_dir_all(model.parent().unwrap()).unwrap();
        std::fs::write(&py, "").unwrap();
        std::fs::write(&model, "").unwrap();
        std::fs::write(&voices, "").unwrap();

        let missing = root.join("missing");
        let resolved = resolve_kokoro_cli_paths_in(&[missing, root.clone()], &[]).expect("resolved");
        assert_eq!(resolved.python, py);
        assert_eq!(resolved.model, model);
        assert_eq!(resolved.voices, voices);
        assert!(resolved.script.is_none());

        let _ = std::fs::remove_dir_all(root);
    }
}
