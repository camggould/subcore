use chrono::Utc;

use super::bandcamp_tags::{
    derive_bandcamp_tag_slugs, format_bandcamp_tag_hit, parse_bandcamp_discover_response,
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
            show_id: Some(7701),
        },
        KexpPlay {
            artist: "Hiroshi Yoshimura".into(),
            song: "Green".into(),
            album: "Green".into(),
            year: "1986".into(),
            labels: vec!["Temporal Drift".into()],
            comment: String::new(),
            show_id: Some(7701),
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
            show_id: Some(7701),
        },
        KexpPlay {
            artist: "Takuro Okada".into(),
            song: "Mahidere Birhan".into(),
            album: "Konoma".into(),
            year: "2024".into(),
            labels: vec!["Temporal Drift".into()],
            comment: "Cosmic jazz explorations from Tokyo".into(),
            show_id: Some(7702),
        },
        KexpPlay {
            artist: "Les Rallizes Dénudés".into(),
            song: "White Awakening".into(),
            album: "Disque 4".into(),
            year: "1976".into(),
            labels: vec!["Temporal Drift".into()],
            comment: "Archival Japanese psych rock".into(),
            show_id: Some(7703),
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
fn bare_novelty_and_action_tags_are_blocked_without_breaking_real_topics() {
    for bad in [
        "explore_novelty",
        "explore-novelty",
        "explore novelty",
        "explore novelty music",
        "Novelty",
        "novelty",
        "novelty music",
        "novelty songs",
        "music_dig",
        "revisit_comfort",
    ] {
        assert!(content_gate::is_bare_novelty_or_action_query(bad), "expected block for {bad}");
        assert_eq!(content_gate::sanitize_query(bad, true), None, "music sanitize should block {bad}");
    }
    assert!(!content_gate::is_bare_novelty_or_action_query("novelty detection in neural networks"));
    assert!(content_gate::sanitize_query("novelty detection in neural networks", false).is_some());

    let novelty_leak = vec![
        content_gate::ItunesTrackEntry {
            title: "Novelty".into(),
            artist: "Quinn Lars Phillips".into(),
            album: "Horizon - EP".into(),
            genre: "House".into(),
        },
        content_gate::ItunesTrackEntry {
            title: "Philly Cheesesteak".into(),
            artist: "Comedy Guy".into(),
            album: "Novelty Hits".into(),
            genre: "Comedy".into(),
        },
    ];
    assert!(!content_gate::gate_itunes_results("Novelty", &novelty_leak));
    assert!(!content_gate::gate_itunes_results("Cheesesteak", &novelty_leak));
}

#[test]
fn explore_novelty_and_bare_novelty_route_to_real_scene_crates_not_itunes() {
    let (db, path) = temp_db("explore_novelty_routing");
    let mut engine = CuriosityEngine::new(None);
    let now = Utc::now();

    // 1. With no music interests in DB, `explore_novelty` or `Novelty` in `music_dig`
    // must NEVER pollute `interests` or search literally — it must route to a curated open-web
    // scene seed backed by Bandcamp Discover / NTS / blogroll crates.
    db.upsert_interest("brutalist-arch", "brutalist concrete architecture", "art", 0.95).unwrap();
    for bad in ["explore_novelty", "explore-novelty", "explore novelty", "Novelty", "novelty music", "music_dig"] {
        let (_slug, topic, cat) = engine
            .resolve_forage_target(&db, now, Some(bad), Some("music_dig"), false)
            .expect("action tag in music_dig should route to a real scene crate");
        assert_eq!(cat, "music");
        assert!(!topic.to_ascii_lowercase().contains("novelty"), "leaked novelty: {topic}");
        assert!(!topic.to_ascii_lowercase().contains("explore"), "leaked explore: {topic}");
        assert_eq!(classify_music_query(&topic), MusicQueryKind::SceneOrGenre);
        assert!(!derive_bandcamp_tag_slugs(&topic).is_empty(), "expected Bandcamp slug for {topic}");
    }
    // Verify none of the action tags were persisted into `interests`.
    for row in db.list_interests(20).unwrap() {
        assert!(!row.topic.to_ascii_lowercase().contains("novelty"));
        assert!(!row.topic.to_ascii_lowercase().contains("explore"));
    }

    // 2. With a real music interest present, `explore_novelty` in `music_dig` picks the real
    // music interest (ignoring higher-salience `art` interests).
    db.upsert_interest("temporal-drift-label", "Temporal Drift label", "music", 0.60).unwrap();
    let (_slug, topic, cat) = engine
        .resolve_forage_target(&db, now, Some("explore_novelty"), Some("music_dig"), false)
        .unwrap();
    assert_eq!(cat, "music");
    assert_eq!(topic, "Temporal Drift label");

    // 3. Embedded action prefix + real scene strips the action prefix and preserves the scene.
    let (_slug, topic, cat) = engine
        .resolve_forage_target(&db, now, Some("explore_novelty: dub techno"), Some("music_dig"), false)
        .unwrap();
    assert_eq!(cat, "music");
    assert_eq!(topic, "dub techno");
    assert_eq!(classify_music_query(&topic), MusicQueryKind::SceneOrGenre);
    assert_eq!(derive_bandcamp_tag_slugs(&topic).first().map(String::as_str), Some("dub-techno"));

    // 4. `absorb_music_seed` rejects internal action tags and bare "Novelty".
    assert_eq!(engine.absorb_music_seed(&db, "explore_novelty", "Novelty", false), 0);
    assert_eq!(engine.absorb_music_seed(&db, "Novelty", "Novelty", false), 0);
    assert_eq!(engine.absorb_music_seed(&db, "Various Artists", "Compilation", false), 0);

    // 5. `Insula::nudge_cortical_pull` never stores `explore_novelty` in `pull_topic`.
    let mut ins = crate::core::insula::Insula::new(None);
    ins.nudge_cortical_pull("explore_novelty", 0.5, Some("explore_novelty".into()));
    assert!(ins.state.pull_topic.is_none());

    let _ = std::fs::remove_file(path);
}

#[tokio::test]
async fn direct_music_fetchers_and_track_resolver_block_explore_novelty_without_network() {
    let (db, path) = temp_db("direct_block");
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(2))
        .build()
        .unwrap();
    for bad in ["explore_novelty", "explore-novelty", "explore novelty", "Novelty", "novelty music"] {
        assert!(discover_music_artifact(&client, bad, 0, true, &db).await.is_none());
        assert!(CuriosityEngine::fetch_itunes_music_graph(&client, bad, &db).await.is_none());
    }
    assert!(crate::actuators::music::resolve_apple_music_track("explore_novelty").await.is_err());
    assert!(crate::actuators::music::resolve_apple_music_track("Novelty").await.is_err());
    let _ = std::fs::remove_file(path);
}

#[test]
fn bandcamp_tag_and_kexp_show_crates_enforce_depth_and_show_id_verification() {
    let (db, path) = temp_db("bc_kexp_crates");
    assert_eq!(classify_music_query("tape loops"), MusicQueryKind::SceneOrGenre);
    assert_eq!(derive_bandcamp_tag_slugs("tape loops"), vec!["tape-loops"]);

    let bc_json = serde_json::json!({
        "resultCount": 420,
        "results": [
            {
                "title": "Tape Loop Study I",
                "album_artist": "M. Ostermeier",
                "band_name": "Tench",
                "band_location": "Chicago, Illinois",
                "featured_track": { "title": "Loop 01" },
                "release_date": "12 Mar 2024 00:00:00 GMT",
                "track_count": 6,
                "item_url": "https://tench.bandcamp.com/album/tape-loop-study?from=discover",
                "item_image_id": 123456
            },
            {
                "title": "Feral Loops",
                "album_artist": "Claire Rousay",
                "band_name": "Thrill Jockey",
                "band_location": "Los Angeles",
                "item_url": "https://clairerousay.bandcamp.com/album/feral-loops"
            }
        ]
    });
    let (count, releases) = parse_bandcamp_discover_response(&bc_json);
    assert_eq!(count, 420);
    // Thin catalog floor (< 25 releases) must reject keyword-literalism flukes.
    assert!(format_bandcamp_tag_hit("tape-loops", "top", 4, &releases, &db).is_none());
    let bc_hit = format_bandcamp_tag_hit("tape-loops", "top", count, &releases, &db)
        .expect("expected Bandcamp tag crate");
    assert_eq!(bc_hit.source, "bandcamp_tag");
    assert_eq!(bc_hit.url.as_deref(), Some("https://tench.bandcamp.com/album/tape-loop-study"));

    // KEXP DJ show crate must drop plays from mismatched show_ids (guard against live-broadcast fallback).
    let show_plays = vec![
        KexpPlay {
            artist: "Bill Evans".into(),
            song: "Peace Piece".into(),
            album: "Everybody Digs Bill Evans".into(),
            year: "1959".into(),
            labels: vec!["Riverside".into()],
            comment: "Late night solo piano".into(),
            show_id: Some(9012),
        },
        KexpPlay {
            artist: "Dorothy Ashby".into(),
            song: "Afro-Harping".into(),
            album: "Afro-Harping".into(),
            year: "1968".into(),
            labels: vec!["Cadet".into()],
            comment: String::new(),
            show_id: Some(9012),
        },
        KexpPlay {
            artist: "Alice Coltrane".into(),
            song: "Turiya and Ramakrishna".into(),
            album: "Ptah, the El Daoud".into(),
            year: "1970".into(),
            labels: vec!["Impulse!".into()],
            comment: String::new(),
            show_id: Some(9012),
        },
        KexpPlay {
            artist: "Wrong Live Broadcast Artist".into(),
            song: "Unrelated Pop Track".into(),
            album: "Now".into(),
            year: "2026".into(),
            labels: vec![],
            comment: String::new(),
            show_id: Some(9999),
        },
    ];
    let show_hit = format_kexp_show_hit(9012, "Bill Evans", &show_plays, &db)
        .expect("expected KEXP show crate");
    assert_eq!(show_hit.source, "kexp_show");
    let body = show_hit.full_page_text.unwrap();
    assert!(body.contains("Dorothy Ashby") && body.contains("Alice Coltrane"));
    assert!(!body.contains("Wrong Live Broadcast Artist"));
    let _ = std::fs::remove_file(path);
}

#[tokio::test]
#[ignore = "hits live open-web NTS, KEXP, and blogroll RSS endpoints"]
async fn live_music_discovery_benchmark() {
    let (db, path) = temp_db("live_music_bench");
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .user_agent("Subcore/0.3 (open-source-curiosity-forager)")
        .build()
        .unwrap();

    assert!(discover_music_artifact(&client, "explore_novelty", 0, true, &db).await.is_none());
    assert!(discover_music_artifact(&client, "explore novelty", 0, true, &db).await.is_none());
    assert!(discover_music_artifact(&client, "revisit_comfort", 0, true, &db).await.is_none());

    let hit_nts = discover_music_artifact(&client, "Hiroshi Yoshimura music", 0, false, &db)
        .await
        .expect("expected live NTS co-play crate");
    println!("LIVE[nts] {} | {} | {:?}", hit_nts.source, hit_nts.title, hit_nts.url);
    assert_eq!(hit_nts.source, "nts_radio");

    let hit_kexp = discover_music_artifact(&client, "Hiroshi Yoshimura music", 1, false, &db)
        .await
        .expect("expected live KEXP label-mate crate");
    println!("LIVE[kexp] {} | {} | {:?}", hit_kexp.source, hit_kexp.title, hit_kexp.url);
    assert_eq!(hit_kexp.source, "kexp_label");

    let hit_label = discover_music_artifact(&client, "Warp Records", 0, false, &db)
        .await
        .expect("expected live KEXP label crate for Warp Records");
    println!("LIVE[label] {} | {} | {:?}", hit_label.source, hit_label.title, hit_label.url);
    assert_eq!(hit_label.source, "kexp_label");

    let hit_scene_0 = discover_music_artifact(&client, "ambient electronic and experimental music", 0, false, &db)
        .await
        .expect("expected live scene hit (blogroll or NTS)");
    println!("LIVE[scene0] {} | {} | {:?}", hit_scene_0.source, hit_scene_0.title, hit_scene_0.url);
    assert_ne!(hit_scene_0.source, "itunes_music");

    let hit_scene_1 = discover_music_artifact(&client, "ambient electronic and experimental music", 1, false, &db)
        .await
        .expect("expected live NTS scene mix");
    println!("LIVE[scene1] {} | {} | {:?}", hit_scene_1.source, hit_scene_1.title, hit_scene_1.url);
    assert_eq!(hit_scene_1.source, "nts_radio");

    let _ = std::fs::remove_file(path);
}
