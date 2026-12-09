use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use subcore_lib::actuators::{ActuatorRequest, MotorCortex};
use subcore_lib::config::Settings;
use subcore_lib::core::memory::retrieve_selective_context;
use subcore_lib::cortex::modulation::build_modulated_prompt;
use subcore_lib::schemas::IosSignalPayload;
use subcore_lib::server::build_companion_router;
use subcore_lib::AppState;

fn temp_test_settings(name: &str, ios_token: Option<&str>) -> (Settings, PathBuf) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("subcore_stage1_{name}_{nanos}"));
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
        ios_ingest_token: ios_token.map(|s| s.to_string()),
        ntfy_topic_url: Some("https://ntfy.example.local/subcore-test".to_string()),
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
async fn stage1_ios_arrival_reflex_and_travel_plasticity_lock() {
    let (settings, dir) = temp_test_settings("arrival_reflex", None);
    let app = Arc::new(AppState::new(settings).unwrap());

    // Simulate a strained day in state
    {
        let mut st = app.current_state.lock().await;
        st.energy = 0.38;
        st.friction = 0.72;
    }

    // 1. iPhone reports approaching home (8m ETA) on a high-strain day
    let res = app
        .ingest_ios_signal(IosSignalPayload {
            event_type: "arriving_home".to_string(),
            location_context: Some("commuting".to_string()),
            eta_home_min: Some(8.0),
            carplay_connected: Some(true),
            steps_today: Some(9420),
            ..Default::default()
        })
        .await
        .expect("ios ingest should succeed");

    assert_eq!(res.status, "ok");
    assert!(!res.plasticity_auto_locked);
    assert!(res
        .thalamus
        .top_salience
        .iter()
        .any(|d| d.channel == "ios_location"));
    // High-strain arrival should fire Tier 0 WiZ + Tier 1 Push reflexes
    assert!(
        res.triggered_actions
            .iter()
            .any(|a| a.actuator == "wiz_lights" && a.tier == "tier0_reflex"),
        "expected Tier 0 WiZ arrival reflex"
    );
    assert!(
        res.triggered_actions
            .iter()
            .any(|a| a.actuator == "ios_push" && a.tier == "tier1_device"),
        "expected Tier 1 iPhone push notification"
    );

    // 2. Verify actions persisted in SQLite audit log & live snapshot
    let snap = app.build_snapshot().await.unwrap();
    assert!(!snap.recent_actions.is_empty());
    assert_eq!(
        snap.thalamus
            .ios_state
            .as_ref()
            .and_then(|s| s.steps_today),
        Some(9420)
    );

    // 3. Verify modulation prompt includes Thalamus salience + iPhone edge + Behavioral Core + Learned Style
    let retrieved = retrieve_selective_context(&app.settings, &app.db, "I'm beat today", &snap.thalamus);
    let prompt = build_modulated_prompt(
        "I'm beat today",
        &snap.state,
        &snap.policy,
        &snap.style,
        &snap.thalamus,
        &retrieved,
        &[],
        None,
        snap.latest_tick.as_ref(),
        &[],
        &snap.recent_events,
        &[],
        true,
    );
    assert!(prompt.contains("ANTI-BLANDNESS CONTRACT"));
    assert!(prompt.contains("LEARNED INTERACTION POLICY"));
    assert!(prompt.contains("Thalamus Top Salience Deltas:"));
    assert!(prompt.contains("iPhone Edge (arriving_home):"));
    assert!(prompt.contains("Solar Phase:"));
    assert!(prompt.contains("IN-CONTEXT BEHAVIORAL CORE"));

    // 4. Travel location auto-locks the Plasticity Gate
    assert!(!app.plasticity_gate.is_locked());
    let travel_res = app
        .ingest_ios_signal(IosSignalPayload {
            event_type: "state_ping".to_string(),
            location_context: Some("travel".to_string()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(travel_res.plasticity_auto_locked);
    assert!(app.plasticity_gate.is_locked());
    assert!(travel_res.state.plasticity_locked);

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn tier2_financial_proposals_never_auto_execute() {
    let (settings, dir) = temp_test_settings("tier2_guard", None);
    let app = Arc::new(AppState::new(settings).unwrap());

    let log = MotorCortex::execute(
        ActuatorRequest::StagedProposal {
            category: "food_delivery".to_string(),
            title: "Favorite Sweetgreen Harvest Bowl".to_string(),
            summary: "Healthy dinner timed for your 6:15 PM arrival (within dining budget)".to_string(),
            estimated_cost_usd: Some(19.50),
            reason: "hard day arrival support".to_string(),
        },
        &app.settings,
        &app.db,
    )
    .await;

    assert_eq!(log.tier, "tier2_staged");
    assert_eq!(log.status, "staged_pending_approval");
    assert!(log.id.is_some());

    let stored = app.db.get_recent_actuator_actions(5).unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].status, "staged_pending_approval");

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn http_companion_server_ios_ingest_auth_and_actuators() {
    let (settings, dir) = temp_test_settings("http_router", Some("secret-ios-token"));
    let app = Arc::new(AppState::new(settings).unwrap());
    let router = build_companion_router(Arc::clone(&app));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let client = reqwest::Client::new();
    let base = format!("http://{addr}");

    // 1. Missing token -> 401 Unauthorized
    let unauth = client
        .post(format!("{base}/api/ingest/ios"))
        .json(&serde_json::json!({
            "event_type": "focus_change",
            "focus_mode": "dnd"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth.status(), reqwest::StatusCode::UNAUTHORIZED);

    // 2. Valid Bearer token -> 200 OK
    let authed = client
        .post(format!("{base}/api/ingest/ios"))
        .bearer_auth("secret-ios-token")
        .json(&serde_json::json!({
            "event_type": "focus_change",
            "focus_mode": "dnd",
            "location_context": "home"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(authed.status(), reqwest::StatusCode::OK);
    let body: serde_json::Value = authed.json().await.unwrap();
    assert_eq!(body["status"], "ok");
    assert_eq!(body["thalamus"]["ios_state"]["focus_mode"], "dnd");

    // 3. Actuator endpoints (Focus + Push + WiZ + List)
    let focus_resp = client
        .post(format!("{base}/api/actuators/focus"))
        .json(&serde_json::json!({ "enabled": true, "reason": "integration test" }))
        .send()
        .await
        .unwrap();
    assert_eq!(focus_resp.status(), reqwest::StatusCode::OK);
    let focus_json: serde_json::Value = focus_resp.json().await.unwrap();
    assert_eq!(focus_json["actuator"], "ios_focus");
    assert_eq!(focus_json["status"], "simulated");

    let push_resp = client
        .post(format!("{base}/api/actuators/push"))
        .json(&serde_json::json!({ "title": "Hello", "body": "World" }))
        .send()
        .await
        .unwrap();
    assert_eq!(push_resp.status(), reqwest::StatusCode::OK);

    let list_resp = client
        .get(format!("{base}/api/actuators"))
        .send()
        .await
        .unwrap();
    assert_eq!(list_resp.status(), reqwest::StatusCode::OK);
    let actions: Vec<serde_json::Value> = list_resp.json().await.unwrap();
    assert!(actions.len() >= 2);

    // 4. Snapshot includes thalamus & recent_actions
    let snap_resp = client
        .get(format!("{base}/api/snapshot"))
        .send()
        .await
        .unwrap();
    assert_eq!(snap_resp.status(), reqwest::StatusCode::OK);
    let snap_json: serde_json::Value = snap_resp.json().await.unwrap();
    assert!(snap_json["thalamus"]["solar_phase"].is_string());
    assert!(snap_json["recent_actions"].as_array().unwrap().len() >= 2);

    server_handle.abort();
    let _ = std::fs::remove_dir_all(dir);
}
