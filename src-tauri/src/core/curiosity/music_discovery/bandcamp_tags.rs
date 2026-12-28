use serde_json::Value;

use crate::core::curiosity::{content_gate, RawForageHit};
use crate::db::EpisodicDb;

const BANDCAMP_DISCOVER_URL: &str = "https://bandcamp.com/api/discover/1/discover_web";

/// Minimum Bandcamp catalog depth for a tag to qualify as a real music scene/subgenre
/// rather than a 1–2 release keyword-literalism fluke.
pub(super) const MIN_SCENE_TAG_RELEASES: u64 = 25;

/// Open-web music scene seeds used when an unscoped exploration action (e.g. `explore_novelty`,
/// `music_dig`) arrives without a concrete music interest, routing into Bandcamp/NTS/blogroll
/// crates instead of literal catalog searches.
pub(super) const CURATED_SCENE_SEEDS: &[&str] = &[
    "ambient electronic and experimental",
    "spiritual jazz",
    "dub techno",
    "tape loops",
    "kankyo ongaku",
    "post-punk",
    "field recordings",
    "krautrock",
];

pub(super) fn curated_scene_seed(forage_count: u64) -> &'static str {
    CURATED_SCENE_SEEDS[(forage_count as usize) % CURATED_SCENE_SEEDS.len()]
}

const MULTIWORD_TAG_MAP: &[(&str, &str)] = &[
    ("modular synth", "modular-synth"), ("minimal synth", "minimal-synth"),
    ("dark ambient", "dark-ambient"), ("tape loops", "tape-loops"), ("tape loop", "tape-loops"),
    ("field recordings", "field-recordings"), ("field recording", "field-recordings"),
    ("musique concrete", "musique-concrete"), ("dub techno", "dub-techno"),
    ("ambient dub", "ambient-dub"), ("spiritual jazz", "spiritual-jazz"),
    ("free jazz", "free-jazz"), ("ethio-jazz", "ethio-jazz"), ("dream pop", "dream-pop"),
    ("post-punk", "post-punk"), ("post punk", "post-punk"), ("post-rock", "post-rock"),
    ("post rock", "post-rock"), ("math rock", "math-rock"), ("space rock", "space-rock"),
    ("trip-hop", "trip-hop"), ("trip hop", "trip-hop"), ("new age", "new-age"),
    ("hip-hop", "hip-hop"), ("hip hop", "hip-hop"), ("boom bap", "boom-bap"),
    ("modern composition", "modern-classical"), ("modern classical", "modern-classical"),
    ("avant-garde", "avant-garde"), ("avant garde", "avant-garde"),
    ("kankyo ongaku", "kankyo-ongaku"), ("kankyo", "kankyo-ongaku"),
    ("synth-pop", "synth-pop"), ("synth pop", "synth-pop"), ("drum and bass", "drum-and-bass"),
    ("lo-fi", "lo-fi"), ("music and production", "electronic"),
];

const SINGLE_TAG_MAP: &[(&str, &str)] = &[
    ("ambient", "ambient"), ("experimental", "experimental"), ("electronic", "electronic"),
    ("jazz", "jazz"), ("shoegaze", "shoegaze"), ("krautrock", "krautrock"),
    ("kosmische", "kosmische"), ("dub", "dub"), ("techno", "techno"), ("house", "house"),
    ("folk", "folk"), ("psychedelic", "psychedelic"), ("psych", "psychedelic"), ("drone", "drone"),
    ("minimal", "minimal"), ("minimalism", "minimal"), ("synth", "synth"),
    ("modular", "modular-synth"), ("soundscape", "soundscape"), ("indie", "indie"),
    ("punk", "punk"), ("metal", "metal"), ("soul", "soul"), ("funk", "funk"),
    ("afrobeat", "afrobeat"), ("cumbia", "cumbia"), ("bossa", "bossa-nova"), ("idm", "idm"),
    ("jungle", "jungle"), ("dnb", "drum-and-bass"), ("grime", "grime"), ("garage", "uk-garage"),
    ("breakbeat", "breakbeat"), ("footwork", "footwork"), ("blues", "blues"),
    ("classical", "classical"), ("downtempo", "downtempo"), ("electro", "electro"),
    ("electroacoustic", "electroacoustic"), ("slowcore", "slowcore"), ("coldwave", "coldwave"),
    ("synthwave", "synthwave"), ("vaporwave", "vaporwave"), ("rock", "rock"),
    ("country", "country"), ("noise", "noise"),
];

#[derive(Debug, Clone)]
pub(super) struct BandcampRelease {
    pub title: String,
    pub artist: String,
    pub label: String,
    pub location: String,
    pub featured_track: String,
    pub release_year: String,
    pub track_count: u64,
    pub url: String,
    pub image_url: Option<String>,
}

fn contains_phrase(haystack_low: &str, phrase: &str) -> bool {
    haystack_low == phrase
        || haystack_low.starts_with(&format!("{phrase} "))
        || haystack_low.ends_with(&format!(" {phrase}"))
        || haystack_low.contains(&format!(" {phrase} "))
}

/// Map a sanitized scene/genre query to normalized Bandcamp Discover tag slugs,
/// ordered from most specific multi-word subgenres to broader scene tags.
pub(super) fn derive_bandcamp_tag_slugs(clean_query: &str) -> Vec<String> {
    let low = clean_query.trim().to_ascii_lowercase();
    let mut slugs: Vec<String> = Vec::new();
    for (needle, slug) in MULTIWORD_TAG_MAP {
        if contains_phrase(&low, needle) && !slugs.iter().any(|s| s == slug) {
            slugs.push((*slug).to_string());
        }
    }
    let toks = content_gate::word_tokens(&low);
    for (needle, slug) in SINGLE_TAG_MAP {
        if toks.iter().any(|t| t == needle) && !slugs.iter().any(|s| s == slug) {
            slugs.push((*slug).to_string());
        }
    }
    slugs
}

fn clean_bandcamp_url(raw: &str) -> String {
    raw.split('?').next().unwrap_or(raw).trim().to_string()
}

pub(super) fn parse_bandcamp_discover_response(json: &Value) -> (u64, Vec<BandcampRelease>) {
    let result_count = json.get("resultCount").and_then(|v| v.as_u64()).unwrap_or(0);
    let Some(arr) = json.get("results").and_then(|v| v.as_array()) else {
        return (result_count, Vec::new());
    };
    let releases = arr
        .iter()
        .filter_map(|item| {
            let title = item.get("title").and_then(|v| v.as_str()).unwrap_or("").trim();
            let artist = item
                .get("album_artist")
                .or_else(|| item.get("band_name"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let raw_url = item.get("item_url").and_then(|v| v.as_str()).unwrap_or("").trim();
            if title.is_empty() || artist.is_empty() || !raw_url.starts_with("http") {
                return None;
            }
            let url = clean_bandcamp_url(raw_url);
            let band_name = item.get("band_name").and_then(|v| v.as_str()).unwrap_or("").trim();
            let label = if !band_name.is_empty() && !band_name.eq_ignore_ascii_case(artist) {
                band_name.to_string()
            } else {
                String::new()
            };
            let location = item.get("band_location").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let featured_track = item
                .get("featured_track")
                .and_then(|ft| ft.get("title"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let release_year = item
                .get("release_date")
                .and_then(|v| v.as_str())
                .and_then(|d| d.split_whitespace().find(|tok| tok.len() == 4 && tok.chars().all(|c| c.is_ascii_digit())))
                .unwrap_or("")
                .to_string();
            let track_count = item.get("track_count").and_then(|v| v.as_u64()).unwrap_or(0);
            let image_url = item
                .get("item_image_id")
                .and_then(|v| v.as_u64())
                .filter(|&id| id > 0)
                .map(|id| format!("https://f4.bcbits.com/img/a{id}_10.jpg"));
            Some(BandcampRelease {
                title: title.to_string(),
                artist: artist.to_string(),
                label,
                location,
                featured_track,
                release_year,
                track_count,
                url,
                image_url,
            })
        })
        .collect();
    (result_count, releases)
}

pub(super) fn format_bandcamp_tag_hit(
    tag_slug: &str,
    slice: &str,
    result_count: u64,
    releases: &[BandcampRelease],
    db: &EpisodicDb,
) -> Option<RawForageHit> {
    if result_count < MIN_SCENE_TAG_RELEASES || releases.is_empty() {
        return None;
    }
    let (lead_idx, lead) = releases.iter().enumerate().find(|(_, r)| {
        let cand_title = format!("Bandcamp #{tag_slug}: {} — {}", r.artist, r.title);
        !db.has_experience_title_or_url(&cand_title, Some(&r.url))
    })?;

    let hit_title = format!("Bandcamp #{tag_slug}: {} — {}", lead.artist, lead.title);
    let mut meta: Vec<String> = Vec::new();
    if !lead.label.is_empty() { meta.push(format!("label: {}", lead.label)); }
    if !lead.location.is_empty() { meta.push(lead.location.clone()); }
    if !lead.release_year.is_empty() { meta.push(lead.release_year.clone()); }
    if lead.track_count > 1 { meta.push(format!("{} tracks", lead.track_count)); }
    let meta_str = if meta.is_empty() { String::new() } else { format!(" ({})", meta.join(" · ")) };
    let track_note = if lead.featured_track.is_empty() {
        String::new()
    } else {
        format!("Featured track: \"{}\"\n", lead.featured_track)
    };

    let neighbor_lines: Vec<String> = releases
        .iter()
        .enumerate()
        .filter(|(idx, _)| *idx != lead_idx)
        .take(5)
        .map(|(_, r)| {
            let imprint = if r.label.is_empty() { String::new() } else { format!(" [{}]", r.label) };
            let loc = if r.location.is_empty() { String::new() } else { format!(" · {}", r.location) };
            format!("- {} — \"{}\"{imprint}{loc}", r.artist, r.title)
        })
        .collect();
    let neighbors_section = if neighbor_lines.is_empty() {
        String::new()
    } else {
        format!("Other independent releases in #{tag_slug}:\n{}", neighbor_lines.join("\n"))
    };
    let full_text = format!(
        "Bandcamp #{tag_slug} ({slice}, {result_count} catalog releases)\n\
         Lead release: {} — \"{}\"{meta_str}\n{track_note}{neighbors_section}",
        lead.artist, lead.title
    );
    let excerpt = format!(
        "Bandcamp #{tag_slug}: {} — \"{}\"{meta_str}{}",
        lead.artist,
        lead.title,
        if lead.featured_track.is_empty() {
            String::new()
        } else {
            format!(" · track: \"{}\"", lead.featured_track)
        }
    );

    Some(RawForageHit {
        source: "bandcamp_tag".to_string(),
        mode: "music_dig".to_string(),
        title: hit_title.chars().take(120).collect(),
        url: Some(lead.url.clone()),
        image_url: lead.image_url.clone(),
        local_image_path: None,
        excerpt: excerpt.chars().take(440).collect(),
        full_page_text: Some(full_text.chars().take(2800).collect()),
        shareability: 0.87,
    })
}

pub(super) async fn fetch_bandcamp_tag_discovery(
    client: &reqwest::Client,
    clean_query: &str,
    forage_count: u64,
    db: &EpisodicDb,
) -> Option<RawForageHit> {
    let slugs = derive_bandcamp_tag_slugs(clean_query);
    if slugs.is_empty() {
        return None;
    }
    let slice = if (forage_count / 3) % 2 == 0 { "top" } else { "new" };
    let start_idx = if slugs[0].contains('-') || slugs.len() == 1 {
        0
    } else {
        (forage_count as usize) % slugs.len()
    };
    for offset in 0..slugs.len().min(2) {
        let slug = &slugs[(start_idx + offset) % slugs.len()];
        let payload = serde_json::json!({
            "category_id": 0,
            "tag_norm_names": [slug],
            "geoname_id": 0,
            "slice": slice,
            "time_facet_id": Value::Null,
            "size": 10,
            "include_result_types": ["a", "s"],
        });
        let Ok(resp) = client.post(BANDCAMP_DISCOVER_URL).json(&payload).send().await else { continue; };
        if !resp.status().is_success() { continue; }
        let Ok(json) = resp.json::<Value>().await else { continue; };
        let (result_count, releases) = parse_bandcamp_discover_response(&json);
        if let Some(hit) = format_bandcamp_tag_hit(slug, slice, result_count, &releases, db) {
            return Some(hit);
        }
    }
    None
}
