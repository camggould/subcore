use serde::{Deserialize, Serialize};

use crate::core::voice::clean_for_speech;
use crate::schemas::{BrainActivationEvent, SpeakerMatchResult};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VoiceOption {
    pub id: &'static str,
    pub label: &'static str,
    pub accent: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct VoiceCatalogResponse {
    pub agent_id: String,
    pub selected_voice: String,
    pub kokoro_reachable: bool,
    pub voices: &'static [VoiceOption],
}

#[derive(Debug, Clone, Deserialize)]
pub struct VoicePreviewRequest {
    #[serde(default)]
    pub voice: String,
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VoicePreviewResponse {
    pub audio_base64: String,
    pub audio_mime: String,
    pub voice_name: String,
}

/// Incremental SSE events emitted by `POST /api/voice/turn/stream`.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum VoiceStreamEvent {
    Speaker { speaker: SpeakerMatchResult },
    Handoff {
        #[serde(skip_serializing_if = "Option::is_none")]
        bridge_text: Option<String>,
        reason: String,
    },
    Audio {
        index: usize,
        text: String,
        audio_base64: String,
        audio_mime: String,
        voice_name: String,
        speech_rate_wpm: u32,
        is_first: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        tier: Option<String>,
    },
    Done {
        reply_text: String,
        voice_name: String,
        speech_rate_wpm: u32,
        speaker: Option<SpeakerMatchResult>,
        activations: Vec<BrainActivationEvent>,
        chunks: usize,
        #[serde(skip_serializing_if = "Option::is_none")]
        tier: Option<String>,
    },
    Error { error: String },
}

/// Curated English voices bundled in Kokoro-82M (`voices-v1.0.bin`).
pub const CURATED_KOKORO_VOICES: &[VoiceOption] = &[
    VoiceOption { id: "am_puck", label: "Puck", accent: "US" },
    VoiceOption { id: "am_liam", label: "Liam", accent: "US" },
    VoiceOption { id: "am_eric", label: "Eric", accent: "US" },
    VoiceOption { id: "am_echo", label: "Echo", accent: "US" },
    VoiceOption { id: "am_michael", label: "Michael", accent: "US" },
    VoiceOption { id: "am_fenrir", label: "Fenrir", accent: "US" },
    VoiceOption { id: "af_heart", label: "Heart", accent: "US" },
    VoiceOption { id: "af_bella", label: "Bella", accent: "US" },
    VoiceOption { id: "af_nova", label: "Nova", accent: "US" },
    VoiceOption { id: "af_sarah", label: "Sarah", accent: "US" },
    VoiceOption { id: "af_sky", label: "Sky", accent: "US" },
    VoiceOption { id: "bm_fable", label: "Fable", accent: "UK" },
    VoiceOption { id: "bm_daniel", label: "Daniel", accent: "UK" },
    VoiceOption { id: "bm_george", label: "George", accent: "UK" },
    VoiceOption { id: "bf_emma", label: "Emma", accent: "UK" },
    VoiceOption { id: "bf_alice", label: "Alice", accent: "UK" },
    VoiceOption { id: "bf_lily", label: "Lily", accent: "UK" },
];

pub const DEFAULT_TTS_VOICE: &str = "am_michael";
pub const DEFAULT_PREVIEW_PHRASE: &str = "Hey, ready whenever you are.";

/// Resolve effective Kokoro voice: request override -> saved config -> `SUBCORE_KOKORO_VOICE` -> default.
pub fn resolve_tts_voice(requested: Option<&str>, configured: Option<&str>) -> String {
    requested
        .map(str::trim).filter(|s| !s.is_empty())
        .or_else(|| configured.map(str::trim).filter(|s| !s.is_empty()))
        .map(str::to_string)
        .or_else(|| std::env::var("SUBCORE_KOKORO_VOICE").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
        .unwrap_or_else(|| DEFAULT_TTS_VOICE.to_string())
}

const ABBREVIATIONS: &[&str] = &[
    "dr.", "mr.", "mrs.", "ms.", "prof.", "sr.", "jr.", "st.", "vs.", "etc.", "e.g.", "i.e.",
    "u.s.", "u.k.", "a.m.", "p.m.", "no.", "fig.",
];

const PAIRED_SILENT_TAGS: &[&str] = &[
    "bsky_post", "bsky_reply", "private_note", "craft_note", "remember", "playlist_add",
    "studio_start", "studio_delegate", "studio_status", "studio_steer", "studio_checkpoint",
    "studio_finish", "sandbox_write", "sandbox_run", "sandbox_exec", "sandbox_bg", "search_chat",
];

fn has_unclosed_markup(s: &str) -> bool {
    if s.matches("```").count() % 2 == 1 || s.matches("[[").count() > s.matches("]]").count() {
        return true;
    }
    if let Some(lt) = s.rfind('<') {
        if !s[lt..].contains('>') {
            return true;
        }
    }
    let lower = s.to_ascii_lowercase();
    for tag in PAIRED_SILENT_TAGS {
        let open = format!("<{tag}");
        if let Some(pos) = lower.rfind(&open) {
            let after = &lower[pos..];
            match after.find('>') {
                Some(gt) if !after[..=gt].trim_end().ends_with("/>")
                    && !after[gt + 1..].contains(&format!("</{tag}>")) => return true,
                None => return true,
                _ => {}
            }
        }
    }
    false
}

fn ends_with_abbreviation(prefix: &str) -> bool {
    let token = prefix.split_whitespace().last().unwrap_or("")
        .trim_matches(|c: char| matches!(c, '(' | '[' | '"' | '\'' | '“' | '‘'));
    if token.is_empty() { return false; }
    if ABBREVIATIONS.contains(&token.to_ascii_lowercase().as_str()) { return true; }
    let chars: Vec<char> = token.chars().collect();
    chars.len() == 2 && chars[0].is_ascii_alphabetic() && chars[1] == '.'
}

/// Incremental sentence extractor for low-latency first-sentence TTS streaming.
#[derive(Debug, Default)]
pub struct SentenceAccumulator {
    buf: String,
    emitted_count: usize,
}

impl SentenceAccumulator {
    pub fn new() -> Self { Self::default() }
    pub fn emitted_count(&self) -> usize { self.emitted_count }

    pub fn push_delta(&mut self, delta: &str) -> Vec<String> {
        if delta.is_empty() { return Vec::new(); }
        self.buf.push_str(delta);
        let mut ready = Vec::new();
        while let Some(split_at) = self.find_next_boundary() {
            let chunk: String = self.buf.drain(..split_at).collect();
            let cleaned = clean_for_speech(&chunk);
            if !cleaned.is_empty() {
                self.emitted_count += 1;
                ready.push(cleaned);
            }
        }
        ready
    }

    pub fn finish(&mut self) -> Option<String> {
        let cleaned = clean_for_speech(&std::mem::take(&mut self.buf));
        if cleaned.is_empty() { None } else { self.emitted_count += 1; Some(cleaned) }
    }

    fn find_next_boundary(&self) -> Option<usize> {
        if self.buf.is_empty() || has_unclosed_markup(&self.buf) { return None; }
        let min_chars = if self.emitted_count == 0 { 8 } else { 12 };
        let indices: Vec<(usize, char)> = self.buf.char_indices().collect();

        for pos in 0..indices.len() {
            let (byte_idx, ch) = indices[pos];
            let next_byte = byte_idx + ch.len_utf8();
            if ch == '\n' {
                let cand = &self.buf[..byte_idx];
                if !has_unclosed_markup(cand) && clean_for_speech(cand).chars().count() >= min_chars {
                    return Some(next_byte);
                }
                continue;
            }
            if !matches!(ch, '.' | '!' | '?') { continue; }
            let mut end_pos = pos + 1;
            while end_pos < indices.len()
                && matches!(indices[end_pos].1, '.' | '!' | '?' | '"' | '\'' | ')' | ']' | '”' | '’')
            {
                end_pos += 1;
            }
            let Some(&(after_byte, after_ch)) = indices.get(end_pos) else { continue; };
            if !after_ch.is_whitespace() { continue; }
            let cand = &self.buf[..after_byte];
            if has_unclosed_markup(cand) || (ch == '.' && ends_with_abbreviation(&self.buf[..next_byte])) {
                continue;
            }
            if clean_for_speech(cand).chars().count() < min_chars { continue; }
            return Some(after_byte + after_ch.len_utf8());
        }
        None
    }
}

/// Split a completed reply into ordered spoken sentences (fallback for non-streaming providers).
pub fn split_sentences_for_speech(text: &str) -> Vec<String> {
    let mut acc = SentenceAccumulator::new();
    let mut out = acc.push_delta(text);
    if let Some(tail) = acc.finish() { out.push(tail); }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streams_first_sentence_immediately_across_token_deltas() {
        let mut acc = SentenceAccumulator::new();
        assert!(acc.push_delta("Yeah, I see ").is_empty());
        assert!(acc.push_delta("the board on your desk.").is_empty());
        assert_eq!(acc.push_delta(" Looks like"), vec!["Yeah, I see the board on your desk."]);
        assert_eq!(acc.emitted_count(), 1);
        assert_eq!(acc.push_delta(" a clean layout! Let's "), vec!["Looks like a clean layout!"]);
        assert_eq!(acc.finish().as_deref(), Some("Let's"));
        assert_eq!(acc.emitted_count(), 3);
    }

    #[test]
    fn avoids_splitting_abbreviations_and_decimals() {
        let text = "Dr. Chen measured 3.14 volts at 9 a.m. today. Everything looks solid!";
        assert_eq!(
            split_sentences_for_speech(text),
            vec!["Dr. Chen measured 3.14 volts at 9 a.m. today.", "Everything looks solid!"]
        );
    }

    #[test]
    fn holds_and_strips_tool_tags_and_code_blocks_mid_stream() {
        let mut acc = SentenceAccumulator::new();
        assert!(acc.push_delta("Lights are warming up now.").is_empty());
        assert_eq!(
            acc.push_delta(" <totem_action action=\"set\" value=\"warm\" />"),
            vec!["Lights are warming up now."]
        );
        assert!(acc.push_delta("<bsky_post>Private draft. Not spoken.").is_empty());
        assert_eq!(acc.push_delta("</bsky_post> Want music too? "), vec!["Want music too?"]);
        assert_eq!(acc.finish(), None);
    }

    #[test]
    fn resolves_voice_precedence_cleanly() {
        assert_eq!(resolve_tts_voice(Some("am_puck"), Some("af_heart")), "am_puck");
        assert_eq!(resolve_tts_voice(Some("  "), Some("af_heart")), "af_heart");
        assert_eq!(resolve_tts_voice(None, Some("bm_fable")), "bm_fable");
    }
}
