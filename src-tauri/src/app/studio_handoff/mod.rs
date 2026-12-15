mod prompt;
#[cfg(test)]
mod routing_tests;

use std::future::Future;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use chrono::{Local, Utc};
use tokio::sync::{broadcast, Mutex};
use tracing::warn;

use crate::actuators::{has_iphone_push_channel, ActuatorRequest, MotorCortex};
use crate::config::{load_agent_registry, Settings};
use crate::core::associative::{AssociativeMemory, SensoryContextInput};
use crate::core::backchannel::{
    resolve_root_data_dir, start_room_agent_activity, update_room_agent_progress_for_run,
    BackchannelActivityGuard,
};
use crate::core::broca::Broca;
use crate::core::dmn::{DefaultModeNetwork, DmnState};
use crate::core::energy::EnergyMeter;
use crate::core::fabric::PatternFabric;
use crate::core::peer_dms::{
    append_peer_dm_message, peer_thread_id, start_peer_dm_activity, PeerDmActivityGuard,
};
use crate::core::rooms::{append_room_message, DEFAULT_ROOM_ID};
use crate::core::studio_origin::StudioOrigin;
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
    resolve_effective_backchannel_room, resolve_studio_subtitle, should_run_handoff_llm,
    split_image_markers, strip_speaker_prefix, StudioHandoffInput, StudioHandoffOutcome,
};

#[allow(dead_code)]
enum HandoffActivityGuard {
    Backchannel(BackchannelActivityGuard),
    PeerDm(PeerDmActivityGuard),
}

fn resolve_agent_accent(
    root_data_dir: &Path,
    agent_id: &str,
    agent_name: &str,
    agent_tagline: Option<&str>,
) -> String {
    load_agent_registry(root_data_dir, agent_name, agent_tagline)
        .agents
        .into_iter()
        .find(|a| a.id.eq_ignore_ascii_case(agent_id))
        .map(|a| a.accent)
        .unwrap_or_else(|| "#38bdf8".to_string())
}

fn resolve_peer_display_name(
    root_data_dir: &Path,
    peer_id: &str,
    fallback_name: &str,
    self_name: &str,
    self_tagline: Option<&str>,
) -> String {
    load_agent_registry(root_data_dir, self_name, self_tagline)
        .agents
        .into_iter()
        .find(|a| a.id.eq_ignore_ascii_case(peer_id))
        .map(|a| a.name)
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| {
            if fallback_name.trim().is_empty() {
                peer_id.to_string()
            } else {
                fallback_name.to_string()
            }
        })
}

async fn deliver_dm_handoff(
    body: Option<&str>,
    studio_card: &str,
    settings: &Settings,
    db: &EpisodicDb,
) {
    if let Some(msg) = body {
        let parsed = StyleLearner::split_chat_bubbles(msg);
        let mut bubbles = if parsed.is_empty() { vec![msg.to_string()] } else { parsed };
        if let Some(last) = bubbles.last_mut() {
            last.push_str("\n\n");
            last.push_str(studio_card);
        } else {
            bubbles.push(studio_card.to_string());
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
        let _ = db.insert_chat_message("assistant", studio_card, Some("Creative Studio"), true);
    }
}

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
    let (channel_ctx, recent_self_msgs) = load_recent_channel_context(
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
    let speaker_key = match &input.origin {
        StudioOrigin::Backchannel { .. } => "peer:backchannel".to_string(),
        StudioOrigin::PeerDm { peer_id, .. } => format!("peer:{peer_id}"),
        StudioOrigin::Dm => "source:primary_user".to_string(),
    };
    let fabric_mind_block = fabric_arc
        .lock()
        .await
        .build_unified_mind_context(Some(&speaker_key), true);
    let visuals = collect_handoff_visuals(input, settings);
    let prompt = build_studio_handoff_prompt(
        &ident.name, ident.tagline.as_deref().unwrap_or("companion agent"), &user_name,
        input, &visuals, &style_policy, &broca_block, &fabric_mind_block,
        &voice_anchors, &recent_own_lines, &channel_ctx,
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

/// Run the mindful handoff pass and deliver the completed Studio message back to its originating
/// chat/channel (Backchannel room, Peer DM thread, or 1-on-1 user DM).
pub(crate) async fn deliver_studio_handoff(
    input: StudioHandoffInput,
    settings: &Settings,
    db: &EpisodicDb,
    fabric_arc: &Arc<Mutex<PatternFabric>>,
    brain_tx: &broadcast::Sender<BrainActivationEvent>,
) -> StudioHandoffOutcome {
    let root_data_dir = resolve_root_data_dir(&settings.config_path);
    let ident = load_agent_identity(db);
    let agent_accent = resolve_agent_accent(
        &root_data_dir,
        &settings.agent_id,
        &ident.name,
        ident.tagline.as_deref(),
    );

    let activity_guard: Option<HandoffActivityGuard> = match &input.origin {
        StudioOrigin::Backchannel { room_id } => {
            let (effective_room, _) = resolve_effective_backchannel_room(&root_data_dir, room_id);
            let guard = start_room_agent_activity(
                effective_room.clone(),
                settings.agent_id.clone(),
                ident.name.clone(),
                agent_accent.clone(),
                ident.avatar_url.clone(),
            );
            update_room_agent_progress_for_run(
                &effective_room,
                &settings.agent_id,
                guard.run_id(),
                "thinking",
                "Wrapping up Studio summary…",
            );
            Some(HandoffActivityGuard::Backchannel(guard))
        }
        StudioOrigin::PeerDm { peer_id, thread_id, .. } => {
            let resolved_tid = peer_thread_id(&settings.agent_id, peer_id)
                .ok()
                .map(|(tid, _)| tid)
                .or_else(|| thread_id.clone());
            resolved_tid.map(|tid| {
                HandoffActivityGuard::PeerDm(start_peer_dm_activity(
                    tid,
                    settings.agent_id.clone(),
                    ident.name.clone(),
                    agent_accent.clone(),
                    ident.avatar_url.clone(),
                ))
            })
        }
        StudioOrigin::Dm => None,
    };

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
    let _ = db.insert_episodic_event(
        "studio_handoff",
        &serde_json::json!({
            "channel": input.origin.channel_str(),
            "room_id": input.origin.room_id(),
            "peer_id": input.origin.peer_id(),
            "title": input.finished_title,
            "used_llm": outcome.used_llm,
            "fallback_reason": outcome.fallback_reason,
            "attached_images": outcome.attached_images,
        })
        .to_string(),
    );

    match &input.origin {
        StudioOrigin::Backchannel { room_id } => {
            let (effective_room, _) = resolve_effective_backchannel_room(&root_data_dir, room_id);
            let mut bc_body = outcome
                .body
                .clone()
                .unwrap_or_else(|| format!("{} — {}", input.finished_title, input.studio_sub));
            if !bc_body.contains("[[action_card:") {
                bc_body.push_str("\n\n");
                bc_body.push_str(&studio_card);
            }
            if append_room_message(
                &root_data_dir,
                &effective_room,
                &settings.agent_id,
                &ident.name,
                &agent_accent,
                ident.avatar_url.clone(),
                &bc_body,
                None,
            )
            .is_err()
                && effective_room != DEFAULT_ROOM_ID
            {
                let _ = append_room_message(
                    &root_data_dir,
                    DEFAULT_ROOM_ID,
                    &settings.agent_id,
                    &ident.name,
                    &agent_accent,
                    ident.avatar_url.clone(),
                    &bc_body,
                    None,
                );
            }
            drop(activity_guard);
            let valence = if input.fatigue_aborted || input.halted_by_user { -0.10 } else { 0.25 };
            let reply_ctx = SensoryContextInput {
                text: bc_body.clone(),
                speaker_key: Some(format!("self:{}", settings.agent_id)),
                speaker_label: Some(ident.name.clone()),
                insula: Some(input.insula_snapshot.clone()),
                valence,
                arousal: 0.45,
                ..Default::default()
            };
            let reply_vec = AssociativeMemory::encode_sensory_context(&reply_ctx, Local::now());
            let mut fab = fabric_arc.lock().await;
            fab.observe_turn_gist(&ident.name, &bc_body);
            fab.mitosis_or_fold(
                &reply_vec, &bc_body, "backchannel", Some("peer:backchannel"),
                valence as f32, 0.45, None, None, None, Utc::now(), false,
            );
            fab.save(db);
        }
        StudioOrigin::PeerDm { peer_id, peer_name, .. } => {
            let mut peer_body = outcome
                .body
                .clone()
                .unwrap_or_else(|| format!("{} — {}", input.finished_title, input.studio_sub));
            if !peer_body.contains("[[action_card:") {
                peer_body.push_str("\n\n");
                peer_body.push_str(&studio_card);
            }
            let resolved_peer_name = resolve_peer_display_name(
                &root_data_dir,
                peer_id,
                peer_name,
                &ident.name,
                ident.tagline.as_deref(),
            );
            let delivery = append_peer_dm_message(
                &root_data_dir,
                &settings.agent_id,
                &ident.name,
                &agent_accent,
                ident.avatar_url.clone(),
                peer_id,
                &resolved_peer_name,
                &peer_body,
                0,
            );
            drop(activity_guard);
            match delivery {
                Ok(_) => {
                    let valence =
                        if input.fatigue_aborted || input.halted_by_user { -0.10 } else { 0.25 };
                    let speaker_key = format!("peer:{peer_id}");
                    let reply_ctx = SensoryContextInput {
                        text: peer_body.clone(),
                        speaker_key: Some(format!("self:{}", settings.agent_id)),
                        speaker_label: Some(ident.name.clone()),
                        insula: Some(input.insula_snapshot.clone()),
                        valence,
                        arousal: 0.45,
                        ..Default::default()
                    };
                    let reply_vec =
                        AssociativeMemory::encode_sensory_context(&reply_ctx, Local::now());
                    let mut fab = fabric_arc.lock().await;
                    fab.observe_turn_gist(&ident.name, &peer_body);
                    fab.mitosis_or_fold(
                        &reply_vec,
                        &peer_body,
                        "peer_dm",
                        Some(&speaker_key),
                        valence as f32,
                        0.45,
                        None,
                        None,
                        None,
                        Utc::now(),
                        false,
                    );
                    fab.save(db);
                }
                Err(err) => {
                    warn!("Peer DM Studio handoff delivery failed ({err}); falling back to 1-on-1 DM");
                    deliver_dm_handoff(outcome.body.as_deref(), &studio_card, settings, db).await;
                }
            }
        }
        StudioOrigin::Dm => {
            drop(activity_guard);
            deliver_dm_handoff(outcome.body.as_deref(), &studio_card, settings, db).await;
        }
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
    use crate::core::backchannel::append_backchannel_message;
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
            origin: StudioOrigin::Dm,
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
        input.origin = StudioOrigin::backchannel(DEFAULT_ROOM_ID);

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
