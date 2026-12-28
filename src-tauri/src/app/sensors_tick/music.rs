use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use chrono::{Local, Utc};
use tracing::info;

use crate::actuators::music::load_playlist_snapshot;
use crate::actuators::{ActuatorRequest, MotorCortex};
use crate::app::tags::{
    extract_and_apply_music_tags, extract_and_apply_playlist_tags,
    extract_and_apply_private_notes, load_agent_identity,
};
use crate::config::Settings;
use crate::core::associative::{AssociativeMemory, SensoryContextInput};
use crate::core::curiosity::CuriosityEngine;
use crate::core::self_model::HarnessSelfModel;
use crate::core::style_learner::StyleLearner;
use crate::cortex::agy::generate_with_agy_custom;
use crate::db::EpisodicDb;
use crate::schemas::{NowPlayingState, StudioLoopStatus};
use crate::{AppState, INSULA_STATE_KV_KEY};

pub(crate) fn apple_music_reaction_permissions(settings: &Settings) -> (bool, bool) {
    let policy = settings.effective().connections.apple_music;
    (policy.can_read(), policy.can_write_autonomous())
}

impl AppState {
    /// Song-change brain signal: whenever a new song starts playing on iPhone or Mac,
    /// log it into episodic memory + Interest Graph and give the agent a live, non-blocking
    /// opportunity to stay quiet (heavy default), text a reaction, hijack/queue the aux,
    /// or quietly save a gem to its own Apple Music playlist!
    pub async fn on_music_state_updated(
        &self,
        prev: Option<&NowPlayingState>,
        current: &NowPlayingState,
    ) {
        let (can_read_music, can_write_music) = apple_music_reaction_permissions(&self.settings);
        if !can_read_music || !current.is_playing || self.settings.mock_hardware {
            return;
        }
        let Some(title) = current.title.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            return;
        };
        let artist = current
            .artist
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Unknown Artist");

        let same_as_prev = prev.is_some_and(|p| {
            p.is_playing
                && p.title
                    .as_deref()
                    .map(|t| t.eq_ignore_ascii_case(title))
                    .unwrap_or(false)
                && p.artist
                    .as_deref()
                    .map(|a| a.eq_ignore_ascii_case(artist))
                    .unwrap_or(false)
        });
        if same_as_prev {
            return;
        }

        info!("Music track changed signal: \"{title}\" — {artist} ({})", current.source);

        let _ = self.db.insert_episodic_event(
            "music_listening",
            &serde_json::json!({
                "title": title,
                "artist": artist,
                "album": current.album,
                "source": current.source,
            })
            .to_string(),
        );

        // Seed artist into Curiosity Engine's Interest Graph & Living Pattern Fabric
        {
            let locked = self.plasticity_gate.is_locked();
            let mut cur = self.curiosity.lock().await;
            let _ = cur.absorb_music_seed(&self.db, artist, title, locked);
            let m_ctx = SensoryContextInput {
                text: format!("{artist} {title}"),
                music_cue: Some(format!("{artist} {title}")),
                valence: 0.45,
                arousal: 0.45,
                ..Default::default()
            };
            let m_vec = AssociativeMemory::encode_sensory_context(&m_ctx, Local::now());
            let mut fab = self.fabric.lock().await;
            let _ = fab.resonate_and_spread(&m_vec, None, 0.35, 0.40, Local::now(), Utc::now(), locked);
            fab.mitosis_or_fold(
                &m_vec,
                &format!("Music: {artist} — {title}"),
                "taste",
                Some(&format!("music:{}", CuriosityEngine::slugify(artist))),
                0.45,
                0.45,
                None,
                None,
                None,
                Utc::now(),
                locked,
            );
            fab.save(&self.db);
        }

        // Prevent overlapping reactions if tracks are rapidly skipped
        if self
            .music_reaction_in_flight
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }

        let settings = self.settings.clone();
        let policy_mode = self.current_policy.lock().await.mode.clone();
        let aux_mode = current
            .aux_mode
            .clone()
            .unwrap_or_else(|| "queue_next".to_string());
        let title_owned = title.to_string();
        let artist_owned = artist.to_string();
        let album_owned = current.album.clone();
        let in_flight = Arc::clone(&self.music_reaction_in_flight);
        let state_snapshot = self.current_state.lock().await.clone();
        let thalamus_snapshot = self.current_thalamus.lock().await.clone();

        // Update the agent's own Insula on song change
        let insula_snap_for_music = {
            let mut ins = self.insula.lock().await;
            ins.on_music_signal(Utc::now());
            if let Ok(json) = serde_json::to_string(&ins.state) {
                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
            }
            ins.snapshot(Utc::now())
        };

        // Check Basal Ganglia Go/NoGo gate (suppresses during DND / high-strain focus)
        let bg_go = {
            let mut bg = self.basal_ganglia.lock().await;
            let dec = bg.decide_proactive_wake(
                "music_track_changed",
                &state_snapshot,
                &thalamus_snapshot,
                0.0,
                Utc::now(),
            );
            dec.go
        };

        tokio::spawn(async move {
            struct Guard(Arc<AtomicBool>);
            impl Drop for Guard {
                fn drop(&mut self) {
                    self.0.store(false, Ordering::SeqCst);
                }
            }
            let _guard = Guard(in_flight);

            let Ok(db) = EpisodicDb::open(&settings.db_path) else {
                return;
            };
            let identity = load_agent_identity(&db);
            let playlist = load_playlist_snapshot(&db);
            let compact_self = HarnessSelfModel::build(
                &settings,
                &db,
                identity.clone(),
                &StudioLoopStatus {
                    active: false,
                    title: None,
                    phase: None,
                    progress: None,
                    goal: None,
                    step: 0,
                    max_steps: settings.creative_max_steps,
                    effort: settings.creative_effort.clone(),
                    last_note: None,
                    started_at: None,
                    recent_steps: Vec::new(),
                    artifacts: Vec::new(),
                    origin: None,
                },
                Some(&insula_snap_for_music),
                None,
                None,
                None,
                None,
                None,
            )
            .to_compact_prompt_block();
            let recent_pl = playlist
                .tracks
                .iter()
                .take(6)
                .map(|t| format!("  - \"{}\" — {}", t.title, t.artist))
                .collect::<Vec<_>>()
                .join("\n");

            let react_user = settings.effective_user_name();
            let react_user_upper = react_user.to_ascii_uppercase();
            let write_options = if can_write_music {
                format!(
                    "\n                 3. HIJACK / QUEUE THE AUX (only if Aux toggle != off AND you know a killer track that fits or playfully swerves off \"{title_owned}\"): emit `<music_play note=\"short cheeky note\">Artist - Song</music_play>` (if Aux toggle is `direct_hijack`) or `<music_queue note=\"short cheeky note\">Artist - Song</music_queue>`.\n\
                 4. QUIETLY EDIT YOUR PLAYLIST: `<playlist_add note=\"why it hits\">Artist - Song</playlist_add>`."
                )
            } else {
                String::new()
            };
            let silent_note_hint = if can_write_music {
                "optionally with `<private_note>...</private_note>` or `<playlist_add note=\"...\">Artist - Song</playlist_add>` if you want to quietly save something without texting!"
            } else {
                "optionally with `<private_note>...</private_note>` if you want to jot a private note without texting!"
            };
            let react_prompt = format!(
                "{compact_self}\n\n\
                 LIVE SENSORY SIGNAL — A new song just came on {react_user}'s Apple Music RIGHT NOW:\n\
                 Track: \"{title_owned}\" by {artist_owned}{album_bit}\n\
                 {react_user}'s live vibe: {policy_mode} | iPhone Aux toggle: {aux_mode} | Interruptions allowed right now: {bg_go}\n\
                 Your playlist ({pl_name}, {pl_count} tracks):\n{pl_list}\n\n\
                 {voice_anchor}\n\n\
                 You have complete agency on how to respond to this song change:\n\
                 1. STAY SILENT (normal heavy default — don't react to every single song!): output `SILENT` ({silent_note_hint}).\n\
                 2. REACT / TEXT {react_user_upper} (only if Interruptions allowed = true AND you have a genuinely sharp, natural take — one brief message in your real texting voice above, zero stock intro).{write_options}\n\
                 Zero corporate filler, zero sycophancy. Be a friend with real music taste.",
                voice_anchor = StyleLearner::live_voice_anchor(&db),
                album_bit = album_owned
                    .as_deref()
                    .map(|a| format!(" (album: {a})"))
                    .unwrap_or_default(),
                pl_name = playlist.name,
                pl_count = playlist.tracks.len(),
                pl_list = if recent_pl.is_empty() {
                    "  (empty yet)".to_string()
                } else {
                    recent_pl
                },
            );

            let Ok(raw) = generate_with_agy_custom(&react_prompt, &settings, false, Some("low"), Some(45)).await else {
                return;
            };

            let after_priv = extract_and_apply_private_notes(&raw, &settings.inner_notebook_path);
            let after_pl = if can_write_music {
                extract_and_apply_playlist_tags(&after_priv, &settings, &db).await
            } else {
                after_priv
            };
            let after_music = if can_write_music && bg_go && !aux_mode.eq_ignore_ascii_case("off") {
                extract_and_apply_music_tags(&after_pl, &settings, &db, true).await
            } else {
                after_pl
            };

            let cleaned = after_music.trim();
            if !bg_go
                || cleaned.is_empty()
                || cleaned.eq_ignore_ascii_case("SILENT")
                || cleaned.to_ascii_uppercase().starts_with("SILENT")
            {
                return;
            }

            let bubbles = {
                let parsed = StyleLearner::split_chat_bubbles(cleaned);
                if parsed.is_empty() { vec![cleaned.to_string()] } else { parsed }
            };
            for b in &bubbles {
                let _ = db.insert_chat_message("assistant", b, Some(&policy_mode), true);
            }
            if crate::actuators::has_iphone_push_channel(&settings, &db) {
                let preview = bubbles.join("\n");
                let clipped: String = if preview.chars().count() > 220 {
                    format!("{}…", preview.chars().take(219).collect::<String>())
                } else {
                    preview
                };
                let _ = MotorCortex::execute(
                    ActuatorRequest::PushNotify {
                        title: identity.name,
                        body: clipped,
                        priority: 3,
                        tags: vec!["musical_note".to_string()],
                        reason: format!("reacted to {title_owned} — {artist_owned}"),
                    },
                    &settings,
                    &db,
                )
                .await;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{
        clear_runtime_config_cache, save_file_config, AutonomyPermission, ConnectionPolicy,
        SubcoreFileConfig,
    };

    #[test]
    fn apple_music_toggle_gates_song_change_reactions_and_writes() {
        let settings = Settings::for_test_ephemeral();

        // Default is Off -> neither read nor write allowed
        assert_eq!(apple_music_reaction_permissions(&settings), (false, false));

        let cases = [
            (ConnectionPolicy::new(false, AutonomyPermission::Autonomous), (false, false)),
            (ConnectionPolicy::new(true, AutonomyPermission::ReadOnly), (true, false)),
            (ConnectionPolicy::new(true, AutonomyPermission::Ask), (true, false)),
            (ConnectionPolicy::new(true, AutonomyPermission::Autonomous), (true, true)),
        ];
        for (policy, expected) in cases {
            let mut cfg = SubcoreFileConfig::default();
            cfg.connections.apple_music = policy;
            save_file_config(&settings.config_path, &cfg).expect("save config");
            assert_eq!(apple_music_reaction_permissions(&settings), expected);
        }

        clear_runtime_config_cache();
        if let Some(parent) = settings.config_path.parent() {
            let _ = std::fs::remove_dir_all(parent);
        }
    }
}
