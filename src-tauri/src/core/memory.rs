use std::fs;
use std::path::Path;

use chrono::Utc;

use crate::config::Settings;
use crate::core::amygdala::Amygdala;
use crate::db::EpisodicDb;
use crate::schemas::{CompiledSkill, FtsHit, MemoryTopic, ThalamusSnapshot};

/// Hard character budget for in-context behavioral memory so prompts stay razor-sharp forever.
pub const PERSONA_MEMORY_MAX_CHARS: usize = 1400;

const DEFAULT_PERSONA_MEMORY: &str = "\
# Behavioral Core (In-Context Memory)

- Voice: warm, grounded close friend—natural contractions, zero metric spreadsheets unless asked.
- Protection vs. Challenge:
  - When physiology shows strain (low HRV/sleep/recovery) and user is self-critical: protect energy, lower the bar, reframe kindly.
  - When physiology is green (high recovery/sleep) and user is procrastinating or making excuses: challenge warmly and directly.
- Active constraints: (updated and pruned nightly during Sleep Consolidation—never append raw event logs here.)
";

pub struct RetrievedMemoryContext {
    pub persona_memory: String,
    pub topics: Vec<MemoryTopic>,
    pub matched_skill: Option<CompiledSkill>,
    pub fts_hits: Vec<FtsHit>,
}

/// Ensures fixed-budget `persona_memory.md` and starter Topic Dossiers / Skills exist.
pub fn ensure_memory_initialized(settings: &Settings, db: &EpisodicDb) {
    if let Some(parent) = settings.persona_memory_path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    if !settings.persona_memory_path.exists() {
        let _ = fs::write(&settings.persona_memory_path, DEFAULT_PERSONA_MEMORY);
    }

    if let Ok(topics) = db.list_memory_topics() {
        if topics.is_empty() {
            let now = Utc::now();
            let starters = [
                MemoryTopic {
                    slug: "thought_patterns".to_string(),
                    title: "Thought Patterns & Calibration".to_string(),
                    summary_md: "Distinguish genuine physiological fatigue (low HRV/sleep) from behavioral avoidance (green recovery + stalling). Consolidate recurring cognitive traps nightly.".to_string(),
                    keywords: vec![
                        "lazy", "tired", "stressed", "overwhelmed", "procrastinat", "focus",
                        "hard", "guilt", "motivation", "burnout", "stuck", "avoid",
                    ]
                    .into_iter()
                    .map(String::from)
                    .collect(),
                    updated_at: now,
                    access_count: 0,
                },
                MemoryTopic {
                    slug: "training_recovery".to_string(),
                    title: "Training, Biometrics & Recovery".to_string(),
                    summary_md: "Track how workouts, sleep debt, and HRV deltas interact over multi-day windows. Updated nightly from COROS + conversation history.".to_string(),
                    keywords: vec![
                        "run", "workout", "tempo", "hrv", "sleep", "recovery", "sore",
                        "calf", "injury", "pace", "coros", "gym", "lift", "marathon",
                    ]
                    .into_iter()
                    .map(String::from)
                    .collect(),
                    updated_at: now,
                    access_count: 0,
                },
                MemoryTopic {
                    slug: "home_and_evening".to_string(),
                    title: "Home, Commute & Evening Rituals".to_string(),
                    summary_md: "Preferences for decompressing after hard days: warm arrival lighting, quiet Focus/DND, healthy favorite meals, and relaxing evening plans with wife.".to_string(),
                    keywords: vec![
                        "home", "commute", "dinner", "food", "movie", "wife", "evening",
                        "lights", "relax", "bed", "wind", "budget", "doordash", "takeout",
                    ]
                    .into_iter()
                    .map(String::from)
                    .collect(),
                    updated_at: now,
                    access_count: 0,
                },
            ];
            for t in &starters {
                let _ = db.upsert_memory_topic(t);
            }
        }
    }

    if let Ok(skills) = db.list_skills() {
        if skills.is_empty() {
            let now = Utc::now();
            let starter_skills = [
                CompiledSkill {
                    slug: "hard-day-commute-home".to_string(),
                    title: "Hard-Day Commute Home Decompression".to_string(),
                    trigger_kind: "ios_event".to_string(),
                    trigger_expr: "arriving_home".to_string(),
                    trust_tier: "tier0_reflex".to_string(),
                    instructions_md: "When arriving home on an evening or strained day: warm WiZ lights to 2700K (Tier 0), protect evening peace with iPhone Focus DND (Tier 1), and keep evening suggestions low-friction.".to_string(),
                    success_count: 1,
                    failure_count: 0,
                    graduated_to_reflex: true,
                    updated_at: now,
                },
                CompiledSkill {
                    slug: "deep-focus-shield".to_string(),
                    title: "Deep Focus Continuity Shield".to_string(),
                    trigger_kind: "conversation".to_string(),
                    trigger_expr: "focus coding flow sprint".to_string(),
                    trust_tier: "tier1_device".to_string(),
                    instructions_md: "During sustained coding/reading flow (>25m, low switches): suppress non-urgent nudges, reply concisely with high signal, and avoid multi-option menus.".to_string(),
                    success_count: 0,
                    failure_count: 0,
                    graduated_to_reflex: false,
                    updated_at: now,
                },
            ];
            for s in &starter_skills {
                let _ = db.upsert_skill(s);
            }
        }
    }
}

/// Rewrites `persona_memory.md` enforcing the strict character budget (cleanly trimmed at line boundary).
pub fn rewrite_persona_memory(path: &Path, new_content: &str) -> Result<String, String> {
    let trimmed = new_content.trim();
    if trimmed.is_empty() {
        return Err("Refusing to write empty persona memory".to_string());
    }
    let bounded = if trimmed.chars().count() <= PERSONA_MEMORY_MAX_CHARS {
        trimmed.to_string()
    } else {
        let mut acc = String::new();
        for line in trimmed.lines() {
            if acc.chars().count() + line.chars().count() + 1 > PERSONA_MEMORY_MAX_CHARS {
                break;
            }
            if !acc.is_empty() {
                acc.push('\n');
            }
            acc.push_str(line);
        }
        if acc.is_empty() {
            trimmed.chars().take(PERSONA_MEMORY_MAX_CHARS).collect()
        } else {
            acc
        }
    };
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    fs::write(path, format!("{bounded}\n")).map_err(|e| e.to_string())?;
    Ok(bounded)
}

pub fn read_persona_memory(path: &Path) -> String {
    fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_PERSONA_MEMORY.trim().to_string())
}

/// Pure-Rust, 0-token selective retrieval before invoking the cortex:
/// - Always loads the compact fixed-budget `persona_memory.md`
/// - Picks at most 2 relevant Topic Dossiers by keyword/salience match
/// - Picks at most 1 relevant Compiled Skill
/// - Runs sub-millisecond SQLite FTS5 search over raw past experience (top 3 hits)
pub fn retrieve_selective_context(
    settings: &Settings,
    db: &EpisodicDb,
    user_text: &str,
    thalamus: &ThalamusSnapshot,
) -> RetrievedMemoryContext {
    let persona_memory = read_persona_memory(&settings.persona_memory_path);

    let mut query_bag = user_text.to_ascii_lowercase();
    for sal in &thalamus.top_salience {
        query_bag.push(' ');
        query_bag.push_str(&sal.channel.to_ascii_lowercase());
        query_bag.push(' ');
        query_bag.push_str(&sal.label.to_ascii_lowercase());
    }
    if let Some(ios) = &thalamus.ios_state {
        query_bag.push(' ');
        query_bag.push_str(&ios.last_event_type.to_ascii_lowercase());
        if let Some(loc) = &ios.location_context {
            query_bag.push(' ');
            query_bag.push_str(&loc.to_ascii_lowercase());
        }
    }

    // 1. Rank Topic Dossiers by keyword overlap
    let mut scored_topics: Vec<(usize, MemoryTopic)> = db
        .list_memory_topics()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|t| {
            let hits = t
                .keywords
                .iter()
                .filter(|kw| !kw.is_empty() && query_bag.contains(&kw.to_ascii_lowercase()))
                .count();
            if hits > 0 {
                Some((hits, t))
            } else {
                None
            }
        })
        .collect();
    scored_topics.sort_by(|a, b| b.0.cmp(&a.0));
    let topics: Vec<MemoryTopic> = scored_topics
        .into_iter()
        .take(2)
        .map(|(_, t)| {
            let _ = db.bump_topic_access(&t.slug);
            t
        })
        .collect();

    // 2. Match at most 1 Compiled Skill
    let matched_skill = db
        .list_skills()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|sk| {
            let terms: Vec<&str> = sk.trigger_expr.split_whitespace().collect();
            let hits = terms
                .iter()
                .filter(|t| !t.is_empty() && query_bag.contains(&t.to_ascii_lowercase()))
                .count();
            if hits > 0 {
                Some((hits, sk))
            } else {
                None
            }
        })
        .max_by_key(|(hits, _)| *hits)
        .map(|(_, sk)| sk);

    // 3. Amygdala-weighted FTS5 recall with real forgetting (<0.14), blurring (0.14..0.42),
    // and reconsolidation on re-retrieval (strengthening + subtle affective drift)
    let (_, cur_val, cur_tag) = Amygdala::score_emotion(user_text, None);
    let fts_hits = Amygdala::recall_with_forgetting_and_reconsolidation(
        db,
        user_text,
        3,
        cur_tag,
        cur_val,
        Utc::now(),
    );

    RetrievedMemoryContext {
        persona_memory,
        topics,
        matched_skill,
        fts_hits,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn persona_memory_enforces_hard_budget() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("subcore_persona_{nanos}.md"));
        let huge = (0..100)
            .map(|i| format!("- Behavioral calibration rule number {i} with extra words."))
            .collect::<Vec<_>>()
            .join("\n");

        let written = rewrite_persona_memory(&path, &huge).unwrap();
        assert!(written.chars().count() <= PERSONA_MEMORY_MAX_CHARS);
        let _ = fs::remove_file(path);
    }
}
