use std::time::Duration;

use serde_json::Value;

use crate::config::Settings;
use crate::core::broca::Broca;
use crate::core::voice::clean_for_speech;
use crate::cortex::small_model::SmallModel;
use crate::schemas::{AgentIdentity, ChatMessage, InsulaSnapshot};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceReflexTier {
    Reflex,
    Cortex,
}

impl VoiceReflexTier {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Reflex => "reflex",
            Self::Cortex => "cortex",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReflexTriage {
    HandleWithReflex,
    EscalateDirect(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReflexOutcome {
    DirectReply { text: String },
    Escalate { bridge: Option<String>, reason: String },
}

/// Compact synced persona & recent continuity packet for the fast voice reflex front-end.
#[derive(Debug, Clone)]
pub struct ReflexPersonaPacket {
    pub agent_name: String,
    pub agent_tagline: Option<String>,
    pub speaker_label: String,
    pub energy_state: String,
    pub felt_texture: String,
    pub recent_turns: Vec<(String, String)>,
    pub overused_tics: Vec<String>,
}

const VISUAL_CUES: &[&str] = &[
    "look at", "looking at", "can you see", "do you see", "see this", "what is this",
    "what's this", "whats this", "what's on", "whats on", "on my screen", "my desk",
    "holding", "behind me", "in front of", "camera", "read this", "show you",
];
const ACTION_TOOL_CUES: &[&str] = &[
    "turn on", "turn off", "lights", "lamp", "brighten", "dim the", "scene", "thermostat",
    "play ", "queue ", "skip ", "pause ", "next track", "playlist", "add to my", "music",
    "social", "post this", "post that", "draft a", "open a pr", "pull request",
    "studio", "sandbox", "refactor", "implement", "debug", "compile", "deploy", "rebuild",
    "git ", "branch", "commit", "push ", "search ", "look up", "browse ", "check my",
    "remind me", "schedule ", "timer", "alarm",
];
const MEMORY_RECALL_CUES: &[&str] = &[
    "remember", "what did we", "did we talk", "earlier you", "last week", "yesterday",
    "last night", "my workout", "my sleep", "my run", "my heart rate", "my schedule",
    "what's on my", "whats on my", "notes about", "where did we leave",
];
const DEEP_REASONING_CUES: &[&str] = &[
    "explain ", "walk me through", "how does ", "how do i ", "why does ", "compare ",
    "tradeoff", "trade-off", "architecture", "design a ", "design that", "plan ",
    "step by step", "analyze", "break down", "write a ", "help me think",
];
const SPEAKER_INTRO_CUES: &[&str] = &[
    "my name is ", "call me ", "this is my friend", "meet ", "introducing ",
];
const CAPABILITY_GAP_CUES: &[&str] = &[
    "i don't have access", "i do not have access", "i can't access", "i cannot access",
    "i can't check", "i cannot check", "i don't have memory", "i don't remember",
    "as an ai", "as a language model", "i can't control", "i cannot control",
    "i'm unable to", "i am unable to",
];

/// Zero-latency pure-Rust pre-triage: routes visual queries, actions/tools, memory recall,
/// speaker introductions, slash commands, and long/complex turns directly to the main brain.
pub fn classify_turn_locally(
    transcript: &str,
    include_live_frame: bool,
    bypass_reflex: bool,
) -> ReflexTriage {
    if bypass_reflex { return ReflexTriage::EscalateDirect("bypass_requested"); }
    let trimmed = transcript.trim();
    if trimmed.is_empty() || trimmed.starts_with('/') {
        return ReflexTriage::EscalateDirect("command");
    }
    if trimmed.split_whitespace().count() > 24 || trimmed.chars().count() > 160 {
        return ReflexTriage::EscalateDirect("complex_turn");
    }
    let lower = format!(" {} ", trimmed.to_ascii_lowercase());
    let has = |needles: &[&str]| needles.iter().any(|n| lower.contains(n));
    if include_live_frame && has(VISUAL_CUES) { return ReflexTriage::EscalateDirect("visual_query"); }
    if has(SPEAKER_INTRO_CUES) { return ReflexTriage::EscalateDirect("speaker_intro"); }
    if has(ACTION_TOOL_CUES) { return ReflexTriage::EscalateDirect("tool_or_action"); }
    if has(MEMORY_RECALL_CUES) { return ReflexTriage::EscalateDirect("memory_recall"); }
    if has(DEEP_REASONING_CUES) { return ReflexTriage::EscalateDirect("deep_reasoning"); }
    ReflexTriage::HandleWithReflex
}

impl ReflexPersonaPacket {
    pub fn build(
        identity: &AgentIdentity,
        speaker_label: &str,
        insula: &InsulaSnapshot,
        recent_messages: &[ChatMessage],
    ) -> Self {
        let recent_turns = recent_messages
            .iter()
            .rev()
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .filter_map(|m| {
                let cleaned = clean_for_speech(&m.content);
                (!cleaned.is_empty()).then(|| (m.role.clone(), cleaned.chars().take(180).collect()))
            })
            .collect();
        let recent_asst: Vec<String> = recent_messages
            .iter()
            .filter(|m| m.role == "assistant")
            .rev()
            .take(6)
            .map(|m| m.content.clone())
            .collect();
        Self {
            agent_name: identity.name.clone(),
            agent_tagline: identity.tagline.clone().filter(|s| !s.trim().is_empty()),
            speaker_label: if speaker_label.trim().is_empty() { "User".into() } else { speaker_label.trim().into() },
            energy_state: insula.energy_state.clone(),
            felt_texture: insula.felt_texture.clone(),
            recent_turns,
            overused_tics: Broca::detect_overused_tics(&recent_asst).into_iter().take(3).collect(),
        }
    }

    pub fn render_instructions(&self) -> String {
        let mut out = format!("You are {}, speaking live out loud with {}.\n", self.agent_name, self.speaker_label);
        if let Some(ref tag) = self.agent_tagline { out.push_str(&format!("Identity vibe: {tag}\n")); }
        out.push_str(&format!("Current mood/energy: {} ({}).\n", self.energy_state, self.felt_texture));
        if !self.overused_tics.is_empty() {
            out.push_str(&format!("Avoid overused phrasing: {}.\n", self.overused_tics.join(", ")));
        }
        out.push_str(
            "Role: fast conversational reflex front-end for real-time voice.\n\
             - Match the warmth and cadence of the recent turns below. Never sound stiff or robotic.\n\
             - For casual banter, quick reactions, or greetings you can answer genuinely in 1-2 short spoken sentences, reply directly in plain spoken words (zero markdown, lists, or XML tags).\n\
             - If the turn needs tools, memory lookup, real knowledge, advice, code, vision, or deep thought, DO NOT bluff or say you lack access. Output ONLY:\n\
               [[ESCALATE]]\n\
               or with a 2-6 word natural bridge:\n\
               [[ESCALATE: Hold on, let me check.]]",
        );
        out
    }

    pub fn render_user_prompt(&self, transcript: &str) -> String {
        let mut prompt = String::new();
        if !self.recent_turns.is_empty() {
            prompt.push_str("Recent voice/chat continuity:\n");
            for (role, content) in &self.recent_turns {
                let who = if role == "user" { self.speaker_label.as_str() } else { self.agent_name.as_str() };
                prompt.push_str(&format!("- {who}: {content}\n"));
            }
            prompt.push('\n');
        }
        prompt.push_str(&format!("{} just said: \"{}\"", self.speaker_label, transcript.trim()));
        prompt
    }
}

/// Parse fast reflex output into either a clean spoken reply or a structured escalation handoff.
pub fn parse_reflex_output(raw: &str) -> ReflexOutcome {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ReflexOutcome::Escalate { bridge: None, reason: "reflex_empty".into() };
    }
    let upper = trimmed.to_ascii_uppercase();
    if let Some(pos) = upper.find("[[ESCALATE") {
        let inner = trimmed[pos + "[[ESCALATE".len()..].split("]]").next().unwrap_or("");
        let bridge = inner.trim_start_matches(|c: char| c == ':' || c == '-' || c.is_whitespace()).trim();
        return ReflexOutcome::Escalate { bridge: sanitize_bridge(bridge), reason: "reflex_escalated".into() };
    }
    if upper.starts_with("[ESCALATE") || upper == "ESCALATE" || upper.starts_with("ESCALATE:") {
        let stripped = trimmed.trim_start_matches(|c: char| matches!(c, '[' | ' '));
        let after = if stripped.len() >= "ESCALATE".len()
            && stripped[.."ESCALATE".len()].eq_ignore_ascii_case("ESCALATE")
        {
            &stripped["ESCALATE".len()..]
        } else {
            ""
        };
        let bridge = after
            .split(']')
            .next()
            .unwrap_or(after)
            .trim_start_matches(|c: char| matches!(c, ']' | ':' | '-' | ' '))
            .trim();
        let tail = after
            .split_once(']')
            .map(|(_, rest)| rest.trim_start_matches(|c: char| matches!(c, ':' | '-' | ' ')).trim())
            .unwrap_or("");
        let picked = if !bridge.is_empty() { bridge } else { tail };
        return ReflexOutcome::Escalate { bridge: sanitize_bridge(picked), reason: "reflex_escalated".into() };
    }
    if trimmed.contains('<') && trimmed.contains('>') {
        return ReflexOutcome::Escalate { bridge: None, reason: "reflex_tool_attempt".into() };
    }
    let cleaned = clean_for_speech(trimmed);
    if cleaned.is_empty() {
        return ReflexOutcome::Escalate { bridge: None, reason: "reflex_empty_after_clean".into() };
    }
    let lower = cleaned.to_ascii_lowercase();
    if CAPABILITY_GAP_CUES.iter().any(|c| lower.contains(c)) {
        return ReflexOutcome::Escalate { bridge: None, reason: "reflex_capability_gap".into() };
    }
    ReflexOutcome::DirectReply { text: cleaned }
}

fn sanitize_bridge(raw: &str) -> Option<String> {
    let cleaned = clean_for_speech(raw);
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    (!words.is_empty() && words.len() <= 12).then(|| words.join(" "))
}

pub fn format_handoff_context(bridge: Option<&str>) -> String {
    match bridge.map(str::trim).filter(|s| !s.is_empty()) {
        Some(said) => format!(
            "\n- Voice reflex handoff: You ALREADY spoke this brief bridge aloud a moment ago: \"{said}\". Continue directly into the real answer without repeating that bridge or re-greeting."
        ),
        None => "\n- Voice reflex handoff: The reflex front-end handed this turn to you silently. Respond naturally in one cohesive spoken reply.".to_string(),
    }
}

pub fn resolve_openai_chat_endpoint(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.ends_with("/chat/completions") {
        trimmed.to_string()
    } else if trimmed.ends_with("/v1") {
        format!("{trimmed}/chat/completions")
    } else {
        format!("{trimmed}/v1/chat/completions")
    }
}

pub fn reflex_backend_label(settings: &Settings) -> String {
    let eff = settings.effective();
    if !eff.voice_reflex_enabled { return "off (direct to main brain)".into(); }
    if let Some(ref url) = eff.voice_reflex_url {
        let model = eff.voice_reflex_model.as_deref().filter(|s| !s.trim().is_empty()).unwrap_or(eff.small_llm_model.as_str());
        return format!("custom ({model} @ {url})");
    }
    format!("inherited ({})", SmallModel::backend_label(&eff))
}

/// Generate a fast reflex turn using either the dedicated `voice_reflex_url` OpenAI-compatible
/// endpoint or the shared local `SmallModel` router.
pub async fn generate_reflex_turn(
    settings: &Settings,
    prompt: &str,
    instructions: &str,
    timeout_sec: u64,
) -> Result<(String, String), String> {
    let eff = settings.effective();
    let bounded = timeout_sec.clamp(2, 12);
    if let Some(ref base_url) = eff.voice_reflex_url {
        let endpoint = resolve_openai_chat_endpoint(base_url);
        let model = eff.voice_reflex_model.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(eff.small_llm_model.as_str());
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(bounded))
            .build()
            .map_err(|e| format!("voice_reflex http client failed: {e}"))?;
        let mut req = client.post(&endpoint).json(&serde_json::json!({
            "model": model,
            "messages": [
                { "role": "system", "content": instructions },
                { "role": "user", "content": prompt }
            ],
            "temperature": 0.65,
            "top_p": 0.9,
            "max_tokens": 140,
            "stream": false
        }));
        if let Some(key) = eff.voice_reflex_api_key.as_deref().or(eff.small_llm_api_key.as_deref()) {
            req = req.bearer_auth(key);
        }
        let resp = req.send().await.map_err(|e| format!("voice_reflex request failed ({endpoint}): {e}"))?;
        if !resp.status().is_success() {
            let code = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(format!("voice_reflex HTTP {code}: {body}"));
        }
        let json: Value = resp.json().await.map_err(|e| format!("voice_reflex json parse failed: {e}"))?;
        let content = json.pointer("/choices/0/message/content")
            .and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty())
            .ok_or_else(|| "voice_reflex returned empty content".to_string())?;
        return Ok((content.to_string(), format!("reflex:{model}")));
    }
    SmallModel::generate(&eff, prompt, instructions, bounded).await
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use super::*;

    fn sample_insula() -> InsulaSnapshot {
        serde_json::from_value(serde_json::json!({
            "energy": 0.72, "energy_state": "charged", "boredom": 0.1, "creative_itch": 0.4,
            "curiosity_debt": 0.2, "social_saturation": 0.1, "boredom_annoyance": 0.0,
            "studio_urge": 0.2, "impulse_pace_multiplier": 1.0,
            "dominant_drive": "curiosity", "felt_texture": "warm and alert"
        })).unwrap()
    }

    #[test]
    fn pre_triage_routes_banter_to_reflex_and_heavy_turns_to_cortex() {
        assert_eq!(classify_turn_locally("Hey, good morning!", false, false), ReflexTriage::HandleWithReflex);
        assert_eq!(classify_turn_locally("Haha wait really?", false, false), ReflexTriage::HandleWithReflex);
        assert_eq!(classify_turn_locally("What is this on my desk?", true, false), ReflexTriage::EscalateDirect("visual_query"));
        assert_eq!(classify_turn_locally("Turn off the desk lamp", false, false), ReflexTriage::EscalateDirect("tool_or_action"));
        assert_eq!(classify_turn_locally("Do you remember our beans?", false, false), ReflexTriage::EscalateDirect("memory_recall"));
        assert_eq!(classify_turn_locally("Walk me through that architecture", false, false), ReflexTriage::EscalateDirect("deep_reasoning"));
        assert_eq!(classify_turn_locally("Hey there", false, true), ReflexTriage::EscalateDirect("bypass_requested"));
        assert_eq!(classify_turn_locally("/stop", false, false), ReflexTriage::EscalateDirect("command"));
    }

    #[test]
    fn parses_replies_escalations_bridges_and_capability_gaps() {
        assert_eq!(parse_reflex_output("Morning! Coffee kicking in yet?"), ReflexOutcome::DirectReply { text: "Morning! Coffee kicking in yet?".into() });
        assert_eq!(parse_reflex_output("[[ESCALATE]]"), ReflexOutcome::Escalate { bridge: None, reason: "reflex_escalated".into() });
        assert_eq!(parse_reflex_output("[[ESCALATE: Give me a sec.]]"), ReflexOutcome::Escalate { bridge: Some("Give me a sec.".into()), reason: "reflex_escalated".into() });
        assert_eq!(parse_reflex_output("[ESCALATE: Let me check.]"), ReflexOutcome::Escalate { bridge: Some("Let me check.".into()), reason: "reflex_escalated".into() });
        assert_eq!(parse_reflex_output("[escalate] Hold on."), ReflexOutcome::Escalate { bridge: Some("Hold on.".into()), reason: "reflex_escalated".into() });
        assert_eq!(parse_reflex_output("[[ESCALATE: one two three four five six seven eight nine ten eleven twelve thirteen]]"), ReflexOutcome::Escalate { bridge: None, reason: "reflex_escalated".into() });
        assert_eq!(parse_reflex_output("Sorry, I don't have access to your calendar."), ReflexOutcome::Escalate { bridge: None, reason: "reflex_capability_gap".into() });
    }

    #[test]
    fn persona_packet_and_handoff_context_preserve_continuity() {
        let identity = AgentIdentity { name: "Atlas".into(), tagline: Some("dry humor".into()), avatar_url: None, updated_at: Utc::now() };
        let msgs = vec![
            ChatMessage { id: Some(1), role: "user".into(), content: "Poured an espresso.".into(), timestamp: Utc::now(), mode: None, proactive: false, reply_to_id: None, reply_preview: None, reactions: vec![] },
            ChatMessage { id: Some(2), role: "assistant".into(), content: "Solid timing.".into(), timestamp: Utc::now(), mode: None, proactive: false, reply_to_id: None, reply_preview: None, reactions: vec![] },
        ];
        let pkt = ReflexPersonaPacket::build(&identity, "Alex", &sample_insula(), &msgs);
        assert!(pkt.render_instructions().contains("Atlas") && pkt.render_instructions().contains("warm and alert"));
        assert!(pkt.render_user_prompt("Almost awake.").contains("Alex: Poured an espresso."));
        assert!(format_handoff_context(Some("Let me check.")).contains("without repeating"));
        assert_eq!(resolve_openai_chat_endpoint("http://127.0.0.1:11434"), "http://127.0.0.1:11434/v1/chat/completions");
    }
}
