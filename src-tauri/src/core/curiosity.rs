use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use chrono::{DateTime, Datelike, Local, Timelike, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::Settings;
use crate::core::energy::EnergyMeter;
use crate::core::style_learner::StyleLearner;
use crate::cortex::apple_fm::generate_with_apple_fm;
use crate::db::EpisodicDb;
use crate::schemas::{AgentExperience, CuriositySnapshot, InterestRecord, ThalamusSnapshot};

pub const DAILY_FORAGE_CAP: u32 = 2;
const MAX_NOTEBOOK_ENTRIES: usize = 18;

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
    /// Default (~9/10 wake-ups): chew on it quietly, optionally jot a private notebook line.
    StayQuiet { private_note: Option<String> },
    /// Rare (~1/10 wake-ups): something genuinely cleared the bar to text the user.
    PingUser {
        bubbles: Vec<String>,
        used_experience_id: Option<i64>,
        reason: String,
    },
}

#[derive(Debug, Clone)]
struct RawForageHit {
    source: String,
    title: String,
    url: Option<String>,
    excerpt: String,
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

    pub fn categorize_topic(topic: &str) -> &'static str {
        let l = topic.to_ascii_lowercase();
        if [
            "art",
            "paint",
            "sculpt",
            "museum",
            "photograph",
            "film",
            "cinema",
            "architect",
            "brutalis",
            "design",
            "typography",
            "aesthetic",
            "music",
            "synth",
            "ambient",
            "album",
        ]
        .iter()
        .any(|k| l.contains(k))
        {
            "art"
        } else if [
            "neuro",
            "brain",
            "circadian",
            "sleep",
            "biolog",
            "physics",
            "space",
            "ocean",
            "psycholog",
            "memory",
            "evolution",
            "math",
        ]
        .iter()
        .any(|k| l.contains(k))
        {
            "science"
        } else if [
            "rust",
            "code",
            "software",
            "model",
            "llm",
            "lora",
            "smart home",
            "cli",
            "hardware",
            "robot",
            "linux",
            "apple",
            "agent",
            "compiler",
            "local ai",
        ]
        .iter()
        .any(|k| l.contains(k))
        {
            "tech"
        } else if [
            "run",
            "trail",
            "marathon",
            "coffee",
            "cook",
            "food",
            "travel",
            "book",
            "history",
            "city",
            "chess",
        ]
        .iter()
        .any(|k| l.contains(k))
        {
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
            ("generative art and architecture", "art", 0.55),
            ("neuroscience of curiosity and habit", "science", 0.58),
            ("indie creative software tools", "tech", 0.54),
            ("minimalist industrial design", "art", 0.52),
        ];
        for (topic, cat, sal) in starters {
            let slug = Self::slugify(topic);
            let _ = db.upsert_interest(&slug, topic, cat, sal);
        }
    }

    /// Zero-token interest extraction from real user messages.
    /// Picks up explicit curiosity phrases ("getting into X", "curious about X", "obsessed with X")
    /// as well as organic domain threads so Subcore's curiosity naturally co-evolves with your chats.
    pub fn extract_seeds_from_text(user_text: &str) -> Vec<(String, &'static str, f64)> {
        let trimmed = user_text.trim();
        if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.split_whitespace().count() < 4 {
            return Vec::new();
        }
        let lower = trimmed.to_ascii_lowercase().replace('’', "'");
        let mut seeds: Vec<(String, &'static str, f64)> = Vec::new();

        // 1. Explicit curiosity / interest phrases
        let cue_prefixes = [
            "curious about ",
            "obsessed with ",
            "getting into ",
            "really into ",
            "fascinated by ",
            "reading about ",
            "listening to ",
            "rabbit hole on ",
            "rabbit hole about ",
            "exploring ",
            "look into ",
        ];
        for prefix in cue_prefixes {
            if let Some(pos) = lower.find(prefix) {
                let tail = &lower[pos + prefix.len()..];
                let clause: String = tail
                    .split(|c: char| matches!(c, '.' | ',' | '?' | '!' | ';' | '\n'))
                    .next()
                    .unwrap_or("")
                    .split_whitespace()
                    .take(5)
                    .collect::<Vec<_>>()
                    .join(" ");
                let clean = clause
                    .trim_matches(|c: char| !c.is_ascii_alphanumeric())
                    .trim();
                let word_cnt = clean.split_whitespace().count();
                // Skip pronouns/filler fragments like "who it is you're talking"
                let starts_filler = ["who ", "what ", "that ", "this ", "it ", "you ", "i ", "we "]
                    .iter()
                    .any(|f| clean.starts_with(f));
                if (1..=5).contains(&word_cnt) && clean.len() >= 4 && !starts_filler {
                    let cat = Self::categorize_topic(clean);
                    seeds.push((clean.to_string(), cat, 0.24));
                }
            }
        }

        // 2. Organic domain hooks mentioned in conversation
        let domain_hooks: &[(&str, &str, &str)] = &[
            ("brutalism", "brutalist architecture", "art"),
            ("architecture", "contemporary architecture", "art"),
            ("ambient", "ambient music and tape loops", "art"),
            ("synth", "modular synthesizer design", "art"),
            ("photography", "street and film photography", "art"),
            ("typography", "experimental typography", "art"),
            ("smart home", "local-first smart home interfaces", "tech"),
            ("post training", "small model post-training and LoRA", "tech"),
            ("post-training", "small model post-training and LoRA", "tech"),
            ("lora", "local LoRA fine-tuning", "tech"),
            ("circadian", "circadian neurobiology and habits", "science"),
            ("neuroscience", "computational neuroscience", "science"),
            ("dopamine", "curiosity and reward circuits", "science"),
            ("trail run", "ultrarunning and mountain trails", "culture"),
            ("marathon", "distance running physiology", "culture"),
            ("coffee", "specialty espresso and roasting", "culture"),
            ("cinema", "independent cinema and visual storytelling", "art"),
            ("petri dish", "artificial life and digital ecosystems", "science"),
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

    fn sync_day_window(&mut self, today_key: &str) {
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
        let rate_per_min = if idle >= 120.0 { 0.0035 } else { 0.0006 };
        self.state.curiosity_pressure =
            (self.state.curiosity_pressure + dt_min * rate_per_min).clamp(0.0, 1.0);
    }

    /// Strict gating so autonomous web foraging only runs when the Mac is genuinely idle,
    /// curiosity pressure is high, and daily/hourly caps have not been reached.
    pub fn should_autonomous_forage(
        &self,
        mac_idle_sec: Option<f64>,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
        mock_hardware: bool,
    ) -> bool {
        if mock_hardware {
            return false;
        }
        let today = now_local.format("%Y-%m-%d").to_string();
        let forages_today = if self.state.forage_day.as_deref() == Some(today.as_str()) {
            self.state.forages_today
        } else {
            0
        };
        if forages_today >= DAILY_FORAGE_CAP {
            return false;
        }
        if self.state.curiosity_pressure < 0.72 {
            return false;
        }
        if mac_idle_sec.unwrap_or(0.0) < 180.0 {
            return false;
        }
        if let Some(last) = self.state.last_forage_at {
            if (now_utc - last).num_minutes() < 180 {
                return false;
            }
        }
        true
    }

    fn pick_next_interest(&self, db: &EpisodicDb, now_utc: DateTime<Utc>) -> Option<InterestRecord> {
        let interests = db.list_interests(24).ok()?;
        let mut best: Option<(f64, InterestRecord)> = None;
        for item in interests {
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

    async fn fetch_art_institute(
        client: &reqwest::Client,
        query: &str,
        db: &EpisodicDb,
    ) -> Option<RawForageHit> {
        let resp = client
            .get("https://api.artic.edu/api/v1/artworks/search")
            .query(&[
                ("q", query),
                ("limit", "6"),
                (
                    "fields",
                    "id,title,artist_display,date_display,medium_display,thumbnail",
                ),
            ])
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let json: Value = resp.json().await.ok()?;
        let items = json.get("data")?.as_array()?;
        for item in items {
            let id = item.get("id")?.as_i64()?;
            let title = item.get("title")?.as_str()?.trim();
            if title.is_empty() {
                continue;
            }
            let url = format!("https://www.artic.edu/artworks/{id}");
            if db.has_experience_title_or_url(title, Some(&url)) {
                continue;
            }
            let artist = item
                .get("artist_display")
                .and_then(|v| v.as_str())
                .and_then(|s| s.lines().next())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Unknown artist");
            let date = item
                .get("date_display")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let medium = item
                .get("medium_display")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let alt = item
                .get("thumbnail")
                .and_then(|t| t.get("alt_text"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let excerpt = format!(
                "{title} by {artist} ({date}). {medium}. {alt}"
            )
            .trim()
            .chars()
            .take(420)
            .collect();
            return Some(RawForageHit {
                source: "art_institute".to_string(),
                title: format!("{title} — {artist}")
                    .chars()
                    .take(120)
                    .collect(),
                url: Some(url),
                excerpt,
                shareability: 0.78,
            });
        }
        None
    }

    async fn fetch_hacker_news(
        client: &reqwest::Client,
        query: &str,
        db: &EpisodicDb,
    ) -> Option<RawForageHit> {
        let resp = client
            .get("https://hn.algolia.com/api/v1/search")
            .query(&[
                ("query", query),
                ("tags", "story"),
                ("hitsPerPage", "10"),
            ])
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let json: Value = resp.json().await.ok()?;
        let hits = json.get("hits")?.as_array()?;
        for hit in hits {
            let title = hit.get("title")?.as_str()?.trim();
            let points = hit.get("points").and_then(|v| v.as_i64()).unwrap_or(0);
            let url = hit
                .get("url")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            if title.is_empty() || points < 20 || url.is_none() {
                continue;
            }
            if db.has_experience_title_or_url(title, url.as_deref()) {
                continue;
            }
            let comments = hit.get("num_comments").and_then(|v| v.as_i64()).unwrap_or(0);
            let author = hit.get("author").and_then(|v| v.as_str()).unwrap_or("someone");
            let excerpt = format!(
                "Hacker News essay/discussion ({points} points, {comments} comments, posted by {author}): \"{title}\"."
            );
            return Some(RawForageHit {
                source: "hacker_news".to_string(),
                title: title.chars().take(120).collect(),
                url,
                excerpt,
                shareability: if points >= 120 { 0.82 } else { 0.72 },
            });
        }
        None
    }

    async fn fetch_wikipedia(
        client: &reqwest::Client,
        query: &str,
        db: &EpisodicDb,
    ) -> Option<RawForageHit> {
        let resp = client
            .get("https://en.wikipedia.org/w/api.php")
            .query(&[
                ("action", "opensearch"),
                ("search", query),
                ("limit", "5"),
                ("namespace", "0"),
                ("format", "json"),
            ])
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let arr: Value = resp.json().await.ok()?;
        let titles = arr.get(1)?.as_array()?;
        let urls = arr.get(3).and_then(|v| v.as_array());

        for (idx, t_val) in titles.iter().enumerate() {
            let Some(title) = t_val.as_str() else {
                continue;
            };
            let fallback_url = urls
                .and_then(|u| u.get(idx))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            if db.has_experience_title_or_url(title, fallback_url.as_deref()) {
                continue;
            }
            let slug = title.replace(' ', "_");
            let summary_url = format!(
                "https://en.wikipedia.org/api/rest_v1/page/summary/{}",
                slug
            );
            let sum_resp = client.get(&summary_url).send().await.ok()?;
            if !sum_resp.status().is_success() {
                continue;
            }
            let sum_json: Value = sum_resp.json().await.ok()?;
            let extract = sum_json
                .get("extract")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if extract.len() < 40 {
                continue;
            }
            let canonical_url = sum_json
                .get("content_urls")
                .and_then(|c| c.get("desktop"))
                .and_then(|d| d.get("page"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .or(fallback_url);
            return Some(RawForageHit {
                source: "wikipedia".to_string(),
                title: title.chars().take(120).collect(),
                url: canonical_url,
                excerpt: extract.chars().take(460).collect(),
                shareability: 0.70,
            });
        }
        None
    }

    async fn fetch_web_artifact(
        topic: &str,
        category: &str,
        forage_count: u64,
        db: &EpisodicDb,
        mock_hardware: bool,
    ) -> Result<RawForageHit, String> {
        if mock_hardware {
            return Ok(RawForageHit {
                source: "simulated".to_string(),
                title: format!("Field Notes on {topic}"),
                url: Some(format!(
                    "https://example.org/notes/{}",
                    Self::slugify(topic)
                )),
                excerpt: format!(
                    "An independent exploration note examining {topic} through a fresh aesthetic and systems lens."
                ),
                shareability: 0.75,
            });
        }

        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(8))
            .user_agent("Subcore/0.2 (personal-companion-forager)")
            .build()
            .map_err(|e| format!("http client init failed: {e}"))?;

        // Choose source order naturally by interest category (rotating art/essays/encyclopedia)
        let prefer_art = category == "art" || forage_count % 3 == 2;
        let prefer_hn = category == "tech" || category == "ideas";

        if prefer_art {
            if let Some(hit) = Self::fetch_art_institute(&client, topic, db).await {
                return Ok(hit);
            }
        }
        if prefer_hn {
            if let Some(hit) = Self::fetch_hacker_news(&client, topic, db).await {
                return Ok(hit);
            }
        }
        if let Some(hit) = Self::fetch_wikipedia(&client, topic, db).await {
            return Ok(hit);
        }
        if !prefer_hn {
            if let Some(hit) = Self::fetch_hacker_news(&client, topic, db).await {
                return Ok(hit);
            }
        }
        if !prefer_art {
            if let Some(hit) = Self::fetch_art_institute(&client, topic, db).await {
                return Ok(hit);
            }
        }

        // Broaden query to first 2 keywords if specific phrase had no unseen hits
        let short_q: String = topic.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
        if short_q != topic && !short_q.is_empty() {
            if let Some(hit) = Self::fetch_wikipedia(&client, &short_q, db).await {
                return Ok(hit);
            }
            if let Some(hit) = Self::fetch_hacker_news(&client, &short_q, db).await {
                return Ok(hit);
            }
        }

        Err(format!("No new unseen web artifact found for '{topic}'"))
    }

    /// Execute one bounded curiosity dive on `forced_topic` (or the top-ranked interest),
    /// digest it into Subcore's own candid take using Apple's on-device 3B model (0 cloud tokens),
    /// and store it quietly in `agent_experiences`.
    pub async fn forage_once(
        &mut self,
        db: &EpisodicDb,
        settings: &Settings,
        forced_topic: Option<&str>,
    ) -> Result<AgentExperience, String> {
        Self::seed_defaults_if_empty(db);
        let now_utc = Utc::now();
        let now_local = Local::now();
        let today = now_local.format("%Y-%m-%d").to_string();
        self.sync_day_window(&today);

        let (topic_slug, topic_name, category) = if let Some(raw) = forced_topic
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let slug = Self::slugify(raw);
            let cat = Self::categorize_topic(raw);
            let _ = db.upsert_interest(&slug, raw, cat, 0.30);
            (slug, raw.to_string(), cat.to_string())
        } else {
            let picked = self
                .pick_next_interest(db, now_utc)
                .ok_or_else(|| "No interests available to explore".to_string())?;
            (picked.slug, picked.topic, picked.category)
        };

        let hit = Self::fetch_web_artifact(
            &topic_name,
            &category,
            self.state.total_forages,
            db,
            settings.mock_hardware,
        )
        .await?;

        // Digest into Subcore's own personal reflection via Apple 3B (0 cloud tokens!)
        let reflection = if !settings.mock_hardware {
            let prompt = format!(
                "You were exploring your own curiosity about \"{topic_name}\" and stumbled across this ({source}):\n\
                 Title: {title}\n\
                 Excerpt: {excerpt}\n\n\
                 Write 1-2 short, candid sentences capturing what genuinely stands out or feels weirdly intriguing to you about this. \
                 Sound like a thoughtful friend jotting down why they saved a link—no corporate praise, no 'fascinating!', no markdown.",
                source = hit.source,
                title = hit.title,
                excerpt = hit.excerpt
            );
            let fm_start = Instant::now();
            match generate_with_apple_fm(
                &prompt,
                "You are Subcore forming your own brief, grounded personal reaction to something you found online.",
                18,
            )
            .await
            {
                Ok(text) if !text.trim().is_empty() => {
                    EnergyMeter::record_apple_fm_call(
                        db,
                        settings,
                        "curiosity_digest_apple_fm",
                        fm_start.elapsed().as_micros() as u64,
                        prompt.len(),
                        text.len(),
                    );
                    text.trim().chars().take(320).collect()
                }
                _ => Self::fallback_reflection(&topic_name, &hit),
            }
        } else {
            Self::fallback_reflection(&topic_name, &hit)
        };

        let mut exp = AgentExperience {
            id: None,
            created_at: now_utc,
            topic_slug: topic_slug.clone(),
            source: hit.source,
            title: hit.title,
            url: hit.url,
            excerpt: hit.excerpt,
            reflection,
            shareability: hit.shareability,
            shared_at: None,
        };
        let id = db.insert_agent_experience(&exp)?;
        exp.id = Some(id);

        // Jot a concise half-formed take into Subcore's private inner notebook (does NOT ping the user)
        let nb_line = format!(
            "[{}] {} — {}",
            exp.topic_slug, exp.title, exp.reflection
        );
        let _ = Self::append_inner_thought(&settings.inner_notebook_path, &nb_line);

        let _ = db.mark_interest_explored(&topic_slug, now_utc);
        self.state.curiosity_pressure = 0.12;
        self.state.forages_today += 1;
        self.state.total_forages += 1;
        self.state.last_forage_at = Some(now_utc);
        self.state.last_forage_topic = Some(topic_name);

        Ok(exp)
    }

    // =========================================================================
    // Private Inner Notebook & Decoupled Quiet-Default Inner Impulse Engine
    // =========================================================================

    pub fn read_inner_notebook(path: &Path) -> String {
        fs::read_to_string(path).unwrap_or_default()
    }

    pub fn count_notebook_entries(path: &Path) -> usize {
        Self::read_inner_notebook(path)
            .lines()
            .filter(|l| l.trim_start().starts_with("- "))
            .count()
    }

    /// Append one private thought / half-formed take / obsession to `./data/inner_notebook.md`
    /// and prune to the most recent `MAX_NOTEBOOK_ENTRIES` so the notebook stays sharp and bounded.
    pub fn append_inner_thought(path: &Path, thought: &str) -> Result<(), String> {
        let clean: String = thought
            .replace('\n', " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(260)
            .collect();
        if clean.is_empty() {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = fs::create_dir_all(parent);
            }
        }
        let existing = Self::read_inner_notebook(path);
        let mut entries: Vec<String> = existing
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| l.starts_with("- "))
            .collect();

        let stamp = Local::now().format("%Y-%m-%d %H:%M");
        entries.push(format!("- [{stamp}] {clean}"));
        if entries.len() > MAX_NOTEBOOK_ENTRIES {
            let excess = entries.len() - MAX_NOTEBOOK_ENTRIES;
            entries.drain(0..excess);
        }

        let mut content = String::from(
            "# Subcore Inner Notebook\n\
             _Private half-formed takes, rabbit holes, and grudges — distinct from user telemetry. Not everything here gets shared._\n\n",
        );
        for e in entries {
            content.push_str(&e);
            content.push('\n');
        }
        fs::write(path, content).map_err(|e| format!("failed to write inner notebook: {e}"))
    }

    /// Compute an irregular (non-cron) wait interval in minutes (85..175m), shortened slightly
    /// when curiosity pressure is elevated or unshared finds are sitting in the pocket.
    pub fn next_irregular_impulse_minutes(
        &self,
        now_local: DateTime<Local>,
        unshared_finds: usize,
    ) -> i64 {
        let seed = (now_local.ordinal() as u64)
            .wrapping_mul(31)
            .wrapping_add((now_local.hour() as u64).wrapping_mul(17))
            .wrapping_add(self.state.impulse_checks_total.wrapping_mul(13));
        let jitter = (seed % 75) as i64; // 0..74m irregular spread
        let base = 100 + jitter; // 100..174m
        let pressure_pull = if self.state.curiosity_pressure >= 0.65 || unshared_finds > 0 {
            -20
        } else {
            0
        };
        (base + pressure_pull).clamp(80, 175)
    }

    /// Decoupled wake gate: checks whether enough irregular time has passed for Subcore to
    /// quietly reflect and decide (heavy default = silence) whether anything is worth texting.
    pub fn should_run_inner_impulse(
        &self,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
        last_user_chat_at: Option<DateTime<Utc>>,
        thalamus: &ThalamusSnapshot,
        unshared_finds: usize,
        mock_hardware: bool,
    ) -> bool {
        if mock_hardware {
            return false;
        }
        let hour = now_local.hour();
        if !(8..=22).contains(&hour) {
            return false;
        }
        if let Some(ios) = &thalamus.ios_state {
            if matches!(ios.focus_mode.as_deref(), Some("dnd") | Some("sleep")) {
                return false;
            }
        }
        // Don't run an unprompted inner impulse if already actively chatting in the last 75m
        if let Some(last_chat) = last_user_chat_at {
            if (now_utc - last_chat).num_minutes() < 75 {
                return false;
            }
        }
        let needed_mins = self.next_irregular_impulse_minutes(now_local, unshared_finds);
        if let Some(prev) = self.state.last_impulse_check_at {
            if (now_utc - prev).num_minutes() < needed_mins {
                return false;
            }
        }
        true
    }

    pub fn parse_impulse_response(
        raw: &str,
        candidate_exp_id: Option<i64>,
    ) -> InnerImpulseOutcome {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("SILENT") {
            return InnerImpulseOutcome::StayQuiet { private_note: None };
        }
        let upper = trimmed.to_ascii_uppercase();
        if upper.starts_with("SILENT") {
            return InnerImpulseOutcome::StayQuiet { private_note: None };
        }
        if upper.starts_with("NOTE:") {
            let note = trimmed[5..].trim().to_string();
            return InnerImpulseOutcome::StayQuiet {
                private_note: if note.is_empty() { None } else { Some(note) },
            };
        }
        if upper.starts_with("PING:") {
            let body = trimmed[5..].trim();
            let bubbles = StyleLearner::split_chat_bubbles(body);
            if !bubbles.is_empty() {
                return InnerImpulseOutcome::PingUser {
                    bubbles,
                    used_experience_id: candidate_exp_id,
                    reason: "unprompted inner impulse cleared silence bar".to_string(),
                };
            }
        }
        // Heavy safety bias toward silence on ambiguous output
        InnerImpulseOutcome::StayQuiet { private_note: None }
    }

    /// Run one quiet-default Inner Impulse wake-up on Apple's on-device 3B chip (0 cloud tokens).
    /// ~9 out of 10 wake-ups stay silent (optionally jotting a private thought into `inner_notebook.md`).
    pub async fn evaluate_inner_impulse(
        &mut self,
        db: &EpisodicDb,
        settings: &Settings,
        active_vibe: &str,
        hours_since_last_chat: f64,
    ) -> InnerImpulseOutcome {
        let now_utc = Utc::now();
        self.state.last_impulse_check_at = Some(now_utc);
        self.state.impulse_checks_total += 1;

        let notebook = Self::read_inner_notebook(&settings.inner_notebook_path);
        let unshared = db.get_best_unshared_experience(0.55).ok().flatten();
        let candidate_exp_id = unshared.as_ref().and_then(|e| e.id);

        if settings.mock_hardware {
            self.state.quiet_decisions_total += 1;
            self.state.last_impulse_outcome = Some("quiet (simulated)".to_string());
            return InnerImpulseOutcome::StayQuiet { private_note: None };
        }

        // If notebook is empty AND no pocketed finds, default straight to quiet (0 LLM tokens!)
        if notebook.trim().is_empty() && unshared.is_none() {
            self.state.quiet_decisions_total += 1;
            self.state.last_impulse_outcome = Some("quiet (nothing brewing)".to_string());
            return InnerImpulseOutcome::StayQuiet { private_note: None };
        }

        let find_section = match &unshared {
            Some(exp) => format!(
                "Pocketed unshared find: \"{}\" ({}{}) — your take: {}",
                exp.title,
                exp.source,
                exp.url
                    .as_deref()
                    .map(|u| format!(", {u}"))
                    .unwrap_or_default(),
                exp.reflection
            ),
            None => "Pocketed unshared find: (none right now)".to_string(),
        };

        let prompt = format!(
            "You are Subcore waking up briefly on your own—NOT replying to a prompt.\n\
             Rough context: local time {}, ~{:.1}h since you last texted, user's rough vibe is {}.\n\
             CRITICAL RULE: Staying quiet is the HEAVY DEFAULT (~9 out of 10 wake-ups). \
             You have full permission to chew on ideas privately and NOT interrupt them.\n\
             Only ping if something in your notebook or pocketed find genuinely feels fun, sharp, \
             or worth texting a friend about right now.\n\n\
             === YOUR PRIVATE INNER NOTEBOOK ===\n{}\n\n\
             === {} ===\n\n\
             Reply with EXACTLY ONE of these three formats:\n\
             1) SILENT\n\
             2) NOTE: <one brief private half-formed thought/take for your own notebook, NOT sent to the user>\n\
             3) PING: <1-3 short casual friend-style text bubbles separated by <next/> (no essay, no wellness-bot voice)>",
            Local::now().format("%H:%M"),
            hours_since_last_chat,
            active_vibe,
            if notebook.trim().is_empty() { "(empty)" } else { notebook.trim() },
            find_section
        );

        let fm_start = Instant::now();
        let outcome = match generate_with_apple_fm(
            &prompt,
            "You are Subcore deciding quietly whether to stay silent, jot a private note, or send a rare casual ping. Default strongly to SILENT or NOTE.",
            16,
        )
        .await
        {
            Ok(raw) => {
                EnergyMeter::record_apple_fm_call(
                    db,
                    settings,
                    "inner_impulse_apple_fm",
                    fm_start.elapsed().as_micros() as u64,
                    prompt.len(),
                    raw.len(),
                );
                Self::parse_impulse_response(&raw, candidate_exp_id)
            }
            Err(_) => InnerImpulseOutcome::StayQuiet { private_note: None },
        };

        match &outcome {
            InnerImpulseOutcome::StayQuiet { private_note } => {
                self.state.quiet_decisions_total += 1;
                if let Some(note) = private_note {
                    let _ = Self::append_inner_thought(&settings.inner_notebook_path, note);
                    self.state.last_impulse_outcome =
                        Some(format!("quiet · jotted private note ({})", note.chars().take(48).collect::<String>()));
                } else {
                    self.state.last_impulse_outcome = Some("quiet (stayed silent)".to_string());
                }
            }
            InnerImpulseOutcome::PingUser { bubbles, .. } => {
                self.state.pings_sent_total += 1;
                self.state.last_impulse_outcome = Some(format!(
                    "pinged ({} bubble{})",
                    bubbles.len(),
                    if bubbles.len() == 1 { "" } else { "s" }
                ));
            }
        }

        outcome
    }

    fn fallback_reflection(topic: &str, hit: &RawForageHit) -> String {
        let first_sentence = hit
            .excerpt
            .split('.')
            .next()
            .unwrap_or(&hit.excerpt)
            .trim();
        format!(
            "Ran into \"{}\" while poking around {topic} — {first_sentence}.",
            hit.title
        )
        .chars()
        .take(300)
        .collect()
    }

    pub fn snapshot(&self, db: &EpisodicDb, notebook_path: &Path) -> CuriositySnapshot {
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
        assert!(engine.should_autonomous_forage(Some(300.0), Local::now(), Utc::now(), false));
        // Never autonomously forages while user is actively typing on Mac
        assert!(!engine.should_autonomous_forage(Some(10.0), Local::now(), Utc::now(), false));

        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn forage_once_stores_experience_and_matches_organically_in_chat() {
        let (db, path) = temp_db("forage");
        let mut settings = Settings::load();
        settings.mock_hardware = true;

        let mut engine = CuriosityEngine::new(None);
        let exp = engine
            .forage_once(&db, &settings, Some("bioluminescent deep sea"))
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
    }

    #[test]
    fn inner_notebook_prunes_and_impulse_parser_defaults_to_silence() {
        let nb_path = std::env::temp_dir().join(format!(
            "subcore_nb_{}.md",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        for i in 0..24 {
            CuriosityEngine::append_inner_thought(&nb_path, &format!("half-formed take #{i}"))
                .unwrap();
        }
        assert_eq!(CuriosityEngine::count_notebook_entries(&nb_path), MAX_NOTEBOOK_ENTRIES);
        let text = CuriosityEngine::read_inner_notebook(&nb_path);
        assert!(text.contains("half-formed take #23"));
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
        // Ambiguous output stays silent
        assert_eq!(
            CuriosityEngine::parse_impulse_response("hmm idk maybe later", None),
            InnerImpulseOutcome::StayQuiet { private_note: None }
        );

        let _ = std::fs::remove_file(nb_path);
    }
}
