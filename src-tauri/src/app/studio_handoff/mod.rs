mod prompt;

use std::future::Future;
use std::sync::Arc;
use std::time::Instant;

use chrono::{Local, Utc};
use tokio::sync::{broadcast, Mutex};
use tracing::warn;

use crate::actuators::{has_iphone_push_channel, ActuatorRequest, MotorCortex};
use crate::config::Settings;
use crate::core::associative::{AssociativeMemory, SensoryContextInput};
use crate::core::backchannel::{
    append_backchannel_message, start_backchannel_agent_activity,
    update_backchannel_agent_progress_for_run,
};
use crate::core::broca::Broca;
use crate::core::dmn::{DefaultModeNetwork, DmnState};
use crate::core::energy::EnergyMeter;
use crate::core::fabric::PatternFabric;
use crate::core::style_learner::{StyleLearner, StyleLearnerState};
use crate::cortex::agy::generate_with_agy_custom;
use crate::db::EpisodicDb;
use crate::schemas::{BrainActivationEvent, InsulaSnapshot, StylePolicySnapshot, VoiceAnchor};
use crate::sensors::vision::AmbientVision;
use crate::{DMN_STATE_KV_KEY, STYLE_LEARNER_KV_KEY};

use super::studio::sanitize_studio_chat_message;
use super::tags::{
    extract_and_apply_meme_tags, extract_and_apply_send_image_tags, load_agent_identity,
};

pub(crate) use prompt::{
    build_studio_completion_card, build_studio_handoff_prompt, collect_handoff_visuals,
    count_image_markers, extract_pr_urls, format_push_preview, is_silent_token,
    load_recent_channel_context, record_session_screenshots, rejoin_image_markers,
    resolve_studio_subtitle, should_run_handoff_llm, split_image_markers, strip_speaker_prefix,
    StudioHandoffInput, StudioHandoffOutcome,
};

#[allow(clippy::too_many_arguments)]
async fn finalize_handoff_candidate(
    raw_candidate: &str,
    agent_name: &str,
    settings: &Settings,
    db: &EpisodicDb,
    style_policy: &StylePolicySnapshot,
    insula: &InsulaSnapshot,
    voice_anchors: &[VoiceAnchor],
    overused_tics: &[String],
    trigger_context: &str,
    run_broca: bool,
) -> (String, usize) {
    let stripped = strip_speaker_prefix(raw_candidate, agent_name);
    let vision_mux = Mutex::new(AmbientVision::new(db));
    let after_images = extract_and_apply_send_image_tags(stripped, settings, &vision_mux, db).await;
    let after_memes = if after_images.contains("<meme") || after_images.contains("<reaction_meme") {
        extract_and_apply_meme_tags(&after_images, &settings.gallery_dir).await
    } else {
        after_images
    };
    let sanitized = sanitize_studio_chat_message(&after_memes);
    let (img_markers, prose) = split_image_markers(&sanitized);
    let final_prose = if run_broca && !prose.is_empty() {
        Broca::apply_voice_pass_if_needed(
            settings, agent_name, &prose, trigger_context, "low",
            style_policy, insula, voice_anchors, overused_tics,
        )
        .await
        .text
        .trim()
        .to_string()
    } else {
        prose
    };
    let combined = rejoin_image_markers(&img_markers, &final_prose);
    let img_count = count_image_markers(&combined);
    (combined, img_count)
}

async fn build_raw_fallback(
    input: &StudioHandoffInput,
    agent_name: &str,
    settings: &Settings,
    db: &EpisodicDb,
    style_policy: &StylePolicySnapshot,
) -> (Option<String>, usize) {
    let Some(raw) = input
        .raw_final_message
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return (None, 0);
    };
    let (clean, img_count) = finalize_handoff_candidate(
        raw, agent_name, settings, db, style_policy,
        &input.insula_snapshot, &[], &[], &input.goal, false,
    )
    .await;
    if clean.is_empty() { (None, 0) } else { (Some(clean), img_count) }
}

/// Run the Studio wrap-up through the agent's living voice/mind prompt and `<send_image>` pipeline,
/// falling back cleanly to the sanitized raw Studio summary on error or empty output.
pub(crate) async fn compose_studio_handoff_with_fn<F, Fut>(
    input: &StudioHandoffInput,
    settings: &Settings,
    db: &EpisodicDb,
    fabric_arc: &Arc<Mutex<PatternFabric>>,
    generate_fn: F,
) -> StudioHandoffOutcome
where
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = Result<String, String>>,
{
    let ident = load_agent_identity(db);
    let user_name = settings.effective_user_name();
    let latest_state = db.get_latest_state().ok().flatten().unwrap_or_default();
    let persisted_style: Option<StyleLearnerState> = db
        .get_kv(STYLE_LEARNER_KV_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok());
    let style_seed = input.raw_final_message.as_deref().unwrap_or(&input.goal);
    let style_policy =
        StyleLearner::new(persisted_style).compute_turn_policy(style_seed, "Clear", &latest_state);

    if !should_run_handoff_llm(input) {
        return StudioHandoffOutcome {
            body: None,
            used_llm: false,
            fallback_reason: Some("quiet_halt_or_checkpoint".to_string()),
            attached_images: 0,
        };
    }
    if settings.mock_hardware {
        let (fallback, attached) =
            build_raw_fallback(input, &ident.name, settings, db, &style_policy).await;
        return StudioHandoffOutcome {
            body: fallback,
            used_llm: false,
            fallback_reason: Some("mock_hardware".to_string()),
            attached_images: attached,
        };
    }

    let persisted_dmn: Option<DmnState> = db
        .get_kv(DMN_STATE_KV_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok());
    let dmn_snap = DefaultModeNetwork::new(persisted_dmn).snapshot(db);
    let voice_anchors = db.get_decayed_voice_anchors(3, false).unwrap_or_default();
    let (channel_transcript, backchannel_peers, recent_self_msgs) = load_recent_channel_context(
        input,
        settings,
        db,
        &ident.name,
        ident.tagline.as_deref(),
    );
    let overused_tics = Broca::detect_overused_tics(&recent_self_msgs);
    let broca_block =
        Broca::format_malleable_style_block(&recent_self_msgs, &input.insula_snapshot, &dmn_snap);
    let recent_own_lines: Vec<String> = recent_self_msgs
        .iter()
        .filter(|s| !s.trim().is_empty() && s.len() >= 12)
        .take(4)
        .map(|s| s.replace('\n', " ").chars().take(180).collect::<String>())
        .collect();
    let speaker_key = if input.origin_backchannel.is_some() {
        "peer:backchannel"
    } else {
        "source:primary_user"
    };
    let fabric_mind_block = fabric_arc
        .lock()
        .await
        .build_unified_mind_context(Some(speaker_key), true);
    let visuals = collect_handoff_visuals(input, settings);
    let prompt = build_studio_handoff_prompt(
        &ident.name, ident.tagline.as_deref().unwrap_or("companion agent"), &user_name,
        input, &visuals, &style_policy, &broca_block, &fabric_mind_block,
        &voice_anchors, &recent_own_lines, &channel_transcript, backchannel_peers.as_deref(),
    );

    let prompt_len = prompt.len();
    let llm_start = Instant::now();
    match generate_fn(prompt).await {
        Ok(raw_handoff) => {
            EnergyMeter::record_cortical_call(
                db, settings, "studio_handoff", "tier3_full_cortex",
                llm_start.elapsed().as_micros() as u64, prompt_len, raw_handoff.len(), "low",
            );
            let (mut clean, attached) = finalize_handoff_candidate(
                &raw_handoff, &ident.name, settings, db, &style_policy,
                &input.insula_snapshot, &voice_anchors, &overused_tics, &input.goal, true,
            )
            .await;

            if is_silent_token(&clean) && attached == 0 {
                warn!("Studio mindful handoff returned empty/silent output; falling back to raw summary");
                let (fallback, fb_attached) =
                    build_raw_fallback(input, &ident.name, settings, db, &style_policy).await;
                return StudioHandoffOutcome {
                    body: fallback,
                    used_llm: false,
                    fallback_reason: Some("empty_handoff_output".to_string()),
                    attached_images: fb_attached,
                };
            }
            if let Some(ref raw_orig) = input.raw_final_message {
                let missing_prs: Vec<String> = extract_pr_urls(raw_orig)
                    .into_iter()
                    .filter(|u| !clean.contains(u.as_str()))
                    .collect();
                if !missing_prs.is_empty() {
                    clean.push_str("\n\n");
                    clean.push_str(&missing_prs.join("\n"));
                }
            }
            StudioHandoffOutcome {
                body: Some(clean),
                used_llm: true,
                fallback_reason: None,
                attached_images: attached,
            }
        }
        Err(err) => {
            warn!("Studio mindful handoff pass failed ({err}); falling back to raw summary");
            let (fallback, fb_attached) =
                build_raw_fallback(input, &ident.name, settings, db, &style_policy).await;
            StudioHandoffOutcome {
                body: fallback,
                used_llm: false,
                fallback_reason: Some(err),
                attached_images: fb_attached,
            }
        }
    }
}

/// Run the mindful handoff pass and deliver the completed Studio message into Backchannel or DM.
pub(crate) async fn deliver_studio_handoff(
    input: StudioHandoffInput,
    settings: &Settings,
    db: &EpisodicDb,
    fabric_arc: &Arc<Mutex<PatternFabric>>,
    brain_tx: &broadcast::Sender<BrainActivationEvent>,
) -> StudioHandoffOutcome {
    let bc_activity_guard = input.origin_backchannel.as_ref().map(|bc| {
        let guard = start_backchannel_agent_activity(
            bc.agent_id.clone(),
            bc.agent_name.clone(),
            bc.agent_accent.clone(),
            bc.avatar_url.clone(),
        );
        update_backchannel_agent_progress_for_run(
            &bc.agent_id,
            guard.run_id(),
            "thinking",
            "Wrapping up Studio summary…",
        );
        guard
    });

    let outcome = compose_studio_handoff_with_fn(
        &input,
        settings,
        db,
        fabric_arc,
        |prompt| async move {
            generate_with_agy_custom(&prompt, settings, false, Some("low"), Some(60)).await
        },
    )
    .await;

    let studio_card_kind = if input.halted_by_user { "studio_halt" } else { "studio_complete" };
    let studio_card = build_studio_completion_card(&input, outcome.body.as_deref());
    let channel = if input.origin_backchannel.is_some() { "backchannel" } else { "dm" };
    let _ = db.insert_episodic_event(
        "studio_handoff",
        &serde_json::json!({
            "channel": channel,
            "title": input.finished_title,
            "used_llm": outcome.used_llm,
            "fallback_reason": outcome.fallback_reason,
            "attached_images": outcome.attached_images,
        })
        .to_string(),
    );

    if let Some(ref bc_origin) = input.origin_backchannel {
        let mut bc_body = outcome
            .body
            .clone()
            .unwrap_or_else(|| format!("{} — {}", input.finished_title, input.studio_sub));
        if !bc_body.contains("[[action_card:") {
            bc_body.push_str("\n\n");
            bc_body.push_str(&studio_card);
        }
        let _ = append_backchannel_message(
            &bc_origin.root_data_dir, &bc_origin.agent_id, &bc_origin.agent_name,
            &bc_origin.agent_accent, bc_origin.avatar_url.clone(), &bc_body, None,
        );
        drop(bc_activity_guard);
        let valence = if input.fatigue_aborted || input.halted_by_user { -0.10 } else { 0.25 };
        let reply_ctx = SensoryContextInput {
            text: bc_body.clone(),
            speaker_key: Some(format!("self:{}", bc_origin.agent_id)),
            speaker_label: Some(bc_origin.agent_name.clone()),
            insula: Some(input.insula_snapshot.clone()),
            valence,
            arousal: 0.45,
            ..Default::default()
        };
        let reply_vec = AssociativeMemory::encode_sensory_context(&reply_ctx, Local::now());
        let mut fab = fabric_arc.lock().await;
        fab.observe_turn_gist(&bc_origin.agent_name, &bc_body);
        fab.mitosis_or_fold(
            &reply_vec, &bc_body, "backchannel", Some("peer:backchannel"),
            valence as f32, 0.45, None, None, None, Utc::now(), false,
        );
        fab.save(db);
    } else if let Some(ref msg) = outcome.body {
        let parsed = StyleLearner::split_chat_bubbles(msg);
        let mut bubbles = if parsed.is_empty() { vec![msg.clone()] } else { parsed };
        if let Some(last) = bubbles.last_mut() {
            last.push_str("\n\n");
            last.push_str(&studio_card);
        } else {
            bubbles.push(studio_card.clone());
        }
        for b in &bubbles {
            let _ = db.insert_chat_message("assistant", b, Some("Creative Studio"), true);
        }
        if has_iphone_push_channel(settings, db) {
            let agent_name = load_agent_identity(db).name;
            let _ = MotorCortex::execute(
                ActuatorRequest::PushNotify {
                    title: format!("{agent_name} · Studio"),
                    body: format_push_preview(msg),
                    priority: 3,
                    tags: vec!["art".to_string()],
                    reason: "creative studio completed".to_string(),
                },
                settings,
                db,
            )
            .await;
        }
    } else {
        let _ = db.insert_chat_message("assistant", &studio_card, Some("Creative Studio"), true);
    }

    let _ = brain_tx.send(BrainActivationEvent {
        timestamp: Utc::now(),
        organ: "chat_sync".to_string(),
        intensity: 0.95,
        valence: 0.0,
        label: studio_card_kind.to_string(),
        detail: input.finished_title,
    });
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::studio::StudioBackchannelOrigin;
    use crate::core::insula::Insula;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn test_env(tag: &str) -> (PathBuf, Settings, EpisodicDb, Arc<Mutex<PatternFabric>>) {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("subcore_handoff_{tag}_{nanos}"));
        std::fs::create_dir_all(dir.join("gallery")).unwrap();
        std::fs::create_dir_all(dir.join("sandbox")).unwrap();
        let mut settings = Settings::load();
        settings.mock_hardware = false;
        settings.config_path = dir.join("subcore.config.json");
        settings.db_path = dir.join("subcortical.db");
        settings.gallery_dir = dir.join("gallery");
        settings.sandbox_dir = dir.join("sandbox");
        settings.user_name = "Alex".to_string();
        let db = EpisodicDb::open(&settings.db_path).unwrap();
        let fabric = Arc::new(Mutex::new(PatternFabric::load_or_seed(&db)));
        (dir, settings, db, fabric)
    }

    fn sample_input(raw_msg: Option<&str>, screenshots: Vec<PathBuf>) -> StudioHandoffInput {
        StudioHandoffInput {
            finished_title: "Voice Token Preview".to_string(),
            goal: "Render the live speaker visual tokens preview and verify layout".to_string(),
            finished_steps: 4,
            halted_by_user: false,
            checkpointed_cleanly: false,
            completed_cleanly: true,
            fatigue_aborted: false,
            wrote_any_files: true,
            studio_sub: "Rendered desktop and mobile previews; all checks pass".to_string(),
            raw_final_message: raw_msg.map(String::from),
            primary_artifact: Some("/sandbox/preview/index.html".to_string()),
            artifacts: vec!["/sandbox/preview/index.html".to_string()],
            captured_screenshots: screenshots,
            recent_step_lines: vec!["- step 1: Built preview [Edited / wrote files]".to_string()],
            last_touched_dir: Some("/workspace/preview".to_string()),
            insula_snapshot: Insula::new(None).snapshot(Utc::now()),
            origin_backchannel: None,
        }
    }

    #[tokio::test]
    async fn mindful_handoff_contextualizes_and_attaches_gallery_screenshot() {
        let (dir, settings, db, fabric) = test_env("attach");
        let shot_path = settings.gallery_dir.join("deploy-desktop-42.png");
        std::fs::write(&shot_path, b"\x89PNG\r\n\x1a\nfake-png-bytes").unwrap();
        let input = sample_input(
            Some("Built the preview and opened https://github.com/org/repo/pull/99"),
            vec![shot_path],
        );

        let mut captured_prompt = String::new();
        let outcome = compose_studio_handoff_with_fn(&input, &settings, &db, &fabric, |prompt| {
            captured_prompt = prompt;
            async {
                Ok(
                    "wrapped up the token preview and checked contrast on both widths. \
                     <send_image path=\"/gallery/deploy-desktop-42.png\" caption=\"Desktop preview\" />"
                        .to_string(),
                )
            }
        })
        .await;

        assert!(captured_prompt.contains("/gallery/deploy-desktop-42.png"));
        assert!(captured_prompt.contains("Voice Token Preview"));
        assert!(outcome.used_llm);
        assert_eq!(outcome.attached_images, 1);
        let body = outcome.body.expect("handoff body");
        assert!(body.contains("[[image:/gallery/deploy-desktop-42.png]]"));
        assert!(body.contains("Desktop preview"));
        assert!(body.contains("https://github.com/org/repo/pull/99"));
        let push = format_push_preview(&body);
        assert!(!push.contains("[[image:"));
        assert!(push.contains("wrapped up the token preview"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn handoff_falls_back_cleanly_to_raw_summary_and_preserves_send_image_on_error() {
        let (dir, settings, db, fabric) = test_env("fallback");
        let shot_path = settings.gallery_dir.join("shot-1.png");
        std::fs::write(&shot_path, b"\x89PNG\r\n\x1a\npng-data").unwrap();
        let input = sample_input(
            Some(
                "All 8 tests green on branch agent/demo/fix.\n\
                 <send_image path=\"/gallery/shot-1.png\" />\n\
                 diff --git a/foo.rs b/foo.rs\n--- a/foo.rs\n+++ b/foo.rs\n@@ -1 +1 @@\n-a\n+b",
            ),
            vec![shot_path],
        );

        let outcome = compose_studio_handoff_with_fn(&input, &settings, &db, &fabric, |_| async {
            Err("cortex timeout".to_string())
        })
        .await;

        assert!(!outcome.used_llm);
        assert_eq!(outcome.fallback_reason.as_deref(), Some("cortex timeout"));
        assert_eq!(outcome.attached_images, 1);
        let body = outcome.body.expect("fallback body");
        assert!(body.contains("[[image:/gallery/shot-1.png]]"));
        assert!(body.contains("All 8 tests green on branch agent/demo/fix."));
        assert!(!body.contains("diff --git"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn handoff_falls_back_when_llm_returns_quiet_and_skips_silent_checkpoint() {
        let (dir, settings, db, fabric) = test_env("quiet_fallback");
        let input = sample_input(Some("Shipped the fix with 3/3 passing tests."), vec![]);
        let outcome = compose_studio_handoff_with_fn(&input, &settings, &db, &fabric, |_| async {
            Ok("QUIET".to_string())
        })
        .await;
        assert!(!outcome.used_llm);
        assert_eq!(outcome.fallback_reason.as_deref(), Some("empty_handoff_output"));
        assert_eq!(outcome.body.as_deref(), Some("Shipped the fix with 3/3 passing tests."));

        let mut cp_input = sample_input(None, vec![]);
        cp_input.completed_cleanly = false;
        cp_input.checkpointed_cleanly = true;
        let mut called = false;
        let cp_outcome = compose_studio_handoff_with_fn(&cp_input, &settings, &db, &fabric, |_| {
            called = true;
            async { Ok("should not run".to_string()) }
        })
        .await;
        assert!(!called);
        assert!(!cp_outcome.used_llm);
        assert!(cp_outcome.body.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn backchannel_prompt_includes_room_context_and_visuals() {
        let (dir, settings, db, fabric) = test_env("bc_prompt");
        append_backchannel_message(
            &dir,
            "user",
            "Alex",
            "#e4e4e7",
            None,
            "can someone inspect the layout preview?",
            None,
        )
        .unwrap();
        let shot_path = settings.gallery_dir.join("deploy-mobile-7.png");
        std::fs::write(&shot_path, b"\x89PNG\r\n\x1a\nmobile").unwrap();

        let mut input = sample_input(
            Some("Checked mobile overflow and adjusted padding."),
            vec![shot_path],
        );
        input.origin_backchannel = Some(StudioBackchannelOrigin {
            root_data_dir: dir.clone(),
            agent_id: "helper".to_string(),
            agent_name: "Helper".to_string(),
            agent_accent: "#38bdf8".to_string(),
            avatar_url: None,
            task_id: None,
        });

        let mut seen_prompt = String::new();
        let outcome = compose_studio_handoff_with_fn(&input, &settings, &db, &fabric, |p| {
            seen_prompt = p;
            async {
                Ok(
                    "mobile padding fix is in, no clipping on 390px. <send_image path=\"/gallery/deploy-mobile-7.png\" />"
                        .to_string(),
                )
            }
        })
        .await;

        assert!(seen_prompt.contains("SHARED BACKCHANNEL GROUP CHAT"));
        assert!(seen_prompt.contains("can someone inspect the layout preview?"));
        assert!(seen_prompt.contains("/gallery/deploy-mobile-7.png"));
        assert!(outcome.used_llm);
        assert_eq!(outcome.attached_images, 1);
        assert!(outcome.body.as_deref().unwrap().contains("[[image:/gallery/deploy-mobile-7.png]]"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn splits_rejoins_image_markers_and_caps_screenshots() {
        let raw = "[[image:/gallery/a.png]]\n[[image:/gallery/b.png]]\n\nLooks sharp now.";
        let (markers, prose) = split_image_markers(raw);
        assert_eq!(markers.len(), 2);
        assert_eq!(prose, "Looks sharp now.");
        assert_eq!(rejoin_image_markers(&markers, &prose), raw);

        let mut list = Vec::new();
        let first: Vec<PathBuf> = (0..8).map(|i| PathBuf::from(format!("/tmp/shot-{i}.png"))).collect();
        record_session_screenshots(&mut list, &first);
        assert_eq!(list.len(), 6);
        assert_eq!(list[0], PathBuf::from("/tmp/shot-2.png"));
        record_session_screenshots(&mut list, &[PathBuf::from("/tmp/shot-7.png")]);
        assert_eq!(list.len(), 6);
    }

    #[test]
    fn builds_rich_studio_completion_card_with_named_links_and_clean_details() {
        let mut input = sample_input(
            Some("Opened https://github.com/org/repo/pull/63 and deployed https://demo.example.com"),
            vec![],
        );
        input.artifacts = vec![
            "/sandbox/preview/index.html".to_string(),
            "/gallery/shot-1.png".to_string(),
        ];
        input.recent_step_lines = vec![
            "- step 1: Built preview [Edited / wrote files]".to_string(),
            "- step 2: Ran verification gate [Read-only inspection]".to_string(),
        ];
        let body = "[[image:/gallery/shot-1.png]]\n\nAll checks pass on https://github.com/org/repo/pull/63";
        let card = build_studio_completion_card(&input, Some(body));
        assert!(card.starts_with("[[action_card:"));
        assert!(card.ends_with("]]"));
        let json_str = &card["[[action_card:".len()..card.len() - 2];
        let v: serde_json::Value = serde_json::from_str(json_str).expect("valid card json");
        assert_eq!(v["kind"], "studio_complete");
        assert_eq!(v["title"], "Voice Token Preview");
        let links = v["links"].as_array().expect("links array");
        assert_eq!(links.len(), 3);
        assert_eq!(links[0]["label"], "PR #63");
        assert_eq!(links[0]["primary"], true);
        assert_eq!(links[1]["label"], "preview");
        assert_eq!(links[2]["label"], "demo.example.com");
        // Inline gallery image is skipped from duplicate card links.
        assert!(!links.iter().any(|l| l["url"] == "/gallery/shot-1.png"));
        let details = v["details"].as_array().expect("details array");
        assert_eq!(details.len(), 2);
        assert_eq!(details[0], "Step 1: Built preview");
        assert_eq!(details[1], "Step 2: Ran verification gate");
    }
}
