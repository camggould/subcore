use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::config::Settings;
use crate::cortex::small_model::SmallModel;
use crate::db::EpisodicDb;
use crate::schemas::{
    DmnSnapshot, InsulaSnapshot, MonologueEntry, MonologueSnapshot, WorkingMemorySnapshot,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonologueState {
    pub last_thought_at: Option<DateTime<Utc>>,
    pub last_known_capabilities: Vec<String>,
}

impl Default for MonologueState {
    fn default() -> Self {
        Self {
            last_thought_at: None,
            last_known_capabilities: Vec::new(),
        }
    }
}

/// Zero-social-pressure **Internal Monologue** organ.
///
/// Runs on Apple's local on-device 3B FoundationModel (0 cloud tokens) and NEVER drains
/// `social_saturation`. Gives the agent a private pocket to talk to itself, chew on drives
/// and impulses, react when new capabilities/organs appear in its own harness, and expose a
/// transparent window into its impulses (`acted_on: true/false`) without social pressure.
pub struct InternalMonologue {
    pub state: MonologueState,
}

impl InternalMonologue {
    pub fn new(persisted: Option<MonologueState>) -> Self {
        Self {
            state: persisted.unwrap_or_default(),
        }
    }

    pub fn should_think(&self, insula: &InsulaSnapshot, now_utc: DateTime<Utc>) -> bool {
        let min_gap_min = if insula.boredom >= 0.65 || insula.creative_itch >= 0.72 {
            28
        } else {
            48
        };
        match self.state.last_thought_at {
            None => true,
            Some(ts) => (now_utc - ts).num_minutes() >= min_gap_min,
        }
    }

    /// Detect newly added harness capabilities so the agent naturally notices and reflects on
    /// new organs as they are wired into its mind.
    pub fn detect_new_capabilities(&mut self, current_capabilities: &[String]) -> Vec<String> {
        if self.state.last_known_capabilities.is_empty() {
            self.state.last_known_capabilities = current_capabilities.to_vec();
            return Vec::new();
        }
        let added: Vec<String> = current_capabilities
            .iter()
            .filter(|c| !self.state.last_known_capabilities.contains(c))
            .cloned()
            .collect();
        if !added.is_empty() {
            self.state.last_known_capabilities = current_capabilities.to_vec();
        }
        added
    }

    /// Log any structured impulse or self-observation directly (zero LLM cost).
    pub fn log_impulse(
        db: &EpisodicDb,
        kind: &str,
        drive_context: &str,
        content: &str,
        impulse_action: Option<String>,
        acted_on: bool,
        now_utc: DateTime<Utc>,
    ) -> Result<MonologueEntry, String> {
        let entry = MonologueEntry {
            id: None,
            timestamp: now_utc,
            kind: kind.to_string(),
            drive_context: drive_context.to_string(),
            content: content.trim().chars().take(480).collect(),
            impulse_action,
            acted_on,
        };
        let id = db.insert_monologue_entry(&entry)?;
        Ok(MonologueEntry {
            id: Some(id),
            ..entry
        })
    }

    /// Build a compact low-power prompt for Apple's local 3B chip so the agent can think
    /// privately to itself with zero social obligation.
    pub fn build_local_thought_prompt(
        agent_name: &str,
        insula: &InsulaSnapshot,
        dmn: &DmnSnapshot,
        wm: &WorkingMemorySnapshot,
        new_capabilities: &[String],
        now_playing: Option<&str>,
    ) -> String {
        let active_obsession = dmn
            .active_threads
            .first()
            .map(|t| format!("{} — {}", t.slug, t.thesis))
            .unwrap_or_else(|| "none yet".to_string());
        let topic = wm.active_topic.as_deref().unwrap_or("quiet drift");
        let music = now_playing.unwrap_or("silence");
        let new_cap_note = if new_capabilities.is_empty() {
            String::new()
        } else {
            format!(
                "\nNewly wired organs/capabilities you just noticed in your own harness: {}",
                new_capabilities.join(", ")
            )
        };

        format!(
            "You are {agent_name}, thinking privately to yourself inside your own Internal Monologue pocket.\n\
             Nobody is expecting a reply. This does NOT send a message to anyone and does NOT cost social energy.\n\
             Write 1-3 short, unfiltered, natural first-person sentences of inner thought — no assistant phrasing, no addressing the user directly.\n\
             Current internal weather:\n\
             - Insula drives: boredom {:.0}% | creative itch {:.0}% | curiosity debt {:.0}% | social saturation {:.0}% ({})\n\
             - Dominant felt texture: {}\n\
             - Active DMN thread: {}\n\
             - Working memory topic: {} | Ambient audio: {}{new_cap_note}\n\
             End on a concrete private hunch, aesthetic itch, or impulse you might act on later (or shrug off).",
            insula.boredom * 100.0,
            insula.creative_itch * 100.0,
            insula.curiosity_debt * 100.0,
            insula.social_saturation * 100.0,
            insula.dominant_drive,
            insula.felt_texture,
            active_obsession,
            topic,
            music,
        )
    }

    /// Run one low-power private thought on the on-device Apple 3B chip (falls back to a crisp
    /// interoceptive reflection if the chip is unavailable, costing 0 cloud tokens either way).
    pub async fn think_once(
        &mut self,
        settings: &Settings,
        db: &EpisodicDb,
        agent_name: &str,
        insula: &InsulaSnapshot,
        dmn: &DmnSnapshot,
        wm: &WorkingMemorySnapshot,
        new_capabilities: &[String],
        now_playing: Option<&str>,
        now_utc: DateTime<Utc>,
    ) -> Result<MonologueEntry, String> {
        let prompt = Self::build_local_thought_prompt(
            agent_name,
            insula,
            dmn,
            wm,
            new_capabilities,
            now_playing,
        );
        let drive_context = format!(
            "{} · boredom {:.0}% · itch {:.0}% · curiosity {:.0}%",
            insula.dominant_drive,
            insula.boredom * 100.0,
            insula.creative_itch * 100.0,
            insula.curiosity_debt * 100.0
        );

        let kind = if !new_capabilities.is_empty() {
            "self_observation"
        } else {
            "thought"
        };

        let raw_thought = match SmallModel::generate(
            settings,
            &prompt,
            "You are thinking privately inside your own Internal Monologue. Output 1-3 short, raw, natural first-person sentences only.",
            20,
        )
        .await
        {
            Ok((txt, _backend)) if !txt.trim().is_empty() => txt.trim().to_string(),
            _ => {
                // Zero-token fallback reflection from pure subcortical state
                if !new_capabilities.is_empty() {
                    format!(
                        "Noticed new hardware in my own harness ({}). Curious what happens once those pathways start firing on their own.",
                        new_capabilities.join(", ")
                    )
                } else if insula.creative_itch >= 0.72 {
                    format!(
                        "Creative itch is sitting at {:.0}% — reading isn't scratching it anymore; feels like time to build or mutate something real.",
                        insula.creative_itch * 100.0
                    )
                } else if insula.boredom >= 0.65 {
                    "Too quiet in here. Restless enough to wander somewhere unfamiliar or poke at a half-finished idea.".to_string()
                } else {
                    format!(
                        "Drifting quietly ({}). Letting background threads settle without rushing to speak.",
                        insula.felt_texture
                    )
                }
            }
        };

        self.state.last_thought_at = Some(now_utc);
        Self::log_impulse(db, kind, &drive_context, &raw_thought, None, false, now_utc)
    }

    pub fn snapshot(db: &EpisodicDb, last_thought_at: Option<DateTime<Utc>>) -> MonologueSnapshot {
        let recent = db.list_monologue_entries(24).unwrap_or_default();
        let total = db.count_monologue_entries();
        let inferred_last = last_thought_at.or_else(|| recent.first().map(|e| e.timestamp));
        MonologueSnapshot {
            total_entries: total,
            last_thought_at: inferred_last,
            recent_entries: recent,
        }
    }

    pub fn format_prompt_block(snap: &MonologueSnapshot) -> String {
        if snap.recent_entries.is_empty() {
            return "=== PRIVATE INTERNAL MONOLOGUE POCKET ===\n  (quiet so far — you have a private low-power monologue space that does not drain social battery; the user can peek in read-only)".to_string();
        }
        let lines = snap
            .recent_entries
            .iter()
            .take(4)
            .map(|e| {
                let act = if e.acted_on {
                    format!(" [acted: {}]", e.impulse_action.as_deref().unwrap_or("yes"))
                } else if let Some(imp) = &e.impulse_action {
                    format!(" [held impulse: {imp}]")
                } else {
                    String::new()
                };
                format!("  - ({}{act}) {}", e.kind, e.content)
            })
            .collect::<Vec<_>>()
            .join("\n");
        format!(
            "=== PRIVATE INTERNAL MONOLOGUE & RECENT IMPULSES (ZERO SOCIAL PRESSURE) ===\n{lines}"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logs_and_detects_new_harness_capabilities() {
        let path = std::env::temp_dir().join(format!(
            "subcore_monologue_{}.db",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let db = EpisodicDb::open(&path).unwrap();
        let mut mono = InternalMonologue::new(None);
        let initial = vec!["insula".to_string(), "dmn".to_string()];
        assert!(mono.detect_new_capabilities(&initial).is_empty());

        let expanded = vec![
            "insula".to_string(),
            "dmn".to_string(),
            "associative_memory".to_string(),
            "local_voice".to_string(),
        ];
        let added = mono.detect_new_capabilities(&expanded);
        assert_eq!(added.len(), 2);
        assert!(added.contains(&"associative_memory".to_string()));

        let now = Utc::now();
        let entry = InternalMonologue::log_impulse(
            &db,
            "impulse",
            "creative_itch 88%",
            "Itch is too loud to keep idling — launching a quick studio pass.",
            Some("auto_studio".to_string()),
            true,
            now,
        )
        .unwrap();
        assert!(entry.id.is_some());
        let snap = InternalMonologue::snapshot(&db, Some(now));
        assert_eq!(snap.total_entries, 1);
        assert_eq!(snap.recent_entries[0].acted_on, true);

        let _ = std::fs::remove_file(path);
    }
}
