use chrono::Utc;

use super::radio_label::{
    format_kexp_label_hit, format_nts_hit, nts_tracklist_find_seed, pick_distinctive_label,
    KexpPlay, NtsTrack,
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
        },
        KexpPlay {
            artist: "Hiroshi Yoshimura".into(),
            song: "Green".into(),
            album: "Green".into(),
            year: "1986".into(),
            labels: vec!["Temporal Drift".into()],
            comment: String::new(),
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
        },
        KexpPlay {
            artist: "Takuro Okada".into(),
            song: "Mahidere Birhan".into(),
            album: "Konoma".into(),
            year: "2024".into(),
            labels: vec!["Temporal Drift".into()],
            comment: "Cosmic jazz explorations from Tokyo".into(),
        },
        KexpPlay {
            artist: "Les Rallizes Dénudés".into(),
            song: "White Awakening".into(),
            album: "Disque 4".into(),
            year: "1976".into(),
            labels: vec!["Temporal Drift".into()],
            comment: "Archival Japanese psych rock".into(),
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
