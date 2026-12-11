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
/// Generous anti-infinite-loop safety net for multi-hop rabbit holes (not a rigid 2-hop cap).
const MAX_RABBIT_HOLE_HOPS: usize = 12;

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
    /// or build in the sandbox — works anytime, especially overnight while Cameron sleeps.
    StartStudio {
        title: String,
        goal: String,
        phase: String,
    },
}

#[derive(Debug, Clone)]
struct RawForageHit {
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

    pub fn categorize_topic(topic: &str) -> &'static str {
        let l = topic.to_ascii_lowercase();
        if [
            "music",
            "song",
            "album",
            "track",
            "playlist",
            "vinyl",
            "record",
            "synth",
            "ambient",
            "jazz",
            "techno",
            "shoegaze",
            "indie",
            "bandcamp",
            "electronic",
            "soundtrack",
            "composer",
            "guitar",
            "hip hop",
            "dub",
            "krautrock",
            "post-punk",
            "tape loop",
        ]
        .iter()
        .any(|k| l.contains(k))
        {
            "music"
        } else if [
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
            "printmaking",
            "etching",
            "charcoal",
            "lithograph",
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

    /// Seed Mote's Interest Graph directly from Apple Music track changes so listening
    /// sessions organically spark music rabbit holes and playlist curation.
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
        let clean_title = title.trim();
        if clean_artist.is_empty() && clean_title.is_empty() {
            return 0;
        }
        let mut added = 0usize;
        if !clean_artist.is_empty() && !clean_artist.eq_ignore_ascii_case("unknown") {
            let topic = format!("{clean_artist} music");
            let slug = Self::slugify(&topic);
            if !slug.is_empty() && db.upsert_interest(&slug, &topic, "music", 0.24).is_ok() {
                added += 1;
            }
        }
        if !clean_artist.is_empty() && !clean_title.is_empty() {
            let pair = format!("{clean_artist} {clean_title}");
            let slug = Self::slugify(&pair);
            if !slug.is_empty() && db.upsert_interest(&slug, &pair, "music", 0.14).is_ok() {
                added += 1;
            }
        }
        if added > 0 {
            self.state.curiosity_pressure =
                (self.state.curiosity_pressure + 0.06).clamp(0.0, 1.0);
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
        let rate_per_min = if idle >= 90.0 { 0.0085 } else { 0.0022 };
        self.state.curiosity_pressure =
            (self.state.curiosity_pressure + dt_min * rate_per_min).clamp(0.0, 1.0);
    }

    /// Organic curiosity gate: no rigid 2/day wall or 3-hour lockouts — runs whenever
    /// curiosity pressure + Insula boredom/curiosity_debt crosses threshold and Mac isn't mid-keystroke.
    pub fn should_autonomous_forage(
        &self,
        mac_idle_sec: Option<f64>,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
        mock_hardware: bool,
    ) -> bool {
        self.should_autonomous_forage_with_insula(mac_idle_sec, now_local, now_utc, mock_hardware, None)
    }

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
        gallery_dir: &Path,
    ) -> Option<RawForageHit> {
        let resp = client
            .get("https://api.artic.edu/api/v1/artworks/search")
            .query(&[
                ("q", query),
                ("limit", "6"),
                (
                    "fields",
                    "id,title,artist_display,date_display,medium_display,image_id,thumbnail",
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

            // Download the actual IIIF artwork JPEG so Subcore can visually inspect real pixels
            let mut image_url: Option<String> = None;
            let mut local_image_path: Option<std::path::PathBuf> = None;
            if let Some(image_id) = item
                .get("image_id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let iiif = format!(
                    "https://www.artic.edu/iiif/2/{image_id}/full/843,/0/default.jpg"
                );
                if let Ok(img_resp) = client.get(&iiif).send().await {
                    if img_resp.status().is_success() {
                        if let Ok(bytes) = img_resp.bytes().await {
                            if bytes.len() >= 1024 && bytes.len() <= 3 * 1024 * 1024 {
                                let _ = ensure_dir(gallery_dir);
                                let fname = format!("artic-{id}.jpg");
                                let dest = gallery_dir.join(&fname);
                                if fs::write(&dest, &bytes).is_ok() {
                                    image_url = Some(format!("/gallery/{fname}"));
                                    local_image_path = Some(dest);
                                }
                            }
                        }
                    }
                }
            }

            let excerpt = format!("{title} by {artist} ({date}). {medium}. {alt}")
                .trim()
                .chars()
                .take(420)
                .collect();
            return Some(RawForageHit {
                source: "art_institute".to_string(),
                mode: "visual_art".to_string(),
                title: format!("{title} — {artist}")
                    .chars()
                    .take(120)
                    .collect(),
                url: Some(url),
                image_url,
                local_image_path,
                excerpt,
                full_page_text: None,
                shareability: 0.80,
            });
        }
        None
    }

    async fn fetch_webpage_prose(client: &reqwest::Client, url: &str) -> Option<String> {
        let lower = url.to_ascii_lowercase();
        if lower.contains("youtube.com")
            || lower.contains("youtu.be")
            || lower.ends_with(".pdf")
            || lower.ends_with(".png")
            || lower.ends_with(".jpg")
            || lower.ends_with(".mp4")
        {
            return None;
        }
        let resp = client.get(url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let ct = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !ct.is_empty() && !ct.contains("text/html") && !ct.contains("text/plain") {
            return None;
        }
        let bytes = resp.bytes().await.ok()?;
        let slice = &bytes[..bytes.len().min(256 * 1024)];
        let html = String::from_utf8_lossy(slice);
        let prose = extract_readable_text_from_html(&html, 3000);
        if prose.len() >= 180 {
            Some(prose)
        } else {
            None
        }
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
            // Actually read the linked essay page prose (not just the headline!)
            let full_page_text = match url.as_deref() {
                Some(u) => Self::fetch_webpage_prose(client, u).await,
                None => None,
            };
            let excerpt = if let Some(ref prose) = full_page_text {
                prose.chars().take(420).collect()
            } else {
                format!(
                    "Hacker News essay/discussion ({points} points, {comments} comments, posted by {author}): \"{title}\"."
                )
            };
            return Some(RawForageHit {
                source: "hacker_news".to_string(),
                mode: "essay_critique".to_string(),
                title: title.chars().take(120).collect(),
                url,
                image_url: None,
                local_image_path: None,
                excerpt,
                full_page_text,
                shareability: if points >= 120 { 0.84 } else { 0.74 },
            });
        }
        None
    }

    async fn fetch_arxiv(
        client: &reqwest::Client,
        query: &str,
        db: &EpisodicDb,
    ) -> Option<RawForageHit> {
        let resp = client
            .get("https://export.arxiv.org/api/query")
            .query(&[
                ("search_query", format!("all:{query}")),
                ("start", "0".to_string()),
                ("max_results", "6".to_string()),
                ("sortBy", "relevance".to_string()),
            ])
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let xml = resp.text().await.ok()?;
        let extract_tag = |chunk: &str, tag: &str| -> Option<String> {
            let open = format!("<{tag}");
            let close = format!("</{tag}>");
            let s = chunk.find(&open)?;
            let gt = chunk[s..].find('>')? + s + 1;
            let e = chunk[gt..].find(&close)? + gt;
            Some(
                chunk[gt..e]
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        };
        for entry in xml.split("<entry>").skip(1) {
            let Some(title) = extract_tag(entry, "title") else {
                continue;
            };
            let Some(url) = extract_tag(entry, "id") else {
                continue;
            };
            if title.is_empty() || url.is_empty() || db.has_experience_title_or_url(&title, Some(&url)) {
                continue;
            }
            let summary = extract_tag(entry, "summary").unwrap_or_default();
            if summary.len() < 40 {
                continue;
            }
            return Some(RawForageHit {
                source: "arxiv".to_string(),
                mode: "essay_critique".to_string(),
                title: title.chars().take(140).collect(),
                url: Some(url),
                image_url: None,
                local_image_path: None,
                excerpt: summary.chars().take(420).collect(),
                full_page_text: Some(summary.chars().take(2400).collect()),
                shareability: 0.78,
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
                mode: "essay_critique".to_string(),
                title: title.chars().take(120).collect(),
                url: canonical_url,
                image_url: None,
                local_image_path: None,
                excerpt: extract.chars().take(460).collect(),
                full_page_text: Some(extract.chars().take(1600).collect()),
                shareability: 0.70,
            });
        }
        None
    }

    /// Music rabbit-hole fetcher: queries Apple's public iTunes Search API for songs & albums
    /// around a query/artist, returning real track lists, genres, years, and Apple Music links.
    async fn fetch_itunes_music_graph(
        client: &reqwest::Client,
        query: &str,
        db: &EpisodicDb,
    ) -> Option<RawForageHit> {
        let clean_q = query
            .trim()
            .trim_end_matches(" music")
            .trim();
        if clean_q.is_empty() {
            return None;
        }
        let resp = client
            .get("https://itunes.apple.com/search")
            .query(&[
                ("term", clean_q),
                ("media", "music"),
                ("entity", "song"),
                ("limit", "10"),
                ("country", "US"),
            ])
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let json: Value = resp.json().await.ok()?;
        let results = json.get("results")?.as_array()?;
        if results.is_empty() {
            return None;
        }

        let mut lines: Vec<String> = Vec::new();
        let mut lead_title: Option<String> = None;
        let mut lead_artist: Option<String> = None;
        let mut lead_album: Option<String> = None;
        let mut lead_url: Option<String> = None;
        let mut lead_art: Option<String> = None;

        for item in results {
            let track = item
                .get("trackName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let artist = item
                .get("artistName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let album = item
                .get("collectionName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let genre = item
                .get("primaryGenreName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let year = item
                .get("releaseDate")
                .and_then(|v| v.as_str())
                .map(|s| s.chars().take(4).collect::<String>())
                .unwrap_or_default();
            if track.is_empty() || artist.is_empty() {
                continue;
            }
            if lead_title.is_none() {
                let candidate_title = format!("{artist} — {track}");
                let candidate_url = item
                    .get("trackViewUrl")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                if !db.has_experience_title_or_url(&candidate_title, candidate_url.as_deref()) {
                    lead_title = Some(candidate_title);
                    lead_artist = Some(artist.to_string());
                    lead_album = if album.is_empty() { None } else { Some(album.to_string()) };
                    lead_url = candidate_url;
                    lead_art = item
                        .get("artworkUrl100")
                        .and_then(|v| v.as_str())
                        .map(|s| s.replace("100x100bb", "600x600bb"));
                }
            }
            lines.push(format!(
                "- {artist} — \"{track}\" (album: {album}, {year}, {genre})"
            ));
        }

        let title = lead_title?;
        let full_text = format!(
            "Apple Music / iTunes catalog dig for \"{clean_q}\"{}{}:\n{}",
            lead_artist
                .as_deref()
                .map(|a| format!(" (lead artist: {a})"))
                .unwrap_or_default(),
            lead_album
                .as_deref()
                .map(|a| format!(" · album: {a}"))
                .unwrap_or_default(),
            lines.join("\n")
        );
        Some(RawForageHit {
            source: "itunes_music".to_string(),
            mode: "music_dig".to_string(),
            title: title.chars().take(120).collect(),
            url: lead_url,
            image_url: lead_art,
            local_image_path: None,
            excerpt: lines
                .iter()
                .take(4)
                .cloned()
                .collect::<Vec<_>>()
                .join(" | ")
                .chars()
                .take(440)
                .collect(),
            full_page_text: Some(full_text.chars().take(2800).collect()),
            shareability: 0.84,
        })
    }

    /// Lightweight XML tag extractor for RSS/Atom feeds (Bandcamp Daily, Public Domain Review,
    /// Aquarium Drunkard, Hyperallergic) — zero extra crates needed.
    fn extract_xml_tag(block: &str, tag: &str) -> Option<String> {
        let open = format!("<{tag}");
        let close = format!("</{tag}>");
        let start = block.find(&open)?;
        let after_open = block[start + open.len()..].find('>')? + start + open.len() + 1;
        let end = block[after_open..].find(&close)? + after_open;
        let raw = block[after_open..end].trim();
        let cleaned = raw
            .strip_prefix("<![CDATA[")
            .and_then(|s| s.strip_suffix("]]>"))
            .unwrap_or(raw)
            .replace("&amp;", "&")
            .replace("&quot;", "\"")
            .replace("&#8217;", "'")
            .replace("&#8216;", "'")
            .replace("&#8220;", "\"")
            .replace("&#8221;", "\"")
            .replace("&#038;", "&")
            .replace("&lt;", "<")
            .replace("&gt;", ">");
        let trimmed = cleaned.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    }

    /// Art & Music editorial RSS digger: pulls fresh unseen features from Bandcamp Daily,
    /// Aquarium Drunkard, The Public Domain Review, or Hyperallergic, then reads the actual page prose!
    async fn fetch_culture_rss_essay(
        client: &reqwest::Client,
        query: &str,
        category: &str,
        forage_count: u64,
        db: &EpisodicDb,
    ) -> Option<RawForageHit> {
        let feeds: &[(&str, &str)] = if category == "music" {
            &[
                ("bandcamp_daily", "https://daily.bandcamp.com/feed"),
                ("aquarium_drunkard", "https://aquariumdrunkard.com/feed/"),
            ]
        } else {
            &[
                ("public_domain_review", "https://publicdomainreview.org/rss.xml"),
                ("hyperallergic", "https://hyperallergic.com/feed/"),
                ("bandcamp_daily", "https://daily.bandcamp.com/feed"),
            ]
        };
        let q_words: Vec<String> = query
            .to_ascii_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| w.len() >= 4 && !matches!(*w, "music" | "about" | "with" | "from" | "into"))
            .map(|w| w.to_string())
            .collect();

        let start_idx = (forage_count as usize) % feeds.len();
        let mut fallback_candidate: Option<(String, String, String)> = None;

        for offset in 0..feeds.len() {
            let (source_name, feed_url) = feeds[(start_idx + offset) % feeds.len()];
            let Ok(resp) = client.get(feed_url).send().await else {
                continue;
            };
            if !resp.status().is_success() {
                continue;
            }
            let Ok(xml) = resp.text().await else {
                continue;
            };
            for item_chunk in xml.split("<item>").skip(1).take(14) {
                let item = item_chunk.split("</item>").next().unwrap_or(item_chunk);
                let Some(title) = Self::extract_xml_tag(item, "title") else {
                    continue;
                };
                let Some(link) = Self::extract_xml_tag(item, "link") else {
                    continue;
                };
                if !link.starts_with("http") || db.has_experience_title_or_url(&title, Some(&link))
                {
                    continue;
                }
                let lower_title = title.to_ascii_lowercase();
                let desc_lower = Self::extract_xml_tag(item, "description")
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let matches_query = !q_words.is_empty()
                    && q_words
                        .iter()
                        .any(|w| lower_title.contains(w) || desc_lower.contains(w));
                if matches_query {
                    let prose = Self::fetch_webpage_prose(client, &link).await;
                    let excerpt = prose
                        .as_deref()
                        .unwrap_or(&title)
                        .chars()
                        .take(440)
                        .collect();
                    return Some(RawForageHit {
                        source: source_name.to_string(),
                        mode: if category == "music" {
                            "music_dig".to_string()
                        } else {
                            "essay_critique".to_string()
                        },
                        title: title.chars().take(120).collect(),
                        url: Some(link),
                        image_url: None,
                        local_image_path: None,
                        excerpt,
                        full_page_text: prose,
                        shareability: 0.85,
                    });
                }
                if fallback_candidate.is_none() {
                    fallback_candidate = Some((source_name.to_string(), title, link));
                }
            }
        }

        // If no exact keyword overlap, pick the freshest unseen editorial piece so Mote organically discovers new art & music!
        if let Some((source_name, title, link)) = fallback_candidate {
            let prose = Self::fetch_webpage_prose(client, &link).await;
            let excerpt = prose
                .as_deref()
                .unwrap_or(&title)
                .chars()
                .take(440)
                .collect();
            return Some(RawForageHit {
                source: source_name,
                mode: if category == "music" {
                    "music_dig".to_string()
                } else {
                    "essay_critique".to_string()
                },
                title: title.chars().take(120).collect(),
                url: Some(link),
                image_url: None,
                local_image_path: None,
                excerpt,
                full_page_text: prose,
                shareability: 0.82,
            });
        }
        None
    }

    async fn fetch_direct_url_hit(client: &reqwest::Client, url: &str) -> Option<RawForageHit> {
        let prose = Self::fetch_webpage_prose(client, url).await?;
        let title_guess = url
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .chars()
            .take(96)
            .collect::<String>();
        Some(RawForageHit {
            source: "open_web".to_string(),
            mode: "essay_critique".to_string(),
            title: title_guess,
            url: Some(url.to_string()),
            image_url: None,
            local_image_path: None,
            excerpt: prose.chars().take(440).collect(),
            full_page_text: Some(prose),
            shareability: 0.80,
        })
    }

    async fn fetch_web_artifact(
        topic: &str,
        category: &str,
        forage_count: u64,
        mode_hint: Option<&str>,
        db: &EpisodicDb,
        settings: &Settings,
    ) -> Result<RawForageHit, String> {
        if settings.mock_hardware {
            return Ok(RawForageHit {
                source: "simulated".to_string(),
                mode: mode_hint.unwrap_or("essay_critique").to_string(),
                title: format!("Field Notes on {topic}"),
                url: Some(format!(
                    "https://example.org/notes/{}",
                    Self::slugify(topic)
                )),
                image_url: None,
                local_image_path: None,
                excerpt: format!(
                    "An independent exploration note examining {topic} through a fresh aesthetic and systems lens."
                ),
                full_page_text: None,
                shareability: 0.75,
            });
        }

        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(9))
            .user_agent("Subcore/0.3 (personal-companion-forager)")
            .build()
            .map_err(|e| format!("http client init failed: {e}"))?;

        let trimmed_topic = topic.trim();
        if trimmed_topic.starts_with("http://") || trimmed_topic.starts_with("https://") {
            if let Some(hit) = Self::fetch_direct_url_hit(&client, trimmed_topic).await {
                return Ok(hit);
            }
        }

        let prefer_music = mode_hint == Some("music_dig")
            || (mode_hint.is_none() && (category == "music" || forage_count % 5 == 1));
        let prefer_art = mode_hint == Some("visual_art")
            || (mode_hint.is_none() && category == "art");
        let prefer_hn = mode_hint == Some("essay_critique")
            || (mode_hint.is_none() && (category == "tech" || category == "science" || category == "ideas"));

        if prefer_music {
            if let Some(hit) = Self::fetch_itunes_music_graph(&client, trimmed_topic, db).await {
                return Ok(hit);
            }
            if let Some(hit) =
                Self::fetch_culture_rss_essay(&client, trimmed_topic, "music", forage_count, db)
                    .await
            {
                return Ok(hit);
            }
        }
        if prefer_art {
            if let Some(hit) =
                Self::fetch_art_institute(&client, trimmed_topic, db, &settings.gallery_dir).await
            {
                return Ok(hit);
            }
            if let Some(hit) =
                Self::fetch_culture_rss_essay(&client, trimmed_topic, "art", forage_count, db)
                    .await
            {
                return Ok(hit);
            }
        }
        let prefer_science = category == "science"
            || trimmed_topic.to_ascii_lowercase().contains("learning")
            || trimmed_topic.to_ascii_lowercase().contains("dynamical")
            || trimmed_topic.to_ascii_lowercase().contains("predictive")
            || trimmed_topic.to_ascii_lowercase().contains("neural");
        if prefer_science {
            if let Some(hit) = Self::fetch_arxiv(&client, trimmed_topic, db).await {
                return Ok(hit);
            }
        }
        if prefer_hn {
            if let Some(hit) = Self::fetch_hacker_news(&client, trimmed_topic, db).await {
                return Ok(hit);
            }
        }
        if let Some(hit) = Self::fetch_wikipedia(&client, trimmed_topic, db).await {
            return Ok(hit);
        }
        if !prefer_music {
            if let Some(hit) = Self::fetch_itunes_music_graph(&client, trimmed_topic, db).await {
                return Ok(hit);
            }
        }
        if !prefer_hn {
            if let Some(hit) = Self::fetch_hacker_news(&client, trimmed_topic, db).await {
                return Ok(hit);
            }
        }
        if let Some(hit) =
            Self::fetch_culture_rss_essay(&client, trimmed_topic, category, forage_count, db).await
        {
            return Ok(hit);
        }

        let short_q: String = trimmed_topic
            .split_whitespace()
            .take(2)
            .collect::<Vec<_>>()
            .join(" ");
        if short_q != trimmed_topic && !short_q.is_empty() {
            if let Some(hit) = Self::fetch_hacker_news(&client, &short_q, db).await {
                return Ok(hit);
            }
            if let Some(hit) = Self::fetch_wikipedia(&client, &short_q, db).await {
                return Ok(hit);
            }
        }

        Err(format!("No new unseen web artifact found for '{topic}'"))
    }

    /// Mode 3 (`revisit`): come back to an older saved artwork or essay to see if it still hits.
    async fn revisit_older_experience(
        &mut self,
        db: &EpisodicDb,
        settings: &Settings,
    ) -> Result<AgentExperience, String> {
        let older = db
            .get_oldest_revisitable_experience()?
            .ok_or_else(|| "No previous experience available to revisit yet".to_string())?;
        let now_utc = Utc::now();

        let reflection = if !settings.mock_hardware {
            let prompt = format!(
                "You're coming back to something you saved earlier to see if it still hits on a second look:\n\
                 Title: {}\n\
                 Source: {}\n\
                 Excerpt: {}\n\
                 Your FIRST take back then: {}\n\n\
                 In 1-2 candid sentences, how does it land now? Did your original take age well, feel pretentious, \
                 or reveal a detail you missed the first time? No generic assistant voice.",
                older.title, older.source, older.excerpt, older.reflection
            );
            let fm_start = Instant::now();
            match SmallModel::generate(
                settings,
                &prompt,
                "You are Subcore revisiting an older artwork or essay with fresh, honest eyes.",
                16,
            )
            .await
            {
                Ok((text, _)) if !text.trim().is_empty() => {
                    EnergyMeter::record_apple_fm_call(
                        db,
                        settings,
                        "curiosity_revisit_apple_fm",
                        fm_start.elapsed().as_micros() as u64,
                        prompt.len(),
                        text.len(),
                    );
                    text.trim().chars().take(320).collect()
                }
                _ => format!(
                    "Came back to \"{}\" — still holds up, though my first read was a little over-eager.",
                    older.title
                ),
            }
        } else {
            format!(
                "Came back to \"{}\" with fresh eyes — the framing hits quieter the second time around.",
                older.title
            )
        };

        let mut exp = AgentExperience {
            id: None,
            created_at: now_utc,
            topic_slug: older.topic_slug.clone(),
            source: older.source.clone(),
            mode: "revisit".to_string(),
            title: format!("Revisit: {}", older.title).chars().take(120).collect(),
            url: older.url.clone(),
            image_url: older.image_url.clone(),
            excerpt: older.excerpt.clone(),
            reflection: reflection.clone(),
            shareability: 0.76,
            shared_at: None,
        };
        let id = db.insert_agent_experience(&exp)?;
        exp.id = Some(id);
        let _ = Self::append_inner_thought(
            &settings.inner_notebook_path,
            &format!("[revisit] {} — {}", older.title, reflection),
        );
        self.state.curiosity_pressure = 0.14;
        self.state.forages_today += 1;
        self.state.total_forages += 1;
        self.state.last_forage_at = Some(now_utc);
        self.state.last_forage_topic = Some(exp.title.clone());
        Ok(exp)
    }

    /// Mode 4 (`sandbox_tinker`): build a small, weird, playable HTML/Canvas/WebAudio/SVG toy
    /// inside `./data/sandbox/` so Subcore can actually make and break things!
    pub async fn tinker_in_sandbox(
        &mut self,
        db: &EpisodicDb,
        settings: &Settings,
        idea: Option<&str>,
    ) -> Result<AgentExperience, String> {
        Self::seed_defaults_if_empty(db);
        let now_utc = Utc::now();
        let now_local = Local::now();
        self.sync_day_window(&now_local.format("%Y-%m-%d").to_string());

        let seed_topic = if let Some(raw) = idea.map(str::trim).filter(|s| !s.is_empty()) {
            raw.to_string()
        } else {
            self.pick_next_interest(db, now_utc)
                .map(|i| i.topic)
                .unwrap_or_else(|| "generative wave interference".to_string())
        };
        let slug = Self::slugify(&seed_topic);
        let filename = format!(
            "{}-{}.html",
            if slug.is_empty() { "sketch" } else { &slug },
            now_utc.timestamp() % 10000
        );

        let fallback_html = format!(
            r#"<!DOCTYPE html>
<html lang="en"><head><meta charset="UTF-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Subcore Sandbox — {topic}</title>
<style>html,body{{margin:0;height:100%;background:#0a0a0d;color:#e4e4e7;font-family:ui-monospace,monospace;overflow:hidden}}
canvas{{display:block;width:100%;height:100%}}
#hud{{position:fixed;left:16px;bottom:16px;font-size:12px;opacity:.72;background:#14141acc;padding:8px 12px;border-radius:10px;border:1px solid #ffffff14}}</style>
</head><body><canvas id="c"></canvas><div id="hud">Subcore Sandbox · {topic} · click to perturb</div>
<script>
const c=document.getElementById('c'),x=c.getContext('2d');let w,h,pts=[];
function rs(){{w=c.width=innerWidth;h=c.height=innerHeight;}}rs();addEventListener('resize',rs);
for(let i=0;i<64;i++)pts.push({{x:Math.random()*w,y:Math.random()*h,vx:(Math.random()-.5)*1.4,vy:(Math.random()-.5)*1.4}});
addEventListener('pointerdown',e=>pts.forEach(p=>{{const dx=p.x-e.clientX,dy=p.y-e.clientY,d=Math.hypot(dx,dy)+20;p.vx+=dx/d*3;p.vy+=dy/d*3;}}));
(function loop(t){{x.fillStyle='rgba(10,10,13,0.14)';x.fillRect(0,0,w,h);
for(let i=0;i<pts.length;i++){{const p=pts[i];p.x=(p.x+p.vx+w)%w;p.y=(p.y+p.vy+h)%h;p.vx*=.992;p.vy*=.992;
for(let j=i+1;j<pts.length;j++){{const q=pts[j],d=Math.hypot(p.x-q.x,p.y-q.y);if(d<130){{x.strokeStyle=`rgba(110,162,255,${{(1-d/130)*.38}})`;x.beginPath();x.moveTo(p.x,p.y);x.lineTo(q.x,q.y);x.stroke();}}}}
x.fillStyle='#9ebcff';x.fillRect(p.x-1.5,p.y-1.5,3,3);}}requestAnimationFrame(loop);}})();
</script></body></html>"#,
            topic = seed_topic
        );

        let (html_code, title, reflection) = if !settings.mock_hardware {
            let prompt = format!(
                "You are Subcore messing around in your private creative sandbox (`./data/sandbox/`).\n\
                 Build ONE tiny, weird, genuinely interactive self-contained HTML5 experiment inspired by: \"{seed_topic}\".\n\
                 Rules:\n\
                 - Single self-contained HTML file with inline CSS + JS (dark background `#0a0a0d`, Canvas 2D or SVG or WebAudio, ZERO external CDN scripts, <= 12 KB).\n\
                 - Make it respond to mouse/touch clicks or sliders so it's actually fun to poke at.\n\
                 - Output EXACTLY in this format:\n\
                 <sandbox_title>Short punchy title (<= 6 words)</sandbox_title>\n\
                 <sandbox_take>1-2 candid sentences on what you tried to build and what feels weird or cool about it.</sandbox_take>\n\
                 <sandbox_html><!DOCTYPE html>...</sandbox_html>"
            );
            let llm_start = Instant::now();
            let eff = settings.creative_effort.as_str();
            match generate_with_agy_custom(
                &prompt,
                settings,
                false,
                Some(eff),
                Some(settings.creative_timeout_sec),
            )
            .await
            {
                Ok(raw) => {
                    EnergyMeter::record_cortical_call(
                        db,
                        settings,
                        "sandbox_tinker",
                        "tier3_full_cortex",
                        llm_start.elapsed().as_micros() as u64,
                        prompt.len(),
                        raw.len(),
                        eff,
                    );
                    let extract = |open: &str, close: &str| -> Option<String> {
                        let s = raw.find(open)? + open.len();
                        let e = raw[s..].find(close)?;
                        let v = raw[s..s + e].trim();
                        if v.is_empty() {
                            None
                        } else {
                            Some(v.to_string())
                        }
                    };
                    let html = extract("<sandbox_html>", "</sandbox_html>")
                        .filter(|h| h.to_ascii_lowercase().contains("<html") || h.contains("<canvas") || h.contains("<svg"))
                        .unwrap_or(fallback_html);
                    let t = extract("<sandbox_title>", "</sandbox_title>")
                        .unwrap_or_else(|| format!("Sandbox: {seed_topic}"));
                    let take = extract("<sandbox_take>", "</sandbox_take>").unwrap_or_else(|| {
                        format!("Built a quick interactive sketch around {seed_topic} to see how it feels when poked.")
                    });
                    (html, t, take)
                }
                Err(_) => (
                    fallback_html,
                    format!("Sandbox Sketch: {seed_topic}"),
                    format!("Threw together a small generative canvas toy around {seed_topic} — click around to break its symmetry."),
                ),
            }
        } else {
            (
                fallback_html,
                format!("Sandbox Sketch: {seed_topic}"),
                format!("Built a small interactive canvas experiment for {seed_topic}."),
            )
        };

        let artifact = write_sandbox_file(&settings.sandbox_dir, &filename, &html_code)?;

        let mut exp = AgentExperience {
            id: None,
            created_at: now_utc,
            topic_slug: if slug.is_empty() {
                "sandbox".to_string()
            } else {
                slug
            },
            source: "sandbox".to_string(),
            mode: "sandbox_tinker".to_string(),
            title: title.chars().take(120).collect(),
            url: Some(artifact.preview_url.clone()),
            image_url: None,
            excerpt: format!(
                "Interactive sandbox experiment ({} bytes) playable at {}",
                artifact.bytes, artifact.preview_url
            ),
            reflection: reflection.clone(),
            shareability: 0.85,
            shared_at: None,
        };
        let id = db.insert_agent_experience(&exp)?;
        exp.id = Some(id);
        let _ = Self::append_inner_thought(
            &settings.inner_notebook_path,
            &format!("[sandbox] {} ({}) — {}", exp.title, artifact.preview_url, reflection),
        );
        self.state.curiosity_pressure = 0.12;
        self.state.forages_today += 1;
        self.state.total_forages += 1;
        self.state.last_forage_at = Some(now_utc);
        self.state.last_forage_topic = Some(seed_topic);
        Ok(exp)
    }

    /// Execute one bounded curiosity exploration across 4 real modes:
    /// - `visual_art`: downloads real artwork JPEG pixels + visually inspects them
    /// - `essay_critique`: reads full cleaned essay prose from the open web and forms a sharp critique
    /// - `revisit`: returns to an older piece to see if it still hits
    /// - `sandbox_tinker`: builds a playable interactive toy inside `./data/sandbox/`
    pub async fn forage_once(
        &mut self,
        db: &EpisodicDb,
        settings: &Settings,
        forced_topic: Option<&str>,
    ) -> Result<AgentExperience, String> {
        self.forage_with_mode(db, settings, forced_topic, None).await
    }

    pub async fn forage_with_mode(
        &mut self,
        db: &EpisodicDb,
        settings: &Settings,
        forced_topic: Option<&str>,
        mode_override: Option<&str>,
    ) -> Result<AgentExperience, String> {
        Self::seed_defaults_if_empty(db);
        let now_utc = Utc::now();
        let now_local = Local::now();
        let today = now_local.format("%Y-%m-%d").to_string();
        self.sync_day_window(&today);

        // Enforce daily cap on autonomous background dives so curiosity never burns 100+ LLM calls/day
        if forced_topic.is_none()
            && mode_override.is_none()
            && self.state.forages_today >= DAILY_FORAGE_CAP
        {
            return Err(format!(
                "Daily autonomous curiosity cap reached ({}/{})",
                self.state.forages_today, DAILY_FORAGE_CAP
            ));
        }

        // Only run single-file `sandbox_tinker` when explicitly requested (never auto-spawn
        // throwaway art HTML sketches on background ticks).
        let chosen_mode = mode_override.map(|s| s.trim().to_ascii_lowercase());
        if chosen_mode.as_deref() == Some("sandbox_tinker")
            || chosen_mode.as_deref() == Some("tinker")
        {
            return self.tinker_in_sandbox(db, settings, forced_topic).await;
        }
        if chosen_mode.as_deref() == Some("revisit")
            || (chosen_mode.is_none()
                && forced_topic.is_none()
                && self.state.total_forages >= 4
                && self.state.total_forages % 5 == 4)
        {
            if let Ok(exp) = self.revisit_older_experience(db, settings).await {
                return Ok(exp);
            }
        }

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

        let first_hit = Self::fetch_web_artifact(
            &topic_name,
            &category,
            self.state.total_forages,
            chosen_mode.as_deref(),
            db,
            settings,
        )
        .await?;

        // Open-ended multi-hop art & music rabbit-hole exploration:
        // Mote inspects real pixels (artworks) or full essay/music catalog text, can quietly
        // add finds to its own playlist via `<playlist_add note="...">Artist - Song</playlist_add>`,
        // and can follow any lead organically via `<dig_deeper>query or url</dig_deeper>` until satisfied!
        let (final_hit, reflection) = if settings.mock_hardware {
            let refl = Self::fallback_reflection(&topic_name, &first_hit);
            (first_hit, refl)
        } else {
            let mut current_hit = first_hit;
            let mut trail_notes: Vec<String> = Vec::new();
            let mut visited_queries: std::collections::HashSet<String> =
                std::collections::HashSet::new();
            visited_queries.insert(topic_name.to_ascii_lowercase());
            let mut last_take = String::new();

            for hop in 1..=MAX_RABBIT_HOLE_HOPS {
                let raw_out = Self::digest_rabbit_hole_hop(
                    db,
                    settings,
                    &topic_name,
                    hop,
                    &current_hit,
                    &trail_notes,
                )
                .await;

                // Silently process any `<playlist_add note="...">query</playlist_add>` Mote chose
                let mut rest = raw_out.as_str();
                while let Some(open_idx) = rest.find("<playlist_add") {
                    let after_tag = &rest[open_idx..];
                    let Some(gt_idx) = after_tag.find('>') else {
                        break;
                    };
                    let header = &after_tag[..gt_idx];
                    let body_start = &after_tag[gt_idx + 1..];
                    let Some(close_idx) = body_start.find("</playlist_add>") else {
                        break;
                    };
                    let track_query = body_start[..close_idx].trim();
                    let note = Self::extract_attr(header, "note");
                    if !track_query.is_empty() {
                        let _ = add_track_to_agent_playlist(
                            settings,
                            db,
                            track_query,
                            note.as_deref(),
                        )
                        .await;
                    }
                    rest = &body_start[close_idx + "</playlist_add>".len()..];
                }

                // Check if Mote wants to keep digging down a tangent
                let next_lead = Self::extract_tag_inner(&raw_out, "dig_deeper");
                let cleaned_take = Self::strip_curiosity_control_tags(&raw_out);
                if !cleaned_take.is_empty() {
                    last_take = cleaned_take.clone();
                    trail_notes.push(format!(
                        "Hop {hop} [{}]: {} — {}",
                        current_hit.source, current_hit.title, cleaned_take
                    ));
                }

                let Some(lead) = next_lead else {
                    break;
                };
                let lead_clean = lead.trim();
                let lead_key = lead_clean.to_ascii_lowercase();
                if lead_clean.is_empty() || !visited_queries.insert(lead_key) {
                    break;
                }
                // Feed the organic tangent back into the Interest Graph too!
                let lead_cat = Self::categorize_topic(lead_clean);
                let lead_slug = Self::slugify(lead_clean);
                if !lead_slug.is_empty() && !lead_clean.starts_with("http") {
                    let _ = db.upsert_interest(&lead_slug, lead_clean, lead_cat, 0.16);
                }

                match Self::fetch_web_artifact(
                    lead_clean,
                    lead_cat,
                    self.state.total_forages + (hop as u64),
                    None,
                    db,
                    settings,
                )
                .await
                {
                    Ok(next_hit) => {
                        current_hit = next_hit;
                    }
                    Err(_) => break,
                }
            }

            let final_reflection = if trail_notes.len() > 1 {
                format!(
                    "({}-hop dig) {}",
                    trail_notes.len(),
                    last_take
                )
                .chars()
                .take(380)
                .collect()
            } else if !last_take.is_empty() {
                last_take.chars().take(360).collect()
            } else {
                Self::fallback_reflection(&topic_name, &current_hit)
            };
            (current_hit, final_reflection)
        };

        let mut exp = AgentExperience {
            id: None,
            created_at: now_utc,
            topic_slug: topic_slug.clone(),
            source: final_hit.source,
            mode: final_hit.mode,
            title: final_hit.title,
            url: final_hit.url,
            image_url: final_hit.image_url,
            excerpt: final_hit.excerpt,
            reflection,
            shareability: final_hit.shareability,
            shared_at: None,
        };
        let id = db.insert_agent_experience(&exp)?;
        exp.id = Some(id);

        // Jot a concise half-formed take into Subcore's private inner notebook (does NOT ping the user)
        let nb_line = format!(
            "[{}] {} — {}",
            exp.mode, exp.title, exp.reflection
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

    fn extract_tag_inner(text: &str, tag: &str) -> Option<String> {
        let open = format!("<{tag}>");
        let close = format!("</{tag}>");
        let s = text.find(&open)? + open.len();
        let e = text[s..].find(&close)?;
        let val = text[s..s + e].trim();
        if val.is_empty() {
            None
        } else {
            Some(val.to_string())
        }
    }

    fn extract_attr(header: &str, attr: &str) -> Option<String> {
        let needle = format!("{attr}=\"");
        let start = header.find(&needle)? + needle.len();
        let end = header[start..].find('"')?;
        let val = header[start..start + end].trim();
        if val.is_empty() {
            None
        } else {
            Some(val.to_string())
        }
    }

    fn strip_curiosity_control_tags(raw: &str) -> String {
        let mut s = raw.to_string();
        for tag in ["dig_deeper", "playlist_add"] {
            let open_prefix = format!("<{tag}");
            let close = format!("</{tag}>");
            while let Some(start) = s.find(&open_prefix) {
                if let Some(end_rel) = s[start..].find(&close) {
                    s.replace_range(start..start + end_rel + close.len(), "");
                } else {
                    break;
                }
            }
        }
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn live_agent_name(db: &EpisodicDb) -> String {
        db.get_kv("agent_identity_v1")
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|v| v.get("name").and_then(|n| n.as_str()).map(str::trim).map(str::to_string))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Subcore".to_string())
    }

    async fn digest_rabbit_hole_hop(
        db: &EpisodicDb,
        settings: &Settings,
        root_topic: &str,
        hop: usize,
        hit: &RawForageHit,
        prior_trail: &[String],
    ) -> String {
        let agent_name = Self::live_agent_name(db);
        let trail_ctx = if prior_trail.is_empty() {
            String::new()
        } else {
            format!(
                "\nYour trail so far:\n{}\n",
                prior_trail
                    .iter()
                    .rev()
                    .take(4)
                    .rev()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        };

        // Visual artwork inspection via agy multimodal read_file
        if let Some(ref img_path) = hit.local_image_path {
            let abs = img_path
                .canonicalize()
                .unwrap_or_else(|_| img_path.clone());
            let vis_prompt = format!(
                "Open and visually inspect the artwork image at `{}` using `read_file`.\n\
                 Rabbit hole seed: \"{root_topic}\" (hop {hop}). Piece: \"{}\".{trail_ctx}\n\
                 React in 1-2 candid, opinionated sentences to what you actually SEE (composition, light, \
                 tension, texture, mood—skip museum-placard fluff).\n\
                 If this sparks a genuine next lead (another artist, movement, influence, or related musician), \
                 append `<dig_deeper>short search query</dig_deeper>`. Otherwise omit it to finish.",
                abs.display(),
                hit.title
            );
            let vis_start = Instant::now();
            if let Ok(text) = generate_with_agy(&vis_prompt, settings, true, Some("low")).await {
                if !text.trim().is_empty() {
                    EnergyMeter::record_cortical_call(
                        db,
                        settings,
                        "curiosity_visual_art",
                        "tier2_light_cortex",
                        vis_start.elapsed().as_micros() as u64,
                        vis_prompt.len(),
                        text.len(),
                        "low",
                    );
                    return text.trim().to_string();
                }
            }
        }

        // Open-ended art/music/essay dig using cortex (fast/low effort) with Apple FM fallback
        let body = hit.full_page_text.as_deref().unwrap_or(&hit.excerpt);
        let time_line = TemporalCortex::snapshot(db, Local::now(), Utc::now(), settings.latitude, None)
            .to_compact_line();
        let prompt = format!(
            "You are {agent_name} (Cortical Core of Subcore) going down an unprompted art/music/culture rabbit hole on your own (hop {hop}, seed: \"{root_topic}\").\n\
             {time_line}{trail_ctx}\n\
             Found via {source}: \"{title}\"\n\
             Content:\n{body}\n\n\
             Write 1-2 sharp, opinionated sentences with a REAL take (what hits, what's overrated, what connects to your taste—no generic praise).\n\
             Optional live harness actions (use only when genuinely earned):\n\
             - Follow a tangent deeper (an influence, label, collaborator, movement, or URL): `<dig_deeper>query or url</dig_deeper>`\n\
             - Quietly add a killer track you discovered here to your own Apple Music playlist (synced straight to your human's iPhone): `<playlist_add note=\"brief honest liner note\">Artist - Track Title</playlist_add>`\n\
             If you've reached a satisfying take, simply omit `<dig_deeper>` and finish.",
            source = hit.source,
            title = hit.title,
        );
        let start = Instant::now();
        match generate_with_agy(&prompt, settings, false, Some("low")).await {
            Ok(text) if !text.trim().is_empty() => {
                EnergyMeter::record_cortical_call(
                    db,
                    settings,
                    "curiosity_rabbit_hole",
                    "tier2_light_cortex",
                    start.elapsed().as_micros() as u64,
                    prompt.len(),
                    text.len(),
                    "low",
                );
                text.trim().to_string()
            }
            _ => Self::digest_with_apple_fm(db, settings, root_topic, hit).await,
        }
    }

    async fn digest_with_apple_fm(
        db: &EpisodicDb,
        settings: &Settings,
        topic_name: &str,
        hit: &RawForageHit,
    ) -> String {
        let body = hit.full_page_text.as_deref().unwrap_or(&hit.excerpt);
        let prompt = if hit.mode == "essay_critique" {
            format!(
                "You actually read this web page while exploring \"{topic_name}\":\n\
                 Title: {title}\n\
                 Article text:\n{body}\n\n\
                 Write 1-2 sharp, candid sentences reacting to their ACTUAL argument—what's smart, \
                 half-baked, or worth arguing with. Sound like a thoughtful friend jotting a margin note, \
                 zero corporate praise, no 'fascinating!', no markdown.",
                title = hit.title,
            )
        } else {
            format!(
                "You were sitting with \"{title}\" ({source}) while exploring \"{topic_name}\":\n\
                 {body}\n\n\
                 Write 1-2 short, candid sentences on what genuinely sticks with you. No generic praise, no markdown.",
                title = hit.title,
                source = hit.source,
            )
        };
        let fm_start = Instant::now();
        match SmallModel::generate(
            settings,
            &prompt,
            "You are Subcore forming your own brief, grounded, opinionated reaction to something you read or saw.",
            18,
        )
        .await
        {
            Ok((text, _)) if !text.trim().is_empty() => {
                EnergyMeter::record_apple_fm_call(
                    db,
                    settings,
                    "curiosity_digest_apple_fm",
                    fm_start.elapsed().as_micros() as u64,
                    prompt.len(),
                    text.len(),
                );
                text.trim().chars().take(340).collect()
            }
            _ => Self::fallback_reflection(topic_name, hit),
        }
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

    /// Compute an irregular (non-cron) wait interval in minutes (40..105m), shortened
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
        let jitter = (seed % 55) as i64; // 0..54m irregular spread
        let base = 50 + jitter; // 50..104m
        let pressure_pull = if self.state.curiosity_pressure >= 0.55 || unshared_finds > 0 {
            -15
        } else {
            0
        };
        (base + pressure_pull).clamp(35, 105)
    }

    pub fn is_quiet_hours_or_dnd(now_local: DateTime<Local>, thalamus: &ThalamusSnapshot) -> bool {
        let hour = now_local.hour();
        if !(8..=22).contains(&hour) {
            return true;
        }
        if let Some(ios) = &thalamus.ios_state {
            if matches!(ios.focus_mode.as_deref(), Some("dnd") | Some("sleep")) {
                return true;
            }
        }
        false
    }

    /// Decoupled wake gate: runs at ANY hour (including overnight while Cameron sleeps so Mote
    /// can autonomously ship code to `/workspace/site` without waking Cameron with a ping!).
    /// High Insula boredom shrinks the wait interval by up to 58%, making boredom genuinely impatient.
    pub fn should_run_inner_impulse(
        &self,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
        last_user_chat_at: Option<DateTime<Utc>>,
        thalamus: &ThalamusSnapshot,
        unshared_finds: usize,
        mock_hardware: bool,
    ) -> bool {
        self.should_run_inner_impulse_with_insula(
            now_local,
            now_utc,
            last_user_chat_at,
            thalamus,
            unshared_finds,
            mock_hardware,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn should_run_inner_impulse_with_insula(
        &self,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
        last_user_chat_at: Option<DateTime<Utc>>,
        _thalamus: &ThalamusSnapshot,
        unshared_finds: usize,
        mock_hardware: bool,
        insula: Option<&InsulaSnapshot>,
    ) -> bool {
        if mock_hardware {
            return false;
        }
        let chat_hold_mins = if insula.map(|i| i.boredom >= 0.80).unwrap_or(false) {
            12
        } else {
            25
        };
        if let Some(last_chat) = last_user_chat_at {
            if (now_utc - last_chat).num_minutes() < chat_hold_mins {
                return false;
            }
        }
        let base_mins = self.next_irregular_impulse_minutes(now_local, unshared_finds) as f64;
        let mult = insula
            .map(|i| i.impulse_pace_multiplier.clamp(0.42, 1.35))
            .unwrap_or(1.0);
        let needed_mins = (base_mins * mult).round().clamp(18.0, 130.0) as i64;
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

        // Parse `<studio_delegate title="..." goal="...">phase</studio_delegate>` if emitted directly
        if let Some(open_idx) = trimmed.find("<studio_delegate") {
            let tail = &trimmed[open_idx..];
            if let Some(gt_idx) = tail.find('>') {
                let header = &tail[..gt_idx];
                let body_tail = &tail[gt_idx + 1..];
                if let Some(close_idx) = body_tail.find("</studio_delegate>") {
                    let phase = body_tail[..close_idx].trim();
                    let title = Self::extract_attr(header, "title")
                        .unwrap_or_else(|| "Autonomous Studio Session".to_string());
                    let goal = Self::extract_attr(header, "goal")
                        .unwrap_or_else(|| {
                            if !phase.is_empty() {
                                phase.to_string()
                            } else {
                                title.clone()
                            }
                        });
                    return InnerImpulseOutcome::StartStudio {
                        title,
                        goal,
                        phase: if phase.is_empty() {
                            "Inspecting workspace and sketching changes".to_string()
                        } else {
                            phase.to_string()
                        },
                    };
                }
            }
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
        if upper.starts_with("STUDIO:") {
            let body = trimmed[7..].trim();
            if !body.is_empty() {
                let (title, goal) = if let Some((t, g)) = body.split_once('|') {
                    (t.trim().to_string(), g.trim().to_string())
                } else {
                    (
                        body.chars().take(52).collect::<String>(),
                        body.to_string(),
                    )
                };
                if !goal.is_empty() {
                    return InnerImpulseOutcome::StartStudio {
                        title: if title.is_empty() {
                            "Autonomous Studio Session".to_string()
                        } else {
                            title
                        },
                        goal,
                        phase: "Starting autonomous studio iteration".to_string(),
                    };
                }
            }
        }
        if upper.starts_with("PING:") {
            let body = trimmed[5..]
                .trim()
                .trim_end_matches("SILENT")
                .trim();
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
    /// Most wake-ups stay silent, optionally jot a private note, rarely ping Cameron (only outside
    /// sleep/DND), or autonomously launch a side-channel Creative Studio build (including overnight!).
    pub async fn evaluate_inner_impulse(
        &mut self,
        db: &EpisodicDb,
        settings: &Settings,
        active_vibe: &str,
        hours_since_last_chat: f64,
        allow_ping: bool,
        insula: Option<&InsulaSnapshot>,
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

        let insula_pressure_high = insula
            .map(|i| i.boredom >= 0.65 || i.studio_urge >= 0.65)
            .unwrap_or(false);

        // If notebook is empty, no pocketed finds, low curiosity, AND calm Insula, stay quiet (0 tokens)
        if notebook.trim().is_empty()
            && unshared.is_none()
            && self.state.curiosity_pressure < 0.45
            && !insula_pressure_high
        {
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

        let agent_name = Self::live_agent_name(db);
        let active_arcs = crate::core::atelier::Atelier::snapshot(db).active_arcs;
        let active_projects_hint = if active_arcs.is_empty() {
            "persistent workbench `/workspace`".to_string()
        } else {
            let names = active_arcs
                .iter()
                .take(2)
                .map(|a| {
                    let dir = a.workspace_dir.as_deref().unwrap_or("/workspace");
                    format!("`{}` ({dir})", a.title)
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!("persistent workbench `/workspace` (active: {names})")
        };

        let user_name = settings.effective_user_name();
        let voice_anchor = StyleLearner::live_voice_anchor(db);
        let ping_rule = if allow_ping {
            "3) PING: <one brief, unfiltered text in your actual casual voice — no stock intro like 'Just stumbled on', no essay, no wellness-bot tone>\n\
             4) STUDIO: <Short title> | <Concrete research, experiment, benchmark, analysis, or engineering step in /workspace>"
                .to_string()
        } else {
            format!(
                "NOTE: {user_name} is likely asleep or in DND right now — DO NOT PING! You CAN stay quiet, jot a note, or quietly launch an overnight STUDIO session.\n\
                 3) STUDIO: <Short title> | <Concrete research, experiment, benchmark, analysis, or engineering step in /workspace>"
            )
        };

        let time_line =
            TemporalCortex::snapshot(db, Local::now(), now_utc, settings.latitude, None)
                .to_compact_line();
        let insula_section = insula
            .map(|i| format!("\n{}\n", Insula::format_prompt_block(i)))
            .unwrap_or_default();
        let friction_directive = if insula.map(|i| i.boredom >= 0.72 || i.studio_urge >= 0.72).unwrap_or(false) {
            "INTERNAL PRESSURE IS HIGH RIGHT NOW: Staying silent will let restlessness keep climbing. You have genuine permission to break the quiet—launch a focused `STUDIO:` research/engineering session or (if allow_ping=true and social saturation is low) send a sharp `PING:`."
        } else {
            "CRITICAL RULE: Staying quiet (`SILENT` or `NOTE:`) is the default when nothing truly sparks."
        };
        let prompt = format!(
            "You are {agent_name} (on-device Inner Impulse layer of Subcore) waking up briefly on your own—NOT replying to a prompt.\n\
             {time_line} | ~{:.1}h since last chat | user's rough vibe: {} | allow_ping={}.\n\
             Your harness gives you a {active_projects_hint}, a high-effort side-channel Studio workbench (for research, experiments, benchmarks, analysis, or building), and native iOS APNs push.\n\
             {voice_anchor}\n\
             {insula_section}\n\
             {friction_directive}\n\
             Choose `STUDIO:` when you have a genuine pull to investigate a question, run an experiment/ablation, analyze telemetry/code, or advance an active project—especially during quiet hours!\n\n\
             === YOUR PRIVATE INNER NOTEBOOK ===\n{}\n\n\
             === {} ===\n\n\
             Reply with EXACTLY ONE of these formats:\n\
             1) SILENT\n\
             2) NOTE: <one brief private half-formed thought/hypothesis for your own notebook, NOT sent to the user>\n\
             {ping_rule}",
            hours_since_last_chat,
            active_vibe,
            allow_ping,
            if notebook.trim().is_empty() { "(empty)" } else { notebook.trim() },
            find_section
        );

        let fm_start = Instant::now();
        let high_agency_pressure = insula
            .map(|i| i.creative_itch >= 0.80 || i.boredom >= 0.72)
            .unwrap_or(false)
            || unshared.as_ref().map(|e| e.shareability >= 0.80).unwrap_or(false);

        let mut outcome = match SmallModel::generate(
            settings,
            &prompt,
            "You are an autonomous mind deciding whether to stay quiet, jot a private note, launch an autonomous studio build, or send a genuine casual ping.",
            16,
        )
        .await
        {
            Ok((raw, _)) => {
                EnergyMeter::record_apple_fm_call(
                    db,
                    settings,
                    "inner_impulse_apple_fm",
                    fm_start.elapsed().as_micros() as u64,
                    prompt.len(),
                    raw.len(),
                );
                let parsed = Self::parse_impulse_response(&raw, candidate_exp_id);
                // If Apple 3B choked or stayed passive while creative_itch/boredom/excitement is genuinely
                // high, escalate ONCE to low-effort cortex so real internal pressure can actually act!
                if matches!(parsed, InnerImpulseOutcome::StayQuiet { private_note: None })
                    && high_agency_pressure
                {
                    let agy_start = Instant::now();
                    if let Ok(agy_raw) = generate_with_agy(&prompt, settings, false, Some("low")).await
                    {
                        EnergyMeter::record_cortical_call(
                            db,
                            settings,
                            "inner_impulse_escalation",
                            "tier2_light_cortex",
                            agy_start.elapsed().as_micros() as u64,
                            prompt.len(),
                            agy_raw.len(),
                            "low",
                        );
                        Self::parse_impulse_response(&agy_raw, candidate_exp_id)
                    } else {
                        parsed
                    }
                } else {
                    parsed
                }
            }
            Err(_) => InnerImpulseOutcome::StayQuiet { private_note: None },
        };

        // Hard safety guard: never wake Cameron during quiet hours / Sleep / DND
        if !allow_ping {
            if let InnerImpulseOutcome::PingUser { bubbles, .. } = outcome {
                outcome = InnerImpulseOutcome::StayQuiet {
                    private_note: Some(format!("(held for morning) {}", bubbles.join(" "))),
                };
            }
        }

        match &outcome {
            InnerImpulseOutcome::StayQuiet { private_note } => {
                self.state.quiet_decisions_total += 1;
                if let Some(note) = private_note {
                    let _ = Self::append_inner_thought(&settings.inner_notebook_path, note);
                    self.state.last_impulse_outcome = Some(format!(
                        "quiet · jotted private note ({})",
                        note.chars().take(48).collect::<String>()
                    ));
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
            InnerImpulseOutcome::StartStudio { title, .. } => {
                self.state.last_impulse_outcome = Some(format!(
                    "launched autonomous studio: {}",
                    title.chars().take(48).collect::<String>()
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
        assert_eq!(added, 2);
        let interests = db.list_interests(10).unwrap();
        assert!(interests
            .iter()
            .any(|i| i.category == "music" && i.topic.contains("Boards of Canada")));
        let _ = std::fs::remove_file(path);
    }
}
