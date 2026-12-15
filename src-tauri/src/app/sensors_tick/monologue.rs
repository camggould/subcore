use chrono::Utc;

use crate::actuators::music::load_now_playing;
use crate::app::sensors_tick::AtomicFlagGuard;
use crate::app::tags::load_agent_identity;
use crate::core::monologue::InternalMonologue;
use crate::schemas::MonologueEntry;
use crate::{AppState, INSULA_STATE_KV_KEY, MONOLOGUE_STATE_KV_KEY};

impl AppState {
    /// Run one zero-social-pressure Internal Monologue thought on Apple's local 3B chip
    /// (0 cloud tokens, does NOT touch social_saturation). Also detects newly wired organs!
    pub async fn trigger_monologue_thought(&self) -> Result<MonologueEntry, String> {
        self.trigger_monologue_thought_with_mode(true).await
    }

    pub async fn trigger_monologue_thought_with_mode(
        &self,
        manual: bool,
    ) -> Result<MonologueEntry, String> {
        let Some(_mono_guard) = AtomicFlagGuard::try_acquire(&self.bg_jobs.monologue) else {
            return Err("Internal monologue is already running".to_string());
        };
        let now_utc = Utc::now();
        let identity = load_agent_identity(&self.db);
        let insula_snap = self.insula.lock().await.snapshot(now_utc);
        let dmn_snap = self.dmn.lock().await.snapshot(&self.db);
        let (wm_snap, mut live_strands) = {
            let fab = self.fabric.lock().await;
            let wm = fab.project_working_memory();
            // Gather diverse, non-habituated live cells (scored by salience * freshness)
            let mut scored: Vec<(f32, String)> = fab
                .state
                .cells
                .iter()
                .filter(|c| c.kind != "person" && !c.label.trim().is_empty())
                .map(|c| {
                    let freshness = (1.0 - c.adaptation).max(0.15);
                    let score = (c.activation + c.tension * 0.8 + c.myelination * 0.3) * freshness;
                    (score, c.label.clone())
                })
                .collect();
            scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
            let strands: Vec<String> = scored.into_iter().take(5).map(|(_, s)| s).collect();
            (wm, strands)
        };
        if let Ok(finds) = self.db.list_agent_experiences(4) {
            for f in finds {
                let s = format!("{} ({})", f.title, f.source);
                if !live_strands.iter().any(|x| x == &s) {
                    live_strands.push(s);
                }
            }
        }
        let self_model = self.build_self_model(None, None).await;
        let current_caps = self_model.capability_names();
        let music_enabled = self.settings.effective().connections.apple_music.can_read();
        let np_text = if music_enabled {
            load_now_playing(&self.db).and_then(|np| {
                if np.is_playing {
                    np.title.map(|t| match np.artist {
                        Some(a) => format!("{t} — {a}"),
                        None => t,
                    })
                } else {
                    None
                }
            })
        } else {
            None
        };

        // Ground private thoughts in actual recent conversation + active focus topics
        let recent_chat: Vec<String> = self
            .db
            .get_recent_messages(4)
            .unwrap_or_default()
            .into_iter()
            .map(|m| {
                let speaker = if m.role == "user" { "User" } else { "You" };
                let snippet: String = m
                    .content
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(160)
                    .collect();
                format!("  {speaker}: {snippet}")
            })
            .collect();
        let active_focus: Vec<String> = self
            .db
            .list_interests(4)
            .unwrap_or_default()
            .into_iter()
            .map(|i| i.topic)
            .collect();

        // Clone tiny MonologueState before awaiting the LLM so `self.monologue` is NEVER held
        // across `.await` (holding it previously blocked `build_self_model()` in live user chat
        // turns and `/api/snapshot` polls for the duration of the monologue call).
        let mut mono_work = {
            let mono = self.monologue.lock().await;
            InternalMonologue::new(Some(mono.state.clone()))
        };
        let new_caps = mono_work.detect_new_capabilities(&current_caps);
        let entry = mono_work
            .think_once(
                &self.settings,
                &self.db,
                &identity.name,
                &insula_snap,
                &dmn_snap,
                &wm_snap,
                &new_caps,
                np_text.as_deref(),
                &live_strands,
                &recent_chat,
                &active_focus,
                manual,
                now_utc,
            )
            .await?;
        {
            let mut mono = self.monologue.lock().await;
            mono.state = mono_work.state;
            if let Ok(json) = serde_json::to_string(&mono.state) {
                let _ = self.db.set_kv(MONOLOGUE_STATE_KV_KEY, &json);
            }
        }

        {
            let mut ins = self.insula.lock().await;
            ins.on_monologue_thought(Utc::now());
            if let Ok(json) = serde_json::to_string(&ins.state) {
                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
            }
        }

        self.emit_activation(
            "monologue",
            0.72,
            0.15,
            format!("Internal thought ({})", entry.kind),
            entry.content.chars().take(120).collect::<String>(),
        )
        .await;
        Ok(entry)
    }
}
