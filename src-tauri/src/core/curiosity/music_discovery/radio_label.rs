use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::{
    query_anchor_tokens, text_matches_anchors, MusicQueryKind, LABEL_HINT_SUFFIXES,
};
use crate::core::curiosity::{content_gate, CuriosityEngine, RawForageHit};
use crate::db::EpisodicDb;

const GENERIC_MAJOR_LABELS: &[&str] = &[
    "sony", "universal", "warner", "emi", "capitol", "columbia", "geffen", "republic",
    "interscope", "atlantic", "mca", "rca", "island", "def jam", "virgin", "polydor",
    "epic", "arista", "decca", "mercury", "verve", "parlophone",
];

const NON_LABEL_PLACEHOLDERS: &[&str] = &[
    "", "[no label]", "no label", "self-released", "self released", "unsigned", "none",
    "unknown", "independent", "not on label",
];

#[derive(Debug, Clone)]
pub(super) struct NtsTrack {
    pub artist: String,
    pub title: String,
}

#[derive(Debug, Clone)]
pub(super) struct KexpPlay {
    pub artist: String,
    pub song: String,
    pub album: String,
    pub year: String,
    pub labels: Vec<String>,
    pub comment: String,
    pub show_id: Option<u64>,
}

fn artist_has_any_anchor(artist: &str, anchors: &[String]) -> bool {
    let toks: HashSet<String> = content_gate::word_tokens(artist).into_iter().collect();
    anchors.iter().any(|a| toks.contains(a))
}

pub(super) fn nts_tracklist_find_seed(tracks: &[NtsTrack], anchors: &[String]) -> Option<usize> {
    if anchors.is_empty() {
        return None;
    }
    // Require artist-anchored matching so non-music nouns (e.g. "cheesesteak", "bernini")
    // cannot trigger false-positive crates purely by colliding with a random song title.
    tracks.iter().position(|t| {
        text_matches_anchors(&t.artist, anchors)
            || (anchors.len() >= 2
                && artist_has_any_anchor(&t.artist, anchors)
                && text_matches_anchors(&format!("{} {}", t.artist, t.title), anchors))
    })
}

fn nts_episode_matches_scene(name: &str, genres: &[String], desc: &str, anchors: &[String]) -> bool {
    if anchors.is_empty() {
        return false;
    }
    let header_toks: HashSet<String> =
        content_gate::word_tokens(&format!("{name} {}", genres.join(" "))).into_iter().collect();
    let body_toks: HashSet<String> = content_gate::word_tokens(desc).into_iter().collect();
    let header_hits = anchors.iter().filter(|a| header_toks.contains(*a)).count();
    let total_hits = anchors.iter().filter(|a| header_toks.contains(*a) || body_toks.contains(*a)).count();
    header_hits >= 1 || total_hits >= 2
}

#[allow(clippy::too_many_arguments)]
pub(super) fn format_nts_hit(
    seed_query: &str,
    ep_name: &str,
    location: &str,
    genres: &[String],
    desc: &str,
    episode_url: String,
    image_url: Option<String>,
    tracks: &[NtsTrack],
    seed_idx: Option<usize>,
) -> Option<RawForageHit> {
    let seed_artist_low = seed_idx
        .and_then(|i| tracks.get(i))
        .map(|t| t.artist.to_ascii_lowercase())
        .unwrap_or_default();
    let neighbors: Vec<&NtsTrack> = tracks
        .iter()
        .filter(|t| {
            !t.artist.is_empty()
                && !t.title.is_empty()
                && (seed_artist_low.is_empty() || t.artist.to_ascii_lowercase() != seed_artist_low)
        })
        .take(16)
        .collect();
    if neighbors.len() < 2 {
        return None;
    }
    let title = if location.is_empty() {
        format!("NTS: {ep_name}")
    } else {
        format!("NTS: {ep_name} ({location})")
    };
    let genre_line = if genres.is_empty() { String::new() } else { format!("Genres / Scene: {}\n", genres.join(", ")) };
    let desc_trim = desc.trim();
    let desc_line = if desc_trim.is_empty() {
        String::new()
    } else {
        format!("Show notes: {}\n", desc_trim.chars().take(360).collect::<String>())
    };
    let seed_line = seed_idx
        .and_then(|i| tracks.get(i))
        .map(|t| format!("Matched in crate: {} — \"{}\"\n", t.artist, t.title))
        .unwrap_or_default();
    let track_lines: Vec<String> =
        neighbors.iter().map(|t| format!("- {} — \"{}\"", t.artist, t.title)).collect();
    let full_text = format!(
        "NTS Radio curated episode for \"{seed_query}\": {title}\n\
         {genre_line}{desc_line}{seed_line}Neighboring tracks from the same radio crate:\n{}",
        track_lines.join("\n")
    );
    let excerpt = format!(
        "{}{}Crate neighbors: {}",
        if genres.is_empty() { String::new() } else { format!("[{}] ", genres.join(" · ")) },
        if desc_trim.is_empty() {
            String::new()
        } else {
            format!("{} — ", desc_trim.chars().take(120).collect::<String>())
        },
        track_lines.iter().take(4).cloned().collect::<Vec<_>>().join(" | ")
    );
    Some(RawForageHit {
        source: "nts_radio".to_string(),
        mode: "music_dig".to_string(),
        title: title.chars().take(120).collect(),
        url: Some(episode_url),
        image_url,
        local_image_path: None,
        excerpt: excerpt.chars().take(440).collect(),
        full_page_text: Some(full_text.chars().take(2800).collect()),
        shareability: 0.86,
    })
}

fn is_valid_label(label: &str) -> bool {
    let low = label.trim().to_ascii_lowercase();
    !low.is_empty() && !NON_LABEL_PLACEHOLDERS.contains(&low.as_str())
}

pub(super) fn pick_distinctive_label(plays: &[KexpPlay]) -> Option<String> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut canonical: HashMap<String, String> = HashMap::new();
    for p in plays {
        for raw in &p.labels {
            let trimmed = raw.trim();
            if !is_valid_label(trimmed) {
                continue;
            }
            let key = trimmed.to_ascii_lowercase();
            // Skip generic major-label conglomerates during artist-to-label pivots;
            // major-label artists pivot to KEXP DJ show co-play crates instead.
            if GENERIC_MAJOR_LABELS.iter().any(|m| key.contains(m)) {
                continue;
            }
            *counts.entry(key.clone()).or_insert(0) += 1;
            canonical.entry(key).or_insert_with(|| trimmed.to_string());
        }
    }
    let mut scored: Vec<(usize, String)> = counts
        .into_iter()
        .map(|(k, c)| (c, canonical.remove(&k).unwrap_or(k)))
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().next().map(|(_, name)| name)
}

fn parse_kexp_plays(json: &Value) -> Vec<KexpPlay> {
    let Some(arr) = json.get("results").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    arr.iter()
        .filter(|p| p.get("play_type").and_then(|v| v.as_str()) == Some("trackplay"))
        .filter_map(|p| {
            let artist = p.get("artist").and_then(|v| v.as_str()).unwrap_or("").trim();
            let song = p.get("song").and_then(|v| v.as_str()).unwrap_or("").trim();
            if artist.is_empty() || song.is_empty() {
                return None;
            }
            let album = p.get("album").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let year = p.get("release_date").and_then(|v| v.as_str()).map(|s| s.chars().take(4).collect()).unwrap_or_default();
            let labels = p
                .get("labels")
                .and_then(|v| v.as_array())
                .map(|ls| ls.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect())
                .unwrap_or_default();
            let comment = p.get("comment").and_then(|v| v.as_str()).unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
            let show_id = p.get("show").and_then(|v| v.as_u64());
            Some(KexpPlay { artist: artist.to_string(), song: song.to_string(), album, year, labels, comment, show_id })
        })
        .collect()
}

pub(super) fn format_kexp_label_hit(
    label: &str,
    via_artist: Option<&str>,
    plays: &[KexpPlay],
    db: &EpisodicDb,
) -> Option<RawForageHit> {
    let label_low = label.to_ascii_lowercase();
    let seed_low = via_artist.map(|a| a.to_ascii_lowercase());
    let mut seen_tracks: HashSet<(String, String)> = HashSet::new();
    let mut distinct_artists: HashSet<String> = HashSet::new();
    let (mut label_mates, mut seed_plays) = (Vec::new(), Vec::new());

    for p in plays {
        if !p.labels.iter().any(|l| l.to_ascii_lowercase().contains(&label_low)) {
            continue;
        }
        let a_low = p.artist.to_ascii_lowercase();
        if !seen_tracks.insert((a_low.clone(), p.song.to_ascii_lowercase())) {
            continue;
        }
        distinct_artists.insert(a_low.clone());
        if seed_low.as_deref().is_some_and(|s| a_low.contains(s) || s.contains(&a_low)) {
            seed_plays.push(p);
        } else {
            label_mates.push(p);
        }
    }
    if (via_artist.is_some() && label_mates.is_empty())
        || (distinct_artists.len() < 2 && label_mates.len() + seed_plays.len() < 2)
    {
        return None;
    }

    let title = match via_artist {
        Some(seed) => format!("Label Crate: {label} (via {seed})"),
        None => format!("Label Crate: {label}"),
    };
    let url = format!("https://www.kexp.org/playlists/#label-{}", CuriosityEngine::slugify(label));
    if db.has_experience_title_or_url(&title, Some(&url)) {
        return None;
    }

    let lines: Vec<String> = label_mates
        .iter()
        .take(10)
        .chain(seed_plays.iter().take(3))
        .map(|p| {
            let meta = match (p.album.is_empty(), p.year.is_empty()) {
                (false, false) => format!(" ({}, {})", p.album, p.year),
                (false, true) => format!(" ({})", p.album),
                (true, false) => format!(" ({})", p.year),
                (true, true) => String::new(),
            };
            let note = if p.comment.is_empty() {
                String::new()
            } else {
                format!(" — DJ note: {}", p.comment.chars().take(180).collect::<String>())
            };
            format!("- {} — \"{}\"{}{}", p.artist, p.song, meta, note)
        })
        .collect();
    let header = match via_artist {
        Some(seed) => format!("KEXP DJ archive label-mate dig on imprint \"{label}\" (pivoted from {seed}):"),
        None => format!("KEXP DJ archive catalog dig for record label \"{label}\":"),
    };
    let full_text = format!("{header}\n{}", lines.join("\n"));
    let excerpt = format!("Imprint {label}: {}", lines.iter().take(3).cloned().collect::<Vec<_>>().join(" | "));
    Some(RawForageHit {
        source: "kexp_label".to_string(),
        mode: "music_dig".to_string(),
        title: title.chars().take(120).collect(),
        url: Some(url),
        image_url: None,
        local_image_path: None,
        excerpt: excerpt.chars().take(440).collect(),
        full_page_text: Some(full_text.chars().take(2800).collect()),
        shareability: 0.85,
    })
}

pub(super) async fn fetch_nts_radio_discovery(
    client: &reqwest::Client,
    clean_query: &str,
    kind: MusicQueryKind,
    db: &EpisodicDb,
) -> Option<RawForageHit> {
    let anchors = query_anchor_tokens(clean_query);
    if anchors.is_empty() {
        return None;
    }
    let search_type = if kind == MusicQueryKind::SceneOrGenre { "episode" } else { "track" };
    let resp = client
        .get("https://www.nts.live/api/v2/search")
        .query(&[("q", clean_query), ("version", "2"), ("offset", "0"), ("limit", "8"), ("types[]", search_type)])
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let json: Value = resp.json().await.ok()?;
    let results = json.get("results")?.as_array()?;
    let mut tried_paths = HashSet::new();

    for item in results.iter().take(6) {
        let Some(path) = item.get("article").and_then(|a| a.get("path")).and_then(|v| v.as_str()).filter(|p| p.starts_with("/shows/")) else {
            continue;
        };
        if !tried_paths.insert(path.to_string()) { continue; }
        let episode_url = format!("https://www.nts.live{path}");
        if db.has_experience_title_or_url("", Some(&episode_url)) { continue; }
        let api_ep = format!("https://www.nts.live/api/v2{path}");
        let Ok(ep_resp) = client.get(&api_ep).send().await else { continue; };
        if !ep_resp.status().is_success() { continue; }
        let Ok(ep_json) = ep_resp.json::<Value>().await else { continue; };
        let ep_name = ep_json.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
        if ep_name.is_empty() { continue; }
        let location = ep_json.get("location_long").and_then(|v| v.as_str()).unwrap_or("").trim();
        let desc = ep_json.get("description").and_then(|v| v.as_str()).unwrap_or("").trim();
        let genres: Vec<String> = ep_json
            .get("genres")
            .and_then(|v| v.as_array())
            .map(|gs| gs.iter().filter_map(|g| g.get("value").and_then(|v| v.as_str()).map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default();
        if kind == MusicQueryKind::SceneOrGenre && !nts_episode_matches_scene(ep_name, &genres, desc, &anchors) {
            continue;
        }
        let image_url = ep_json.get("media").and_then(|m| m.get("picture_large").or_else(|| m.get("picture_medium"))).and_then(|v| v.as_str()).map(str::to_string);
        let Ok(tl_resp) = client.get(format!("{api_ep}/tracklist")).send().await else { continue; };
        if !tl_resp.status().is_success() { continue; }
        let Ok(tl_json) = tl_resp.json::<Value>().await else { continue; };
        let tracks: Vec<NtsTrack> = tl_json
            .get("results")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|t| {
                        let artist = t.get("artist").and_then(|v| v.as_str()).unwrap_or("").trim();
                        let title = t.get("title").and_then(|v| v.as_str()).unwrap_or("").trim();
                        if artist.is_empty() || title.is_empty() { None } else { Some(NtsTrack { artist: artist.to_string(), title: title.to_string() }) }
                    })
                    .collect()
            })
            .unwrap_or_default();
        if tracks.len() < 4 { continue; }
        let seed_idx = if kind == MusicQueryKind::SceneOrGenre {
            None
        } else {
            let Some(idx) = nts_tracklist_find_seed(&tracks, &anchors) else { continue; };
            Some(idx)
        };
        if let Some(hit) = format_nts_hit(clean_query, ep_name, location, &genres, desc, episode_url, image_url, &tracks, seed_idx) {
            if !db.has_experience_title_or_url(&hit.title, hit.url.as_deref()) {
                return Some(hit);
            }
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
pub(super) fn format_kexp_show_hit(
    show_id: u64,
    program_name: &str,
    hosts: &[String],
    tagline: &str,
    seed_artist: &str,
    seed_song: &str,
    plays: &[KexpPlay],
    image_url: Option<String>,
    db: &EpisodicDb,
) -> Option<RawForageHit> {
    let seed_low = seed_artist.to_ascii_lowercase();
    let mut seen_tracks: HashSet<(String, String)> = HashSet::new();
    let mut neighbors: Vec<&KexpPlay> = Vec::new();
    for p in plays {
        let a_low = p.artist.to_ascii_lowercase();
        if a_low.contains(&seed_low) || seed_low.contains(&a_low) {
            continue;
        }
        if !seen_tracks.insert((a_low, p.song.to_ascii_lowercase())) {
            continue;
        }
        neighbors.push(p);
        if neighbors.len() >= 12 {
            break;
        }
    }
    if neighbors.len() < 2 {
        return None;
    }

    let show_label = if program_name.trim().is_empty() {
        format!("Show #{show_id}")
    } else if hosts.is_empty() {
        program_name.trim().to_string()
    } else {
        format!("{} w/ {}", program_name.trim(), hosts.join(" & "))
    };
    let title = format!("KEXP: {show_label} (via {seed_artist})");
    let url = format!("https://www.kexp.org/playlists/#show-{show_id}");
    if db.has_experience_title_or_url(&title, Some(&url)) {
        return None;
    }

    let lines: Vec<String> = neighbors
        .iter()
        .map(|p| {
            let lbl = p
                .labels
                .iter()
                .find(|l| is_valid_label(l))
                .map(|l| format!(" [{l}]"))
                .unwrap_or_default();
            let note = if p.comment.is_empty() {
                String::new()
            } else {
                format!(" — DJ note: {}", p.comment.chars().take(160).collect::<String>())
            };
            format!("- {} — \"{}\"{lbl}{note}", p.artist, p.song)
        })
        .collect();
    let tag_line = if tagline.trim().is_empty() {
        String::new()
    } else {
        format!("Show note: {}\n", tagline.trim().chars().take(240).collect::<String>())
    };
    let full_text = format!(
        "KEXP DJ setlist co-play crate for \"{seed_artist}\" ({show_label}):\n\
         {tag_line}Matched spin: {seed_artist} — \"{seed_song}\"\n\
         Neighboring tracks sequenced in the same DJ set:\n{}",
        lines.join("\n")
    );
    let excerpt = format!(
        "KEXP {show_label} (via {seed_artist}): {}",
        lines.iter().take(3).cloned().collect::<Vec<_>>().join(" | ")
    );
    Some(RawForageHit {
        source: "kexp_show".to_string(),
        mode: "music_dig".to_string(),
        title: title.chars().take(120).collect(),
        url: Some(url),
        image_url,
        local_image_path: None,
        excerpt: excerpt.chars().take(440).collect(),
        full_page_text: Some(full_text.chars().take(2800).collect()),
        shareability: 0.86,
    })
}

async fn fetch_kexp_show_meta(
    client: &reqwest::Client,
    show_id: u64,
) -> (String, Vec<String>, String, Option<String>) {
    let url = format!("https://api.kexp.org/v2/shows/{show_id}/?format=json");
    let Ok(resp) = client.get(&url).send().await else {
        return (String::new(), Vec::new(), String::new(), None);
    };
    if !resp.status().is_success() {
        return (String::new(), Vec::new(), String::new(), None);
    }
    let Ok(json) = resp.json::<Value>().await else {
        return (String::new(), Vec::new(), String::new(), None);
    };
    let program = json.get("program_name").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let hosts = json
        .get("host_names")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|v| v.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    let tagline = json.get("tagline").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let image = json
        .get("image_uri")
        .and_then(|v| v.as_str())
        .filter(|s| s.starts_with("http"))
        .map(str::to_string);
    (program, hosts, tagline, image)
}

async fn fetch_kexp_plays_by_param(client: &reqwest::Client, param: &str, val: &str, limit: &str) -> Option<Vec<KexpPlay>> {
    let resp = client
        .get("https://api.kexp.org/v2/plays/")
        .query(&[("format", "json"), (param, val), ("limit", limit)])
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    Some(parse_kexp_plays(&resp.json::<Value>().await.ok()?))
}

pub(super) async fn fetch_kexp_label_discovery(
    client: &reqwest::Client,
    clean_query: &str,
    kind: MusicQueryKind,
    db: &EpisodicDb,
) -> Option<RawForageHit> {
    let anchors = query_anchor_tokens(clean_query);
    if anchors.is_empty() {
        return None;
    }
    if kind == MusicQueryKind::LabelOrImprint {
        let mut candidates = vec![clean_query.to_string()];
        let low = clean_query.to_ascii_lowercase();
        for suf in LABEL_HINT_SUFFIXES {
            if low.ends_with(suf) {
                let trimmed = clean_query[..clean_query.len() - suf.len()].trim();
                if !trimmed.is_empty() {
                    candidates.push(trimmed.to_string());
                }
            }
        }
        for label_q in candidates {
            if let Some(plays) = fetch_kexp_plays_by_param(client, "label", &label_q, "20").await {
                if let Some(hit) = format_kexp_label_hit(&label_q, None, &plays, db) {
                    return Some(hit);
                }
            }
        }
        return None;
    }
    if let Some(artist_plays) = fetch_kexp_plays_by_param(client, "artist", clean_query, "15").await {
        let verified: Vec<KexpPlay> = artist_plays.into_iter().filter(|p| text_matches_anchors(&p.artist, &anchors)).collect();
        if let Some(label) = pick_distinctive_label(&verified) {
            if let Some(label_plays) = fetch_kexp_plays_by_param(client, "label", &label, "24").await {
                if let Some(hit) = format_kexp_label_hit(&label, Some(clean_query), &label_plays, db) {
                    return Some(hit);
                }
            }
        }
        // Fallback for major-label, self-released, or already-explored label artists:
        // pull the exact human-sequenced KEXP DJ show setlist where the artist was spun.
        let mut tried_shows: HashSet<u64> = HashSet::new();
        for play in verified.iter().take(6) {
            let Some(show_id) = play.show_id else { continue; };
            if !tried_shows.insert(show_id) || tried_shows.len() > 3 {
                continue;
            }
            let show_url = format!("https://www.kexp.org/playlists/#show-{show_id}");
            if db.has_experience_title_or_url("", Some(&show_url)) {
                continue;
            }
            let show_str = show_id.to_string();
            let Some(show_plays) = fetch_kexp_plays_by_param(client, "show", &show_str, "20").await else {
                continue;
            };
            let (program, hosts, tagline, image) = fetch_kexp_show_meta(client, show_id).await;
            if let Some(hit) = format_kexp_show_hit(
                show_id,
                &program,
                &hosts,
                &tagline,
                &play.artist,
                &play.song,
                &show_plays,
                image,
                db,
            ) {
                return Some(hit);
            }
        }
    }
    if kind == MusicQueryKind::ArtistOrSpecific {
        if let Some(plays) = fetch_kexp_plays_by_param(client, "label", clean_query, "20").await {
            if let Some(hit) = format_kexp_label_hit(clean_query, None, &plays, db) {
                return Some(hit);
            }
        }
    }
    None
}
