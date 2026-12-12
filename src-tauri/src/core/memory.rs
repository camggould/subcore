use chrono::Utc;

use crate::config::Settings;
use crate::core::amygdala::Amygdala;
use crate::db::EpisodicDb;
use crate::schemas::{CompiledSkill, FtsHit, MemoryTopic, ThalamusSnapshot};

pub struct RetrievedMemoryContext {
    pub topics: Vec<MemoryTopic>,
    pub matched_skill: Option<CompiledSkill>,
    pub fts_hits: Vec<FtsHit>,
}

/// Ensures local storage directories exist without seeding static persona markdown files
/// or personal starter dossiers. Personality and memory emerge strictly from live experience
/// in `PatternFabric` and SQLite.
pub fn ensure_memory_initialized(settings: &Settings, _db: &EpisodicDb) {
    if let Some(parent) = settings.db_path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
}

/// Pure-Rust, 0-token selective retrieval before invoking the cortex:
/// - Picks at most 2 relevant learned Topic Dossiers by keyword/salience match
/// - Picks at most 1 relevant learned Compiled Skill
/// - Runs sub-millisecond SQLite FTS5 search over raw past experience (top 3 hits)
pub fn retrieve_selective_context(
    _settings: &Settings,
    db: &EpisodicDb,
    user_text: &str,
    thalamus: &ThalamusSnapshot,
) -> RetrievedMemoryContext {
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

    // 1. Rank learned Topic Dossiers by keyword overlap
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

    // 2. Match at most 1 learned Compiled Skill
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

    // 3. Amygdala-weighted FTS5 recall with forgetting, blurring, and reconsolidation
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
        topics,
        matched_skill,
        fts_hits,
    }
}
