use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use subcore_lib::config::Settings;
use subcore_lib::core::energy::EnergyMeter;
use subcore_lib::core::memory::retrieve_selective_context;
use subcore_lib::server::build_companion_router;
use subcore_lib::AppState;

fn temp_settings(name: &str) -> (Settings, PathBuf) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("subcore_brain_{name}_{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();

    let settings = Settings {
        mock_hardware: true,
        db_path: dir.join("subcortical.db"),
        dreams_path: dir.join("dreams.md"),
        scratchpad_path: dir.join("scratchpad.md"),
        persona_memory_path: dir.join("persona_memory.md"),
        inner_notebook_path: dir.join("inner_notebook.md"),
        sandbox_dir: dir.join("sandbox"),
        gallery_dir: dir.join("gallery"),
        local_cpu_watts: 0.6,
        api_port: 0,
        tick_interval_sec: 30,
        coros_poll_interval_min: 15,
        wiz_bulb_ips: vec![],
        agy_bin: "agy".to_string(),
        agy_model: String::new(),
        agy_effort: "low".to_string(),
        agy_timeout_sec: 30,
        ema_alpha: 0.2,
        ios_ingest_token: None,
        ntfy_topic_url: None,
        ntfy_token: None,
        apns_key_path: None,
        apns_key_id: None,
        apns_team_id: None,
        apns_bundle_id: "com.camggould.subcore".to_string(),
        focus_shortcut_on: "Subcore Evening DND".to_string(),
        focus_shortcut_off: "Subcore Focus Off".to_string(),
        home_arrival_wiz_brightness: 120,
        home_arrival_wiz_temp: 2700,
        latitude: Some(30.2672),
        longitude: Some(-97.7431),
        totem_bin: "totem".to_string(),
        totem_url: None,
        totem_token: None,
        totem_arrival_scene: None,
        sandbox_github_repo: None,
        sandbox_deploy_url: None,
        creative_effort: "high".to_string(),
        creative_timeout_sec: 180,
        creative_max_steps: 20,
        small_llm_url: None,
        small_llm_model: "qwen2.5:3b".to_string(),
        small_llm_api_key: None,
        bsky_handle: None,
        bsky_app_password: None,
        bsky_pds_url: "https://bsky.social".to_string(),
        bsky_enabled: false,
    };
    (settings, dir)
}

#[tokio::test]
async fn non_note_memory_fts5_topics_skills_and_energy_api() {
    let (settings, dir) = temp_settings("fts_energy");
    let app = Arc::new(AppState::new(settings).unwrap());

    // 1. Seed raw experience (automatically indexed into SQLite FTS5)
    let _ = app
        .db
        .insert_chat_message("user", "My left calf felt tight after Tuesday hill repeats", None, false)
        .unwrap();
    let _ = app
        .db
        .insert_episodic_event("user_note", r#"{"text":"Wife wants to watch cozy sci-fi tonight"}"#)
        .unwrap();

    // 2. Selective 0-token retrieval should pull matching Topic Dossiers + FTS5 hit
    let snap = app.build_snapshot().await.unwrap();
    let retrieved = retrieve_selective_context(
        &app.settings,
        &app.db,
        "How should I train with my tight calf after Tuesday hills?",
        &snap.thalamus,
    );
    assert!(retrieved.topics.iter().any(|t| t.slug == "training_recovery"));
    assert!(retrieved
        .fts_hits
        .iter()
        .any(|h| h.snippet.to_ascii_lowercase().contains("calf")));

    // 3. Exercise Energy Metering (subcortical op + blocked wakeup + cortical call)
    EnergyMeter::record_subcortical_op(&app.db, &app.settings, "subcortical_tick", "tier0_reflex", 500);
    EnergyMeter::record_blocked_wakeup(&app.db, &app.settings, "basal_ganglia_nogo", 150);
    EnergyMeter::record_cortical_call(
        &app.db,
        &app.settings,
        "user_chat",
        "tier2_light_cortex",
        1_200_000,
        1200,
        400,
        "low",
    );

    // 4. Spin up live Axum companion router and exercise new endpoints
    let router = build_companion_router(Arc::clone(&app));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let client = reqwest::Client::new();
    let base = format!("http://{addr}");

    // /api/energy
    let en: serde_json::Value = client
        .get(format!("{base}/api/energy"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(en["wakeups_saved_24h"], 1);
    assert!(en["est_joules_saved_24h"].as_f64().unwrap() >= 200.0);
    assert!(en["subcortical_ops_24h"].as_u64().unwrap() >= 2);
    assert_eq!(en["cortical_calls_24h"], 1);
    assert!(en["offload_ratio_pct"].as_f64().unwrap() > 50.0);

    // /api/memory/search (0-token FTS5)
    let hits: Vec<serde_json::Value> = client
        .get(format!("{base}/api/memory/search?q=calf"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(!hits.is_empty());

    // /api/memory/topics & /api/memory/skills
    let topics: Vec<serde_json::Value> = client
        .get(format!("{base}/api/memory/topics"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(topics.len() >= 3);

    let skills: Vec<serde_json::Value> = client
        .get(format!("{base}/api/memory/skills"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(skills.len() >= 2);

    // /api/feedback (Basal Ganglia reward)
    // Simulate one Go decision first so last_nudge_context exists
    {
        let mut bg = app.basal_ganglia.lock().await;
        bg.decide_proactive_wake("workout_completed", &snap.state, &snap.thalamus, 5.0, chrono::Utc::now());
    }
    let bg_resp: serde_json::Value = client
        .post(format!("{base}/api/feedback"))
        .json(&serde_json::json!({ "positive": true }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(bg_resp["positive_rewards"], 1);

    // /api/vibe/correct trains online LVQ VibeLearner & persists correction count
    let vibe_resp: serde_json::Value = client
        .post(format!("{base}/api/vibe/correct"))
        .json(&serde_json::json!({ "vibe": "Locked In" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(vibe_resp["message"].as_str().unwrap().contains("Locked In"));
    assert_eq!(vibe_resp["snapshot"]["vibe_corrections"], 1);

    // Voice Anchor retrieval after positive engagement on assistant turn
    let _ = app
        .db
        .insert_chat_message("assistant", "Skip the track work tonight, protect that calf.", Some("Worn Thin"), false)
        .unwrap();
    let _ = app.db.adjust_latest_assistant_engagement(1.5).unwrap();
    let anchors = app.db.get_top_voice_anchors(2).unwrap();
    assert!(!anchors.is_empty());
    assert!(anchors[0].assistant_text.contains("protect that calf"));

    // /api/snapshot exposes locus_coeruleus, basal_ganglia, energy, style, and vibe_corrections
    let live: serde_json::Value = client
        .get(format!("{base}/api/snapshot"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(live["locus_coeruleus"]["arousal"].is_number());
    assert!(live["basal_ganglia"]["decisions_total"].as_u64().unwrap() >= 1);
    assert!(live["energy"]["avg_total_mw"].is_number());
    assert!(live["style"]["target_words"].as_u64().unwrap() >= 14);
    assert_eq!(live["vibe_corrections"], 1);
    assert!(live["social_rhythm"]["hourly_curve"].as_array().unwrap().len() == 24);
    assert!(live["curiosity"]["top_interests"].as_array().unwrap().len() >= 4);

    // /api/curiosity/forage runs a bounded curiosity dive and stores an unshared agent experience
    let forged: serde_json::Value = client
        .post(format!("{base}/api/curiosity/forage"))
        .json(&serde_json::json!({ "topic": "modular synth architecture" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(forged["topic_slug"], "modular-synth-architecture");
    assert!(forged["shared_at"].is_null());

    // /api/curiosity reflects the newly pocketed find
    let cur_snap: serde_json::Value = client
        .get(format!("{base}/api/curiosity"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(cur_snap["unshared_finds"], 1);
    assert_eq!(cur_snap["forages_today"], 1);

    // /api/social-rhythm endpoint works cleanly
    let sr_snap: serde_json::Value = client
        .get(format!("{base}/api/social-rhythm"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(sr_snap["hourly_curve"].as_array().unwrap().len(), 24);

    // /api/curiosity/forage with mode=sandbox_tinker builds a playable HTML toy in ./data/sandbox/
    let tinkered: serde_json::Value = client
        .post(format!("{base}/api/curiosity/forage"))
        .json(&serde_json::json!({ "topic": "gravity waves", "mode": "sandbox_tinker" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(tinkered["mode"], "sandbox_tinker");
    assert!(tinkered["url"].as_str().unwrap().starts_with("/sandbox/"));

    // /api/sandbox lists the newly created HTML toy and /api/sandbox/run runs isolated JS
    let sb_list: Vec<serde_json::Value> = client
        .get(format!("{base}/api/sandbox"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(!sb_list.is_empty());

    let sb_run: serde_json::Value = client
        .post(format!("{base}/api/sandbox/run"))
        .json(&serde_json::json!({
            "lang": "node",
            "filename": "ping.js",
            "code": "console.log('sandbox-ok-' + (6 * 7));"
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(sb_run["exit_code"], 0, "sb_run was: {sb_run}");
    assert!(sb_run["stdout"].as_str().unwrap().contains("sandbox-ok-42"));

    // /api/actuators/totem exposes simulated Totem hub & enforces Tier 2 staging on locks
    let totem_snap: serde_json::Value = client
        .get(format!("{base}/api/actuators/totem"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(totem_snap["running"], true);
    assert_eq!(totem_snap["devices"].as_array().unwrap().len(), 2);

    let totem_staged: serde_json::Value = client
        .post(format!("{base}/api/actuators/totem"))
        .json(&serde_json::json!({ "action": "unlock", "target": "Front Door" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(totem_staged["status"], "staged_pending_approval");
    assert_eq!(totem_staged["tier"], "tier2_staged");

    server.abort();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn insula_amygdala_dmn_and_self_model_end_to_end() {
    let (settings, dir) = temp_settings("insula_amygdala_dmn");
    let app = Arc::new(AppState::new(settings).unwrap());

    // Seed emotionally charged & mundane chat messages so memory_traces & DMN have material
    let _ = app
        .db
        .insert_chat_message(
            "user",
            "That haunting charcoal sketch and our talk about finite time really stayed with me",
            None,
            false,
        )
        .unwrap();
    let _ = app
        .db
        .insert_chat_message("user", "ok cool", None, false)
        .unwrap();

    // Advance Insula by 6 simulated idle hours so boredom climbs into annoying territory
    {
        let mut ins = app.insula.lock().await;
        let t0 = chrono::Utc::now() - chrono::Duration::hours(6);
        ins.state.last_tick_at = Some(t0);
        ins.state.last_creation_at = Some(t0 - chrono::Duration::hours(4));
        ins.state.last_dive_at = Some(t0 - chrono::Duration::hours(4));
        ins.step(chrono::Utc::now(), false);
    }

    let router = build_companion_router(Arc::clone(&app));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let client = reqwest::Client::new();
    let base = format!("http://{addr}");

    // 1. /api/insula reflects real elevated boredom & accelerated impulse multiplier
    let insula: serde_json::Value = client
        .get(format!("{base}/api/insula"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(insula["boredom"].as_f64().unwrap() >= 0.75, "insula={insula}");
    assert_eq!(insula["dominant_drive"], "boredom");
    assert!(insula["impulse_pace_multiplier"].as_f64().unwrap() < 0.75);

    // 2. /api/memory/vitality reports real amygdala traces
    let vit: serde_json::Value = client
        .get(format!("{base}/api/memory/vitality"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(vit["total_traces"].as_u64().unwrap() >= 2, "vit={vit}");
    assert!(vit["vivid_count"].as_u64().unwrap() >= 2);

    // 3. /api/dmn/wander forms an obsession, then a second wander evolves/changes its mind!
    let w1: serde_json::Value = client
        .post(format!("{base}/api/dmn/wander"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(w1["dmn"]["active_threads"].as_array().unwrap().len(), 1, "w1={w1}");

    let w2: serde_json::Value = client
        .post(format!("{base}/api/dmn/wander"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(w2["dmn"]["mind_changes_total"].as_u64().unwrap(), 1, "w2={w2}");
    assert_eq!(w2["dmn"]["evolved_threads"].as_array().unwrap().len(), 1);

    // 4. /api/self-model reflects live Insula, DMN mind-changes, Temporal Cortex, and Memory Vitality
    let sm: serde_json::Value = client
        .get(format!("{base}/api/self-model"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let prompt_block = sm["prompt_block"].as_str().unwrap();
    assert!(prompt_block.contains("INSULA"));
    assert!(prompt_block.contains("DEFAULT MODE NETWORK"));
    assert!(prompt_block.contains("TEMPORAL CORTEX"));
    assert!(prompt_block.contains("changed mind"));

    server.abort();
    let _ = std::fs::remove_dir_all(dir);
}
