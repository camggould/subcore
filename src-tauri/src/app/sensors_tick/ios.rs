use crate::actuators::MotorCortex;
use crate::core::vibe_learner::VibeLearner;
use crate::cortex::modulation::compute_modulation_policy;
use crate::schemas::{IosIngestResponse, IosSignalPayload};
use crate::{AppState, THALAMUS_STATE_KV_KEY};

impl AppState {
    /// Stage 1 Phone-First Ingest: absorbs an iPhone Apple Shortcut event into the Thalamus,
    /// auto-freezes plasticity on travel, logs meaningful episodic transitions, and runs
    /// closed-loop Tier 0/1 Motor Cortex reflexes (e.g., arrival lighting / Focus DND / push).
    pub async fn ingest_ios_signal(
        &self,
        payload: IosSignalPayload,
    ) -> Result<IosIngestResponse, String> {
        let ev = payload.event_type.trim();
        if ev.is_empty() {
            return Err("event_type cannot be empty".to_string());
        }

        let _ = self.db.insert_ios_signal(&payload);

        let mut plasticity_auto_locked = false;
        if payload
            .location_context
            .as_deref()
            .map(|s| s.eq_ignore_ascii_case("travel"))
            .unwrap_or(false)
        {
            if self.plasticity_gate.lock() {
                plasticity_auto_locked = true;
            }
            self.current_state.lock().await.plasticity_locked = true;
        }

        // Persist meaningful lifecycle transitions into episodic memory for nightly consolidation
        if matches!(
            ev,
            "arriving_home"
                | "arrived_home"
                | "commute_start"
                | "charging_night"
                | "wake_up"
                | "manual_mood"
        ) || plasticity_auto_locked
        {
            if let Ok(raw) = serde_json::to_string(&payload) {
                let _ = self
                    .db
                    .insert_episodic_event(&format!("ios_{ev}"), &raw);
            }
        }

        let (thalamus_snap, serialized_thalamus) = {
            let mut th = self.thalamus.lock().await;
            let snap = th.ingest_ios(&payload);
            let json = serde_json::to_string(&th.state).ok();
            (snap, json)
        };
        if let Some(json) = serialized_thalamus {
            let _ = self.db.set_kv(THALAMUS_STATE_KV_KEY, &json);
        }
        *self.current_thalamus.lock().await = thalamus_snap.clone();

        let mut state = self.current_state.lock().await.clone();
        state.plasticity_locked = self.plasticity_gate.is_locked();

        // Immediately recompute active Vibe using the fresh iPhone Focus/Location context!
        let latest_tick = self.db.get_latest_telemetry_tick().unwrap_or(None);
        let policy = {
            let core = self.predictive_core.lock().await;
            let vl = self.vibe_learner.lock().await;
            let sl = self.style_learner.lock().await;
            let hrv_delta = latest_tick.as_ref().and_then(|t| core.hrv_delta_pct(t));
            let streak = core.focus_streak_minutes(self.settings.tick_interval_sec);
            let sw = core.context_switches_last_10m();
            let lh = core.learned_hours_count();
            let prelim_x = VibeLearner::encode_features(
                &state,
                latest_tick.as_ref(),
                Some(&thalamus_snap),
                hrv_delta,
                streak,
                sw,
            );
            let top = vl
                .score(&prelim_x)
                .first()
                .map(|v| v.name.clone())
                .unwrap_or_else(|| "Clear".to_string());
            let style_pol = sl.compute_policy(&top, &state);
            let pol = compute_modulation_policy(
                &vl,
                &style_pol,
                &state,
                latest_tick.as_ref(),
                Some(&thalamus_snap),
                hrv_delta,
                streak,
                sw,
                lh,
            );
            *self.current_policy.lock().await = pol.clone();
            pol
        };

        let triggered_actions = MotorCortex::evaluate_ios_reflexes(
            &payload,
            &state,
            &thalamus_snap,
            &self.settings,
            &self.db,
        )
        .await;

        Ok(IosIngestResponse {
            status: "ok".to_string(),
            plasticity_auto_locked,
            thalamus: thalamus_snap,
            state,
            policy,
            triggered_actions,
        })
    }
}
