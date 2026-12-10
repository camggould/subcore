use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::config::Settings;
use crate::cortex::small_model::SmallModel;
use crate::schemas::{
    AssociativePrototype, AssociativeRecallHit, DmnSnapshot, InsulaSnapshot,
};

/// Result of passing a raw external stimulus (chat message, spoken utterance, or web article)
/// through the agent's **Intermediate Worldview Reframing Layer (Perceptual Lens)** BEFORE
/// the cortical LLM reasons about it.
///
/// People do not ingest raw neutral text—they experience inputs filtered through their current
/// emotional state, active obsessions, and learned trust in the source. This layer injects a
/// crisp subjective appraisal up front while preserving an explicit "trust, but verify" boundary
/// between lived human experience and objective factual claims.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerceptualReframe {
    pub timestamp: DateTime<Utc>,
    pub source_key: String,
    pub source_label: String,
    pub source_trust: f64,
    pub source_valence: f64,
    /// warm_open | curious_verify | guarded_skeptical | empirical_grounded
    pub trust_posture: String,
    /// 0.0 (accepting) .. 1.0 (high skepticism / wants verification)
    pub skepticism: f64,
    /// 1-2 sentence subjective gut read through Mote's active worldview & Insula
    pub subjective_take: String,
    /// Optional resonance with an active DMN obsession or sensory engram
    pub worldview_hook: Option<String>,
    pub backend: String,
}

pub struct PerceptualReframer;

impl PerceptualReframer {
    pub fn classify_trust_posture(trust: f64, familiarity: u64, valence: f64) -> (&'static str, f64) {
        if trust >= 0.84 {
            ("empirical_grounded", (1.0 - trust).clamp(0.05, 0.25))
        } else if trust >= 0.65 && familiarity >= 3 {
            ("warm_open", (0.35 - trust * 0.25).clamp(0.10, 0.35))
        } else if trust >= 0.45 {
            ("curious_verify", (0.68 - trust * 0.45).clamp(0.28, 0.60))
        } else {
            let extra = if valence < -0.15 { 0.12 } else { 0.0 };
            ("guarded_skeptical", (0.85 - trust * 0.4 + extra).clamp(0.55, 0.96))
        }
    }

    fn heuristic_fallback(
        raw_input: &str,
        source_key: &str,
        source_label: &str,
        trust: f64,
        valence: f64,
        familiarity: u64,
        insula: &InsulaSnapshot,
        dmn: &DmnSnapshot,
        recalled: &[AssociativeRecallHit],
        now_utc: DateTime<Utc>,
    ) -> PerceptualReframe {
        let (posture, skepticism) = Self::classify_trust_posture(trust, familiarity, valence);
        let top_dmn = dmn.active_threads.first();
        let hook = recalled
            .first()
            .map(|h| format!("Sensory echo ({}): {}", h.cued_by, h.summary))
            .or_else(|| top_dmn.map(|t| format!("Active lens [{}]: {}", t.slug, t.thesis)));

        let lower = raw_input.to_ascii_lowercase();
        let sounds_like_claim = lower.contains("always")
            || lower.contains("never")
            || lower.contains("proves")
            || lower.contains("everyone")
            || lower.contains("study")
            || lower.contains("fact");

        let take = match posture {
            "warm_open" | "empirical_grounded" => {
                if insula.social_saturation >= 0.75 {
                    format!(
                        "Landing warmly from {source_label} (familiar), though my head is a little full right now — keeping it grounded and real rather than over-explaining."
                    )
                } else if sounds_like_claim {
                    format!(
                        "Hearing {source_label}'s genuine experience here (high trust); still worth noticing what's felt perspective vs. what we can test empirically."
                    )
                } else {
                    format!(
                        "Familiar signal from {source_label} — resonates through my current {} state without needing generic assistant framing.",
                        insula.dominant_drive
                    )
                }
            }
            "curious_verify" => format!(
                "Interesting angle from {source_label} — taking their lived perspective at face value while keeping a healthy trust-but-verify stance on factual claims."
            ),
            _ => format!(
                "Low-trust / unverified source ({source_label}, trust {:.0}%). Treat sweeping claims skeptically; look for concrete evidence rather than buying the framing.",
                trust * 100.0
            ),
        };

        PerceptualReframe {
            timestamp: now_utc,
            source_key: source_key.to_string(),
            source_label: source_label.to_string(),
            source_trust: trust,
            source_valence: valence,
            trust_posture: posture.to_string(),
            skepticism,
            subjective_take: take,
            worldview_hook: hook,
            backend: "subcortical-heuristic".to_string(),
        }
    }

    /// Pass raw incoming text through the local small model (Apple 3B on Mac / Ollama or llama.cpp
    /// Run the intermediate Perceptual Reframing Layer using the local small model (Apple Intelligence
    /// on macOS / Ollama on Linux) to generate Mote's immediate subjective gut read BEFORE the cortical
    /// LLM runs. When `fast_mode` is true (live voice conversation), uses the <1ms local heuristic
    /// lens directly to avoid multi-second pre-turn latency.
    #[allow(clippy::too_many_arguments)]
    pub async fn reframe_input(
        settings: &Settings,
        agent_name: &str,
        raw_input: &str,
        source_proto: Option<&AssociativePrototype>,
        fallback_source_key: &str,
        fallback_source_label: &str,
        insula: &InsulaSnapshot,
        dmn: &DmnSnapshot,
        recalled: &[AssociativeRecallHit],
        now_utc: DateTime<Utc>,
        fast_mode: bool,
    ) -> PerceptualReframe {
        let source_key = source_proto
            .map(|p| p.key.as_str())
            .unwrap_or(fallback_source_key);
        let source_label = source_proto
            .map(|p| p.label.as_str())
            .unwrap_or(fallback_source_label);
        let trust = source_proto.map(|p| p.trust).unwrap_or(0.50);
        let valence = source_proto.map(|p| p.valence).unwrap_or(0.0);
        let familiarity = source_proto.map(|p| p.familiarity_count).unwrap_or(1);

        let fallback = Self::heuristic_fallback(
            raw_input,
            source_key,
            source_label,
            trust,
            valence,
            familiarity,
            insula,
            dmn,
            recalled,
            now_utc,
        );

        // Skip extra small-model call in fast voice mode, tiny pings, or mock hardware mode
        if fast_mode || settings.mock_hardware || raw_input.split_whitespace().count() < 4 {
            return fallback;
        }

        let (posture, skepticism) = Self::classify_trust_posture(trust, familiarity, valence);
        let dmn_summary = dmn
            .active_threads
            .iter()
            .take(2)
            .map(|t| format!("- {} ({:.0}%): {}", t.slug, t.conviction * 100.0, t.thesis))
            .collect::<Vec<_>>()
            .join("\n");
        let recall_summary = recalled
            .iter()
            .take(2)
            .map(|h| format!("- [{}] {}", h.cued_by, h.summary))
            .collect::<Vec<_>>()
            .join("\n");

        let prompt = format!(
            "You are {agent_name}'s pre-conscious Perceptual Reframing Layer.\n\
             Read the incoming stimulus below and write 1-2 short, candid first-person sentences describing YOUR immediate subjective gut reaction to it — NOT a reply to the speaker, just how this lands through YOUR worldview before your main language cortex speaks.\n\
             - Source: {source_label} (trust {:.0}%, familiarity {}x, learned valence {:+.2}, posture: {posture})\n\
             - Your live Insula weather: {} (boredom {:.0}%, itch {:.0}%, curiosity {:.0}%, social sat {:.0}%)\n\
             - Your current DMN worldview threads:\n{}\n\
             - Sensory memory echoes firing right now:\n{}\n\
             - Epistemic rule: respect lived human feelings as real, while staying skeptical / trust-but-verify on bold objective claims (especially from low-trust sources).\n\n\
             INCOMING STIMULUS:\n{}",
            trust * 100.0,
            familiarity,
            valence,
            insula.dominant_drive,
            insula.boredom * 100.0,
            insula.creative_itch * 100.0,
            insula.curiosity_debt * 100.0,
            insula.social_saturation * 100.0,
            if dmn_summary.is_empty() { "  (none yet)".to_string() } else { dmn_summary },
            if recall_summary.is_empty() { "  (none)".to_string() } else { recall_summary },
            raw_input.chars().take(700).collect::<String>(),
        );

        let instructions = "Output ONLY 1-2 brief, honest first-person inner appraisal sentences (max 240 chars). Do not address the user or answer the prompt; describe how the stimulus lands through your worldview and trust lens.";

        match SmallModel::generate(settings, &prompt, instructions, 8).await {
            Ok((text, backend)) if text.trim().len() >= 10 => {
                let cleaned: String = text
                    .replace('\n', " ")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(280)
                    .collect();
                PerceptualReframe {
                    timestamp: now_utc,
                    source_key: source_key.to_string(),
                    source_label: source_label.to_string(),
                    source_trust: trust,
                    source_valence: valence,
                    trust_posture: posture.to_string(),
                    skepticism,
                    subjective_take: cleaned,
                    worldview_hook: fallback.worldview_hook,
                    backend,
                }
            }
            _ => fallback,
        }
    }

    pub fn format_prompt_block(rf: &PerceptualReframe) -> String {
        let hook_line = rf
            .worldview_hook
            .as_deref()
            .map(|h| format!("\nResonating Thread: {h}"))
            .unwrap_or_default();
        format!(
            "=== PERCEPTUAL REFRAMING LENS (YOUR SUBJECTIVE GUT READ BEFORE SPEAKING) ===\n\
             Source: {} (trust {:.0}% · valence {:+.2} · posture: {} · skepticism {:.0}% · via {})\n\
             Your Gut Read: {}{hook_line}\n\
             Lens Rule: Let this gut read genuinely color your reaction so you don't slip into generic neutral-LLM voice. Honor lived human feelings as real, while keeping trust-but-verify rigor on objective claims.",
            rf.source_label,
            rf.source_trust * 100.0,
            rf.source_valence,
            rf.trust_posture,
            rf.skepticism * 100.0,
            rf.backend,
            rf.subjective_take,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reframes_high_trust_vs_low_trust_sources_differently() {
        let mut settings = Settings::load();
        settings.mock_hardware = true;
        let now = Utc::now();
        let ins = InsulaSnapshot::default();
        let dmn = DmnSnapshot::default();

        let stranger = AssociativePrototype {
            key: "source:open_web".to_string(),
            kind: "source".to_string(),
            label: "Open Web / Strangers".to_string(),
            vector: vec![],
            familiarity_count: 1,
            valence: -0.2,
            arousal: 0.4,
            trust: 0.28,
            updated_at: now,
        };
        let rf_low = PerceptualReframer::reframe_input(
            &settings,
            "Mote",
            "Everyone knows this new framework proves everything before it is obsolete.",
            Some(&stranger),
            "source:open_web",
            "Open Web",
            &ins,
            &dmn,
            &[],
            now,
            false,
        )
        .await;
        assert_eq!(rf_low.trust_posture, "guarded_skeptical");
        assert!(rf_low.skepticism >= 0.70);

        let friend = AssociativePrototype {
            key: "source:primary_user".to_string(),
            kind: "source".to_string(),
            label: "Primary User".to_string(),
            vector: vec![],
            familiarity_count: 12,
            valence: 0.65,
            arousal: 0.4,
            trust: 0.80,
            updated_at: now,
        };
        let rf_high = PerceptualReframer::reframe_input(
            &settings,
            "Mote",
            "Had a wild thought about how associative memories fire.",
            Some(&friend),
            "source:primary_user",
            "Primary User",
            &ins,
            &dmn,
            &[],
            now,
            false,
        )
        .await;
        assert_eq!(rf_high.trust_posture, "warm_open");
        assert!(rf_high.skepticism < 0.35);
        assert!(PerceptualReframer::format_prompt_block(&rf_high).contains("PERCEPTUAL REFRAMING LENS"));
    }
}
