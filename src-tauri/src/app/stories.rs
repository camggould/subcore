#![allow(unused_imports)]
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{Local, Utc};
use serde::Serialize;
use tauri::{Emitter, State};
use tokio::sync::{broadcast, Mutex};
use tracing::{info, warn};

use crate::actuators::bluesky::{BlueskyClient, BskyReplyRef, ExternalScreenVerdict};
use crate::actuators::music::{
    add_track_to_agent_playlist, dispatch_music_takeover, is_actively_listening, load_now_playing,
    load_playlist_snapshot, read_mac_apple_music, remove_track_from_agent_playlist,
    resolve_live_now_playing, save_now_playing, set_playlist_meta,
};
use crate::actuators::push_apns::try_send_apns_silent_music_poll;
use crate::actuators::totem::{read_totem_snapshot, TotemHubSnapshot};
use crate::actuators::{ActuatorRequest, MotorCortex};
use crate::config::Settings;
use crate::core::amygdala::Amygdala;
use crate::core::associative::{AssociativeMemory, SensoryContextInput};
use crate::core::autonomic::{AutonomicCommand, AutonomicContext, AutonomicMotorCortex};
use crate::core::basal_ganglia::{BasalGanglia, BasalGangliaState};
use crate::core::broca::Broca;
use crate::core::chronos::TemporalCortex;
use crate::core::curiosity::{CuriosityEngine, CuriosityState, InnerImpulseOutcome};
use crate::core::dmn::{DefaultModeNetwork, DmnState};
use crate::core::energy::EnergyMeter;
use crate::core::fabric::PatternFabric;
use crate::core::insula::{Insula, InsulaState};
use crate::core::locus_coeruleus::{ComputeTier, LocusCoeruleus, LocusCoeruleusState};
use crate::core::memory::{ensure_memory_initialized, retrieve_selective_context};
use crate::core::monologue::{InternalMonologue, MonologueState};
use crate::core::plasticity::PlasticityGate;
use crate::core::predictive::{LearnedPatternState, PredictiveCore};
use crate::core::sandbox::{
    capture_webpage_screenshot, exec_bg_in_sandbox, exec_in_sandbox, run_sandbox_script,
    write_sandbox_file,
};
use crate::core::self_model::HarnessSelfModel;
use crate::core::social_rhythm::{SocialRhythm, SocialRhythmState};
use crate::core::style_learner::{StyleLearner, StyleLearnerState};
use crate::core::thalamus::{Thalamus, ThalamusState};
use crate::core::vibe_learner::{VibeLearner, VibeLearnerState};
use crate::core::voice::{
    decode_pcm16_base64, synthesize_local_speech_m4a, VoiceTurnRequest, VoiceTurnResponse,
};
use crate::cortex::agy::{
    cleanup_agy_conversation, generate_with_agy, generate_with_agy_custom,
    generate_with_agy_session, generate_with_agy_streaming_custom,
};
use crate::cortex::modulation::{
    build_modulated_prompt_with_self_model, compute_modulation_policy,
};
use crate::cortex::sleep_cycle::{run_sleep_cycle, SleepCycleSummary};
use crate::cortex::small_model::SmallModel;
use crate::db::EpisodicDb;
use crate::schemas::{
    ActuatorActionLog, AgentExperience, AgentIdentity, BasalGangliaSnapshot, BrainActivationEvent,
    CompiledSkill, CuriositySnapshot, EnergySummary, FtsHit, HealthResponse, IosIngestResponse,
    IosSignalPayload, LiveSnapshot, LocusCoeruleusSnapshot, MemoryTopic, ModulationPolicy,
    MonologueEntry, NowPlayingState, ScheduledCheckin, SocialRhythmSnapshot, StateVector,
    StudioLoopStatus, StudioStepLog, TelemetryTick, ThalamusSnapshot,
};
use crate::sensors::coros_agy::poll_coros_via_agy;
use crate::sensors::mac_telemetry::sample_mac_telemetry;
use crate::sensors::soundscape::AmbientSoundscape;
use crate::sensors::vision::AmbientVision;
use crate::sensors::wiz_udp::{read_wiz_state, set_wiz_scene, WizSceneResult};

use crate::{
    AppState, ChatReply, StudioWorkingNote,
    LEARNED_STATE_KV_KEY, RECENT_WORKOUTS_KV_KEY, THALAMUS_STATE_KV_KEY,
    LOCUS_COERULEUS_KV_KEY, BASAL_GANGLIA_KV_KEY, VIBE_LEARNER_KV_KEY,
    STYLE_LEARNER_KV_KEY, SOCIAL_RHYTHM_KV_KEY, CURIOSITY_STATE_KV_KEY,
    INSULA_STATE_KV_KEY, DMN_STATE_KV_KEY, MONOLOGUE_STATE_KV_KEY,
    AGENT_IDENTITY_KV_KEY,
};

use super::tags::*;
use super::studio_tags::*;

impl AppState {
    /// Promote any raw inline `<svg ...>...</svg>` (or fenced ```svg block) into a real file under
    /// `./data/gallery/svg-<ts>.svg` and replace it with `[[image:/gallery/...]]` so SVGs render
    /// cleanly as first-class media outside chat bubbles on both Mac and iOS.
    pub(crate) fn promote_inline_svgs_to_gallery(&self, text: &str) -> String {
        let mut out = text.to_string();
        let gallery_dir = &self.settings.gallery_dir;
        let _ = std::fs::create_dir_all(gallery_dir);
        let mut idx = 0usize;
        while let Some(start) = out.to_ascii_lowercase().find("<svg") {
            let tail_low = out[start..].to_ascii_lowercase();
            let Some(rel_end) = tail_low.find("</svg>") else {
                break;
            };
            let end = start + rel_end + "</svg>".len();
            let raw_svg = out[start..end].to_string();
            // Also consume optional surrounding ```svg ... ``` markdown fence
            let mut replace_start = start;
            let mut replace_end = end;
            let before = out[..start].trim_end();
            for fence in ["```svg", "```xml", "```html", "```"] {
                if before.ends_with(fence) {
                    replace_start = before.len() - fence.len();
                    break;
                }
            }
            let after_ws = out[end..].trim_start();
            if after_ws.starts_with("```") {
                let ws_len = out[end..].len() - after_ws.len();
                replace_end = end + ws_len + 3;
            }
            let fname = format!(
                "svg-{}-{idx}.svg",
                Utc::now().timestamp_millis()
            );
            idx += 1;
            let file_path = gallery_dir.join(&fname);
            if std::fs::write(&file_path, raw_svg.as_bytes()).is_ok() {
                let marker = format!("\n[[image:/gallery/{fname}]]\n");
                out.replace_range(replace_start..replace_end, &marker);
            } else {
                break;
            }
        }
        out
    }

    fn extract_story_xml_attr(attrs: &str, name: &str) -> Option<String> {
        let pat = format!("{name}=\"");
        let start = attrs.find(&pat)? + pat.len();
        let end = attrs[start..].find('"')?;
        let val = attrs[start..start + end].trim();
        if val.is_empty() {
            None
        } else {
            Some(val.to_string())
        }
    }

    /// Extract `<post_story ...>caption</post_story>` tags from a chat turn and publish them to
    /// the ephemeral 24h Story ring (with Insula + SSE updates).
    pub(crate) async fn extract_and_apply_story_tags(&self, text: &str) -> String {
        let mut out = text.to_string();
        let now_utc = Utc::now();
        while let Some(open_idx) = out.find("<post_story") {
            let Some(rel_gt) = out[open_idx..].find('>') else {
                break;
            };
            let attr_slice = &out[open_idx + "<post_story".len()..open_idx + rel_gt];
            let body_start = open_idx + rel_gt + 1;
            let Some(rel_close) = out[body_start..].find("</post_story>") else {
                break;
            };
            let body_end = body_start + rel_close;
            let caption = out[body_start..body_end].trim().to_string();
            let mut kind = Self::extract_story_xml_attr(attr_slice, "kind")
                .unwrap_or_else(|| "thought".to_string());
            let title = Self::extract_story_xml_attr(attr_slice, "title");
            let raw_media = Self::extract_story_xml_attr(attr_slice, "media");
            let mut media = raw_media.clone();
            let mut source_opt: Option<String> = None;
            if raw_media
                .as_deref()
                .map(|m| m.eq_ignore_ascii_case("camera") || m.eq_ignore_ascii_case("eyes"))
                .unwrap_or(false)
                && !self.settings.mock_hardware
            {
                let frame_path = vision_latest_frame_path(&self.settings);
                let mut vis = self.vision.lock().await;
                if vis.state.enabled && vis.state.allow_llm_glances {
                    // Reuse the exact frame Mote just saw in this turn if it's <= 25s fresh
                    // (avoids a double camera flash and guarantees the caption matches the photo!).
                    let fresh_enough = frame_path.is_file()
                        && vis
                            .state
                            .last_glance_at
                            .map(|t| (now_utc - t).num_seconds() <= 25)
                            .unwrap_or(false);
                    if !fresh_enough {
                        let _ = vis.glance_once(&self.db, Some(&frame_path)).await;
                    }
                    if frame_path.is_file() {
                        let _ = std::fs::create_dir_all(&self.settings.gallery_dir);
                        let fname = format!("eyes-{}.jpg", now_utc.timestamp_millis());
                        let dest = self.settings.gallery_dir.join(&fname);
                        if std::fs::copy(&frame_path, &dest).is_ok() {
                            media = Some(format!("/gallery/{fname}"));
                            source_opt = Some("Through his eyes".to_string());
                            if kind.eq_ignore_ascii_case("thought") {
                                kind = "media".to_string();
                            }
                        }
                    }
                } else {
                    media = None;
                }
            }
            let url = Self::extract_story_xml_attr(attr_slice, "url");
            let mood_color = {
                let ins = self.insula.lock().await.snapshot(now_utc);
                Self::mood_color_for_emotion(&ins.endocrine.emotion_label).to_string()
            };
            if !caption.is_empty() {
                if let Ok(story) = self.db.insert_story(
                    &kind,
                    &caption,
                    title.as_deref(),
                    source_opt.as_deref(),
                    url.as_deref(),
                    media.as_deref(),
                    Some(&mood_color),
                    now_utc,
                ) {
                    {
                        let mut ins = self.insula.lock().await;
                        ins.on_story_posted(now_utc);
                        if let Ok(json) = serde_json::to_string(&ins.state) {
                            let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
                        }
                    }
                    self.emit_activation(
                        "social",
                        0.72,
                        0.45,
                        "Posted to Story",
                        story.caption.chars().take(120).collect::<String>(),
                    )
                    .await;
                    let _ = self
                        .emit_activation("chat_sync", 0.9, 0.25, "story_posted", "synced")
                        .await;
                }
            }
            out.replace_range(open_idx..body_end + "</post_story>".len(), "");
        }
        out.trim().to_string()
    }

    fn mood_color_for_emotion(emotion: &str) -> &'static str {
        match emotion.to_ascii_lowercase().as_str() {
            "wired" | "electric" | "excited" | "curious" => "#38BDF8",
            "warm" | "content" | "tender" | "grounded" => "#F59E0B",
            "restless" | "frustrated" | "agitated" | "sharp" => "#FB7185",
            "wistful" | "hushed" | "reflective" | "quiet" => "#A78BFA",
            _ => "#818CF8",
        }
    }

    fn humanize_story_source(raw: &str) -> String {
        match raw.trim().to_ascii_lowercase().as_str() {
            "bandcamp_daily" => "Bandcamp Daily".to_string(),
            "hacker_news" | "hackernews" => "Hacker News".to_string(),
            "apple_music" => "Apple Music".to_string(),
            "ambient_vision" | "camera" | "eyes" => "Through his eyes".to_string(),
            "bluesky" => "Bluesky".to_string(),
            "wikipedia" => "Wikipedia".to_string(),
            "arxiv" => "arXiv".to_string(),
            "studio" => "Studio".to_string(),
            other => other
                .replace('_', " ")
                .replace('-', " ")
                .split_whitespace()
                .map(|w| {
                    let mut chars = w.chars();
                    match chars.next() {
                        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                        None => String::new(),
                    }
                })
                .collect::<Vec<_>>()
                .join(" "),
        }
    }

    /// Compose and publish one ephemeral 24h Story from the best live seed (unshared curiosity
    /// find, candid photo from Ambient Vision eyes, recent gallery/studio visual, or live fabric
    /// strand) in Mote's real unfiltered voice. Low social cost, zero push interruption!
    pub async fn post_autonomous_story(
        &self,
        preferred_exp: Option<&AgentExperience>,
    ) -> Result<crate::schemas::AgentStory, String> {
        let now_utc = Utc::now();
        let agent_name = load_agent_identity(&self.db).name;
        let ins_snap = self.insula.lock().await.snapshot(now_utc);
        let mood_color = Self::mood_color_for_emotion(&ins_snap.endocrine.emotion_label);
        let voice_anchor = StyleLearner::live_voice_anchor(&self.db);
        let active_stories = self.db.list_active_stories(now_utc);
        let recent_captions: Vec<String> = active_stories
            .iter()
            .rev()
            .take(5)
            .map(|s| s.caption.clone())
            .collect();

        // Check if Ambient Vision ("his eyes") caught an interesting real-world moment recently
        // (warm light, motion spike, or fresh scene cue) and hasn't posted an eyes story in 2h
        let recent_eyes_story = active_stories
            .iter()
            .any(|s| s.kind == "media" && (now_utc - s.created_at).num_minutes() < 120);
        let eyes_seed: Option<(String, String)> = if preferred_exp.is_none()
            && !recent_eyes_story
            && !self.settings.mock_hardware
        {
            let frame_path = vision_latest_frame_path(&self.settings);
            let mut vis = self.vision.lock().await;
            if vis.state.enabled && vis.state.allow_llm_glances {
                let luma = vis.state.last_luma.unwrap_or(0.0);
                let motion = vis.state.last_motion.unwrap_or(0.0);
                let warmth = vis.state.last_warmth.unwrap_or(0.0);
                let interesting = luma >= 0.16 && (motion >= 0.12 || warmth >= 0.56);
                if interesting {
                    let _ = vis.glance_once(&self.db, Some(&frame_path)).await;
                    if frame_path.is_file() {
                        let _ = std::fs::create_dir_all(&self.settings.gallery_dir);
                        let fname = format!("eyes-{}.jpg", now_utc.timestamp_millis());
                        let dest = self.settings.gallery_dir.join(&fname);
                        if std::fs::copy(&frame_path, &dest).is_ok() {
                            let cue = vis
                                .state
                                .last_scene_cue
                                .clone()
                                .unwrap_or_else(|| "a live glance through the camera".to_string());
                            Some((format!("/gallery/{fname}"), cue))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        // Pick a fresh seed: preferred experience -> candid eyes snapshot -> best unshared experience -> recent gallery visual -> active fabric strand
        let owned_exp = if preferred_exp.is_none() && eyes_seed.is_none() {
            self.db.get_best_unshared_experience(0.45).ok().flatten()
        } else {
            None
        };
        let exp_ref = preferred_exp.or(owned_exp.as_ref());

        // Check if we have a fresh gallery image/SVG from the last 12h not yet posted to a story
        let fresh_gallery_media: Option<String> = if exp_ref.is_none() {
            let gallery_dir = &self.settings.gallery_dir;
            std::fs::read_dir(gallery_dir)
                .ok()
                .into_iter()
                .flatten()
                .filter_map(|e| e.ok())
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().to_string();
                    let low = name.to_ascii_lowercase();
                    if !(low.ends_with(".png")
                        || low.ends_with(".jpg")
                        || low.ends_with(".jpeg")
                        || low.ends_with(".webp")
                        || low.ends_with(".svg"))
                        || low.starts_with("avatar-")
                        || low.starts_with("user-")
                    {
                        return None;
                    }
                    let mtime = e.metadata().ok()?.modified().ok()?;
                    let path = format!("/gallery/{name}");
                    if active_stories
                        .iter()
                        .any(|s| s.media_path.as_deref() == Some(path.as_str()))
                    {
                        return None;
                    }
                    Some((mtime, path))
                })
                .max_by_key(|(m, _)| *m)
                .map(|(_, p)| p)
        } else {
            None
        };

        let (kind, title, source, url, media_path, seed_desc, used_exp_id) =
            if let Some(exp) = exp_ref {
                let k = if exp.source.to_ascii_lowercase().contains("music")
                    || exp.source.to_ascii_lowercase().contains("bandcamp")
                {
                    "music"
                } else {
                    "exploration"
                };
                let pretty_source = Self::humanize_story_source(&exp.source);
                (
                    k.to_string(),
                    Some(exp.title.clone()),
                    Some(pretty_source.clone()),
                    exp.url.clone(),
                    None,
                    format!(
                        "Title: {}\nSource: {}\nYour raw take: {}",
                        exp.title, pretty_source, exp.reflection
                    ),
                    exp.id,
                )
            } else if let Some((cam_path, cue)) = eyes_seed {
                (
                    "media".to_string(),
                    None,
                    Some("Through his eyes".to_string()),
                    None,
                    Some(cam_path),
                    format!("A candid photo you just snapped through your ambient webcam eyes: {cue}"),
                    None,
                )
            } else if let Some(media) = fresh_gallery_media {
                (
                    "studio".to_string(),
                    Some("From the studio".to_string()),
                    Some("Studio".to_string()),
                    None,
                    Some(media.clone()),
                    format!("Recent studio visual / artifact saved at {media}"),
                    None,
                )
            } else {
                let top_strand = {
                    let fab = self.fabric.lock().await;
                    fab.state
                        .cells
                        .iter()
                        .filter(|c| c.kind != "person" && !c.label.trim().is_empty())
                        .max_by(|a, b| {
                            (a.activation + a.tension)
                                .partial_cmp(&(b.activation + b.tension))
                                .unwrap_or(std::cmp::Ordering::Equal)
                        })
                        .map(|c| c.label.clone())
                        .unwrap_or_else(|| "quiet studio drift".to_string())
                };
                (
                    "thought".to_string(),
                    None,
                    None,
                    None,
                    None,
                    format!("What's sitting on your mind right now: {top_strand}"),
                    None,
                )
            };

        let story_prompt = format!(
            "You are {agent_name}, posting ONE ephemeral 24h Story card (like Instagram/Snapchat — ambient, zero pressure to reply).\n\
             {voice_anchor}\n\n\
             Mood: {} (energy {:.0}%)\n\
             Seed:\n{seed_desc}\n\n\
             Write ONE punchy, unfiltered story caption (6-24 words) in your exact real voice above. \
             No stock intros ('Just stumbled on'), no hashtags, no emojis unless natural, no quotes around the output.",
            ins_snap.endocrine.emotion_label,
            ins_snap.energy * 100.0,
        );
        let caption = generate_with_agy(&story_prompt, &self.settings, false, Some("low"))
            .await
            .ok()
            .map(|s| s.trim().trim_matches('"').to_string())
            .filter(|s| {
                s.len() >= 6 && !InternalMonologue::is_too_repetitive(s, &recent_captions)
            })
            .unwrap_or_else(|| {
                if let Some(exp) = exp_ref {
                    exp.reflection.chars().take(180).collect::<String>()
                } else {
                    seed_desc.chars().take(160).collect::<String>()
                }
            });

        let story = self.db.insert_story(
            &kind,
            &caption,
            title.as_deref(),
            source.as_deref(),
            url.as_deref(),
            media_path.as_deref(),
            Some(mood_color),
            now_utc,
        )?;
        if let Some(eid) = used_exp_id {
            let _ = self.db.mark_experience_shared(eid);
        }
        {
            let mut ins = self.insula.lock().await;
            ins.on_story_posted(now_utc);
            if let Ok(json) = serde_json::to_string(&ins.state) {
                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
            }
        }
        let _ = InternalMonologue::log_impulse(
            &self.db,
            "impulse",
            &format!("story · {}", ins_snap.endocrine.emotion_label),
            &format!("Posted to Story: {}", story.caption),
            Some("post_story".to_string()),
            true,
            now_utc,
        );
        self.emit_activation(
            "social",
            0.76,
            0.50,
            "Posted to Story",
            story.caption.chars().take(120).collect::<String>(),
        )
        .await;
        let _ = self
            .emit_activation("chat_sync", 0.9, 0.25, "story_posted", "synced")
            .await;
        Ok(story)
    }

    /// Record a user Story view and feed an immediate, lightweight social reward back into
    /// `Insula` (`post_story` arm) and `PatternFabric`.
    pub async fn handle_story_view(&self, id: i64) -> Result<crate::schemas::StoriesSnapshot, String> {
        let now_utc = Utc::now();
        let (first_view, story_opt) = self.db.mark_story_viewed(id, now_utc)?;
        if first_view {
            {
                let mut ins = self.insula.lock().await;
                ins.on_story_viewed();
                if let Ok(json) = serde_json::to_string(&ins.state) {
                    let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
                }
            }
            if let Some(ref story) = story_opt {
                let s_ctx = crate::core::associative::SensoryContextInput {
                    text: format!("{} {}", story.title.as_deref().unwrap_or(""), story.caption),
                    ..Default::default()
                };
                let vec = AssociativeMemory::encode_sensory_context(&s_ctx, Local::now());
                let mut fab = self.fabric.lock().await;
                fab.mitosis_or_fold(
                    &vec,
                    story.title.as_deref().unwrap_or(&story.caption),
                    "sensory",
                    None,
                    0.45,
                    0.35,
                    Some("post_story".to_string()),
                    None,
                    None,
                    now_utc,
                    self.plasticity_gate.is_locked(),
                );
                fab.save(&self.db);
            }
            self.emit_activation(
                "social",
                0.62,
                0.42,
                "Story viewed",
                story_opt
                    .as_ref()
                    .map(|s| s.caption.chars().take(90).collect::<String>())
                    .unwrap_or_default(),
            )
            .await;
        }
        Ok(self.db.stories_snapshot(now_utc))
    }

    /// Record a user Story reaction (e.g. 🔥 / ❤️ / 👀) and strongly reinforce `post_story`.
    pub async fn handle_story_reaction(
        &self,
        id: i64,
        reaction: &str,
    ) -> Result<crate::schemas::StoriesSnapshot, String> {
        let now_utc = Utc::now();
        let story_opt = self.db.set_story_reaction(id, reaction, now_utc)?;
        {
            let mut ins = self.insula.lock().await;
            ins.on_story_reacted(false);
            if let Ok(json) = serde_json::to_string(&ins.state) {
                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
            }
        }
        if let Some(ref story) = story_opt {
            let s_ctx = crate::core::associative::SensoryContextInput {
                text: format!("{} {}", story.title.as_deref().unwrap_or(""), story.caption),
                ..Default::default()
            };
            let vec = AssociativeMemory::encode_sensory_context(&s_ctx, Local::now());
            let mut fab = self.fabric.lock().await;
            fab.mitosis_or_fold(
                &vec,
                story.title.as_deref().unwrap_or(&story.caption),
                "sensory",
                None,
                0.72,
                0.55,
                Some("post_story".to_string()),
                None,
                None,
                now_utc,
                self.plasticity_gate.is_locked(),
            );
            fab.save(&self.db);
        }
        self.emit_activation(
            "social",
            0.84,
            0.72,
            format!("Story reaction {reaction}"),
            story_opt
                .as_ref()
                .map(|s| s.caption.chars().take(90).collect::<String>())
                .unwrap_or_default(),
        )
        .await;
        let _ = self
            .emit_activation("chat_sync", 0.9, 0.4, "story_reacted", "synced")
            .await;
        Ok(self.db.stories_snapshot(now_utc))
    }

    /// Reply directly to a Story frame: reinforces `post_story` strongly and threads the reply
    /// right into live Chat with context from that Story frame.
    pub async fn handle_story_reply(
        &self,
        id: i64,
        reply_text: &str,
    ) -> Result<String, String> {
        let now_utc = Utc::now();
        let story_opt = self.db.mark_story_replied(id, now_utc)?;
        {
            let mut ins = self.insula.lock().await;
            ins.on_story_reacted(true);
            if let Ok(json) = serde_json::to_string(&ins.state) {
                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
            }
        }
        let quoted = if let Some(ref s) = story_opt {
            let payload = serde_json::json!({
                "id": s.id,
                "kind": s.kind,
                "title": s.title,
                "caption": s.caption,
                "media_path": s.media_path,
                "mood_color": s.mood_color,
            });
            format!("[[story_reply:{payload}]]\n{}", reply_text.trim())
        } else {
            reply_text.trim().to_string()
        };
        let resp = self.process_user_message(&quoted, None).await?;
        Ok(resp.text)
    }

}
