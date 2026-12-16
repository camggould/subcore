use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn unique_test_dir(tag: &str) -> PathBuf {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("subcore_cfg_iso_{tag}_{nanos}_{seq}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

struct RuntimeCacheResetGuard;

impl Drop for RuntimeCacheResetGuard {
    fn drop(&mut self) {
        clear_runtime_config_cache();
    }
}

#[test]
fn isolated_test_settings_ignore_foreign_global_runtime_config() {
    let _guard = RuntimeCacheResetGuard;
    let host_dir = unique_test_dir("host");
    let test_dir = unique_test_dir("isolated");

    let host_cfg = SubcoreFileConfig {
        onboarding_completed: true,
        user_name: Some("HostUser".to_string()),
        agent_name: Some("HostAgent".to_string()),
        tts_voice: Some("bm_host_custom".to_string()),
        mock_hardware: Some(false),
        small_llm_url: Some("http://127.0.0.1:19998/v1".to_string()),
        small_llm_model: Some("host-small-model".to_string()),
        sandbox_github_repo: Some("host/private-repo".to_string()),
        ..SubcoreFileConfig::default()
    };
    let host_path = host_dir.join("subcore.config.json");
    save_file_config(&host_path, &host_cfg).expect("save host cfg");
    assert_eq!(runtime_config_path(), Some(normalize_cfg_key(&host_path)));

    let mut isolated = Settings::for_test(&test_dir);
    isolated.user_name = "Alex".to_string();
    isolated.small_llm_model = "gemma3:4b".to_string();
    isolated.sandbox_github_repo = Some("example/subcore-sandbox".to_string());

    assert_eq!(isolated.effective_user_name(), "Alex");
    let eff = isolated.effective();
    assert_eq!(eff.user_name, "Alex");
    assert_eq!(eff.default_agent_name, "Subcore");
    assert_eq!(eff.tts_voice, crate::core::voice_stream::DEFAULT_TTS_VOICE);
    assert!(eff.mock_hardware);
    assert_eq!(eff.small_llm_model, "gemma3:4b");
    assert_eq!(eff.sandbox_github_repo.as_deref(), Some("example/subcore-sandbox"));

    let ephemeral = Settings::for_test_ephemeral();
    assert_eq!(ephemeral.effective_user_name(), "User");
    assert!(ephemeral.effective().mock_hardware);

    let _ = fs::remove_dir_all(host_dir);
    let _ = fs::remove_dir_all(test_dir);
}

#[test]
fn runtime_config_path_tracks_primary_saves_and_clears_on_removal() {
    let _guard = RuntimeCacheResetGuard;
    let root = unique_test_dir("track");
    let primary_path = root.join("subcore.config.json");
    let nested_path = root.join("agents").join("atlas").join("subcore.config.json");

    let primary_cfg = SubcoreFileConfig {
        user_name: Some("Jordan".to_string()),
        agent_name: Some("Primary".to_string()),
        ..SubcoreFileConfig::default()
    };
    save_file_config(&primary_path, &primary_cfg).expect("save primary");
    assert_eq!(runtime_config_path(), Some(normalize_cfg_key(&primary_path)));
    assert_eq!(current_runtime_config().user_name.as_deref(), Some("Jordan"));

    // Saving a nested secondary agent config must NOT hijack primary tracking
    let nested_cfg = SubcoreFileConfig {
        user_name: Some("SecondaryUser".to_string()),
        agent_name: Some("Atlas".to_string()),
        ..SubcoreFileConfig::default()
    };
    save_file_config(&nested_path, &nested_cfg).expect("save nested");
    assert_eq!(runtime_config_path(), Some(normalize_cfg_key(&primary_path)));
    assert_eq!(current_runtime_config().user_name.as_deref(), Some("Jordan"));
    assert_eq!(
        runtime_config_for_path(&nested_path).and_then(|c| c.agent_name),
        Some("Atlas".to_string())
    );

    // Removing nested config leaves primary tracking intact
    remove_runtime_config_for_path(&nested_path);
    assert!(runtime_config_for_path(&nested_path).is_none());
    assert_eq!(runtime_config_path(), Some(normalize_cfg_key(&primary_path)));

    // Removing the tracked primary config clears tracked path and resets global fallback
    remove_runtime_config_for_path(&primary_path);
    assert!(runtime_config_for_path(&primary_path).is_none());
    assert!(runtime_config_path().is_none());
    assert!(current_runtime_config().user_name.is_none());

    let _ = fs::remove_dir_all(root);
}

#[test]
fn normalize_cfg_key_matches_before_and_after_file_creation() {
    let _guard = RuntimeCacheResetGuard;
    let dir = unique_test_dir("norm");
    let cfg_path = dir.join("subcore.config.json");
    assert!(!cfg_path.exists());

    let key_before = normalize_cfg_key(&cfg_path);
    let mut cfg = SubcoreFileConfig::default();
    cfg.agent_name = Some("BeforeWrite".to_string());
    set_runtime_config_for_path(&cfg_path, cfg);

    fs::write(&cfg_path, "{}").expect("create file");
    let key_after = normalize_cfg_key(&cfg_path);
    assert_eq!(key_before, key_after);

    let canonical_path = fs::canonicalize(&cfg_path).unwrap();
    assert_eq!(
        runtime_config_for_path(&canonical_path).and_then(|c| c.agent_name),
        Some("BeforeWrite".to_string())
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn ephemeral_probe_path_preserves_candidate_overrides_without_touching_global_config() {
    let _guard = RuntimeCacheResetGuard;
    let dir = unique_test_dir("probe");
    let primary_path = dir.join("subcore.config.json");

    let saved = SubcoreFileConfig {
        cortex_provider: Some("anthropic".to_string()),
        cortex_model: Some("claude-saved".to_string()),
        ..SubcoreFileConfig::default()
    };
    save_file_config(&primary_path, &saved).expect("save primary");

    let primary = Settings::for_test(&dir);
    assert_eq!(primary.effective().cortex_provider, "anthropic");

    let mut probe = primary.effective();
    probe.cortex_provider = "openai_compat".to_string();
    probe.cortex_api_url = Some("http://127.0.0.1:11434/v1".to_string());
    probe.cortex_model = Some("qwen2.5:14b".to_string());
    probe.config_path = primary.config_path.with_extension("cortex-probe.ephemeral");

    let probe_eff = probe.effective();
    assert_eq!(probe_eff.cortex_provider, "openai_compat");
    assert_eq!(probe_eff.cortex_model.as_deref(), Some("qwen2.5:14b"));
    assert_eq!(
        crate::cortex::agy::resolve_cortex_provider(&probe),
        "openai_compat"
    );

    // Primary config and global tracking remain completely untouched
    assert_eq!(primary.effective().cortex_provider, "anthropic");
    assert_eq!(current_runtime_config().cortex_provider.as_deref(), Some("anthropic"));

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn secondary_agent_effective_user_name_does_not_leak_global_when_uncached() {
    let _guard = RuntimeCacheResetGuard;
    let root = unique_test_dir("sec_user");
    let primary_path = root.join("subcore.config.json");
    let primary_cfg = SubcoreFileConfig {
        user_name: Some("GlobalLeak".to_string()),
        ..SubcoreFileConfig::default()
    };
    save_file_config(&primary_path, &primary_cfg).expect("save primary");

    let agent_dir = root.join("agents").join("spark");
    let profile = AgentProfile {
        id: "spark".to_string(),
        name: "Spark".to_string(),
        tagline: None,
        accent: "#38bdf8".to_string(),
        is_primary: false,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    let mut base = Settings::for_test(&root);
    base.user_name = "LocalUser".to_string();
    let secondary = Settings::for_agent_dir(&base, &profile, &agent_dir);

    // Even after removing secondary's cached path entry, it must not leak primary's global user_name
    remove_runtime_config_for_path(&secondary.config_path);
    assert_eq!(secondary.effective_user_name(), "LocalUser");

    let _ = fs::remove_dir_all(root);
}
