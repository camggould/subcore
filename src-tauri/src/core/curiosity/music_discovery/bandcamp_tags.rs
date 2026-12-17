use serde_json::Value;

use crate::core::curiosity::{content_gate, RawForageHit};
use crate::db::EpisodicDb;

const BANDCAMP_DISCOVER_URL: &str = "https://bandcamp.com/api/discover/1/discover_web";

/// Minimum Bandcamp catalog depth for a tag to qualify as a real music scene/subgenre
/// rather than a 1–2 release keyword-literalism fluke (e.g. non-music nouns).
pub(super) const MIN_SCENE_TAG_RELEASES: u64 = 25;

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
    let result_count = json
        .get("resultCount")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let Some(arr) = json.get("results").and_then(|v| v.as_array()) else {
        return (result_count, Vec::new());
    };
    let releases = arr
        .iter()
        .filter_map(|item| {
            let title = item.get("title").and_then(|v| v.as_str()).unwrap_or("").trim();
            let raw_url = item.get("itemUrl").and_then(|v| v.as_str()).unwrap_or("").trim();
            if title.is_empty() || !raw_url.starts_with("http") {
                return None;
            }
            let band_name = item.get("bandName").and_then(|v| v.as_str()).unwrap_or("").trim();
            let player_artist = item
                .get("playerData")
                .and_then(|p| p.get("artistName"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let album_artist = item
                .get("albumArtist")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let artist = if !album_artist.is_empty() {
                album_artist
            } else if !player_artist.is_empty() {
                player_artist
            } else {
                band_name
            };
            if artist.is_empty() {
                return None;
            }
            let label = if !band_name.is_empty() && !band_name.eq_ignore_ascii_case(artist) {
                band_name.to_string()
            } else {
                String::new()
            };
            let featured_track = item
                .get("playerData")
                .and_then(|p| p.get("title"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let location = item
                .get("bandLocation")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let release_year: String = item
                .get("releaseDate")
                .and_then(|v| v.as_str())
                .map(|s| s.chars().take(4).collect())
                .unwrap_or_default();
            let track_count = item.get("trackCount").and_then(|v| v.as_u64()).unwrap_or(0);
            let image_url = item
                .get("primaryImage")
                .and_then(|m| m.get("imageId"))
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
                url: clean_bandcamp_url(raw_url),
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
    let lead_idx = releases.iter().position(|r| {
        let cand_title = format!("Bandcamp [{tag_slug}]: {} — {}", r.artist, r.title);
        !db.has_experience_title_or_url(&cand_title, Some(&r.url))
    })?;
    let lead = &releases[lead_idx];
    let hit_title = format!("Bandcamp [{tag_slug}]: {} — {}", lead.artist, lead.title);

    let mut meta_parts: Vec<String> = Vec::new();
    if !lead.label.is_empty() {
        meta_parts.push(format!("label: {}", lead.label));
    }
    if !lead.location.is_empty() {
        meta_parts.push(lead.location.clone());
    }
    if !lead.release_year.is_empty() {
        meta_parts.push(lead.release_year.clone());
    }
    if lead.track_count > 0 {
        meta_parts.push(format!("{} tracks", lead.track_count));
    }
    let meta_str = if meta_parts.is_empty() {
        String::new()
    } else {
        format!(" ({})", meta_parts.join(" · "))
    };
    let track_note = if lead.featured_track.is_empty() {
        String::new()
    } else {
        format!("Featured track: \"{}\"\n", lead.featured_track)
    };

    let mut neighbor_lines: Vec<String> = Vec::new();
    for (idx, r) in releases.iter().enumerate() {
        if idx == lead_idx {
            continue;
        }
        let imprint = if r.label.is_empty() {
            String::new()
        } else {
            format!(" [{}]", r.label)
        };
        let loc = if r.location.is_empty() {
            String::new()
        } else {
            format!(" · {}", r.location)
        };
        let feat = if r.featured_track.is_empty() {
            String::new()
        } else {
            format!(" — track: \"{}\"", r.featured_track)
        };
        neighbor_lines.push(format!("- {} — \"{}\"{imprint}{loc}{feat}", r.artist, r.title));
        if neighbor_lines.len() >= 5 {
            break;
        }
    }

    let neighbors_section = if neighbor_lines.is_empty() {
        String::new()
    } else {
        format!(
            "Other independent releases in the #{tag_slug} scene:\n{}",
            neighbor_lines.join("\n")
        )
    };
    let full_text = format!(
        "Bandcamp #{tag_slug} ({slice}, {result_count} catalog releases)\n\
         Lead release: {} — \"{}\"{meta_str}\n\
         {track_note}{neighbors_section}",
        lead.artist, lead.title
    );
    let excerpt = format!(
        "Bandcamp #{tag_slug}: {} — \"{}\"{meta_str}{}",
        lead.artist,
        lead.title,
        if lead.featured_track.is_empty() {
            String::new()
        } else {
            format!(" · featured track: \"{}\"", lead.featured_track)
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
    // Preserve multi-word subgenre priority when index 0 contains '-', otherwise rotate broad tags.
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
        let Ok(resp) = client
            .post(BANDCAMP_DISCOVER_URL)
            .json(&payload)
            .send()
            .await
        else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(json) = resp.json::<Value>().await else {
            continue;
        };
        let (result_count, releases) = parse_bandcamp_discover_response(&json);
        if let Some(hit) = format_bandcamp_tag_hit(slug, slice, result_count, &releases, db) {
            return Some(hit);
        }
    }
    None
}
