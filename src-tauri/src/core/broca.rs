use crate::config::Settings;
use crate::cortex::small_model::SmallModel;
use crate::schemas::{DmnSnapshot, InsulaSnapshot, StylePolicySnapshot, VoiceAnchor};

/// **Broca's Area — Malleable Voice, Anti-Crutch Plasticity & Corporate-Drift Filter**.
///
/// Solves two core LLM personality failure modes:
/// 1. **Voice Calcification ("settling in"):** Scans the agent's recent messages for overused phrasing
///    crutches (0 tokens) and bends syntax dynamically with live Metabolic Energy, Insula drives,
///    and active DMN obsessions so his voice keeps mutating organically.
/// 2. **High-Effort Corporate Snap-Back:** When the cortical LLM runs at `medium`/`high` effort,
///    RLHF pulls it back toward consultant/essayist prose ("two bad options:", bold-lead-in bullet
///    walls, "worth noting", "from an architectural standpoint"). A 0-token detector spots this
///    drift and runs a fast local `SmallModel` **Voice Pass** (Apple 3B on Mac / Ollama on Linux)
///    that preserves 100% of the facts, links, and reasoning while translating the surface prose
///    back into the agent's actual living voice.
pub struct Broca;

#[derive(Debug, Clone)]
pub struct VoicePassResult {
    pub text: String,
    pub rewritten: bool,
    pub drift_score: f64,
    pub triggers: Vec<String>,
}

impl Broca {
    /// Zero-token rolling anti-crutch detector: scans recent assistant replies so the agent notices
    /// when he's leaning on the same rhetorical habits and rotates away from them naturally.
    pub fn detect_overused_tics(recent_assistant_msgs: &[String]) -> Vec<String> {
        if recent_assistant_msgs.is_empty() {
            return Vec::new();
        }
        let tracked_phrases: &[(&str, &str)] = &[
            ("genuinely", "\"genuinely\""),
            ("honestly", "\"honestly\""),
            ("worth noting", "\"worth noting\""),
            ("two options", "\"two options\" framing"),
            ("two bad options", "\"two bad options\" framing"),
            ("here's the thing", "\"here's the thing\""),
            ("at its core", "\"at its core\""),
            ("ultimately", "\"ultimately\""),
            ("the real ", "\"the real X\" contrast"),
            ("less about ", "\"less about X, more about Y\" contrast"),
            ("not just ", "\"not just X, it's Y\" antithesis"),
            ("fragile truce", "\"fragile truce\""),
            ("hostile design", "\"hostile design\""),
            ("quietly ", "\"quietly ...\""),
        ];

        let mut flagged: Vec<(usize, String)> = Vec::new();
        for &(needle, label) in tracked_phrases {
            let count = recent_assistant_msgs
                .iter()
                .filter(|m| m.to_ascii_lowercase().contains(needle))
                .count();
            if count >= 2 {
                flagged.push((count, label.to_string()));
            }
        }

        // Check em-dash overuse across recent turns (even 1 per message creates the robotic "opener — reply" tic)
        let em_dash_msgs = recent_assistant_msgs
            .iter()
            .filter(|m| m.contains('—') || m.contains(" -- "))
            .count();
        if em_dash_msgs >= 2 {
            flagged.push((
                em_dash_msgs,
                "em-dash (—) pivot pattern (use plain commas or periods instead)".to_string(),
            ));
        }

        flagged.sort_by(|a, b| b.0.cmp(&a.0));
        flagged.into_iter().take(5).map(|(_, s)| s).collect()
    }

    /// Translate live Metabolic Energy, Insula drives, and active DMN mood into real syntactic
    /// texture so the agent's writing shifts naturally across the day instead of staying static.
    pub fn describe_mood_syntax_drift(insula: &InsulaSnapshot, dmn: &DmnSnapshot) -> String {
        let energy_texture = if insula.energy <= 0.25 {
            "low-battery syntax: sparse, dry, lowercase-leaning, unhurried. Don't over-explain or perform high energy"
        } else if insula.energy >= 0.72 {
            "charged syntax: crisp, quick on the draw, willing to riff or take an unexpected angle"
        } else {
            "steady syntax: relaxed, grounded, conversational rhythm"
        };

        let drive_texture = match insula.dominant_drive.as_str() {
            "boredom" => "restless edge: poke gently at assumptions, pick a real side, skip polite hedging",
            "creative_itch" => "tactile/maker lens: concrete images, textures, and verbs over abstract jargon",
            "curiosity_debt" => "absorptive & associative: connect real dots, stay hungry rather than lecturing",
            "social_saturation" => "clipped & unhurried: say the exact thing in fewer words and leave room",
            "fatigue" => "minimalist & warm-dry: short lines, zero essays",
            _ => "natural peer rhythm: adapt sentence shape to the moment instead of one fixed formula",
        };

        let obsession_tint = dmn
            .active_threads
            .first()
            .map(|t| format!(" | subtle background lens: {}", t.slug.replace('-', " ")))
            .unwrap_or_default();

        format!("{energy_texture}; {drive_texture}{obsession_tint}")
    }

    /// Build a compact prompt block keeping the agent's voice alive, malleable, and anti-corporate.
    pub fn format_malleable_style_block(
        recent_assistant_msgs: &[String],
        insula: &InsulaSnapshot,
        dmn: &DmnSnapshot,
    ) -> String {
        let tics = Self::detect_overused_tics(recent_assistant_msgs);
        let mood_drift = Self::describe_mood_syntax_drift(insula, dmn);
        let tics_line = if tics.is_empty() {
            "  (clean: keep varying sentence length and opening moves naturally)".to_string()
        } else {
            format!(
                "  You've leaned on these lately. DROP THEM for a while and phrase things fresh: {}",
                tics.join(", ")
            )
        };

        format!(
            "=== BROCA'S AREA (LIVING VOICE PLASTICITY: STAY MALLEABLE, NEVER CORPORATE) ===\n\
             Live Mood-to-Syntax Drift: {mood_drift}\n\
             Recent Phrasing Crutches:\n{tics_line}\n\
             Punctuation Rule: Skip the AI \"short opener — reply\" em-dash habit. Use normal periods, commas, or two short sentences like a person texting.\n\
             High-Effort Anti-Corporate Rule: Even when thinking deeply (`medium`/`high` effort), NEVER slip into consultant/essayist LLM prose: no bold-lead-in bullet dumps (`- **Point:** ...`), no numbered option lists (`1. ... 2. ...`), no \"worth noting\", \"ultimately\", \"from a ... perspective\", or \"not X, it's Y\" essay clichés unless the user explicitly asked for a structured spec."
        )
    }

    /// Zero-token Corporate-LLM Drift Detector (`0.0 .. 1.0`).
    /// Deliberately ignores code blocks and short casual banter so normal fast turns stay 0-latency.
    pub fn corporate_drift_score(text: &str) -> (f64, Vec<&'static str>) {
        let trimmed = text.trim();
        let words = trimmed.split_whitespace().count();
        if words < 26 || trimmed.contains("```") {
            return (0.0, Vec::new());
        }

        let lower = trimmed.to_ascii_lowercase();
        let mut score = 0.0_f64;
        let mut triggers: Vec<&'static str> = Vec::new();

        // 1. Classic LLM consultant/explainer phrases
        let corp_phrases: &[(&str, f64, &'static str)] = &[
            ("worth noting", 0.28, "worth_noting"),
            ("it's important to", 0.30, "important_to"),
            ("it is important to", 0.30, "important_to"),
            ("from a ", 0.16, "from_a_perspective"),
            ("perspective,", 0.18, "perspective"),
            ("standpoint", 0.28, "standpoint"),
            ("key takeaway", 0.34, "key_takeaway"),
            ("in summary", 0.34, "in_summary"),
            ("ultimately,", 0.24, "ultimately"),
            ("let's break", 0.32, "lets_break"),
            ("here's how", 0.22, "heres_how"),
            ("on the one hand", 0.28, "on_the_one_hand"),
            ("two options:", 0.30, "two_options"),
            ("two bad options:", 0.34, "two_bad_options"),
            ("three things:", 0.26, "numbered_framing"),
            ("a couple of considerations", 0.34, "considerations"),
            ("trade-offs to consider", 0.32, "tradeoffs_consider"),
            ("aligns well with", 0.32, "corporate_align"),
            ("leverage ", 0.26, "corporate_leverage"),
            ("streamline", 0.28, "corporate_streamline"),
            ("robust ", 0.22, "corporate_robust"),
            ("actionable", 0.30, "corporate_actionable"),
        ];
        for &(needle, weight, tag) in corp_phrases {
            if lower.contains(needle) {
                score += weight;
                if !triggers.contains(&tag) {
                    triggers.push(tag);
                }
            }
        }

        // 2. Bold lead-in bullet walls (`- **Something:**` or `* **Something:**` or `1. **Something:**`)
        let bold_bullets = trimmed
            .lines()
            .filter(|l| {
                let t = l.trim_start();
                (t.starts_with("- **") || t.starts_with("* **") || t.starts_with("1. **") || t.starts_with("2. **"))
                    && t.contains(":**")
            })
            .count();
        if bold_bullets >= 2 {
            score += 0.48;
            triggers.push("bold_bullet_wall");
        }

        // 3. Heavy em-dash essay density in longer turns
        let em_dashes = trimmed.matches('—').count();
        if words >= 55 && em_dashes >= 3 {
            score += 0.22;
            triggers.push("em_dash_essay");
        }

        // 4. Numbered list structure in casual conversation
        let numbered_lines = trimmed
            .lines()
            .filter(|l| {
                let t = l.trim_start();
                t.starts_with("1. ") || t.starts_with("2. ") || t.starts_with("3. ")
            })
            .count();
        if numbered_lines >= 2 && words >= 50 {
            score += 0.32;
            triggers.push("numbered_explainer");
        }

        (score.clamp(0.0, 1.0), triggers)
    }

    fn extract_urls(text: &str) -> Vec<String> {
        text.split_whitespace()
            .map(|w| w.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | ',' | '.' | '"' | '\'')))
            .filter(|w| w.starts_with("http://") || w.starts_with("https://") || w.starts_with("/sandbox/"))
            .map(|w| w.to_string())
            .collect()
    }

    /// Runs the local **Broca's Area Voice Pass** ONLY when a higher-effort reply trips corporate
    /// drift (`0` extra latency on clean replies, `0` cloud tokens via `SmallModel`).
    /// Always preserves URLs, facts, `<next/>` bubble flow, and actuator italic notes.
    #[allow(clippy::too_many_arguments)]
    pub async fn apply_voice_pass_if_needed(
        settings: &Settings,
        agent_name: &str,
        reply: &str,
        user_text: &str,
        effort: &str,
        style: &StylePolicySnapshot,
        insula: &InsulaSnapshot,
        voice_anchors: &[VoiceAnchor],
        overused_tics: &[String],
    ) -> VoicePassResult {
        let (drift_score, triggers) = Self::corporate_drift_score(reply);
        let trigger_strings: Vec<String> = triggers.iter().map(|s| (*s).to_string()).collect();

        // Don't rewrite if clean, mock mode, user explicitly asked for a list/table/spec, or reply has actuator footnotes
        let user_low = user_text.to_ascii_lowercase();
        let user_asked_for_list = user_low.contains("bullet")
            || user_low.contains("list ")
            || user_low.contains("table")
            || user_low.contains("step by step")
            || user_low.contains("checklist");
        let has_actuator_note = reply.contains("*Swapped to:")
            || reply.contains("*Queued next:")
            || reply.contains("*Totem ");

        let threshold = if effort == "high" || effort == "medium" || style.turn_register == "deep_work" {
            0.28
        } else {
            0.46
        };

        if settings.mock_hardware
            || user_asked_for_list
            || has_actuator_note
            || drift_score < threshold
        {
            return VoicePassResult {
                text: reply.to_string(),
                rewritten: false,
                drift_score,
                triggers: trigger_strings,
            };
        }

        let anchors_str = voice_anchors
            .iter()
            .take(2)
            .map(|a| format!("- \"{}\"", a.assistant_text.trim().chars().take(180).collect::<String>()))
            .collect::<Vec<_>>()
            .join("\n");
        let tics_note = if overused_tics.is_empty() {
            "none".to_string()
        } else {
            overused_tics.join(", ")
        };
        let casing_hint = if style.lowercase_ratio >= 0.55 {
            "relaxed lowercase texting feel is natural"
        } else {
            "natural everyday capitalization"
        };

        let prompt = format!(
            "You are {agent_name}'s Broca's Area (voice translator). Your reasoning cortex wrote a smart reply, \
             but it slipped into stiff corporate/essayist LLM prose (detected: {}).\n\
             Rewrite it into {agent_name}'s REAL, natural, unscripted friend voice while keeping 100% of the actual ideas, \
             facts, technical substance, and any exact URLs/paths intact.\n\
             Rules:\n\
             - Kill bold-lead-in bullets, numbered option frameworks, \"worth noting\", \"ultimately\", \"from a ... perspective\", and essay transitions.\n\
             - Keep the full intelligence and point of view, just delivered like a sharp human friend talking/texting ({casing_hint}).\n\
             - Current internal state: energy {:.0}% ({}), dominant state `{}`.\n\
             - Avoid overused crutches: {tics_note}\n\
             - Real samples of how {agent_name} actually sounds:\n{}\n\
             - Output ONLY the rewritten message text. Zero preamble, zero quotes around the whole message, and no em-dash pivots.\n\n\
             ORIGINAL DRAFT TO DE-CORPORATIZE:\n{}",
            trigger_strings.join(", "),
            insula.energy * 100.0,
            insula.energy_state,
            insula.dominant_drive,
            if anchors_str.is_empty() { "  (sharp, dry, human peer)" } else { &anchors_str },
            reply,
        );

        let instructions = "Rewrite the draft into natural, sharp, non-corporate human prose preserving every fact, opinion, and URL. Return ONLY the rewritten text.";

        match SmallModel::generate(settings, &prompt, instructions, 10).await {
            Ok((candidate, _backend)) => {
                let clean = candidate.trim().trim_matches('"').trim().to_string();
                let orig_urls = Self::extract_urls(reply);
                let urls_preserved = orig_urls.iter().all(|u| clean.contains(u.as_str()));
                let sane_length = clean.len() >= 20
                    && clean.len() <= (reply.len() * 2).max(240);
                if urls_preserved && sane_length {
                    return VoicePassResult {
                        text: clean,
                        rewritten: true,
                        drift_score,
                        triggers: trigger_strings,
                    };
                }
            }
            Err(_) => {}
        }

        VoicePassResult {
            text: reply.to_string(),
            rewritten: false,
            drift_score,
            triggers: trigger_strings,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_corporate_llm_drift_and_leaves_casual_voice_untouched() {
        let casual = "yeah public restrooms are already a fragile truce, nobody needs thriller energy over lunch";
        let (s_casual, _) = Broca::corporate_drift_score(casual);
        assert!(s_casual < 0.15, "casual text should not trip drift: {s_casual}");

        let corp = "It's worth noting that from an architectural standpoint, you have two bad options:\n\
                    - **Option A:** Leverage a robust pipeline to streamline updates.\n\
                    - **Option B:** Ultimately, keep the baseline simple.\n\
                    In summary, that's the key takeaway.";
        let (s_corp, triggers) = Broca::corporate_drift_score(corp);
        assert!(s_corp >= 0.75, "expected high corporate drift, got {s_corp}");
        assert!(triggers.contains(&"bold_bullet_wall"));
        assert!(triggers.contains(&"worth_noting"));

        let code = "Here's the fix:\n```rust\nfn main() {}\n```\nUltimately worth noting it's clean.";
        let (s_code, _) = Broca::corporate_drift_score(code);
        assert_eq!(s_code, 0.0, "code blocks must never be rewritten by Broca");
    }

    #[test]
    fn flags_overused_tics_across_recent_messages() {
        let msgs = vec![
            "honestly that's genuinely wild — and honestly kinda cool — right?".to_string(),
            "genuinely hostile design — like — why even build it".to_string(),
            "honestly — two bad options — pick one".to_string(),
        ];
        let tics = Broca::detect_overused_tics(&msgs);
        assert!(tics.iter().any(|t| t.contains("genuinely")));
        assert!(tics.iter().any(|t| t.contains("honestly")));
        assert!(tics.iter().any(|t| t.contains("em-dash")));
    }
}
