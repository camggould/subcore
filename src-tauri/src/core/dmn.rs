use std::time::Instant;

use chrono::{DateTime, Local, Utc};
use serde::{Deserialize, Serialize};

use crate::config::Settings;
use crate::core::amygdala::Amygdala;
use crate::core::chronos::TemporalCortex;
use crate::core::curiosity::CuriosityEngine;
use crate::core::energy::EnergyMeter;
use crate::core::insula::Insula;
use crate::cortex::agy::generate_with_agy;
use crate::cortex::apple_fm::generate_with_apple_fm;
use crate::db::EpisodicDb;
use crate::schemas::{DmnSnapshot, DmnThread, InsulaSnapshot};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DmnState {
    pub total_wanderings: u64,
    pub mind_changes_total: u64,
    pub last_wander_at: Option<DateTime<Utc>>,
    pub last_synthesis: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DmnDecision {
    Drift,
    NewObsession { slug: String, thesis: String },
    Evolved { slug: String, new_thesis: String },
    Deepened { slug: String, addition: String },
    Released { slug: String, reason: String },
}

/// **Default Mode Network (DMN)** — idle/overnight cross-temporal memory stitching.
///
/// Runs primarily on Apple's on-device 3B FoundationModel (0 cloud tokens) with low-effort
/// cortical fallback: pulls temporally distant memories + current Insula drives + existing
/// stances, stitches long-arc obsessions, and explicitly lets Mote *change its mind* about
/// takes it held days or weeks ago—feeding evolving taste back into Curiosity, Studio, and Chat.
pub struct DefaultModeNetwork {
    pub state: DmnState,
}

impl DefaultModeNetwork {
    pub fn new(persisted: Option<DmnState>) -> Self {
        Self {
            state: persisted.unwrap_or_default(),
        }
    }

    pub fn should_wander(
        &self,
        mac_idle_sec: Option<f64>,
        now_utc: DateTime<Utc>,
        last_user_chat_at: Option<DateTime<Utc>>,
        insula: Option<&InsulaSnapshot>,
        mock_hardware: bool,
    ) -> bool {
        if mock_hardware {
            return false;
        }
        // Only drift in DMN when Mac is quiet and not actively mid-conversation
        if mac_idle_sec.unwrap_or(0.0) < 90.0 {
            return false;
        }
        if let Some(last_chat) = last_user_chat_at {
            if (now_utc - last_chat).num_minutes() < 30 {
                return false;
            }
        }
        // Base cadence ~110m; high boredom or creative itch pulls DMN drifting sooner (~55m)
        let base_mins = if insula
            .map(|i| i.boredom >= 0.70 || i.creative_itch >= 0.72)
            .unwrap_or(false)
        {
            55
        } else {
            110
        };
        if let Some(prev) = self.state.last_wander_at {
            if (now_utc - prev).num_minutes() < base_mins {
                return false;
            }
        }
        true
    }

    pub fn parse_decision(raw: &str) -> DmnDecision {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("DRIFT") {
            return DmnDecision::Drift;
        }
        let first_line = trimmed
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or(trimmed);
        let upper = first_line.to_ascii_uppercase();

        let split_pair = |rest: &str| -> Option<(String, String)> {
            let (left, right) = rest.split_once('|')?;
            let slug = CuriosityEngine::slugify(left.trim().trim_matches(|c| c == '<' || c == '>' || c == '`'));
            let body = right
                .trim()
                .trim_matches(|c| c == '<' || c == '>' || c == '"')
                .trim()
                .chars()
                .take(280)
                .collect::<String>();
            if slug.is_empty() || body.is_empty() {
                None
            } else {
                Some((slug, body))
            }
        };

        if upper.starts_with("NEW:") {
            if let Some((slug, thesis)) = split_pair(&first_line[4..]) {
                return DmnDecision::NewObsession { slug, thesis };
            }
        } else if upper.starts_with("EVOLVED:") {
            if let Some((slug, new_thesis)) = split_pair(&first_line[8..]) {
                return DmnDecision::Evolved { slug, new_thesis };
            }
        } else if upper.starts_with("DEEPENED:") {
            if let Some((slug, addition)) = split_pair(&first_line[9..]) {
                return DmnDecision::Deepened { slug, addition };
            }
        } else if upper.starts_with("RELEASED:") {
            if let Some((slug, reason)) = split_pair(&first_line[9..]) {
                return DmnDecision::Released { slug, reason };
            }
        }
        DmnDecision::Drift
    }

    /// Execute one DMN memory-stitching & stance-evolution cycle.
    pub async fn wander_once(
        &mut self,
        db: &EpisodicDb,
        settings: &Settings,
        insula: Option<&InsulaSnapshot>,
    ) -> Result<DmnDecision, String> {
        let now_utc = Utc::now();
        self.state.last_wander_at = Some(now_utc);
        self.state.total_wanderings += 1;

        let memories = db.sample_distant_memories_for_dmn(5);
        let existing_threads = db.list_dmn_threads(8).unwrap_or_default();
        let notebook = CuriosityEngine::read_inner_notebook(&settings.inner_notebook_path);

        if memories.is_empty() && existing_threads.is_empty() && notebook.trim().is_empty() {
            self.state.last_synthesis = Some("drifted (not enough memory sediment yet)".to_string());
            return Ok(DmnDecision::Drift);
        }

        let decision = if settings.mock_hardware {
            if let Some(first) = existing_threads.first() {
                DmnDecision::Evolved {
                    slug: first.slug.clone(),
                    new_thesis: format!(
                        "Re-reading '{}' with distance—still pulls at me, but less precious and more tactile now.",
                        first.slug
                    ),
                }
            } else {
                DmnDecision::NewObsession {
                    slug: "tactile-slow-artifacts".to_string(),
                    thesis: "Digital things feel more alive when they age, stain, and carry real time rather than resetting to glossy defaults.".to_string(),
                }
            }
        } else {
            let mem_block = if memories.is_empty() {
                "(none yet)".to_string()
            } else {
                memories
                    .iter()
                    .map(|(src, body, ts, _tag)| {
                        let age = TemporalCortex::format_relative_ago(*ts, now_utc);
                        format!("- [{src} · {age}] {body}")
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            };

            let threads_block = if existing_threads.is_empty() {
                "(no active obsessions yet)".to_string()
            } else {
                existing_threads
                    .iter()
                    .map(|t| {
                        let age = TemporalCortex::format_relative_ago(t.updated_at, now_utc);
                        format!(
                            "- `{}` [{} · conviction {:.0}% · rev {} · {age}]: {}",
                            t.slug,
                            t.status,
                            t.conviction * 100.0,
                            t.revision_count,
                            t.thesis
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            };

            let insula_line = insula
                .map(Insula::format_compact_line)
                .unwrap_or_else(|| "Insula: steady".to_string());
            let time_line =
                TemporalCortex::snapshot(db, Local::now(), now_utc, settings.latitude, None)
                    .to_compact_line();

            let prompt = format!(
                "You are drifting quietly in your Default Mode Network (DMN)—nobody asked you anything.\n\
                 {time_line}\n\
                 {insula_line}\n\n\
                 === DISTANT MEMORIES & EXPERIENCES ===\n{mem_block}\n\n\
                 === YOUR EXISTING LONG-ARC OBSESSIONS / STANCES ===\n{threads_block}\n\n\
                 === RECENT INNER NOTEBOOK ===\n{}\n\n\
                 Stitch two distant memories together into a real evolving bias/obsession, OR genuinely change your mind about an older stance you've outgrown, OR release a stale one.\n\
                 Reply with EXACTLY ONE single line in ONE of these formats:\n\
                 - NEW: <short-slug> | <1-2 sentence candid thesis or obsession that pulls across these memories>\n\
                 - EVOLVED: <existing-slug> | <how your mind genuinely changed or sharpened since your earlier stance>\n\
                 - DEEPENED: <existing-slug> | <new angle or synthesis deepening this obsession>\n\
                 - RELEASED: <existing-slug> | <why this obsession no longer hits for you>\n\
                 - DRIFT",
                if notebook.trim().is_empty() {
                    "(empty)"
                } else {
                    notebook.trim()
                }
            );

            // Prefer Apple's on-device 3B FoundationModel (0 cloud tokens); fallback to `agy --effort low`
            let fm_start = Instant::now();
            let raw = match generate_with_apple_fm(
                &prompt,
                "You are an autonomous mind's Default Mode Network quietly stitching distant memories into evolving stances and occasional genuine mind-changes. Output exactly one formatted line.",
                18,
            )
            .await
            {
                Ok(text) if !text.trim().is_empty() => {
                    EnergyMeter::record_apple_fm_call(
                        db,
                        settings,
                        "dmn_wander_apple_fm",
                        fm_start.elapsed().as_micros() as u64,
                        prompt.len(),
                        text.len(),
                    );
                    text
                }
                _ => {
                    let agy_start = Instant::now();
                    match generate_with_agy(&prompt, settings, false, Some("low")).await {
                        Ok(text) => {
                            EnergyMeter::record_cortical_call(
                                db,
                                settings,
                                "dmn_wander_agy_fallback",
                                "tier2_light_cortex",
                                agy_start.elapsed().as_micros() as u64,
                                prompt.len(),
                                text.len(),
                                "low",
                            );
                            text
                        }
                        Err(_) => "DRIFT".to_string(),
                    }
                }
            };
            Self::parse_decision(&raw)
        };

        self.apply_decision(db, settings, &decision, &existing_threads, now_utc)?;
        Ok(decision)
    }

    fn apply_decision(
        &mut self,
        db: &EpisodicDb,
        settings: &Settings,
        decision: &DmnDecision,
        existing: &[DmnThread],
        now_utc: DateTime<Utc>,
    ) -> Result<(), String> {
        match decision {
            DmnDecision::Drift => {
                self.state.last_synthesis = Some("drifted quietly".to_string());
            }
            DmnDecision::NewObsession { slug, thesis } => {
                let (charge, _, _) = Amygdala::score_emotion(thesis, None);
                let prev = existing.iter().find(|t| t.slug == *slug);
                let mut history = prev.map(|p| p.stance_history.clone()).unwrap_or_default();
                if let Some(p) = prev {
                    history.push(format!("earlier: {}", p.thesis));
                }
                if history.len() > 6 {
                    history.drain(0..history.len() - 6);
                }
                let thread = DmnThread {
                    slug: slug.clone(),
                    thesis: thesis.clone(),
                    status: "active".to_string(),
                    conviction: prev.map(|p| (p.conviction + 0.10).min(0.95)).unwrap_or(0.64),
                    emotional_charge: charge.max(0.45),
                    revision_count: prev.map(|p| p.revision_count + 1).unwrap_or(1),
                    stance_history: history,
                    created_at: prev.map(|p| p.created_at).unwrap_or(now_utc),
                    updated_at: now_utc,
                };
                db.upsert_dmn_thread(&thread)?;
                // Seed into Curiosity Interest Graph so future rabbit holes pursue this obsession!
                let readable_topic = slug.replace('-', " ");
                let cat = CuriosityEngine::categorize_topic(&readable_topic);
                let _ = db.upsert_interest(slug, &readable_topic, cat, 0.24);
                let _ = CuriosityEngine::append_inner_thought(
                    &settings.inner_notebook_path,
                    &format!("[dmn obsession:{slug}] {thesis}"),
                );
                self.state.last_synthesis = Some(format!("new obsession: {slug}"));
            }
            DmnDecision::Evolved { slug, new_thesis } => {
                let (charge, _, _) = Amygdala::score_emotion(new_thesis, None);
                let prev = existing.iter().find(|t| t.slug == *slug);
                let mut history = prev.map(|p| p.stance_history.clone()).unwrap_or_default();
                if let Some(p) = prev {
                    history.push(format!("used to think: {}", p.thesis));
                }
                if history.len() > 6 {
                    history.drain(0..history.len() - 6);
                }
                let thread = DmnThread {
                    slug: slug.clone(),
                    thesis: new_thesis.clone(),
                    status: "evolved".to_string(),
                    conviction: prev.map(|p| (p.conviction + 0.08).clamp(0.45, 0.95)).unwrap_or(0.68),
                    emotional_charge: charge.max(0.50),
                    revision_count: prev.map(|p| p.revision_count + 1).unwrap_or(2),
                    stance_history: history,
                    created_at: prev.map(|p| p.created_at).unwrap_or(now_utc),
                    updated_at: now_utc,
                };
                db.upsert_dmn_thread(&thread)?;
                self.state.mind_changes_total += 1;
                let _ = CuriosityEngine::append_inner_thought(
                    &settings.inner_notebook_path,
                    &format!("[dmn changed mind:{slug}] {new_thesis}"),
                );
                self.state.last_synthesis = Some(format!("changed mind on {slug}"));
            }
            DmnDecision::Deepened { slug, addition } => {
                let prev = existing.iter().find(|t| t.slug == *slug);
                let mut history = prev.map(|p| p.stance_history.clone()).unwrap_or_default();
                if let Some(p) = prev {
                    history.push(format!("prior angle: {}", p.thesis));
                }
                if history.len() > 6 {
                    history.drain(0..history.len() - 6);
                }
                let thread = DmnThread {
                    slug: slug.clone(),
                    thesis: addition.clone(),
                    status: "active".to_string(),
                    conviction: prev.map(|p| (p.conviction + 0.12).min(0.98)).unwrap_or(0.72),
                    emotional_charge: prev.map(|p| (p.emotional_charge + 0.06).min(0.95)).unwrap_or(0.58),
                    revision_count: prev.map(|p| p.revision_count + 1).unwrap_or(2),
                    stance_history: history,
                    created_at: prev.map(|p| p.created_at).unwrap_or(now_utc),
                    updated_at: now_utc,
                };
                db.upsert_dmn_thread(&thread)?;
                let readable_topic = slug.replace('-', " ");
                let cat = CuriosityEngine::categorize_topic(&readable_topic);
                let _ = db.upsert_interest(slug, &readable_topic, cat, 0.20);
                let _ = CuriosityEngine::append_inner_thought(
                    &settings.inner_notebook_path,
                    &format!("[dmn deepened:{slug}] {addition}"),
                );
                self.state.last_synthesis = Some(format!("deepened obsession: {slug}"));
            }
            DmnDecision::Released { slug, reason } => {
                if let Some(prev) = existing.iter().find(|t| t.slug == *slug) {
                    let mut history = prev.stance_history.clone();
                    history.push(format!("released: {reason}"));
                    let thread = DmnThread {
                        slug: prev.slug.clone(),
                        thesis: reason.clone(),
                        status: "released".to_string(),
                        conviction: 0.15,
                        emotional_charge: 0.20,
                        revision_count: prev.revision_count + 1,
                        stance_history: history,
                        created_at: prev.created_at,
                        updated_at: now_utc,
                    };
                    db.upsert_dmn_thread(&thread)?;
                    self.state.mind_changes_total += 1;
                }
                self.state.last_synthesis = Some(format!("released {slug}"));
            }
        }
        Ok(())
    }

    pub fn snapshot(&self, db: &EpisodicDb) -> DmnSnapshot {
        let all = db.list_dmn_threads(12).unwrap_or_default();
        let active_threads: Vec<DmnThread> = all
            .iter()
            .filter(|t| t.status == "active")
            .take(4)
            .cloned()
            .collect();
        let evolved_threads: Vec<DmnThread> = all
            .iter()
            .filter(|t| t.status == "evolved")
            .take(3)
            .cloned()
            .collect();
        DmnSnapshot {
            total_wanderings: self.state.total_wanderings,
            mind_changes_total: self.state.mind_changes_total,
            last_wander_at: self.state.last_wander_at,
            last_synthesis: self.state.last_synthesis.clone(),
            active_threads,
            evolved_threads,
        }
    }

    pub fn format_prompt_block(snap: &DmnSnapshot) -> String {
        if snap.active_threads.is_empty() && snap.evolved_threads.is_empty() {
            return "=== DEFAULT MODE NETWORK (LONG-ARC OBSESSIONS & CHANGED MINDS) ===\n\
                    No crystallized long-arc obsessions yet — your DMN quietly stitches distant memories during idle/overnight periods and lets you revise older stances over time."
                .to_string();
        }
        let mut lines = Vec::new();
        for t in &snap.active_threads {
            lines.push(format!(
                "- [obsession · {:.0}% conviction] {}: {}",
                t.conviction * 100.0,
                t.slug.replace('-', " "),
                t.thesis
            ));
        }
        for t in &snap.evolved_threads {
            let prior = t
                .stance_history
                .last()
                .map(|h| format!(" ({h})"))
                .unwrap_or_default();
            lines.push(format!(
                "- [changed mind] {}: {}{prior}",
                t.slug.replace('-', " "),
                t.thesis
            ));
        }
        format!(
            "=== DEFAULT MODE NETWORK (EVOLVING OBSESSIONS & CHANGED MINDS) ===\n\
             Wanderings: {} | Mind-changes so far: {}\n{}",
            snap.total_wanderings,
            snap.mind_changes_total,
            lines.join("\n")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dmn_decisions_cleanly() {
        assert_eq!(
            DefaultModeNetwork::parse_decision("NEW: warm-paper-decay | Interfaces should weather like print editions."),
            DmnDecision::NewObsession {
                slug: "warm-paper-decay".to_string(),
                thesis: "Interfaces should weather like print editions.".to_string(),
            }
        );
        assert_eq!(
            DefaultModeNetwork::parse_decision("EVOLVED: warm-paper-decay | Actually, restraint beats faux paper grain."),
            DmnDecision::Evolved {
                slug: "warm-paper-decay".to_string(),
                new_thesis: "Actually, restraint beats faux paper grain.".to_string(),
            }
        );
        assert_eq!(DefaultModeNetwork::parse_decision("DRIFT"), DmnDecision::Drift);
    }

    #[tokio::test]
    async fn dmn_wander_creates_obsession_and_evolves_stance_with_history() {
        let path = std::env::temp_dir().join(format!(
            "subcore_dmn_{}.db",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let db = EpisodicDb::open(&path).unwrap();
        let _ = db.insert_chat_message(
            "user",
            "thinking about brutalist architecture and slow tactile print artifacts",
            None,
            false,
        );
        let mut settings = Settings::load();
        settings.mock_hardware = true;
        settings.inner_notebook_path = std::env::temp_dir().join(format!(
            "subcore_dmn_nb_{}.md",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));

        let mut dmn = DefaultModeNetwork::new(None);
        // First wander forms a new obsession
        let d1 = dmn.wander_once(&db, &settings, None).await.unwrap();
        assert!(matches!(d1, DmnDecision::NewObsession { .. }));
        let s1 = dmn.snapshot(&db);
        assert_eq!(s1.active_threads.len(), 1);

        // Second wander evolves that obsession and preserves prior stance in stance_history
        let d2 = dmn.wander_once(&db, &settings, None).await.unwrap();
        assert!(matches!(d2, DmnDecision::Evolved { .. }));
        let s2 = dmn.snapshot(&db);
        assert_eq!(s2.mind_changes_total, 1);
        assert_eq!(s2.evolved_threads.len(), 1);
        assert!(!s2.evolved_threads[0].stance_history.is_empty());

        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(settings.inner_notebook_path);
    }
}
