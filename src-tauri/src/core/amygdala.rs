use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::core::substrate::manifold;
use crate::db::EpisodicDb;
use crate::schemas::{FtsHit, InsulaSnapshot, MemoryVitalitySnapshot};

/// One emotional + retention trace attached to any memory row (`chat_messages`,
/// `episodic_events`, `agent_experiences`, `memory_topics`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryTrace {
    pub source_table: String,
    pub source_id: i64,
    /// Emotional salience 0.0 (mundane) .. 1.0 (unforgettable).
    pub emotional_weight: f64,
    /// Affective valence -1.0 (ache/friction) .. +1.0 (warmth/awe).
    pub valence: f64,
    /// Grounded emotional color (`awe`, `warmth`, `friction`, `pride`, `curiosity`, `restlessness`, `neutral`).
    pub emotion_tag: String,
    /// Ebbinghaus retention strength 0.0..1.0. Decays over days; boosts on recall.
    pub retention_strength: f64,
    pub recall_count: u64,
    pub created_at: DateTime<Utc>,
    pub last_recalled_at: DateTime<Utc>,
    /// Subtle reconsolidation lens accumulated when pulled back up in a different mood.
    pub recalled_mood_drift: Option<String>,
}

/// Zero-token **Amygdala Salience + Forgetting & Reconsolidation Engine**.
///
/// Replaces the "eternal filing cabinet" failure mode:
/// - Scores emotional weight & valence at ingest (0 LLM tokens)
/// - Decays mundane un-recalled memories over real days while emotionally charged ones endure
/// - Blurs fading memories (0.14..0.42 retention) into hazy impressions and forgets (< 0.14)
/// - Reconsolidates memories every time they are pulled back up (strengthening + subtly mutating
///   their affective tone through the agent's current mood/drive)
pub struct Amygdala;

impl Amygdala {
    /// Zero-token emotional salience & valence scorer for any text.
    pub fn score_emotion(text: &str, insula: Option<&InsulaSnapshot>) -> (f64, f64, &'static str) {
        let trimmed = text.trim();
        let lower = trimmed.to_ascii_lowercase();
        let words = trimmed.split_whitespace().count();

        let awe_terms = [
            "dream", "haunting", "beautiful", "strange", "finite", "mortality", "time",
            "consciousness", "alive", "universe", "silence", "ethereal", "sublime",
            "profound", "transcendent", "breathtaking", "cosmos",
        ];
        let warmth_terms = [
            "love", "friend", "grateful", "thank", "wife", "home", "cozy", "laugh",
            "funny", "fire", "kickass", "sick", "awesome", "lit", "sweet", "glad",
        ];
        let friction_terms = [
            "tired", "fried", "stuck", "failed", "broken", "annoying", "cringe", "hate",
            "angry", "stressed", "burnout", "guilt", "overwhelmed", "ugh", "bullshit",
            "wrong", "argue", "fight", "grudge", "rotting", "boring",
        ];
        let pride_terms = [
            "shipped", "deployed", "built", "finished", "live", "working", "solved",
            "edition", "milestone", "breakthrough", "push", "vercel",
        ];
        let curiosity_terms = [
            "curious", "obsessed", "weird", "wonder", "why", "experiment",
            "hypothesis", "mechanism", "theory", "neuroscience", "physics",
            "explore", "discover", "investigate",
        ];

        let comfort_terms = [
            "morning", "coffee", "walk", "lunch", "dinner", "evening", "routine", "ritual",
            "favorite", "again", "calm", "quiet", "peaceful", "steady", "settled", "familiar",
            "warm", "revisit",
        ];
        let token_set: std::collections::HashSet<&str> = lower
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        let count_hits = |list: &[&str]| -> usize {
            list.iter()
                .filter(|k| {
                    if k.contains(' ') {
                        lower.contains(*k)
                    } else {
                        token_set.contains(*k)
                    }
                })
                .count()
        };

        let awe = count_hits(&awe_terms);
        let warmth = count_hits(&warmth_terms);
        let friction = count_hits(&friction_terms);
        let pride = count_hits(&pride_terms);
        let curiosity = count_hits(&curiosity_terms);
        let comfort = count_hits(&comfort_terms);

        let (tag, raw_val, raw_charge): (&'static str, f64, f64) = if awe >= 2
            || (awe > 0 && awe >= warmth && awe >= friction && awe >= pride)
        {
            ("awe", 0.58, 0.54 + 0.09 * (awe.min(3) as f64))
        } else if friction > 0 && friction >= warmth && friction >= pride {
            ("friction", -0.62, 0.52 + 0.10 * (friction.min(4) as f64))
        } else if pride > 0 && pride >= warmth {
            ("pride", 0.72, 0.54 + 0.09 * (pride.min(3) as f64))
        } else if warmth > 0 {
            ("warmth", 0.68, 0.46 + 0.09 * (warmth.min(3) as f64))
        } else if comfort > 0 {
            // Familiar routine & cozy rituals carry real positive retention (kills the friction bias!)
            ("comfort", 0.48, 0.40 + 0.07 * (comfort.min(3) as f64))
        } else if curiosity > 0 {
            ("curiosity", 0.35, 0.44 + 0.08 * (curiosity.min(3) as f64))
        } else if insula.map(|i| i.comfort_warmth >= 0.68).unwrap_or(false) {
            ("comfort", 0.42, 0.38)
        } else if insula.map(|i| i.boredom >= 0.72).unwrap_or(false) {
            ("restlessness", -0.25, 0.36)
        } else {
            ("neutral", 0.0, 0.18)
        };

        // Longer, more personal or emphatic utterances carry slightly higher salience;
        // quick 1-3 word pleasantries decay fast like mundane noise.
        let depth_bonus = if words >= 25 {
            0.16
        } else if words >= 10 {
            0.08
        } else if words <= 3 {
            -0.08
        } else {
            0.0
        };
        let excl_bonus = if trimmed.contains('!') || trimmed.contains('?') {
            0.04
        } else {
            0.0
        };
        let (insula_bonus, endo_val_shift) = insula
            .map(|i| {
                let drive_boost = if i.boredom >= 0.72 || i.creative_itch >= 0.72 {
                    0.06
                } else {
                    0.0
                };
                // Endocrine chemical bath: high strain heightens vigilance salience; high bonding warms valence!
                let strain_vigilance = (i.endocrine.strain - 0.30).max(0.0) * 0.16;
                let val_shift = (i.endocrine.bonding - 0.42) * 0.18 - (i.endocrine.strain - 0.25).max(0.0) * 0.22;
                (drive_boost + strain_vigilance, val_shift)
            })
            .unwrap_or((0.0, 0.0));

        let weight = (raw_charge + depth_bonus + excl_bonus + insula_bonus).clamp(0.08, 0.98);
        let valence = (raw_val + endo_val_shift).clamp(-1.0, 1.0);
        (weight, valence, tag)
    }

    /// Compute decayed retention strength via unified `substrate::manifold`.
    pub fn decayed_retention(
        current_retention: f64,
        emotional_weight: f64,
        recall_count: u64,
        elapsed_days: f64,
    ) -> f64 {
        manifold::ebbinghaus_retention(current_retention, emotional_weight, recall_count, elapsed_days)
    }

    /// Blur a fading memory (0.14..0.42 retention) into an impressionistic, human-like haze
    /// rather than returning a sharp verbatim database transcript.
    pub fn blur_snippet(raw: &str, emotion_tag: &str, age_label: &str) -> String {
        // Keep salient content words, drop exact numbers/timestamps/URLs so details fuzz naturally
        let salient_words: Vec<&str> = raw
            .split_whitespace()
            .filter(|w| {
                let clean = w.trim_matches(|c: char| !c.is_alphanumeric());
                clean.len() >= 4
                    && !clean.chars().all(|c| c.is_ascii_digit())
                    && !w.starts_with("http")
            })
            .take(10)
            .collect();
        let gist = if salient_words.is_empty() {
            raw.chars().take(60).collect::<String>()
        } else {
            salient_words.join(" ")
        };
        format!("[fading · {emotion_tag}, {age_label}] hazy impression around: {gist}… (exact details blurred)")
    }

    /// Run one zero-token forgetting/decay pass across all stored `memory_traces`.
    pub fn run_decay_pass(db: &EpisodicDb, now_utc: DateTime<Utc>) -> usize {
        let traces = db.list_memory_traces(500).unwrap_or_default();
        let mut updated = 0usize;
        for t in traces {
            let elapsed_days =
                ((now_utc - t.last_recalled_at).num_seconds().max(0) as f64) / 86_400.0;
            if elapsed_days < 0.15 {
                continue;
            }
            let next_ret = Self::decayed_retention(
                t.retention_strength,
                t.emotional_weight,
                t.recall_count,
                elapsed_days,
            );
            if (next_ret - t.retention_strength).abs() >= 0.01 {
                if db
                    .update_memory_trace_retention(&t.source_table, t.source_id, next_ret)
                    .is_ok()
                {
                    updated += 1;
                }
            }
        }
        updated
    }

    /// Retrieve, emotionally rank, forget (<0.14), blur (0.14..0.42), and reconsolidate FTS5 hits.
    pub fn recall_with_forgetting_and_reconsolidation(
        db: &EpisodicDb,
        query: &str,
        limit: usize,
        current_mood_lens: &str,
        current_valence: f64,
        now_utc: DateTime<Utc>,
    ) -> Vec<FtsHit> {
        let candidates = db
            .search_past_experience(query, (limit * 3).max(8))
            .unwrap_or_default();
        if candidates.is_empty() {
            return Vec::new();
        }

        let mut ranked: Vec<(f64, FtsHit, MemoryTrace)> = Vec::new();
        for hit in candidates {
            let trace = match db.get_memory_trace(&hit.source_table, hit.source_id) {
                Some(t) => t,
                None => {
                    // Backfill trace for older pre-amygdala rows
                    let (w, v, tag) = Self::score_emotion(&hit.snippet, None);
                    let fresh = MemoryTrace {
                        source_table: hit.source_table.clone(),
                        source_id: hit.source_id,
                        emotional_weight: w,
                        valence: v,
                        emotion_tag: tag.to_string(),
                        retention_strength: 0.72,
                        recall_count: 0,
                        created_at: now_utc,
                        last_recalled_at: now_utc,
                        recalled_mood_drift: None,
                    };
                    let _ = db.upsert_memory_trace(&fresh);
                    fresh
                }
            };

            let elapsed_days =
                ((now_utc - trace.last_recalled_at).num_seconds().max(0) as f64) / 86_400.0;
            let live_ret = Self::decayed_retention(
                trace.retention_strength,
                trace.emotional_weight,
                trace.recall_count,
                elapsed_days,
            );

            // Real forgetting: below 0.14 retention, mundane memories fade below retrieval threshold
            if live_ret < 0.14 {
                continue;
            }

            let priority = live_ret * (0.55 + 0.45 * trace.emotional_weight);
            let mut updated_trace = trace.clone();
            updated_trace.retention_strength = live_ret;
            ranked.push((priority, hit, updated_trace));
        }

        ranked.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

        let mut out = Vec::new();
        for (_, mut hit, mut trace) in ranked.into_iter().take(limit) {
            let age_label =
                crate::core::chronos::TemporalCortex::format_relative_ago(trace.created_at, now_utc);
            let drift_note = trace
                .recalled_mood_drift
                .as_deref()
                .map(|d| format!(" · tinted by {d}"))
                .unwrap_or_default();

            if trace.retention_strength < 0.42 {
                // Fading memory -> hazy blurred impression
                hit.snippet = Self::blur_snippet(&hit.snippet, &trace.emotion_tag, &age_label);
            } else {
                // Vivid memory -> carries emotional color & reconsolidation history
                let recalls = if trace.recall_count > 0 {
                    format!(", recalled {}x", trace.recall_count)
                } else {
                    String::new()
                };
                hit.snippet = format!(
                    "[vivid · {}, {age_label}{recalls}{drift_note}] {}",
                    trace.emotion_tag, hit.snippet
                );
            }

            // Reconsolidation on recall: strengthens retention AND subtly shifts affective valence
            // toward the mood/context in which it is being remembered right now!
            trace.recall_count += 1;
            trace.last_recalled_at = now_utc;
            trace.retention_strength = (trace.retention_strength + 0.24).clamp(0.0, 1.0);
            trace.valence = (trace.valence * 0.85 + current_valence * 0.15).clamp(-1.0, 1.0);
            trace.recalled_mood_drift = Some(current_mood_lens.to_string());
            let _ = db.upsert_memory_trace(&trace);

            out.push(hit);
        }

        out
    }

    pub fn vitality_snapshot(db: &EpisodicDb) -> MemoryVitalitySnapshot {
        let Ok((total, vivid, blurred, faded, avg_weight, reconsolidations)) =
            db.memory_vitality_counts()
        else {
            return MemoryVitalitySnapshot::default();
        };
        if total == 0 {
            return MemoryVitalitySnapshot::default();
        }
        MemoryVitalitySnapshot {
            total_traces: total,
            vivid_count: vivid,
            blurred_count: blurred,
            faded_count: faded,
            avg_emotional_weight: (avg_weight * 100.0).round() / 100.0,
            reconsolidations_total: reconsolidations,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration as ChronoDuration;

    #[test]
    fn emotional_memories_endure_while_mundane_memories_blur_and_fade() {
        let (high_w, _, high_tag) = Amygdala::score_emotion(
            "That haunting charcoal sketch and our conversation about mortality really hit me.",
            None,
        );
        let (low_w, _, low_tag) = Amygdala::score_emotion("ok cool", None);
        assert!(high_w > 0.65, "high_w={high_w}");
        assert_eq!(high_tag, "awe");
        assert!(low_w < 0.25, "low_w={low_w}");
        assert_eq!(low_tag, "neutral");

        // After 10 days without recall, mundane memory decays far below vivid threshold,
        // while emotionally charged memory remains vivid!
        let mundane_ret = Amygdala::decayed_retention(1.0, low_w, 0, 10.0);
        let charged_ret = Amygdala::decayed_retention(1.0, high_w, 0, 10.0);
        assert!(mundane_ret < 0.14, "mundane_ret={mundane_ret}");
        assert!(charged_ret > 0.45, "charged_ret={charged_ret}");
    }

    #[test]
    fn recall_forgets_faded_blurs_hazy_and_reconsolidates_vivid_memories() {
        let path = std::env::temp_dir().join(format!(
            "subcore_amygdala_{}.db",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let db = EpisodicDb::open(&path).unwrap();
        let now = Utc::now();

        let id_faded = db
            .insert_chat_message("user", "pick up lantern batteries at grocery store", None, false)
            .unwrap()
            .id
            .unwrap();
        let id_hazy = db
            .insert_chat_message("user", "lantern light on brutalist concrete wall looked surreal", None, false)
            .unwrap()
            .id
            .unwrap();

        // Force first memory into forgotten state, second into fading/blurred state
        let _ = db.upsert_memory_trace(&MemoryTrace {
            source_table: "chat_messages".to_string(),
            source_id: id_faded,
            emotional_weight: 0.12,
            valence: 0.0,
            emotion_tag: "neutral".to_string(),
            retention_strength: 0.08,
            recall_count: 0,
            created_at: now - ChronoDuration::days(18),
            last_recalled_at: now - ChronoDuration::days(18),
            recalled_mood_drift: None,
        });
        let _ = db.upsert_memory_trace(&MemoryTrace {
            source_table: "chat_messages".to_string(),
            source_id: id_hazy,
            emotional_weight: 0.65,
            valence: 0.50,
            emotion_tag: "awe".to_string(),
            retention_strength: 0.30,
            recall_count: 0,
            created_at: now - ChronoDuration::days(9),
            last_recalled_at: now - ChronoDuration::days(1),
            recalled_mood_drift: None,
        });

        let hits = Amygdala::recall_with_forgetting_and_reconsolidation(
            &db,
            "lantern",
            3,
            "restless late night",
            -0.30,
            now,
        );
        // Forgotten memory (<0.14) is excluded; fading memory surfaces blurred AND gets reconsolidated!
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].source_id, id_hazy);
        assert!(hits[0].snippet.contains("[fading · awe"), "snippet={}", hits[0].snippet);

        // Verify reconsolidation strengthened retention & drifted valence
        let after = db.get_memory_trace("chat_messages", id_hazy).unwrap();
        assert_eq!(after.recall_count, 1);
        assert!(after.retention_strength > 0.48, "ret={}", after.retention_strength);
        assert!(after.valence < 0.50, "valence drifted={}", after.valence);
        assert_eq!(after.recalled_mood_drift.as_deref(), Some("restless late night"));

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn art_and_music_nouns_do_not_inflate_awe_score() {
        let (art_w, art_val, art_tag) = Amygdala::score_emotion(
            "Listening to an album song melody while browsing a painting poem and cinema art piece",
            None,
        );
        assert_ne!(art_tag, "awe", "generic art/music nouns must not trigger awe");
        assert!(art_val < 0.35, "art_val={art_val}");
        assert!(art_w < 0.40, "art_w={art_w}");

        // Substring collisions like "start"/"part"/"article" must not match "art"
        let (_, _, sub_tag) = Amygdala::score_emotion("start reading the technical article on parsers", None);
        assert_ne!(sub_tag, "awe");

        // Engineering milestones and genuine domain-agnostic awe still score strongly
        let (pride_w, pride_val, pride_tag) = Amygdala::score_emotion(
            "Shipped a breakthrough fix that solved the memory leak milestone",
            None,
        );
        assert_eq!(pride_tag, "pride");
        assert!(pride_w > art_w && pride_val > art_val);

        let (awe_w, _, awe_tag) = Amygdala::score_emotion(
            "A profound and haunting observation about the cosmos and finite consciousness",
            None,
        );
        assert_eq!(awe_tag, "awe");
        assert!(awe_w > 0.65);
    }
}
