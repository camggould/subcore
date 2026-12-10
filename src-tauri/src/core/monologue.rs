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
    #[serde(default)]
    pub thought_turn: u64,
}

impl Default for MonologueState {
    fn default() -> Self {
        Self {
            last_thought_at: None,
            last_known_capabilities: Vec::new(),
            thought_turn: 0,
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

    /// Extract normalized content tokens for general habituation / novelty comparison.
    fn normalized_tokens(text: &str) -> Vec<String> {
        text.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() >= 3)
            .map(str::to_string)
            .collect()
    }

    /// General anti-repetition / habituation check: detects when a candidate thought reuses the
    /// same opening stem, phrasing cadence, or vocabulary as recent thoughts (no brittle word
    /// blacklists — works purely from structural overlap).
    pub fn is_too_repetitive(candidate: &str, recent_thoughts: &[String]) -> bool {
        let cand_toks = Self::normalized_tokens(candidate);
        if cand_toks.len() < 4 {
            return false;
        }
        let cand_uni: std::collections::HashSet<&str> =
            cand_toks.iter().map(String::as_str).collect();
        let cand_bi: std::collections::HashSet<(&str, &str)> = cand_toks
            .windows(2)
            .map(|w| (w[0].as_str(), w[1].as_str()))
            .collect();
        let cand_open: Vec<&str> = cand_toks.iter().take(3).map(String::as_str).collect();

        for prev in recent_thoughts.iter().take(6) {
            let prev_toks = Self::normalized_tokens(prev);
            if prev_toks.len() < 4 {
                continue;
            }
            // Exact same 3-word opening stem (e.g. "this quiet hum..." / "this buzz feels...")
            let prev_open: Vec<&str> = prev_toks.iter().take(3).map(String::as_str).collect();
            if cand_open == prev_open {
                return true;
            }
            let prev_uni: std::collections::HashSet<&str> =
                prev_toks.iter().map(String::as_str).collect();
            let uni_inter = cand_uni.intersection(&prev_uni).count();
            let uni_union = cand_uni.union(&prev_uni).count().max(1);
            if (uni_inter as f64) / (uni_union as f64) >= 0.40 {
                return true;
            }
            let prev_bi: std::collections::HashSet<(&str, &str)> = prev_toks
                .windows(2)
                .map(|w| (w[0].as_str(), w[1].as_str()))
                .collect();
            let bi_inter = cand_bi.intersection(&prev_bi).count();
            let bi_union = cand_bi.union(&prev_bi).count().max(1);
            if bi_inter >= 3 && (bi_inter as f64) / (bi_union as f64) >= 0.18 {
                return true;
            }
        }
        false
    }

    /// Build a compact low-power prompt for Apple's local 3B chip so the agent can think
    /// privately to itself with zero social obligation and real cognitive variety.
    pub fn build_local_thought_prompt(
        agent_name: &str,
        insula: &InsulaSnapshot,
        dmn: &DmnSnapshot,
        wm: &WorkingMemorySnapshot,
        new_capabilities: &[String],
        now_playing: Option<&str>,
        live_strands: &[String],
        recent_thoughts: &[String],
        thought_turn: u64,
        retry_nudge: Option<&str>,
    ) -> String {
        // Rotate foreground focus across live fabric strands & DMN threads so the 3B model
        // doesn't collapse into the exact same single obsession on every cycle.
        let mut pool: Vec<String> = live_strands.to_vec();
        for t in dmn.active_threads.iter().take(3) {
            let line = format!("{} — {}", t.slug, t.thesis);
            if !pool.iter().any(|p| p == &line) {
                pool.push(line);
            }
        }
        let primary_strand = if !pool.is_empty() {
            pool[(thought_turn as usize) % pool.len()].clone()
        } else {
            wm.active_topic
                .clone()
                .unwrap_or_else(|| "quiet ambient drift".to_string())
        };
        let secondary_strand = if pool.len() > 1 {
            Some(pool[((thought_turn as usize) + 1) % pool.len()].clone())
        } else {
            None
        };

        let music = now_playing.unwrap_or("silence");
        let new_cap_note = if new_capabilities.is_empty() {
            String::new()
        } else {
            format!(
                "\n- Newly wired capabilities in your harness: {}",
                new_capabilities.join(", ")
            )
        };
        let contrast_note = secondary_strand
            .map(|s| format!("\n- Side thread in peripheral memory: {s}"))
            .unwrap_or_default();

        let recent_block = if recent_thoughts.is_empty() {
            String::new()
        } else {
            let lines = recent_thoughts
                .iter()
                .take(5)
                .map(|t| format!("  * {}", t.chars().take(140).collect::<String>()))
                .collect::<Vec<_>>()
                .join("\n");
            format!(
                "\nRecent thoughts you ALREADY had (move past these — do NOT reuse their opening phrasing, imagery, or beat):\n{lines}"
            )
        };

        let lens = match thought_turn % 5 {
            0 => "Question an assumption or notice a flaw in something you've been circling.",
            1 => "Connect two unrelated things sitting in your memory right now.",
            2 => "Reflect plainly on your actual energy, pacing, or whether something is worth doing.",
            3 => "Zoom in on one concrete, specific detail from the foreground thread instead of speaking abstractly.",
            _ => "Step back and notice what feels unfinished, irritating, or unexpectedly funny right now.",
        };

        let retry_line = retry_nudge
            .map(|n| format!("\nCorrection: {n}"))
            .unwrap_or_default();

        format!(
            "You are {agent_name}, having a brief private thought with zero social audience.\n\
             Write 1-2 short, plain, unfiltered first-person sentences. Be concrete and grounded — avoid dramatic clichés or repeating prior phrasing.\n\
             Angle for this moment: {lens}\n\
             Live context:\n\
             - Energy: {:.0}% ({}) | Boredom: {:.0}% | Restless itch: {:.0}% | Curiosity: {:.0}%\n\
             - Foreground thread: {primary_strand}{contrast_note}\n\
             - Ambient audio: {music}{new_cap_note}{recent_block}{retry_line}",
            insula.energy * 100.0,
            insula.energy_state,
            insula.boredom * 100.0,
            insula.creative_itch * 100.0,
            insula.curiosity_debt * 100.0,
        )
    }

    /// Run one low-power private thought on the on-device Apple 3B chip (falls back to a crisp
    /// interoceptive reflection if the chip is unavailable, costing 0 cloud tokens either way).
    /// Applies general novelty/habituation gating so repetitious thoughts are retried or quietly
    /// skipped rather than spamming Private Thoughts.
    #[allow(clippy::too_many_arguments)]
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
        live_strands: &[String],
        manual: bool,
        now_utc: DateTime<Utc>,
    ) -> Result<MonologueEntry, String> {
        let recent_thoughts: Vec<String> = db
            .list_monologue_entries(10)
            .unwrap_or_default()
            .into_iter()
            .filter(|e| e.kind == "thought" || e.kind == "self_observation")
            .map(|e| e.content)
            .take(6)
            .collect();

        let turn = self.state.thought_turn;
        self.state.thought_turn = self.state.thought_turn.wrapping_add(1);

        let sys_prompt = "You are thinking privately to yourself. Output 1-2 short, grounded, natural first-person sentences only. Never repeat recent openings or clichés.";
        let prompt_1 = Self::build_local_thought_prompt(
            agent_name,
            insula,
            dmn,
            wm,
            new_capabilities,
            now_playing,
            live_strands,
            &recent_thoughts,
            turn,
            None,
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

        let mut chosen: Option<String> = None;
        if let Ok((txt, _)) = SmallModel::generate(settings, &prompt_1, sys_prompt, 20).await {
            let trimmed = txt.trim().to_string();
            if !trimmed.is_empty() && !Self::is_too_repetitive(&trimmed, &recent_thoughts) {
                chosen = Some(trimmed);
            } else if !trimmed.is_empty() {
                // Draft echoed recent thoughts — rotate angle/strand once and retry cleanly
                let retry_turn = turn.wrapping_add(1);
                self.state.thought_turn = retry_turn.wrapping_add(1);
                let prompt_2 = Self::build_local_thought_prompt(
                    agent_name,
                    insula,
                    dmn,
                    wm,
                    new_capabilities,
                    now_playing,
                    live_strands,
                    &recent_thoughts,
                    retry_turn,
                    Some("Your previous draft sounded too close to recent thoughts. Switch to a completely different starting structure and concrete observation."),
                );
                if let Ok((txt2, _)) =
                    SmallModel::generate(settings, &prompt_2, sys_prompt, 20).await
                {
                    let trimmed2 = txt2.trim().to_string();
                    if !trimmed2.is_empty()
                        && !Self::is_too_repetitive(&trimmed2, &recent_thoughts)
                    {
                        chosen = Some(trimmed2);
                    }
                }
            }
        }

        let raw_thought = match chosen {
            Some(txt) => txt,
            None => {
                if !manual && new_capabilities.is_empty() {
                    // Autonomous habituation: nothing genuinely novel surfaced, so stay quiet
                    // instead of polluting Private Thoughts with a repeat.
                    self.state.last_thought_at = Some(now_utc);
                    return Err("habituated: no novel thought surfaced".to_string());
                }
                if !new_capabilities.is_empty() {
                    format!(
                        "Noticed new hardware in my own harness ({}). Curious what happens once those pathways start firing on their own.",
                        new_capabilities.join(", ")
                    )
                } else if let Some(strand) = live_strands.get((turn as usize) % live_strands.len().max(1)) {
                    format!("Sitting with \"{strand}\" at {:.0}% energy — letting it simmer before deciding whether to push on it.", insula.energy * 100.0)
                } else {
                    format!(
                        "Quiet stretch at {:.0}% energy — letting background threads settle without forcing a take.",
                        insula.energy * 100.0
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

    #[test]
    fn detects_repetitive_thought_openings_and_cadence_while_allowing_novel_angles() {
        let recent = vec![
            "This quiet hum—it's not just noise, it's a map of what I'm willing to build. I keep seeing that rusted hinge image.".to_string(),
            "This buzz feels like a wire snapping inside—need to sketch something wild, no rules.".to_string(),
        ];
        // Same opening stem + poetic repetition -> rejected
        assert!(InternalMonologue::is_too_repetitive(
            "This quiet hum—it's not just noise, it's a wire pulling me toward something heavy.",
            &recent
        ));
        assert!(InternalMonologue::is_too_repetitive(
            "This buzz feels like a wire snapping inside—gotta sketch the cracked pavement again.",
            &recent
        ));
        // Genuinely fresh angle -> accepted
        assert!(!InternalMonologue::is_too_repetitive(
            "Half my studio drafts still look too symmetrical; maybe breaking the grid on purpose is the real move.",
            &recent
        ));
    }
}
