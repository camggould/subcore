use chrono::Utc;

use super::bandcamp_tags::{
    derive_bandcamp_tag_slugs, format_bandcamp_tag_hit, parse_bandcamp_discover_response,
    MIN_SCENE_TAG_RELEASES,
};
use super::radio_label::{
    format_kexp_label_hit, format_kexp_show_hit, format_nts_hit, nts_tracklist_find_seed,
    pick_distinctive_label, KexpPlay, NtsTrack,
};
use super::*;

fn temp_db(name: &str) -> (EpisodicDb, std::path::PathBuf) {
    let path = std::env::temp_dir().join(format!(
        "subcore_music_disc_{}_{}.db",
        name,
        Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    (EpisodicDb::open(&path).unwrap(), path)
}

#[test]
fn classifies_scene_label_and_artist_music_queries() {
    assert_eq!(strip_music_suffix("Hiroshi Yoshimura music"), "Hiroshi Yoshimura");
    assert_eq!(classify_music_query("ambient electronic and experimental"), MusicQueryKind::SceneOrGenre);
    assert_eq!(classify_music_query("tape loops"), MusicQueryKind::SceneOrGenre);
    assert_eq!(classify_music_query("field recordings"), MusicQueryKind::SceneOrGenre);
    assert_eq!(classify_music_query("Warp Records"), MusicQueryKind::LabelOrImprint);
    assert_eq!(classify_music_query("Temporal Drift label"), MusicQueryKind::LabelOrImprint);
    assert_eq!(classify_music_query("Hiroshi Yoshimura"), MusicQueryKind::ArtistOrSpecific);
    assert_eq!(classify_music_query("Boards of Canada"), MusicQueryKind::ArtistOrSpecific);
}

#[test]
fn nts_tracklist_verification_rejects_fuzzy_partial_mismatches() {
    let anchors = query_anchor_tokens("Hiroshi Yoshimura");
    let wrong_crate = vec![
        NtsTrack { artist: "Hiroshi Fujiwara".into(), title: "Human Nature".into() },
        NtsTrack { artist: "Michael Jackson".into(), title: "Billie Jean".into() },
    ];
    assert!(nts_tracklist_find_seed(&wrong_crate, &anchors).is_none());

    let real_crate = vec![
        NtsTrack { artist: "Christina Vantzou".into(), title: "Small Choir".into() },
        NtsTrack { artist: "Hiroshi Yoshimura".into(), title: "Silence".into() },
        NtsTrack { artist: "Dylan Henner".into(), title: "Everyone".into() },
        NtsTrack { artist: "Malibu".into(), title: "Atlantic Diva".into() },
    ];
    let idx = nts_tracklist_find_seed(&real_crate, &anchors).expect("seed should match");
    assert_eq!(idx, 1);

    let hit = format_nts_hit(
        "Hiroshi Yoshimura",
        "The Early Bird Show w/ Maria Somerville",
        "Galway",
        &["Ambient".into(), "Dream Pop".into()],
        "Morning ambient drift.",
        "https://www.nts.live/shows/early-bird".into(),
        None,
        &real_crate,
        Some(idx),
    )
    .expect("should build NTS co-play crate hit");
    assert_eq!(hit.source, "nts_radio");
    let body = hit.full_page_text.unwrap();
    assert!(body.contains("Christina Vantzou") && body.contains("Malibu"));
    assert!(body.contains("Matched in crate: Hiroshi Yoshimura"));
}

#[test]
fn kexp_label_picker_prefers_indie_imprints_and_surfaces_label_mates() {
    let (db, path) = temp_db("kexp_label");
    let seed_plays = vec![
        KexpPlay {
            artist: "Hiroshi Yoshimura".into(),
            song: "Sunrise".into(),
            album: "Quiet Forest".into(),
            year: "1986".into(),
            labels: vec!["Columbia".into(), "Temporal Drift".into()],
            comment: "Reissue".into(),
            show_id: Some(68001),
        },
        KexpPlay {
            artist: "Hiroshi Yoshimura".into(),
            song: "Green".into(),
            album: "Green".into(),
            year: "1986".into(),
            labels: vec!["Temporal Drift".into()],
            comment: String::new(),
            show_id: Some(68001),
        },
    ];
    assert_eq!(pick_distinctive_label(&seed_plays).as_deref(), Some("Temporal Drift"));

    let label_plays = vec![
        KexpPlay {
            artist: "Hiroshi Yoshimura".into(),
            song: "Sunrise".into(),
            album: "Quiet Forest".into(),
            year: "1986".into(),
            labels: vec!["Temporal Drift".into()],
            comment: "Ambient reissue".into(),
            show_id: Some(68001),
        },
        KexpPlay {
            artist: "Takuro Okada".into(),
            song: "Mahidere Birhan".into(),
            album: "Konoma".into(),
            year: "2024".into(),
            labels: vec!["Temporal Drift".into()],
            comment: "Cosmic jazz explorations from Tokyo".into(),
            show_id: Some(68002),
        },
        KexpPlay {
            artist: "Les Rallizes Dénudés".into(),
            song: "White Awakening".into(),
            album: "Disque 4".into(),
            year: "1976".into(),
            labels: vec!["Temporal Drift".into()],
            comment: "Archival Japanese psych rock".into(),
            show_id: Some(68003),
        },
    ];
    let hit = format_kexp_label_hit("Temporal Drift", Some("Hiroshi Yoshimura"), &label_plays, &db)
        .expect("should build label-mate hit");
    assert_eq!(hit.source, "kexp_label");
    let body = hit.full_page_text.unwrap();
    assert!(body.contains("Takuro Okada") && body.contains("Les Rallizes Dénudés"));
    let _ = std::fs::remove_file(path);
}

#[test]
fn blogroll_matches_exact_scenes_and_blocks_prefix_or_housekeeping_drift() {
    let item_xml = r#"<title>The Best Ambient Music of 2026</title><category><![CDATA[Field Recording &amp; Soundscape]]></category><category>Ambient</category>"#;
    let cats = extract_xml_categories(item_xml);
    assert_eq!(cats, vec!["Field Recording & Soundscape", "Ambient"]);
    assert!(blogroll_item_matches_query(
        "ambient electronic and experimental",
        MusicQueryKind::SceneOrGenre,
        "The Best Ambient Music of 2026",
        &cats,
        "Our guide to the year's crucial ambient LPs.",
    ));
    // Must NOT false-positive on "music" + "experienced" (6-char prefix of "experimental")
    assert!(!blogroll_item_matches_query(
        "ambient electronic and experimental",
        MusicQueryKind::SceneOrGenre,
        "West Indies Christmas: Volume II (A Mixtape)",
        &["Holiday".to_string(), "Mixtapes".to_string()],
        "Christmas music experienced a notable surge, mirroring developments in Jamaica.",
    ));
    // Must skip membership / merch housekeeping posts
    assert!(!blogroll_item_matches_query(
        "ambient electronic and experimental",
        MusicQueryKind::SceneOrGenre,
        "Aquarium Drunkard :: One-Year Gift Membership",
        &["Membership".to_string()],
        "Support the site.",
    ));
}

#[test]
fn internal_curiosity_tags_cannot_enter_interests_or_music_discovery() {
    let (db, path) = temp_db("internal_tag_block");
    for bad in [
        "explore_novelty",
        "explore-novelty",
        "explore novelty",
        "revisit_comfort",
        "revisit-comfort",
        "browse_feed",
        "post_story",
        "build_studio",
    ] {
        db.upsert_interest(&CuriosityEngine::slugify(bad), bad, "music", 0.90).unwrap();
        assert!(!CuriosityEngine::is_searchable_topic(bad));
    }
    assert!(db.list_interests(20).unwrap().is_empty());
    let _ = std::fs::remove_file(path);
}

#[test]
fn nts_tracklist_seed_blocks_title_only_keyword_literalism() {
    let tracks = vec![
        NtsTrack { artist: "Jace".into(), title: "Cheesesteak".into() },
        NtsTrack { artist: "Morgan Kibby".into(), title: "Bernini".into() },
        NtsTrack { artist: "Hiroshi Yoshimura".into(), title: "CREEK".into() },
        NtsTrack { artist: "Grouper".into(), title: "Headache".into() },
    ];
    // Single-word non-artist title collisions MUST NOT match
    assert!(nts_tracklist_find_seed(&tracks, &query_anchor_tokens("cheesesteak")).is_none());
    assert!(nts_tracklist_find_seed(&tracks, &query_anchor_tokens("Bernini")).is_none());
    assert!(nts_tracklist_find_seed(&tracks, &query_anchor_tokens("Philly cheesesteak")).is_none());
    // Real artist and Artist+Track queries MUST match
    assert_eq!(nts_tracklist_find_seed(&tracks, &query_anchor_tokens("Grouper")), Some(3));
    assert_eq!(
        nts_tracklist_find_seed(&tracks, &query_anchor_tokens("Hiroshi Yoshimura CREEK")),
        Some(2)
    );
}

#[test]
fn kexp_major_label_pivots_to_dj_show_coplay_crate() {
    let (db, path) = temp_db("kexp_show");
    let major_only = vec![KexpPlay {
        artist: "Bill Evans".into(),
        song: "Peace Piece".into(),
        album: "Everybody Digs Bill Evans".into(),
        year: "1959".into(),
        labels: vec!["Columbia".into(), "Universal".into()],
        comment: "Late-night solo piano".into(),
        show_id: Some(68560),
    }];
    // Generic major conglomerates must not trigger unfocused major-label catalog pivots
    assert_eq!(pick_distinctive_label(&major_only), None);

    let show_plays = vec![
        major_only[0].clone(),
        KexpPlay {
            artist: "Ken Nordine".into(),
            song: "Burgundy".into(),
            album: "Colors".into(),
            year: "1966".into(),
            labels: vec!["Philips".into()],
            comment: "Word jazz meditation on color".into(),
            show_id: Some(68560),
        },
        KexpPlay {
            artist: "Stereolab".into(),
            song: "Wow and Flutter".into(),
            album: "Mars Audiac Quintet".into(),
            year: "1994".into(),
            labels: vec!["Duophonic".into()],
            comment: "Motorik synth pulse".into(),
            show_id: Some(68560),
        },
    ];
    let hit = format_kexp_show_hit(
        68560,
        "Variety Mix",
        &["Greta Rose".into()],
        "Late night pairings.",
        "Bill Evans",
        "Peace Piece",
        &show_plays,
        None,
        &db,
    )
    .expect("should format KEXP DJ show co-play crate");
    assert_eq!(hit.source, "kexp_show");
    assert!(hit.title.contains("Variety Mix") && hit.title.contains("Bill Evans"));
    let body = hit.full_page_text.unwrap();
    assert!(body.contains("Ken Nordine") && body.contains("Stereolab"));
    let _ = std::fs::remove_file(path);
}

#[test]
fn bandcamp_tags_map_subgenres_and_reject_shallow_literalism() {
    let (db, path) = temp_db("bc_tags");
    assert_eq!(derive_bandcamp_tag_slugs("dub techno")[0], "dub-techno");
    assert_eq!(derive_bandcamp_tag_slugs("tape loops")[0], "tape-loops");
    assert_eq!(derive_bandcamp_tag_slugs("modular synth")[0], "modular-synth");
    assert!(derive_bandcamp_tag_slugs("cheesesteak").is_empty());
    assert!(derive_bandcamp_tag_slugs("Gian Lorenzo Bernini").is_empty());

    let raw_json = serde_json::json!({
        "resultCount": 4605,
        "results": [
            {
                "title": "If I Fade, Let It Be Quiet",
                "itemUrl": "https://examplelabel.bandcamp.com/album/if-i-fade?from=discover_page",
                "albumArtist": "mare immobile",
                "bandName": "Quiet Tapes",
                "bandLocation": "Osaka, Japan",
                "releaseDate": "2026-11-01 00:00:00 UTC",
                "trackCount": 6,
                "primaryImage": { "imageId": 12345678 },
                "playerData": { "title": "Loop IV", "artistName": "mare immobile" }
            },
            {
                "title": "Dusk Reels",
                "itemUrl": "https://other.bandcamp.com/album/dusk-reels?from=discover_page",
                "albumArtist": "K. Sato",
                "bandName": "K. Sato",
                "bandLocation": "Kyoto, Japan",
                "releaseDate": "2026-10-12 00:00:00 UTC",
                "trackCount": 4,
                "playerData": { "title": "Reel Two", "artistName": "K. Sato" }
            }
        ]
    });
    let (count, releases) = parse_bandcamp_discover_response(&raw_json);
    assert_eq!(count, 4605);
    assert_eq!(releases.len(), 2);
    assert_eq!(releases[0].url, "https://examplelabel.bandcamp.com/album/if-i-fade");
    assert_eq!(releases[0].label, "Quiet Tapes");

    // Shallow non-scene tag counts (< MIN_SCENE_TAG_RELEASES) must be rejected
    assert!(format_bandcamp_tag_hit("cheesesteak", "top", MIN_SCENE_TAG_RELEASES - 1, &releases, &db).is_none());

    let hit = format_bandcamp_tag_hit("tape-loops", "top", count, &releases, &db)
        .expect("should format Bandcamp scene release");
    assert_eq!(hit.source, "bandcamp_tag");
    assert_eq!(hit.url.as_deref(), Some("https://examplelabel.bandcamp.com/album/if-i-fade"));
    let body = hit.full_page_text.unwrap();
    assert!(body.contains("Quiet Tapes") && body.contains("Loop IV") && body.contains("K. Sato"));
    let _ = std::fs::remove_file(path);
}

fn itunes_entry(title: &str, artist: &str, album: &str, genre: &str) -> content_gate::ItunesTrackEntry {
    content_gate::ItunesTrackEntry {
        title: title.into(),
        artist: artist.into(),
        album: album.into(),
        genre: genre.into(),
    }
}

#[test]
fn itunes_gate_rejects_spoken_word_audio_guides_and_novelty_title_collisions() {
    let audio_guide = vec![
        itunes_entry("Ecstacy of Saint Theresa", "Anthony Capozzoli & Gian Lorenzo Bernini", "Unabellavista: Rome", "Spoken Word"),
        itunes_entry("David", "Anthony Capozzoli & Gian Lorenzo Bernini", "Unabellavista: Rome", "Spoken Word"),
    ];
    assert!(!content_gate::gate_itunes_results("Gian Lorenzo Bernini", &audio_guide));

    let cheesesteak_literalism = vec![
        itunes_entry("Philly Cheesesteak", "Robert Morales", "Travel Music 2020", "Pop"),
        itunes_entry("Philly Cheesesteak", "G-Mayne da Wreck", "Foodie Freestyles 6", "Hip-Hop/Rap"),
    ];
    assert!(!content_gate::gate_itunes_results("Philly cheesesteak", &cheesesteak_literalism));

    let cert_exam = vec![itunes_entry(
        "System Security Architecture Concepts",
        "SecuriTunes",
        "Cissp Domain 3 - Security Architecture and Engineering",
        "Electronic",
    )];
    assert!(!content_gate::gate_itunes_results("systems engineering architecture", &cert_exam));

    // Shared first/last-name collisions MUST NOT leak ("Mark Fisher" -> "Marc Fisher", "Claude Monet" -> "Claude Debussy")
    let shared_surname = vec![
        itunes_entry("Groovejet (Radio Edit)", "Lissat & Voltaxx & Marc Fisher", "Groovejet", "House"),
        itunes_entry("Groovejet (Andrey Exx Remix)", "Lissat & Voltaxx & Marc Fisher", "Groovejet", "House"),
    ];
    assert!(!content_gate::itunes_artist_matches_query("Mark Fisher", "Lissat & Voltaxx & Marc Fisher"));
    assert!(!content_gate::gate_itunes_results("Mark Fisher", &shared_surname));
    assert!(!content_gate::itunes_artist_matches_query("Claude Monet", "Claude Debussy"));
    assert!(content_gate::itunes_artist_matches_query("Boards of Canada", "Boards of Canada"));
    assert!(content_gate::itunes_artist_matches_query("Hiroshi Yoshimura", "Hiroshi Yoshimura"));
}

#[test]
fn topic_categorizer_avoids_substring_misroutes_and_keeps_music_hops_in_music_dig() {
    // Non-music topics whose words contain "synth", "record", "track", "dub", "electronic", "indie", "art"
    assert_eq!(CuriosityEngine::categorize_topic("synthetic biology"), "science");
    assert_eq!(CuriosityEngine::categorize_topic("photosynthesis"), "science");
    assert_eq!(CuriosityEngine::categorize_topic("fossil record"), "science");
    assert_eq!(CuriosityEngine::categorize_topic("DNS records"), "tech");
    assert_eq!(CuriosityEngine::categorize_topic("backtracking algorithms"), "tech");
    assert_eq!(CuriosityEngine::categorize_topic("electronic circuits"), "tech");
    assert_eq!(CuriosityEngine::categorize_topic("Dublin architecture"), "art");
    assert_eq!(CuriosityEngine::categorize_topic("cartography"), "ideas");
    assert_eq!(CuriosityEngine::categorize_topic("indie games"), "ideas");

    // Genuine music scenes, labels, and imprints MUST route to "music"
    assert_eq!(CuriosityEngine::categorize_topic("Warp Records"), "music");
    assert_eq!(CuriosityEngine::categorize_topic("Temporal Drift imprint"), "music");
    assert_eq!(CuriosityEngine::categorize_topic("kankyo ongaku"), "music");
    assert_eq!(CuriosityEngine::categorize_topic("kosmische"), "music");
    assert_eq!(CuriosityEngine::categorize_topic("field recordings"), "music");
    assert_eq!(CuriosityEngine::categorize_topic("dub techno"), "music");

    // Multi-hop music_dig leads (e.g. label-mate artist "Takuro Okada") stay in music_dig,
    // while explicit non-music pivots (science/art) and direct URLs drop out cleanly.
    assert_eq!(CuriosityEngine::next_hop_mode("music_dig", "ideas", false), Some("music_dig"));
    assert_eq!(CuriosityEngine::next_hop_mode("music_dig", "music", false), Some("music_dig"));
    assert_eq!(CuriosityEngine::next_hop_mode("music_dig", "science", false), None);
    assert_eq!(CuriosityEngine::next_hop_mode("music_dig", "art", false), None);
    assert_eq!(CuriosityEngine::next_hop_mode("music_dig", "ideas", true), None);
    assert_eq!(CuriosityEngine::next_hop_mode("essay_critique", "ideas", false), None);
}

#[test]
fn absorb_music_seed_rejects_placeholders_internal_tags_and_spoken_word() {
    let (db, path) = temp_db("music_seed_hygiene");
    let mut engine = CuriosityEngine::new(None);
    assert_eq!(engine.absorb_music_seed(&db, "Unknown Artist", "Untitled", false), 0);
    assert_eq!(engine.absorb_music_seed(&db, "Various Artists", "Compilation", false), 0);
    assert_eq!(engine.absorb_music_seed(&db, "explore_novelty", "Track", false), 0);
    assert_eq!(
        engine.absorb_music_seed(&db, "Anthony Capozzoli", "Rome Audio Guide", false),
        0
    );
    assert_eq!(engine.absorb_music_seed(&db, "Hiroshi Yoshimura", "Green", false), 1);
    let interests = db.list_interests(10).unwrap();
    assert_eq!(interests.len(), 1);
    assert_eq!(interests[0].topic, "Hiroshi Yoshimura music");
    let _ = std::fs::remove_file(path);
}

#[tokio::test]
async fn forage_with_mode_rejects_non_music_forced_topic_in_music_dig() {
    let (db, path) = temp_db("music_dig_forced_reject");
    let mut settings = crate::config::Settings::for_test_ephemeral();
    settings.mock_hardware = false;
    let mut engine = CuriosityEngine::new(None);

    let err = engine
        .forage_with_mode(&db, &settings, Some("brutalist architecture"), Some("music_dig"))
        .await
        .unwrap_err();
    assert!(err.contains("Rejected non-music topic"), "unexpected err: {err}");
    assert!(
        db.list_interests(10)
            .unwrap()
            .iter()
            .all(|i| i.slug != "brutalist-architecture"),
        "rejected non-music forced_topic must not pollute interests table"
    );
    let _ = std::fs::remove_file(path);
}

#[tokio::test]
#[ignore = "hits live open-web NTS, KEXP, Bandcamp, and blogroll endpoints"]
async fn live_music_discovery_benchmark() {
    let (db, path) = temp_db("live_music_bench");
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .user_agent("Subcore/0.3 (open-source-curiosity-forager)")
        .build()
        .unwrap();

    // 1. Internal tags and non-music keyword-literalism traps MUST return None even with Apple Music enabled
    let traps = [
        "explore_novelty",
        "explore novelty",
        "revisit_comfort",
        "Gian Lorenzo Bernini",
        "Claude Monet",
        "David Hockney",
        "Paul Klee",
        "Frank Lloyd Wright",
        "Philly cheesesteak",
        "cheesesteak",
        "systems engineering architecture",
        "studio-v2-index-html",
    ];
    for trap in traps {
        let hit = discover_music_artifact(&client, trap, 0, true, &db).await;
        assert!(hit.is_none(), "trap '{trap}' leaked hit: {:?}", hit.map(|h| (h.source, h.title)));
    }
    println!("BENCH[traps] 0/{} leaked (0.0%)", traps.len());

    // 2. Head-to-head real music corpus (artists, labels, scenes) with Apple Music fallback enabled
    let music_corpus = [
        ("artist", "Hiroshi Yoshimura music", 0u64),
        ("artist", "Hiroshi Yoshimura music", 1u64),
        ("artist", "Bill Evans music", 1u64),
        ("artist", "Boards of Canada music", 0u64),
        ("artist", "Midori Takada music", 0u64),
        ("label", "Warp Records", 0u64),
        ("label", "Kranky Records", 0u64),
        ("scene", "tape loops", 0u64),
        ("scene", "ambient electronic and experimental music", 1u64),
        ("scene", "dub techno", 0u64),
        ("scene", "spiritual jazz", 0u64),
    ];
    let mut hits = 0usize;
    let mut curated_open_web = 0usize;
    for (kind, q, count) in music_corpus {
        let hit = discover_music_artifact(&client, q, count, true, &db).await;
        match hit {
            Some(h) => {
                hits += 1;
                if h.source != "itunes_music" {
                    curated_open_web += 1;
                }
                println!("LIVE[{kind:6}] ({q}) -> {} | {} | {:?}", h.source, h.title, h.url);
                assert_ne!(h.source, "itunes_music", "expected curated open-web pillar for '{q}'");
            }
            None => panic!("expected curated music discovery hit for ({kind}) '{q}'"),
        }
    }
    println!(
        "BENCH[music] {hits}/{} hits, {curated_open_web}/{} curated open-web (0 iTunes fallback)",
        music_corpus.len(),
        music_corpus.len()
    );

    let _ = std::fs::remove_file(path);
}
