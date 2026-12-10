use serde::{Deserialize, Serialize};

use crate::config::Settings;
use crate::core::fabric::DecisionPacket;
use crate::cortex::small_model::SmallModel;
use crate::schemas::{DmnSnapshot, InsulaSnapshot, StylePolicySnapshot, VoiceAnchor};

pub const BROCA_MODE_KV_KEY: &str = "broca_mode_v1";

/// Runtime switch for the **Broca Swap Test** — lets you keep the exact same Subcore brain
/// (`DecisionPacket` + `PatternFabric` + `Insula` + Re-entrant Tether) while swapping the
/// language articulator between local 3B (`LocalBroca`), frontier Broca-only (`FrontierBroca`),
/// surprise-gated hybrid (`HybridAuto`), or the original frontier-decides baseline (`Legacy`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrocaMode {
    LocalBroca,
    FrontierBroca,
    HybridAuto,
    Legacy,
}

impl BrocaMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::LocalBroca => "local_broca",
            Self::FrontierBroca => "frontier_broca",
            Self::HybridAuto => "hybrid_auto",
            Self::Legacy => "legacy",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "local" | "local_broca" | "local_3b" | "3b" => Self::LocalBroca,
            "frontier" | "frontier_broca" => Self::FrontierBroca,
            "hybrid" | "hybrid_auto" | "auto" => Self::HybridAuto,
            "legacy" | "baseline" => Self::Legacy,
            _ => Self::LocalBroca,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrocaStatusSnapshot {
    pub mode: String,
    pub local_backend: String,
    pub local_broca_turns: u64,
    pub frontier_broca_turns: u64,
    pub legacy_turns: u64,
    pub tether_revisions_total: u64,
    pub avg_self_audition_surprise: f32,
    pub last_decision: Option<DecisionPacket>,
}

#[derive(Debug, Clone)]
pub struct BrocaRuntimeState {
    pub mode: BrocaMode,
    pub local_broca_turns: u64,
    pub frontier_broca_turns: u64,
    pub legacy_turns: u64,
    pub tether_revisions_total: u64,
    pub surprise_sum: f64,
    pub surprise_count: u64,
    pub last_decision: Option<DecisionPacket>,
}

impl Default for BrocaRuntimeState {
    fn default() -> Self {
        Self {
            // Lean Path 1 default: sparse frontier (`agy`) for actual conversation & coding;
            // no pinned local 12B server burning RAM/watts on idle.
            mode: BrocaMode::Legacy,
            local_broca_turns: 0,
            frontier_broca_turns: 0,
            legacy_turns: 0,
            tether_revisions_total: 0,
            surprise_sum: 0.0,
            surprise_count: 0,
            last_decision: None,
        }
    }
}

impl BrocaRuntimeState {
    pub fn snapshot(&self, settings: &Settings) -> BrocaStatusSnapshot {
        BrocaStatusSnapshot {
            mode: self.mode.as_str().to_string(),
            local_backend: SmallModel::backend_label(settings),
            local_broca_turns: self.local_broca_turns,
            frontier_broca_turns: self.frontier_broca_turns,
            legacy_turns: self.legacy_turns,
            tether_revisions_total: self.tether_revisions_total,
            avg_self_audition_surprise: if self.surprise_count > 0 {
                (self.surprise_sum / self.surprise_count as f64) as f32
            } else {
                0.0
            },
            last_decision: self.last_decision.clone(),
        }
    }
}

/// **Broca's Area — Malleable Voice, Anti-Crutch Plasticity & Corporate-Drift Filter**.
///
/// Solves two core LLM personality failure modes:
/// 1. **Voice Calcification ("settling in"):** Scans Mote's recent messages for overused phrasing
///    crutches (0 tokens) and bends syntax dynamically with live Metabolic Energy, Insula drives,
///    and active DMN obsessions so his voice keeps mutating organically.
/// 2. **High-Effort Corporate Snap-Back:** When the cortical LLM runs at `medium`/`high` effort,
///    RLHF pulls it back toward consultant/essayist prose ("two bad options:", bold-lead-in bullet
///    walls, "worth noting", "from an architectural standpoint"). A 0-token detector spots this
///    drift and runs a fast local `SmallModel` **Voice Pass** (Apple 3B on Mac / Ollama on Linux)
///    that preserves 100% of the facts, links, and reasoning while translating the surface prose
///    back into Mote's actual living voice.
pub struct Broca;

#[derive(Debug, Clone)]
pub struct VoicePassResult {
    pub text: String,
    pub rewritten: bool,
    pub drift_score: f64,
    pub triggers: Vec<String>,
}

impl Broca {
    /// Zero-token rolling anti-crutch detector: scans recent assistant replies so Mote notices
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

        // Check em-dash overuse across recent turns
        let em_dash_msgs = recent_assistant_msgs
            .iter()
            .filter(|m| m.matches('—').count() >= 2)
            .count();
        if em_dash_msgs >= 3 {
            flagged.push((em_dash_msgs, "heavy em-dash (—) cadence".to_string()));
        }

        flagged.sort_by(|a, b| b.0.cmp(&a.0));
        flagged.into_iter().take(5).map(|(_, s)| s).collect()
    }

    /// Translate live Metabolic Energy, Insula drives, and active DMN mood into real syntactic
    /// texture so Mote's writing shifts naturally across the day instead of staying static.
    pub fn describe_mood_syntax_drift(insula: &InsulaSnapshot, dmn: &DmnSnapshot) -> String {
        let energy_texture = if insula.energy <= 0.25 {
            "low-battery syntax: sparse, dry, lowercase-leaning, unhurried—don't over-explain or perform high energy"
        } else if insula.energy >= 0.72 {
            "charged syntax: crisp, quick on the draw, willing to riff or take an unexpected angle"
        } else {
            "steady syntax: relaxed, grounded, conversational rhythm"
        };

        let drive_texture = match insula.dominant_drive.as_str() {
            "boredom" => "restless edge — poke gently at assumptions, pick a real side, skip polite hedging",
            "creative_itch" => "tactile/maker lens — concrete images, textures, and verbs over abstract jargon",
            "curiosity_debt" => "absorptive & associative — connect weird dots, stay hungry rather than lecturing",
            "social_saturation" => "clipped & unhurried — say the exact thing in fewer words and leave room",
            "fatigue" => "minimalist & warm-dry — short lines, zero essays",
            _ => "natural peer rhythm — adapt sentence shape to the moment instead of one fixed formula",
        };

        let obsession_tint = dmn
            .active_threads
            .first()
            .map(|t| format!(" | subtle background lens: {}", t.slug.replace('-', " ")))
            .unwrap_or_default();

        format!("{energy_texture}; {drive_texture}{obsession_tint}")
    }

    /// Build a compact prompt block keeping Mote's voice alive, malleable, and anti-corporate.
    pub fn format_malleable_style_block(
        recent_assistant_msgs: &[String],
        insula: &InsulaSnapshot,
        dmn: &DmnSnapshot,
    ) -> String {
        let tics = Self::detect_overused_tics(recent_assistant_msgs);
        let mood_drift = Self::describe_mood_syntax_drift(insula, dmn);
        let tics_line = if tics.is_empty() {
            "  (clean — keep varying sentence length and opening moves naturally)".to_string()
        } else {
            format!(
                "  You've leaned on these lately — DROP THEM for a while and phrase things fresh: {}",
                tics.join(", ")
            )
        };

        format!(
            "=== BROCA'S AREA (LIVING VOICE PLASTICITY — STAY MALLEABLE, NEVER CORPORATE) ===\n\
             Live Mood-to-Syntax Drift: {mood_drift}\n\
             Recent Phrasing Crutches:\n{tics_line}\n\
             High-Effort Anti-Corporate Rule: Even when thinking deeply (`medium`/`high` effort), NEVER slip into consultant/essayist LLM prose—no bold-lead-in bullet dumps (`- **Point:** ...`), no numbered option lists (`1. ... 2. ...`), no \"worth noting\", \"ultimately\", \"from a ... perspective\", or \"not X, it's Y\" essay clichés unless the user explicitly asked for a structured spec."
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
             - Output ONLY the rewritten message text — zero preamble, zero quotes around the whole message.\n\n\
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

    /// Build the pure **Broca Articulation Prompt** from an already-committed `DecisionPacket`.
    /// Zero tool schemas, zero decision authority — the LM's ONLY job is to translate the
    /// committed brain state, grounded atoms, and any re-entrant self-audition friction into
    /// natural human speech in the agent's voice.
    #[allow(clippy::too_many_arguments)]
    pub fn build_articulation_prompt(
        agent_name: &str,
        user_name: &str,
        user_text: &str,
        recent_chat_lines: &str,
        packet: &DecisionPacket,
        style: &StylePolicySnapshot,
        voice_anchors: &[VoiceAnchor],
        _overused_tics: &[String],
        tether_feedback: Option<&str>,
        motor_tag_hint: Option<&str>,
    ) -> (String, String) {
        let anchors_str = voice_anchors
            .iter()
            .take(2)
            .map(|a| format!("- \"{}\"", a.assistant_text.trim().chars().take(130).collect::<String>()))
            .collect::<Vec<_>>()
            .join("\n");
        let stance_cue = match packet.stance.as_str() {
            "stonewall" => "push back firmly and stay curt—do not agree",
            "push_back" => "disagree or push back directly in your own voice",
            "hesitate" => "stay honest and unhurried—don't fake enthusiasm",
            "embrace" => "lean in warmly with genuine energy",
            _ => "answer straight like a sharp human friend",
        };
        let memory_block = if packet.grounded_atoms.is_empty() {
            String::new()
        } else {
            let items = packet
                .grounded_atoms
                .iter()
                .map(|a| format!("- {a}"))
                .collect::<Vec<_>>()
                .join("\n");
            format!("Relevant context (mention ONLY if it directly fits what {user_name} just said):\n{items}\n")
        };
        let actions_block = if packet.committed_actions.is_empty() {
            String::new()
        } else {
            format!("Already done: {}\n", packet.committed_actions.join("; "))
        };
        let motor_block = motor_tag_hint
            .map(|h| format!("Action motor available for this turn (include exact tag only if you choose to execute it):\n{h}\n"))
            .unwrap_or_default();
        let tether_block = tether_feedback
            .map(|fb| format!("Revision note: {fb}\n"))
            .unwrap_or_default();
        let casing_hint = if style.lowercase_ratio >= 0.55 {
            "casual lowercase texting style"
        } else {
            "natural everyday texting style"
        };

        let prompt = format!(
            "Conversation so far:\n{}\n\n\
             {user_name} just said: \"{}\"\n\n\
             {memory_block}{actions_block}{motor_block}{tether_block}\
             Your stance: {stance_cue}.\n\
             Your tone: {} ({casing_hint}).\n\
             How {agent_name} sounds:\n{}\n\n\
             Write {agent_name}'s reply to {user_name}'s latest message in 1–3 short, natural sentences. \
             Respond directly to what {user_name} JUST said. Do NOT repeat anything from your earlier messages, \
             do NOT bring up unrelated topics, and do NOT echo internal prompt labels.",
            if recent_chat_lines.is_empty() { "(start of chat)" } else { recent_chat_lines },
            user_text,
            packet.felt_tone.split('(').next().unwrap_or("grounded").trim(),
            if anchors_str.is_empty() { "- \"yeah fair enough, let's see if it holds up\"" } else { &anchors_str },
        );

        let instructions = if motor_tag_hint.is_some() {
            format!(
                "You are {agent_name}, {user_name}'s sharp, casual companion. Reply directly in 1–3 natural sentences matching the requested stance, and include the requested action XML tag if acting. Never repeat previous replies or use corporate clichés."
            )
        } else {
            format!(
                "You are {agent_name}, {user_name}'s sharp, casual companion. Reply ONLY to {user_name}'s latest message in 1–3 crisp, natural sentences matching the requested stance. Never repeat previous replies, never mention unrelated topics, and never emit XML tags or assistant clichés."
            )
        };
        (prompt, instructions)
    }

    /// Pack Subcore's live internal signals into the exact 78-D continuous vector expected by
    /// `BrainToBrocaProjector`: `[endocrine(4), affect(3), stance(5), energy(1), tension(1), fabric(64)]`.
    pub fn pack_brain_state_78(
        insula: &InsulaSnapshot,
        packet: &DecisionPacket,
        active_fabric_vec64: &[f32],
    ) -> Vec<f32> {
        let mut v = vec![0.0_f32; 78];
        v[0] = (insula.endocrine.drive as f32).clamp(0.0, 1.0);
        v[1] = (insula.endocrine.strain as f32).clamp(0.0, 1.0);
        v[2] = (insula.endocrine.bonding as f32).clamp(0.0, 1.0);
        v[3] = (insula.endocrine.quiet as f32).clamp(0.0, 1.0);
        v[4] = (insula.endocrine.valence as f32).clamp(-1.0, 1.0);
        v[5] = (insula.endocrine.arousal as f32).clamp(-1.0, 1.0);
        v[6] = (insula.endocrine.dominance as f32).clamp(-1.0, 1.0);
        let stance_idx = match packet.stance.as_str() {
            "embrace" => 0,
            "neutral" => 1,
            "hesitate" => 2,
            "push_back" => 3,
            "stonewall" => 4,
            _ => 1,
        };
        v[7 + stance_idx] = 1.0;
        v[12] = (insula.energy as f32).clamp(0.0, 1.0);
        v[13] = if packet.open_tension.is_some() { 0.65 } else { 0.20 };
        for (i, &x) in active_fabric_vec64.iter().take(64).enumerate() {
            v[14 + i] = x;
        }
        v
    }

    /// Articulate a committed `DecisionPacket` via the local small model (direct 78-D latent
    /// conditioning on MLX `latent_broca_server.py`, or Apple FM 3B fallback, zero cloud tokens).
    /// When `brain_state_78` is supplied to our local latent server, ZERO English mood/stance
    /// stage directions are prompted — internal signals physically steer the decoder's embeddings!
    #[allow(clippy::too_many_arguments)]
    pub async fn articulate_local(
        settings: &Settings,
        agent_name: &str,
        user_name: &str,
        user_text: &str,
        recent_chat_lines: &str,
        recent_turns: &[(String, String)],
        packet: &DecisionPacket,
        brain_state_78: Option<&[f32]>,
        workspace_notes: &[String],
        style: &StylePolicySnapshot,
        voice_anchors: &[VoiceAnchor],
        overused_tics: &[String],
        tether_feedback: Option<&str>,
        motor_tag_hint: Option<&str>,
    ) -> Result<(String, String), String> {
        let (raw, backend) = if settings.effective().small_llm_url.is_some() {
            // ZERO hardcoded identity, personality, or mood prompts!
            // Mood, hormones, and stance flow purely via `brain_state_78`; voice & identity
            // emerge from sleep-consolidated LoRA weights; Global Workspace broadcasts ONLY
            // live brain-generated factual contents (active thoughts, resonant cells, sensory
            // percepts) so Broca has real conscious substance to articulate.
            let mut sys_parts: Vec<String> = Vec::new();
            if !workspace_notes.is_empty() {
                sys_parts.push(workspace_notes.join("\n"));
            }
            if !packet.grounded_atoms.is_empty() {
                sys_parts.push(packet.grounded_atoms.join(" | "));
            }
            if let Some(h) = motor_tag_hint {
                sys_parts.push(format!(
                    "Actuator tag available (emit raw XML tag with no backticks if acting):\n{h}"
                ));
            }
            if let Some(fb) = tether_feedback {
                sys_parts.push(format!("Revision: {fb}"));
            }
            let system_prompt = sys_parts.join("\n");
            let mut turns = recent_turns.to_vec();
            turns.push(("user".to_string(), user_text.to_string()));
            SmallModel::generate_messages(settings, &system_prompt, &turns, brain_state_78, 24).await?
        } else {
            let (prompt, instructions) = Self::build_articulation_prompt(
                agent_name,
                user_name,
                user_text,
                recent_chat_lines,
                packet,
                style,
                voice_anchors,
                overused_tics,
                tether_feedback,
                motor_tag_hint,
            );
            SmallModel::generate(settings, &prompt, &instructions, 12).await?
        };
        let cleaned = raw.trim().trim_matches('"').trim().to_string();
        if cleaned.len() < 2
            || cleaned.contains("As an AI")
            || cleaned.contains("I cannot fulfill")
        {
            return Err("local broca returned generic refusal or empty output".to_string());
        }
        Ok((cleaned, backend))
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
