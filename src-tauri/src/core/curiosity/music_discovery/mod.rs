mod bandcamp_tags;
mod radio_label;
#[cfg(test)]
mod tests;

use std::collections::HashSet;

use super::{content_gate, query_relevance, scrape_gate, CuriosityEngine, RawForageHit};
use crate::core::sandbox::extract_readable_text_from_html;
use crate::db::EpisodicDb;

/// Open-web, system-agnostic music discovery driven by curated radio co-play crates (NTS),
/// record-label lineage + DJ liner notes (KEXP), and an independent music blogroll RSS ring.
///
/// Replaces raw iTunes keyword lookup as the primary music discovery path so artist seeds pivot
/// to neighboring crates/label-mates and scene queries pull human-curated mixes & criticism.

const MUSIC_BLOGROLL_FEEDS: &[(&str, &str)] = &[
    ("bandcamp_daily", "https://daily.bandcamp.com/feed"),
    ("aquarium_drunkard", "https://aquariumdrunkard.com/feed/"),
    ("the_quietus", "https://thequietus.com/feed/"),
    ("a_closer_listen", "https://acloserlisten.com/feed/"),
    ("foxy_digitalis", "https://foxydigitalis.zone/feed/"),
    ("post_trash", "https://post-trash.com/news?format=rss"),
];

pub(super) fn curated_scene_seed(forage_count: u64) -> &'static str {
    bandcamp_tags::curated_scene_seed(forage_count)
}

pub(super) const SCENE_OR_GENRE_KEYWORDS: &[&str] = &[
    "ambient", "dark ambient", "electronic", "experimental", "jazz", "spiritual jazz", "free jazz",
    "shoegaze", "slowcore", "post-punk", "post-rock", "math rock", "space rock",
    "krautrock", "kosmische", "dub", "dub techno", "techno", "house", "hip-hop", "hip hop",
    "boom bap", "trip-hop", "folk", "psych", "psychedelic", "drone", "minimal", "minimalism",
    "minimal synth", "coldwave", "synth", "synth-pop", "synthwave", "modular", "tape loop",
    "tape loops", "field recording", "field recordings", "soundscape", "electroacoustic",
    "musique concrete", "modern composition", "modern classical", "indie", "punk", "metal",
    "soul", "funk", "afrobeat", "ethio-jazz", "cumbia", "bossa", "kankyo", "kankyo ongaku",
    "new age", "idm", "jungle", "dnb", "drum and bass", "grime", "garage", "breakbeat",
    "footwork", "lo-fi", "vaporwave", "blues", "country", "classical", "music and production",
    "downtempo", "dream pop", "rock", "electro", "noise", "avant-garde",
];

pub(super) const LABEL_HINT_SUFFIXES: &[&str] = &[
    " label", " imprint", " recordings", " records", " tapes", " catalog", " editions",
];

const BLOGROLL_HOUSEKEEPING_TITLES: &[&str] = &[
    "gift membership", "last order dates", "annual membership", "donate now",
    "support us", "merch store", "subscriber newsletter", "pledge drive",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MusicQueryKind {
    ArtistOrSpecific,
    SceneOrGenre,
    LabelOrImprint,
}

pub(super) fn strip_music_suffix(raw: &str) -> String {
    let mut cur = raw.trim().to_string();
    let suffixes = [" music", " songs", " tracks", " discography", " playlist", " album", " albums"];
    loop {
        let low = cur.to_ascii_lowercase();
        let next = suffixes.iter().find_map(|suf| {
            low.strip_suffix(suf).map(|_| cur[..cur.len() - suf.len()].trim().to_string())
        });
        match next {
            Some(s) if !s.is_empty() && s.len() < cur.len() => cur = s,
            _ => break,
        }
    }
    cur
}

pub(super) fn classify_music_query(clean_query: &str) -> MusicQueryKind {
    let low = clean_query.to_ascii_lowercase();
    let matches_scene = SCENE_OR_GENRE_KEYWORDS.iter().any(|kw| {
        low == *kw
            || low.starts_with(&format!("{kw} "))
            || low.ends_with(&format!(" {kw}"))
            || low.contains(&format!(" {kw} "))
    });
    if matches_scene
        && ![" label", " imprint", " records", " catalog", " editions"]
            .iter()
            .any(|s| low.ends_with(s) || low.contains(&format!("{s} ")))
    {
        return MusicQueryKind::SceneOrGenre;
    }
    if LABEL_HINT_SUFFIXES.iter().any(|s| low.ends_with(s) || low.contains(&format!("{s} "))) {
        return MusicQueryKind::LabelOrImprint;
    }
    if matches_scene {
        return MusicQueryKind::SceneOrGenre;
    }
    MusicQueryKind::ArtistOrSpecific
}

pub(super) fn query_anchor_tokens(query: &str) -> Vec<String> {
    content_gate::word_tokens(query)
        .into_iter()
        .filter(|t| !content_gate::is_stopword(t) && !content_gate::is_itunes_collision(t))
        .collect()
}

pub(super) fn text_matches_anchors(text: &str, anchors: &[String]) -> bool {
    if anchors.is_empty() {
        return false;
    }
    let toks: HashSet<String> = content_gate::word_tokens(text).into_iter().collect();
    let hits = anchors.iter().filter(|a| toks.contains(*a)).count();
    if anchors.len() <= 2 { hits == anchors.len() } else { hits >= 2 && hits * 3 >= anchors.len() * 2 }
}

pub(super) fn extract_xml_categories(block: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = block;
    while let Some(pos) = rest.find("<category") {
        let after_open = &rest[pos + "<category".len()..];
        let Some(gt) = after_open.find('>') else { break; };
        let body = &after_open[gt + 1..];
        let Some(end) = body.find("</category>") else { break; };
        let raw = body[..end].trim();
        let cleaned = raw
            .strip_prefix("<![CDATA[")
            .and_then(|s| s.strip_suffix("]]>"))
            .unwrap_or(raw)
            .replace("&amp;", "&")
            .replace("&#038;", "&")
            .trim()
            .to_string();
        if !cleaned.is_empty() && !out.contains(&cleaned) {
            out.push(cleaned);
        }
        rest = &body[end + "</category>".len()..];
    }
    out
}

pub(super) fn blogroll_item_matches_query(
    clean_query: &str,
    kind: MusicQueryKind,
    title: &str,
    categories: &[String],
    description: &str,
) -> bool {
    let title_low = title.to_ascii_lowercase();
    if BLOGROLL_HOUSEKEEPING_TITLES.iter().any(|h| title_low.contains(h)) {
        return false;
    }
    let cat_text = categories.join(" ");
    let header_toks: HashSet<String> =
        content_gate::word_tokens(&format!("{title} {cat_text}")).into_iter().collect();

    if kind == MusicQueryKind::SceneOrGenre {
        // Require exact scene/genre word matches (never generic "music" or 6-char prefix collisions
        // like "experimental" -> "experienced" on unrelated holiday mixtapes).
        let scene_anchors: Vec<String> = query_anchor_tokens(clean_query)
            .into_iter()
            .filter(|t| {
                SCENE_OR_GENRE_KEYWORDS
                    .iter()
                    .any(|kw| kw == t || kw.split([' ', '-']).any(|p| p == t))
            })
            .collect();
        let anchors = if scene_anchors.is_empty() {
            query_anchor_tokens(clean_query)
        } else {
            scene_anchors
        };
        if anchors.is_empty() {
            return false;
        }
        if anchors.iter().any(|a| header_toks.contains(a)) {
            return true;
        }
        let desc_toks: HashSet<String> = content_gate::word_tokens(description).into_iter().collect();
        let desc_hits = anchors.iter().filter(|a| desc_toks.contains(*a)).count();
        return desc_hits >= 2 || (anchors.len() == 1 && desc_hits == 1);
    }

    let mut candidate_queries = vec![clean_query.to_string()];
    if kind == MusicQueryKind::LabelOrImprint {
        let low = clean_query.to_ascii_lowercase();
        for suf in [" label", " imprint", " catalog"] {
            if low.ends_with(suf) {
                let trimmed = clean_query[..clean_query.len() - suf.len()].trim();
                if !trimmed.is_empty() {
                    candidate_queries.push(trimmed.to_string());
                }
            }
        }
    }
    let combined = format!("{title} {cat_text} {description}");
    candidate_queries.iter().any(|q| {
        let anchors = query_anchor_tokens(q);
        text_matches_anchors(&combined, &anchors)
    })
}

async fn fetch_music_blogroll_rss(
    client: &reqwest::Client,
    clean_query: &str,
    kind: MusicQueryKind,
    forage_count: u64,
    db: &EpisodicDb,
) -> Option<RawForageHit> {
    let start_idx = (forage_count as usize) % MUSIC_BLOGROLL_FEEDS.len();
    for offset in 0..MUSIC_BLOGROLL_FEEDS.len() {
        let (source_name, feed_url) = MUSIC_BLOGROLL_FEEDS[(start_idx + offset) % MUSIC_BLOGROLL_FEEDS.len()];
        let Ok(resp) = client.get(feed_url).send().await else { continue; };
        if !resp.status().is_success() { continue; }
        let Ok(xml) = resp.text().await else { continue; };
        for item_chunk in xml.split("<item>").skip(1).take(18) {
            let item = item_chunk.split("</item>").next().unwrap_or(item_chunk);
            let Some(title) = CuriosityEngine::extract_xml_tag(item, "title") else { continue; };
            let Some(link) = CuriosityEngine::extract_xml_tag(item, "link") else { continue; };
            if !link.starts_with("http") || db.has_experience_title_or_url(&title, Some(&link)) {
                continue;
            }
            let desc = CuriosityEngine::extract_xml_tag(item, "description").unwrap_or_default();
            let cats = extract_xml_categories(item);
            if !blogroll_item_matches_query(clean_query, kind, &title, &cats, &desc) {
                continue;
            }
            let prose = match CuriosityEngine::fetch_webpage_prose(client, &link).await {
                Some(p) => p,
                None => {
                    let encoded = CuriosityEngine::extract_xml_tag(item, "content:encoded")
                        .unwrap_or_default();
                    let extracted = extract_readable_text_from_html(&encoded, 3000);
                    if extracted.len() >= 180 && !scrape_gate::is_nav_chrome_or_shell(&extracted) {
                        extracted
                    } else {
                        continue;
                    }
                }
            };
            if !scrape_gate::gate_webpage_prose(&title, Some(&prose)) { continue; }
            let full_text = if cats.is_empty() { prose.clone() } else { format!("Tags: {}\n{prose}", cats.join(", ")) };
            return Some(RawForageHit {
                source: source_name.to_string(),
                mode: "music_dig".to_string(),
                title: title.chars().take(120).collect(),
                url: Some(link),
                image_url: None,
                local_image_path: None,
                excerpt: prose.chars().take(440).collect(),
                full_page_text: Some(full_text.chars().take(2800).collect()),
                shareability: 0.86,
            });
        }
    }
    None
}

/// Discover music via human-curated radio co-play crates (NTS), record-label lineage (KEXP),
/// and independent music blogroll RSS feeds — never raw iTunes keyword lookups first.
/// Falls back to iTunes only when `apple_music_allowed` is true, the query is a specific artist,
/// and all open-web curation pillars return no unseen hit.
pub(super) async fn discover_music_artifact(
    client: &reqwest::Client,
    raw_topic: &str,
    forage_count: u64,
    apple_music_allowed: bool,
    db: &EpisodicDb,
) -> Option<RawForageHit> {
    if content_gate::is_bare_novelty_or_action_query(raw_topic) {
        return None;
    }
    let stripped = strip_music_suffix(raw_topic);
    let clean_q = content_gate::sanitize_query(&stripped, true)?;
    let _ = query_relevance::analyze_query_context(&clean_q, true)?;
    let kind = classify_music_query(&clean_q);

    match kind {
        MusicQueryKind::SceneOrGenre => {
            match forage_count % 3 {
                0 => {
                    if let Some(hit) = bandcamp_tags::fetch_bandcamp_tag_discovery(client, &clean_q, forage_count, db).await {
                        return Some(hit);
                    }
                    if let Some(hit) = radio_label::fetch_nts_radio_discovery(client, &clean_q, kind, db).await {
                        return Some(hit);
                    }
                    fetch_music_blogroll_rss(client, &clean_q, kind, forage_count, db).await
                }
                1 => {
                    if let Some(hit) = radio_label::fetch_nts_radio_discovery(client, &clean_q, kind, db).await {
                        return Some(hit);
                    }
                    if let Some(hit) = bandcamp_tags::fetch_bandcamp_tag_discovery(client, &clean_q, forage_count, db).await {
                        return Some(hit);
                    }
                    fetch_music_blogroll_rss(client, &clean_q, kind, forage_count, db).await
                }
                _ => {
                    if let Some(hit) = fetch_music_blogroll_rss(client, &clean_q, kind, forage_count, db).await {
                        return Some(hit);
                    }
                    if let Some(hit) = bandcamp_tags::fetch_bandcamp_tag_discovery(client, &clean_q, forage_count, db).await {
                        return Some(hit);
                    }
                    radio_label::fetch_nts_radio_discovery(client, &clean_q, kind, db).await
                }
            }
        }
        MusicQueryKind::LabelOrImprint => {
            if let Some(hit) = radio_label::fetch_kexp_label_discovery(client, &clean_q, kind, db).await {
                return Some(hit);
            }
            if let Some(hit) = fetch_music_blogroll_rss(client, &clean_q, kind, forage_count, db).await {
                return Some(hit);
            }
            radio_label::fetch_nts_radio_discovery(client, &clean_q, kind, db).await
        }
        MusicQueryKind::ArtistOrSpecific => {
            if forage_count % 2 == 0 {
                if let Some(hit) = radio_label::fetch_nts_radio_discovery(client, &clean_q, kind, db).await {
                    return Some(hit);
                }
                if let Some(hit) = radio_label::fetch_kexp_label_discovery(client, &clean_q, kind, db).await {
                    return Some(hit);
                }
            } else {
                if let Some(hit) = radio_label::fetch_kexp_label_discovery(client, &clean_q, kind, db).await {
                    return Some(hit);
                }
                if let Some(hit) = radio_label::fetch_nts_radio_discovery(client, &clean_q, kind, db).await {
                    return Some(hit);
                }
            }
            if let Some(hit) = fetch_music_blogroll_rss(client, &clean_q, kind, forage_count, db).await {
                return Some(hit);
            }
            if apple_music_allowed {
                return CuriosityEngine::fetch_itunes_music_graph(client, &clean_q, db).await;
            }
            None
        }
    }
}
