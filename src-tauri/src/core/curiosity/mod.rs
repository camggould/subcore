mod content_gate;
mod fetchers;
mod forage;
mod impulse;
mod music_discovery;
mod pocket_sweep;
mod query_relevance;
mod scrape_gate;

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use chrono::{DateTime, Datelike, Local, Timelike, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::actuators::music::add_track_to_agent_playlist;
use crate::config::Settings;
use crate::core::chronos::TemporalCortex;
use crate::core::energy::EnergyMeter;
use crate::core::insula::Insula;
use crate::core::sandbox::{
    ensure_dir, extract_readable_text_from_html, list_sandbox_artifacts, write_sandbox_file,
};
use crate::core::style_learner::StyleLearner;
use crate::cortex::agy::{generate_with_agy, generate_with_agy_custom};
use crate::cortex::small_model::SmallModel;
use crate::db::EpisodicDb;
use crate::schemas::{
    AgentExperience, CuriositySnapshot, InsulaSnapshot, InterestRecord, ThalamusSnapshot,
};

/// Soft daily display reference (arbitrary rigid forage walls are lifted; curiosity runs organically).
pub const DAILY_FORAGE_CAP: u32 = 24;
const MAX_NOTEBOOK_ENTRIES: usize = 24;
/// Keep multi-hop digs focused and deep (max 3 hops) instead of drifting into obscure trivia.
const MAX_RABBIT_HOLE_HOPS: usize = 3;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CuriosityState {
    /// Agent-owned internal curiosity drive (0.0..1.0), completely separate from user biometrics.
    pub curiosity_pressure: f64,
    pub forages_today: u32,
    pub forage_day: Option<String>,
    pub last_forage_at: Option<DateTime<Utc>>,
    pub last_forage_topic: Option<String>,
    pub total_forages: u64,
    /// Decoupled non-cron inner impulse tracking (most wake-ups end in silence).
    #[serde(default)]
    pub last_impulse_check_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub impulse_checks_total: u64,
    #[serde(default)]
    pub quiet_decisions_total: u64,
    #[serde(default)]
    pub pings_sent_total: u64,
    #[serde(default)]
    pub last_impulse_outcome: Option<String>,
}

impl Default for CuriosityState {
    fn default() -> Self {
        Self {
            curiosity_pressure: 0.25,
            forages_today: 0,
            forage_day: None,
            last_forage_at: None,
            last_forage_topic: None,
            total_forages: 0,
            last_impulse_check_at: None,
            impulse_checks_total: 0,
            quiet_decisions_total: 0,
            pings_sent_total: 0,
            last_impulse_outcome: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InnerImpulseOutcome {
    /// Default (~8/10 wake-ups): chew on it quietly, optionally jot a private notebook line.
    StayQuiet { private_note: Option<String> },
    /// Rare (~1/10 wake-ups): something genuinely cleared the bar to text the user.
    PingUser {
        bubbles: Vec<String>,
        used_experience_id: Option<i64>,
        reason: String,
    },
    /// Autonomous Creative Studio trigger: ship code/art to `/workspace/site` (`subcore-art`)
    /// or build in the sandbox — works anytime, especially overnight while the user sleeps.
    StartStudio {
        title: String,
        goal: String,
        phase: String,
    },
}

#[derive(Debug, Clone)]
pub(super) struct RawForageHit {
    source: String,
    mode: String,
    title: String,
    url: Option<String>,
    image_url: Option<String>,
    local_image_path: Option<std::path::PathBuf>,
    excerpt: String,
    full_page_text: Option<String>,
    shareability: f64,
}

/// Companion Core Curiosity Engine & Bounded Idle Web Forager.
///
/// Gives Subcore its own internal curiosity drive and independent experiences on the open web
/// (Hacker News essays/projects, Art Institute of Chicago artworks, Wikipedia deep dives),
/// digested on-device via Apple's 3B FoundationModel (0 cloud tokens) and held silently until
/// a natural social rhythm window or related conversation opens.
pub struct CuriosityEngine {
    pub state: CuriosityState,
}

impl CuriosityEngine {
    pub fn new(persisted: Option<CuriosityState>) -> Self {
        Self {
            state: persisted.unwrap_or_default(),
        }
    }

    pub fn slugify(topic: &str) -> String {
        let mut out = String::new();
        let mut prev_dash = false;
        for ch in topic.trim().to_ascii_lowercase().chars() {
            if ch.is_ascii_alphanumeric() {
                out.push(ch);
                prev_dash = false;
            } else if !prev_dash && !out.is_empty() {
                out.push('-');
                prev_dash = true;
            }
        }
        out.trim_matches('-').chars().take(48).collect()
    }

    fn contains_topic_term(haystack_low: &str, term: &str) -> bool {
        let bytes = haystack_low.as_bytes();
        let tlen = term.len();
        if tlen == 0 || tlen > bytes.len() {
            return false;
        }
        let mut start = 0usize;
        while let Some(rel) = haystack_low[start..].find(term) {
            let idx = start + rel;
            let left_ok = idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric();
            let right_idx = idx + tlen;
            let right_ok = right_idx == bytes.len() || !bytes[right_idx].is_ascii_alphanumeric();
            if left_ok && right_ok {
                return true;
            }
            start = idx + 1;
        }
        false
    }

    pub fn categorize_topic(topic: &str) -> &'static str {
        let l = topic.to_ascii_lowercase();
        const MUSIC_TERMS: &[&str] = &[
            "music", "song", "songs", "album", "albums", "playlist", "vinyl", "record label",
            "music label", "recordings", "imprint", "tapes", "synth", "synthesizer",
            "modular synth", "ambient", "jazz", "techno", "shoegaze", "slowcore", "bandcamp",
            "nts radio", "kexp", "electronic music", "indie rock", "indie pop", "indie music",
            "soundtrack", "composer", "guitar", "hip hop", "hip-hop", "dub", "dub techno",
            "krautrock", "kosmische", "kankyo", "kankyo ongaku", "post-punk", "post-rock",
            "dream pop", "downtempo", "breakbeat", "idm", "afrobeat", "cumbia", "drone", "folk",
            "psychedelic", "tape loop", "tape loops", "field recording", "field recordings",
            "soundscape", "electroacoustic",
        ];
        const NON_MUSIC_RECORDS_MODIFIERS: &[&str] = &[
            "dns", "medical", "health", "tax", "public", "court", "criminal", "database",
            "financial", "fossil", "historical", "world", "patient", "student", "employee",
        ];
        let is_music_records_label = Self::contains_topic_term(&l, "records")
            && !NON_MUSIC_RECORDS_MODIFIERS
                .iter()
                .any(|m| Self::contains_topic_term(&l, m));
        const ART_TERMS: &[&str] = &[
            "art", "arts", "painting", "painter", "sculpture", "sculptor", "museum",
            "photography", "photographer", "film", "cinema", "architecture", "architect",
            "architectural", "brutalism", "brutalist", "design", "typography", "aesthetic",
            "printmaking", "etching", "charcoal", "lithograph", "baroque", "renaissance",
        ];
        const SCIENCE_TERMS: &[&str] = &[
            "neuroscience", "neural", "brain", "circadian", "sleep", "biology", "biological",
            "physics", "space", "ocean", "psychology", "memory", "evolution", "math",
            "mathematics", "synthetic biology", "photosynthesis", "dynamical", "cognitive",
            "fossil",
        ];
        const TECH_TERMS: &[&str] = &[
            "rust", "code", "software", "model", "llm", "lora", "smart home", "cli", "hardware",
            "robot", "robotics", "linux", "apple", "agent", "compiler", "local ai", "circuits",
            "electronics", "algorithms", "dns",
        ];
        const CULTURE_TERMS: &[&str] = &[
            "run", "running", "trail", "marathon", "coffee", "espresso", "cooking", "food",
            "travel", "book", "books", "history", "city", "chess",
        ];
        if is_music_records_label || MUSIC_TERMS.iter().any(|k| Self::contains_topic_term(&l, k)) {
            "music"
        } else if ART_TERMS.iter().any(|k| Self::contains_topic_term(&l, k)) {
            "art"
        } else if SCIENCE_TERMS.iter().any(|k| Self::contains_topic_term(&l, k)) {
            "science"
        } else if TECH_TERMS.iter().any(|k| Self::contains_topic_term(&l, k)) {
            "tech"
        } else if CULTURE_TERMS.iter().any(|k| Self::contains_topic_term(&l, k)) {
            "culture"
        } else {
            "ideas"
        }
    }

    /// Seed a small, tasteful starter set of curiosity domains only if the Interest Graph is empty.
    pub fn seed_defaults_if_empty(db: &EpisodicDb) {
        let existing = db.list_interests(1).unwrap_or_default();
        if !existing.is_empty() {
            return;
        }
        let starters = [
            ("continual learning and adaptive systems", "science", 0.58),
            ("ambient electronic and experimental music", "music", 0.56),
            ("artificial life and dynamical systems", "science", 0.56),
            ("local-first software and systems engineering", "tech", 0.55),
        ];
        for (topic, cat, sal) in starters {
            let slug = Self::slugify(topic);
            let _ = db.upsert_interest(&slug, topic, cat, sal);
        }
    }

    /// Returns true if `raw` matches an internal Subcore agency/curiosity action or mode tag
    /// (snake_case, kebab-case, or space-separated — e.g. `explore_novelty`, `explore-novelty`,
    /// `explore novelty`, `revisit_comfort`, `browse_feed`, `build_studio`).
    pub fn is_internal_tag(raw: &str) -> bool {
        content_gate::is_internal_action_or_mode_tag(raw)
    }

    /// Returns true if `raw` is either a direct URL or a substantive, non-ambiguous topic
    /// that survives phrase-context sanitization (prevents dev/UI chores like `"studio work"`
    /// or `"CreateTaskInput default"` from triggering off-topic web searches).
    pub fn is_searchable_topic(raw: &str) -> bool {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return false;
        }
        if Self::extract_first_url(trimmed).is_some() {
            return true;
        }
        let is_music = Self::categorize_topic(trimmed) == "music";
        content_gate::sanitize_query(trimmed, is_music).is_some()
    }

    /// Zero-token interest extraction from real user messages.
    /// Picks up explicit curiosity phrases ("getting into X", "curious about X", "obsessed with X")
    /// as well as organic domain threads so Subcore's curiosity naturally co-evolves with your chats.
    pub fn extract_seeds_from_text(user_text: &str) -> Vec<(String, &'static str, f64)> {
        let trimmed = user_text.trim();
        if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.split_whitespace().count() < 4 {
            return Vec::new();
        }
        // Normalize curly apostrophes while keeping original ASCII casing so camelCase code
        // identifiers (`CreateTaskInput`) survive until `sanitize_query` inspects them.
        let normalized = trimmed.replace('’', "'");
        let lower = normalized.to_ascii_lowercase();
        let mut seeds: Vec<(String, &'static str, f64)> = Vec::new();

        // 0. Scoped URL / docs / Confluence curiosity directives (e.g. "be curious about https://...")
        let wants_url_study = [
            "curious", "peruse", "study", "learn", "research", "explore", "dig",
            "focus", "objective", "docs", "confluence", "wiki", "read", "subdirectory",
        ]
        .iter()
        .any(|kw| lower.contains(kw));
        if wants_url_study {
            if let Some(url) = Self::extract_first_url(trimmed) {
                seeds.push((url, "docs", 0.90));
            }
        }

        // 1. High-priority user steering & objective phrases + organic curiosity phrases
        let steering_prefixes: &[(&str, f64)] = &[
            ("your objective is ", 0.85),
            ("objective is ", 0.82),
            ("focus on ", 0.78),
            ("prioritize ", 0.78),
            ("deeply curious about ", 0.82),
            ("extremely curious about ", 0.85),
            ("be curious about ", 0.78),
            ("dig into ", 0.74),
            ("research ", 0.72),
            ("study ", 0.68),
            ("curious about ", 0.34),
            ("obsessed with ", 0.34),
            ("getting into ", 0.30),
            ("really into ", 0.30),
            ("fascinated by ", 0.30),
            ("reading about ", 0.28),
            ("listening to ", 0.24),
            ("rabbit hole on ", 0.34),
            ("rabbit hole about ", 0.34),
            ("exploring ", 0.28),
            ("look into ", 0.32),
        ];
        for (prefix, weight) in steering_prefixes {
            if let Some(pos) = lower.find(prefix) {
                let tail_orig = &normalized[pos + prefix.len()..];
                let clause_orig: String = tail_orig
                    .split(|c: char| matches!(c, '.' | ',' | '?' | '!' | ';' | '\n'))
                    .next()
                    .unwrap_or("")
                    .split_whitespace()
                    .take(6)
                    .collect::<Vec<_>>()
                    .join(" ");
                let orig_clean = clause_orig
                    .trim_matches(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '<' | '>' | '#' | '@'))
                    .trim();
                let clean = orig_clean.to_ascii_lowercase();
                let word_cnt = clean.split_whitespace().count();
                let starts_filler = [
                    "who ", "what ", "that ", "this ", "it ", "you ", "i ", "we ",
                    "everything ", "things ", "stuff ", "how to ",
                ]
                .iter()
                .any(|f| clean.starts_with(f));
                if (1..=6).contains(&word_cnt) && clean.len() >= 4 && !starts_filler {
                    if let Some(sanitized) = content_gate::sanitize_query(orig_clean, false) {
                        let topic = sanitized.to_ascii_lowercase();
                        let cat = Self::categorize_topic(&topic);
                        seeds.push((topic, cat, *weight));
                    }
                }
            }
        }

        // 2. Organic domain hooks mentioned in conversation (broad/real topics, no forced hipster-art bias)
        let domain_hooks: &[(&str, &str, &str)] = &[
            ("continual learning", "continual learning and online adaptation", "science"),
            ("predictive coding", "predictive coding and active inference", "science"),
            ("dynamical systems", "adaptive dynamical systems", "science"),
            ("smart home", "local-first smart home systems", "tech"),
            ("systems", "systems engineering and architecture", "tech"),
            ("circadian", "circadian biology and sleep", "science"),
            ("neuroscience", "computational neuroscience", "science"),
            ("trail run", "running and endurance training", "culture"),
            ("marathon", "distance running physiology", "culture"),
            ("coffee", "coffee and espresso", "culture"),
            ("music", "ambient electronic and experimental music", "music"),
            ("organism", "artificial life and continual learning", "science"),
        ];
        for (needle, topic, cat) in domain_hooks {
            if lower.contains(needle) {
                seeds.push(((*topic).to_string(), *cat, 0.18));
            }
        }

        // Deduplicate by slug
        let mut seen = std::collections::HashSet::new();
        seeds.retain(|(t, _, _)| seen.insert(Self::slugify(t)));
        seeds.truncate(3);
        seeds
    }

    pub fn absorb_chat_seeds(
        &mut self,
        db: &EpisodicDb,
        user_text: &str,
        plasticity_locked: bool,
    ) -> usize {
        if plasticity_locked {
            return 0;
        }
        let seeds = Self::extract_seeds_from_text(user_text);
        let mut added = 0;
        for (topic, cat, boost) in seeds {
            let slug = Self::slugify(&topic);
            if !slug.is_empty() && db.upsert_interest(&slug, &topic, cat, boost).is_ok() {
                added += 1;
            }
        }
        if added > 0 {
            self.state.curiosity_pressure =
                (self.state.curiosity_pressure + 0.08 * (added as f64)).clamp(0.0, 1.0);
        }
        added
    }

    /// Seed the agent's Interest Graph gently from music listening so music taste evolves
    /// organically without admitting placeholder artists, internal tags, or spoken-word audio guides.
    pub fn absorb_music_seed(
        &mut self,
        db: &EpisodicDb,
        artist: &str,
        title: &str,
        plasticity_locked: bool,
    ) -> usize {
        if plasticity_locked {
            return 0;
        }
        let clean_artist = artist.trim();
        let low_artist = clean_artist.to_ascii_lowercase();
        if clean_artist.is_empty()
            || matches!(
                low_artist.as_str(),
                "unknown" | "unknown artist" | "various" | "various artists" | "compilation"
            )
            || content_gate::is_internal_action_or_mode_tag(clean_artist)
            || content_gate::is_non_music_itunes_entry(title, "", "")
            || content_gate::sanitize_query(clean_artist, true).is_none()
        {
            return 0;
        }
        let topic = format!("{clean_artist} music");
        let slug = Self::slugify(&topic);
        if !slug.is_empty() && db.upsert_interest(&slug, &topic, "music", 0.16).is_ok() {
            self.state.curiosity_pressure =
                (self.state.curiosity_pressure + 0.04).clamp(0.0, 1.0);
            1
        } else {
            0
        }
    }

    pub(super) fn sync_day_window(&mut self, today_key: &str) {
        if self.state.forage_day.as_deref() != Some(today_key) {
            self.state.forage_day = Some(today_key.to_string());
            self.state.forages_today = 0;
        }
    }

    /// Accumulate internal curiosity pressure over quiet/idle time (0 tokens).
    pub fn step_pressure(
        &mut self,
        dt_sec: u64,
        mac_idle_sec: Option<f64>,
        now_local: DateTime<Local>,
    ) {
        let today = now_local.format("%Y-%m-%d").to_string();
        self.sync_day_window(&today);

        let dt_min = (dt_sec as f64) / 60.0;
        let idle = mac_idle_sec.unwrap_or(0.0);
        let rate_per_min = if idle >= 90.0 { 0.0085 } else { 0.0022 };
        self.state.curiosity_pressure =
            (self.state.curiosity_pressure + dt_min * rate_per_min).clamp(0.0, 1.0);
    }

    /// Organic curiosity gate: no rigid 2/day wall or 3-hour lockouts — runs whenever
    /// curiosity pressure + Insula boredom/curiosity_debt crosses threshold and Mac isn't mid-keystroke.
    pub fn should_autonomous_forage_with_insula(
        &self,
        mac_idle_sec: Option<f64>,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
        mock_hardware: bool,
        insula: Option<&InsulaSnapshot>,
    ) -> bool {
        if mock_hardware {
            return false;
        }
        let _ = now_local;
        let insula_boost = insula
            .map(|ins| {
                let b = (ins.boredom - 0.50).max(0.0) * 0.34;
                let d = (ins.curiosity_debt - 0.50).max(0.0) * 0.40;
                (b + d).clamp(0.0, 0.38)
            })
            .unwrap_or(0.0);
        if self.state.curiosity_pressure + insula_boost < 0.48 {
            return false;
        }
        // Only avoid competing with active keystrokes on the Mac
        if mac_idle_sec.unwrap_or(0.0) < 45.0 {
            return false;
        }
        let cooldown_mins = if insula.map(|i| i.boredom >= 0.78).unwrap_or(false) {
            10
        } else {
            18
        };
        if let Some(last) = self.state.last_forage_at {
            if (now_utc - last).num_minutes() < cooldown_mins {
                return false;
            }
        }
        true
    }

    pub(super) fn pick_next_interest(&self, db: &EpisodicDb, now_utc: DateTime<Utc>) -> Option<InterestRecord> {
        self.pick_next_interest_for_mode(db, now_utc, None)
    }

    pub(super) fn pick_next_interest_for_mode(
        &self,
        db: &EpisodicDb,
        now_utc: DateTime<Utc>,
        mode: Option<&str>,
    ) -> Option<InterestRecord> {
        let interests = db.list_interests(24).ok()?;
        let mode_norm = mode.map(|m| m.trim().to_ascii_lowercase());
        let mut best: Option<(f64, InterestRecord)> = None;
        for item in interests {
            // Never route non-music topics (e.g. art/food/tech) into an explicit `music_dig`
            // dive, which previously caused keyword-literalism iTunes hits on non-music nouns.
            if mode_norm.as_deref() == Some("music_dig") && item.category != "music" {
                continue;
            }
            if mode_norm.as_deref() == Some("visual_art")
                && item.category != "art"
                && item.category != "culture"
            {
                continue;
            }
            let is_direct_url = Self::extract_first_url(&item.topic).is_some();
            if !is_direct_url
                && content_gate::sanitize_query(&item.topic, item.category == "music").is_none()
            {
                continue;
            }
            let hours_since_explored = item
                .last_explored_at
                .map(|t| ((now_utc - t).num_minutes().max(0) as f64) / 60.0)
                .unwrap_or(72.0);
            // Avoid re-foraging the exact same topic within 12 hours unless it's the only one
            let recency_mult = if hours_since_explored < 12.0 {
                0.25
            } else if hours_since_explored < 36.0 {
                0.85
            } else {
                1.25
            };
            let score = item.salience * recency_mult;
            if best.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
                best = Some((score, item));
            }
        }
        best.map(|(_, i)| i)
    }


    pub fn snapshot(&self, db: &EpisodicDb, notebook_path: &Path, sandbox_dir: &Path) -> CuriositySnapshot {
        let today = Local::now().format("%Y-%m-%d").to_string();
        let forages_today = if self.state.forage_day.as_deref() == Some(today.as_str()) {
            self.state.forages_today
        } else {
            0
        };
        CuriositySnapshot {
            curiosity_pressure: (self.state.curiosity_pressure * 100.0).round() / 100.0,
            forages_today,
            daily_cap: DAILY_FORAGE_CAP,
            unshared_finds: db.count_unshared_experiences(),
            top_interests: db.list_interests(8).unwrap_or_default(),
            recent_experiences: db.list_agent_experiences(6).unwrap_or_default(),
            last_forage_topic: self.state.last_forage_topic.clone(),
            impulse_checks_total: self.state.impulse_checks_total,
            quiet_decisions_total: self.state.quiet_decisions_total,
            notebook_entries: Self::count_notebook_entries(notebook_path),
            last_impulse_outcome: self.state.last_impulse_outcome.clone(),
            sandbox_artifacts: list_sandbox_artifacts(sandbox_dir, 8),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_db(name: &str) -> (EpisodicDb, PathBuf) {
        let path = std::env::temp_dir().join(format!(
            "subcore_curiosity_{}_{}.db",
            name,
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let db = EpisodicDb::open(&path).unwrap();
        (db, path)
    }

    #[test]
    fn extracts_interest_seeds_and_accumulates_curiosity_pressure() {
        let (db, path) = temp_db("seeds");
        let mut engine = CuriosityEngine::new(None);
        let added = engine.absorb_chat_seeds(
            &db,
            "I've been really into brutalist architecture and ambient music lately",
            false,
        );
        assert!(added >= 2, "expected >=2 extracted seeds, got {added}");
        assert!(engine.state.curiosity_pressure > 0.35);

        let interests = db.list_interests(10).unwrap();
        assert!(interests
            .iter()
            .any(|i| i.topic.to_ascii_lowercase().contains("brutalist")));

        // Idle pressure accumulation reaches forage readiness
        for _ in 0..200 {
            engine.step_pressure(60, Some(300.0), Local::now());
        }
        assert!(engine.should_autonomous_forage_with_insula(Some(300.0), Local::now(), Utc::now(), false, None));
        // Never autonomously forages while user is actively typing on Mac
        assert!(!engine.should_autonomous_forage_with_insula(Some(10.0), Local::now(), Utc::now(), false, None));

        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn forage_once_stores_experience_and_matches_organically_in_chat() {
        let (db, path) = temp_db("forage");
        let nb_path = std::env::temp_dir().join(format!(
            "subcore_test_forage_nb_{}_{}.md",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let mut settings = Settings::for_test_ephemeral();
        settings.mock_hardware = true;
        settings.inner_notebook_path = nb_path.clone();

        let mut engine = CuriosityEngine::new(None);
        let exp = engine
            .forage_with_mode(&db, &settings, Some("bioluminescent deep sea"), None)
            .await
            .unwrap();
        assert!(exp.id.is_some());
        assert!(exp.shared_at.is_none());
        assert_eq!(db.count_unshared_experiences(), 1);
        assert!(engine.state.curiosity_pressure < 0.20);

        // Organic lexical match in a later related chat
        let matched = db
            .find_relevant_unshared_experience("thinking about bioluminescent creatures tonight")
            .unwrap();
        assert!(matched.is_some());
        assert_eq!(matched.unwrap().id, exp.id);

        // Marking shared removes it from unshared queue
        db.mark_experience_shared(exp.id.unwrap()).unwrap();
        assert_eq!(db.count_unshared_experiences(), 0);

        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(nb_path);
    }

    #[test]
    fn inner_notebook_prunes_and_impulse_parser_defaults_to_silence() {
        let nb_path = std::env::temp_dir().join(format!(
            "subcore_nb_{}.md",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        for i in 0..(MAX_NOTEBOOK_ENTRIES + 6) {
            CuriosityEngine::append_inner_thought(&nb_path, &format!("half-formed take #{i}"))
                .unwrap();
        }
        assert_eq!(CuriosityEngine::count_notebook_entries(&nb_path), MAX_NOTEBOOK_ENTRIES);
        let text = CuriosityEngine::read_inner_notebook(&nb_path);
        assert!(text.contains(&format!("half-formed take #{}", MAX_NOTEBOOK_ENTRIES + 5)));
        assert!(!text.contains("half-formed take #0"));

        // Quiet-default impulse parsing
        assert_eq!(
            CuriosityEngine::parse_impulse_response("SILENT", Some(42)),
            InnerImpulseOutcome::StayQuiet { private_note: None }
        );
        assert_eq!(
            CuriosityEngine::parse_impulse_response("NOTE: brutalist concrete ages better than glass", Some(42)),
            InnerImpulseOutcome::StayQuiet {
                private_note: Some("brutalist concrete ages better than glass".to_string())
            }
        );
        match CuriosityEngine::parse_impulse_response(
            "PING: random thought<next/>that 1945 stencil is kinda haunting",
            Some(42),
        ) {
            InnerImpulseOutcome::PingUser {
                bubbles,
                used_experience_id,
                ..
            } => {
                assert_eq!(bubbles.len(), 2);
                assert_eq!(used_experience_id, Some(42));
            }
            other => panic!("expected PingUser, got {other:?}"),
        }
        // Autonomous Studio trigger parsing (both STUDIO: and <studio_delegate>)
        match CuriosityEngine::parse_impulse_response(
            "STUDIO: Edition 002 | Build a halftone grain synthesizer and deploy to /workspace/site",
            None,
        ) {
            InnerImpulseOutcome::StartStudio { title, goal, .. } => {
                assert_eq!(title, "Edition 002");
                assert!(goal.contains("halftone"));
            }
            other => panic!("expected StartStudio, got {other:?}"),
        }
        match CuriosityEngine::parse_impulse_response(
            "<studio_delegate title=\"Night Polish\" goal=\"Screenshot desktop & mobile and fix spacing\">Inspecting live site</studio_delegate>",
            None,
        ) {
            InnerImpulseOutcome::StartStudio { title, goal, phase } => {
                assert_eq!(title, "Night Polish");
                assert!(goal.contains("Screenshot"));
                assert_eq!(phase, "Inspecting live site");
            }
            other => panic!("expected StartStudio from tag, got {other:?}"),
        }
        // Ambiguous output stays silent
        assert_eq!(
            CuriosityEngine::parse_impulse_response("hmm idk maybe later", None),
            InnerImpulseOutcome::StayQuiet { private_note: None }
        );

        let _ = std::fs::remove_file(nb_path);
    }

    #[test]
    fn music_seed_populates_music_interests() {
        let (db, path) = temp_db("music_seed");
        let mut engine = CuriosityEngine::new(None);
        let added = engine.absorb_music_seed(&db, "Boards of Canada", "Dayvan Cowboy", false);
        assert_eq!(added, 1);
        let interests = db.list_interests(10).unwrap();
        assert!(interests
            .iter()
            .any(|i| i.category == "music" && i.topic.contains("Boards of Canada")));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn inner_notebook_dedups_repeated_field_notes_and_hyphen_variants() {
        let path = std::env::temp_dir().join(format!(
            "subcore_nb_field_notes_dedup_{}.md",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        CuriosityEngine::append_inner_thought(
            &path,
            "[essay_critique] Field Notes on bioluminescent deep sea — First take on cold marine light.",
        )
        .unwrap();
        CuriosityEngine::append_inner_thought(
            &path,
            "[essay_critique] Field Notes on bioluminescent deep sea — Second different wording about abyssal glow.",
        )
        .unwrap();
        CuriosityEngine::append_inner_thought(
            &path,
            "[essay_critique] Field Notes on bioluminescent deep sea - Single hyphen separator variant.",
        )
        .unwrap();
        CuriosityEngine::append_inner_thought(
            &path,
            "[visual_art] Vladimir Lebedev — Clean modernist stencil rhythm.",
        )
        .unwrap();
        assert_eq!(CuriosityEngine::count_notebook_entries(&path), 2);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn compact_inner_notebook_scrubs_preexisting_duplicates() {
        let path = std::env::temp_dir().join(format!(
            "subcore_nb_compact_test_{}.md",
            std::process::id()
        ));
        let seed = "# Subcore Inner Notebook\n_Private takes_\n\n- [2026-12-14 05:51] [essay_critique] Field Notes on bioluminescent deep sea — First reflection.\n- [2026-12-14 06:06] [essay_critique] Field Notes on bioluminescent deep sea — Second reflection.\n- [2026-12-14 06:10] [visual_art] Charles Sheeler — Precisionist steel geometry.\n";
        std::fs::write(&path, seed).unwrap();
        assert_eq!(CuriosityEngine::compact_inner_notebook(&path).unwrap(), 1);
        assert_eq!(CuriosityEngine::count_notebook_entries(&path), 2);
        assert_eq!(CuriosityEngine::compact_inner_notebook(&path).unwrap(), 0);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn seed_extractor_and_interest_picker_reject_ambiguous_dev_task_queries() {
        assert!(CuriosityEngine::extract_seeds_from_text("Please focus on studio work right now").is_empty());
        assert!(CuriosityEngine::extract_seeds_from_text("Can you look into CreateTaskInput default today?").is_empty());
        assert!(CuriosityEngine::extract_seeds_from_text("Let us dig into unclip sidebar left nav").is_empty());
        assert!(CuriosityEngine::extract_seeds_from_text("Please prioritize draft PR #68 project").is_empty());
        assert!(CuriosityEngine::extract_seeds_from_text("Please focus on spin up studio").is_empty());

        let good = CuriosityEngine::extract_seeds_from_text("I'm curious about default mode network dynamics lately");
        assert!(
            good.iter().any(|(t, _, _)| t.contains("default mode network")),
            "expected valid phrase-context seed to survive, got {good:?}"
        );
        let stripped = CuriosityEngine::extract_seeds_from_text("Can you look into CreateTaskInput caching architecture");
        assert!(
            stripped.iter().any(|(t, _, _)| t == "caching architecture"),
            "expected stripped camelCase identifier not to leak into stored seed, got {stripped:?}"
        );

        let (db, path) = temp_db("picker_query_relevance");
        db.upsert_interest("studio-work", "studio work", "ideas", 0.99).unwrap();
        db.upsert_interest("revisit-comfort", "revisit_comfort", "ideas", 0.98).unwrap();
        db.upsert_interest("opt-screen", "<optimize base screen experience>", "ideas", 0.95).unwrap();
        db.upsert_interest("createtaskinput-default", "CreateTaskInput default", "ideas", 0.98).unwrap();
        db.upsert_interest("spin-up-studio", "spin up studio", "ideas", 0.97).unwrap();
        db.upsert_interest("unclip-sidebar-left-nav", "unclip sidebar left nav", "ideas", 0.96).unwrap();
        db.upsert_interest("reservoir-computing", "reservoir computing echo state networks", "science", 0.55).unwrap();

        let engine = CuriosityEngine::new(None);
        let picked = engine.pick_next_interest(&db, Utc::now()).unwrap();
        assert_eq!(picked.slug, "reservoir-computing");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn inner_notebook_rejects_nav_chrome_and_mismatch_forage_entries() {
        let path = std::env::temp_dir().join(format!(
            "subcore_nb_scrape_guard_{}.md",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);

        CuriosityEngine::append_inner_thought(
            &path,
            "[essay_critique] Show HN: Trivial script to spin up a Debian VM — The scraped page only contains GitHub Gist navigation chrome and a header, with none of the actual script or documentation text.",
        )
        .unwrap();
        CuriosityEngine::append_inner_thought(
            &path,
            "[essay_critique] Outlook now ignores Windows Default Browser — The scraped text only captured the Microsoft Support site's top navigation menu, with none of the actual article body.",
        )
        .unwrap();
        CuriosityEngine::append_inner_thought(
            &path,
            "[essay_critique] Three-Step Nav — This is a keyword mismatch on \"nav\"—it's an embodied AI paper rather than UI sidebars.",
        )
        .unwrap();
        CuriosityEngine::append_inner_thought(
            &path,
            "Skip to content Search Gists Sign in Sign up You signed in with another tab or window. Reload to refresh your session. Dismiss alert.",
        )
        .unwrap();
        assert_eq!(CuriosityEngine::count_notebook_entries(&path), 0);

        // Real critique and genuine personal notes MUST still be accepted
        CuriosityEngine::append_inner_thought(
            &path,
            "[essay_critique] Why I Quit Google — Promotion committees grade written promo packets rather than letting direct managers promote.",
        )
        .unwrap();
        CuriosityEngine::append_inner_thought(
            &path,
            "Brutalist concrete holds quiet winter light better than curtain-wall glass.",
        )
        .unwrap();
        assert_eq!(CuriosityEngine::count_notebook_entries(&path), 2);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn forage_with_mode_rejects_ambiguous_forced_topic_without_polluting_interests() {
        let (db, path) = temp_db("forage_reject_ambiguous");
        let mut settings = Settings::for_test_ephemeral();
        settings.mock_hardware = false;
        let mut engine = CuriosityEngine::new(None);

        let err = engine
            .forage_with_mode(&db, &settings, Some("CreateTaskInput default"), None)
            .await
            .unwrap_err();
        assert!(err.contains("Rejected ambiguous"), "unexpected error: {err}");
        assert!(
            db.list_interests(10)
                .unwrap()
                .iter()
                .all(|i| i.slug != "createtaskinput-default"),
            "ambiguous forced_topic must not pollute interests table"
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn pick_next_interest_for_mode_filters_music_dig_to_music_interests() {
        let (db, path) = temp_db("pick_mode_music");
        let engine = CuriosityEngine::new(None);
        db.upsert_interest("gian-lorenzo-bernini", "Gian Lorenzo Bernini", "art", 0.95).unwrap();
        db.upsert_interest("philly-cheesesteak", "Philly cheesesteak", "culture", 0.90).unwrap();
        assert!(engine.pick_next_interest_for_mode(&db, Utc::now(), Some("music_dig")).is_none());

        db.upsert_interest("tape-loops", "tape loops", "music", 0.35).unwrap();
        let picked = engine
            .pick_next_interest_for_mode(&db, Utc::now(), Some("music_dig"))
            .expect("should pick music interest for music_dig");
        assert_eq!(picked.category, "music");
        assert_eq!(picked.topic, "tape loops");

        let picked_art = engine
            .pick_next_interest_for_mode(&db, Utc::now(), Some("visual_art"))
            .expect("should pick art interest for visual_art");
        assert_eq!(picked_art.topic, "Gian Lorenzo Bernini");
        let _ = std::fs::remove_file(path);
    }
}
