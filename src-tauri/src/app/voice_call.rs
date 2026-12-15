use std::sync::atomic::Ordering;
use std::time::Instant;

use chrono::Utc;
use tokio::sync::mpsc;
use tracing::warn;

use crate::app::tags::load_agent_identity;
use crate::core::amygdala::Amygdala;
use crate::core::associative::AssociativeMemory;
use crate::core::voice::{
    clean_for_speech, decode_pcm16_base64, insula_speech_rate_wpm, synthesize_local_speech_m4a,
    VoiceTurnRequest, VoiceTurnResponse,
};
use crate::core::voice_reflex::{
    classify_turn_locally, generate_reflex_turn, parse_reflex_output, ReflexOutcome,
    ReflexPersonaPacket, ReflexTriage, VoiceReflexTier,
};
use crate::core::voice_stream::{
    resolve_tts_voice, split_sentences_for_speech, SentenceAccumulator, VoicePreviewRequest,
    VoicePreviewResponse, VoiceStreamEvent, DEFAULT_PREVIEW_PHRASE,
};
use crate::schemas::{BrainActivationEvent, InsulaSnapshot, SpeakerMatchResult};
use crate::sensors::live_vision::VolatileTempFrameGuard;
use crate::{AppState, INSULA_STATE_KV_KEY, STYLE_LEARNER_KV_KEY};

struct PreparedVoiceTurn {
    transcript: String,
    speaker_match: Option<SpeakerMatchResult>,
    activations: Vec<BrainActivationEvent>,
    ephemeral_frame: Option<VolatileTempFrameGuard>,
    effective_voice: String,
}

enum ReflexAttempt {
    DirectReply {
        text: String,
        backend: String,
    },
    Escalate {
        bridge: Option<String>,
        reason: String,
        invoked_model: bool,
    },
}

impl AppState {
    async fn prepare_voice_turn(&self, req: &VoiceTurnRequest) -> Result<PreparedVoiceTurn, String> {
        let transcript = req.transcript.trim().to_string();
        if transcript.is_empty() {
            return Err("Voice transcript cannot be empty".to_string());
        }
        let mut activations = Vec::new();
        let now_utc = Utc::now();

        let speaker_match = match req.pcm16_base64.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(b64) => match decode_pcm16_base64(b64)
                .and_then(|pcm| AssociativeMemory::extract_voiceprint_from_pcm16(&pcm, req.sample_rate))
                .and_then(|vp| {
                    AssociativeMemory::identify_or_enroll_speaker(
                        &self.db,
                        &vp,
                        req.speaker_name_hint.as_deref(),
                        now_utc,
                    )
                }) {
                Ok(matched) => {
                    let ev = if matched.is_novel {
                        {
                            let mut ins = self.insula.lock().await;
                            ins.on_emotional_stimulus("awe", 0.55, 0.55);
                            if let Ok(j) = serde_json::to_string(&ins.state) {
                                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &j);
                            }
                        }
                        self.emit_activation(
                            "voiceprint", 0.94, 0.40,
                            format!("Novel voice detected: {}", matched.label),
                            format!("New speaker cluster {} enrolled (curiosity/attention spike)", matched.key),
                        ).await
                    } else {
                        {
                            let mut ins = self.insula.lock().await;
                            ins.on_comfort_ritual(0.65, now_utc);
                            ins.on_emotional_stimulus("warmth", 0.65, 0.55);
                            if let Ok(j) = serde_json::to_string(&ins.state) {
                                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &j);
                            }
                        }
                        self.emit_activation(
                            "voiceprint",
                            (0.65 + matched.similarity * 0.35).clamp(0.65, 1.0),
                            matched.valence,
                            format!("Familiar voice: {}", matched.label),
                            format!(
                                "sim {:.0}% · seen {}x · trust {:.0}%",
                                matched.similarity * 100.0, matched.familiarity_count, matched.trust * 100.0
                            ),
                        ).await
                    };
                    activations.push(ev);
                    Some(matched)
                }
                Err(err) => {
                    warn!("Voiceprint skipped: {err}");
                    None
                }
            },
            None => None,
        };

        let ephemeral_frame = if req.include_live_frame {
            let now = Instant::now();
            let mut ring = self.live_vision.lock().await;
            ring.note_user_speech(now);
            ring.latest_jpeg_bytes(std::time::Duration::from_secs(6), now)
                .and_then(|bytes| VolatileTempFrameGuard::write_ephemeral(&bytes).ok())
        } else {
            None
        };

        let configured_voice = self.settings.effective().tts_voice;
        let effective_voice = resolve_tts_voice(req.voice.as_deref(), Some(configured_voice.as_str()));
        Ok(PreparedVoiceTurn { transcript, speaker_match, activations, ephemeral_frame, effective_voice })
    }

    async fn collect_voice_activations(&self, mut base: Vec<BrainActivationEvent>) -> Vec<BrainActivationEvent> {
        for ev in self.get_recent_activations(6).await {
            if !base.iter().any(|x| x.organ == ev.organ && x.label == ev.label) {
                base.push(ev);
            }
        }
        base
    }

    /// Run Tier-1 voice reflex pre-triage and (for light banter) the fast synced reflex model.
    /// Returns `None` when the voice reflex layer is disabled in Settings.
    async fn attempt_voice_reflex(
        &self,
        req: &VoiceTurnRequest,
        prep: &PreparedVoiceTurn,
        speaker_label: &str,
        insula_snap: &InsulaSnapshot,
    ) -> Option<ReflexAttempt> {
        let eff = self.settings.effective();
        if !eff.voice_reflex_enabled {
            return None;
        }
        match classify_turn_locally(&prep.transcript, req.include_live_frame, req.bypass_reflex) {
            ReflexTriage::EscalateDirect(reason) => Some(ReflexAttempt::Escalate {
                bridge: None,
                reason: reason.to_string(),
                invoked_model: false,
            }),
            ReflexTriage::HandleWithReflex => {
                let identity = load_agent_identity(&self.db);
                let recent = self.db.get_recent_messages(6).unwrap_or_default();
                let packet = ReflexPersonaPacket::build(&identity, speaker_label, insula_snap, &recent);
                let instructions = packet.render_instructions();
                let prompt = packet.render_user_prompt(&prep.transcript);
                match generate_reflex_turn(&eff, &prompt, &instructions, 6).await {
                    Ok((raw, backend)) => match parse_reflex_output(&raw) {
                        ReflexOutcome::DirectReply { text } => {
                            Some(ReflexAttempt::DirectReply { text, backend })
                        }
                        ReflexOutcome::Escalate { bridge, reason } => Some(ReflexAttempt::Escalate {
                            bridge,
                            reason,
                            invoked_model: true,
                        }),
                    },
                    Err(err) => {
                        warn!("Voice reflex fallback to main brain: {err}");
                        Some(ReflexAttempt::Escalate {
                            bridge: None,
                            reason: "reflex_unavailable".to_string(),
                            invoked_model: true,
                        })
                    }
                }
            }
        }
    }

    /// Persist a reflex-handled voice turn into chat history, Insula, StyleLearner, and PatternFabric
    /// so the main brain has seamless continuity on the very next turn.
    async fn commit_reflex_turn(
        &self,
        transcript: &str,
        speaker_label: &str,
        reply_text: &str,
        backend: &str,
    ) {
        let now_utc = Utc::now();
        self.followup_generation.fetch_add(1, Ordering::SeqCst);
        let policy = self.current_policy.lock().await.clone();
        let locked = self.plasticity_gate.is_locked();

        let _ = self.db.insert_chat_message("user", transcript, None, false);
        let _ = self
            .db
            .insert_chat_message("assistant", reply_text, Some(&policy.mode), false);

        {
            let mut ins = self.insula.lock().await;
            let pre = ins.snapshot(now_utc);
            ins.on_chat_turn(transcript, now_utc);
            let (w, val, tag) = Amygdala::score_emotion(transcript, Some(&pre));
            ins.on_emotional_stimulus(tag, val, w);
            if let Ok(j) = serde_json::to_string(&ins.state) {
                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &j);
            }
        }
        {
            let mut sl = self.style_learner.lock().await;
            sl.observe_user_turn(transcript, &policy.mode, now_utc, locked);
            sl.observe_assistant_turn(reply_text, &policy.mode, now_utc);
            if let Ok(j) = serde_json::to_string(&sl.state) {
                let _ = self.db.set_kv(STYLE_LEARNER_KV_KEY, &j);
            }
        }
        {
            let mut fab = self.fabric.lock().await;
            fab.observe_turn_gist(speaker_label, transcript);
        }
        let _ = self
            .emit_activation(
                "voice_reflex",
                0.72,
                0.20,
                format!("Reflex reply ({backend})"),
                reply_text.chars().take(100).collect::<String>(),
            )
            .await;
        let _ = self
            .emit_activation("chat_sync", 0.9, 0.0, "turn_complete", "synced")
            .await;
    }

    /// Non-streaming local voice turn (`POST /api/voice/turn`, preserved for compatibility).
    pub async fn process_voice_turn(&self, req: VoiceTurnRequest) -> Result<VoiceTurnResponse, String> {
        let prep = self.prepare_voice_turn(&req).await?;
        let spk_key = prep.speaker_match.as_ref().map(|m| m.key.as_str());
        let user_default = self.settings.effective_user_name();
        let spk_label = prep
            .speaker_match
            .as_ref()
            .map(|m| m.label.as_str())
            .or(req.speaker_name_hint.as_deref());
        let reflex_speaker = spk_label.unwrap_or(user_default.as_str());
        let pre_insula = self.insula.lock().await.snapshot(Utc::now());

        let (reply_text, tier) = match self.attempt_voice_reflex(&req, &prep, reflex_speaker, &pre_insula).await {
            Some(ReflexAttempt::DirectReply { text, backend }) => {
                self.commit_reflex_turn(&prep.transcript, reflex_speaker, &text, &backend).await;
                (text, VoiceReflexTier::Reflex)
            }
            reflex_res => {
                let handoff = match reflex_res {
                    Some(ReflexAttempt::Escalate { invoked_model: true, .. }) => Some(None),
                    _ => None,
                };
                let reply = self
                    .process_message_internal(
                        &prep.transcript, None, spk_key, spk_label, true, None,
                        prep.ephemeral_frame.as_ref().map(|g| g.path()), None, handoff,
                    )
                    .await?;
                let text = if reply.text.trim().is_empty() { "Got it.".to_string() } else { reply.text };
                (text, VoiceReflexTier::Cortex)
            }
        };

        let insula_snap = self.insula.lock().await.snapshot(Utc::now());
        let rate_default = insula_speech_rate_wpm(&insula_snap);
        let (audio_base64, audio_mime, voice_name, speech_rate_wpm) =
            if req.skip_tts || clean_for_speech(&reply_text).is_empty() {
                (None, None, "local-silent".to_string(), rate_default)
            } else {
                match synthesize_local_speech_m4a(&reply_text, &insula_snap, Some(&prep.effective_voice)).await {
                    Ok((b64, mime, voice, rate)) => (Some(b64), Some(mime), voice, rate),
                    Err(err) => {
                        warn!("Local TTS failed (returning text only): {err}");
                        (None, None, "unavailable".to_string(), rate_default)
                    }
                }
            };

        let activations = self.collect_voice_activations(prep.activations).await;
        Ok(VoiceTurnResponse {
            reply_text, audio_base64, audio_mime, voice_name, speech_rate_wpm,
            speaker: prep.speaker_match, activations,
            tier: Some(tier.as_str().to_string()),
        })
    }

    /// Low-latency two-tier streaming voice turn (`POST /api/voice/turn/stream`).
    /// When Voice Reflex is enabled, short banter returns sub-second from Tier-1 while heavier
    /// turns hand off cleanly to the main brain (with optional short spoken bridge + barge-in cancel).
    pub async fn process_voice_turn_stream(
        &self,
        req: VoiceTurnRequest,
        tx: mpsc::UnboundedSender<VoiceStreamEvent>,
    ) {
        let prep = match self.prepare_voice_turn(&req).await {
            Ok(p) => p,
            Err(err) => {
                let _ = tx.send(VoiceStreamEvent::Error { error: err });
                return;
            }
        };
        if tx.is_closed() {
            return;
        }
        if let Some(ref speaker) = prep.speaker_match {
            let _ = tx.send(VoiceStreamEvent::Speaker { speaker: speaker.clone() });
        }

        let spk_key = prep.speaker_match.as_ref().map(|m| m.key.as_str());
        let user_default = self.settings.effective_user_name();
        let spk_label = prep
            .speaker_match
            .as_ref()
            .map(|m| m.label.as_str())
            .or(req.speaker_name_hint.as_deref());
        let reflex_speaker = spk_label.unwrap_or(user_default.as_str());
        let insula_snap = self.insula.lock().await.snapshot(Utc::now());
        let speech_rate_wpm = insula_speech_rate_wpm(&insula_snap);

        // Tier 1: Optional fast voice reflex front-end (cancellable on client barge-in).
        let reflex_attempt = tokio::select! {
            _ = tx.closed() => return,
            res = self.attempt_voice_reflex(&req, &prep, reflex_speaker, &insula_snap) => res,
        };

        let mut handoff_bridge: Option<String> = None;
        let mut escalated_from_reflex = false;
        match reflex_attempt {
            Some(ReflexAttempt::DirectReply { text, backend }) => {
                if tx.is_closed() {
                    return;
                }
                self.commit_reflex_turn(&prep.transcript, reflex_speaker, &text, &backend)
                    .await;
                let mut chunks = 0usize;
                let mut voice_name = if req.skip_tts {
                    "local-silent".to_string()
                } else {
                    format!("kokoro:{}", prep.effective_voice)
                };
                if !req.skip_tts {
                    for sentence in split_sentences_for_speech(&text) {
                        if tx.is_closed() {
                            return;
                        }
                        match synthesize_local_speech_m4a(&sentence, &insula_snap, Some(&prep.effective_voice)).await {
                            Ok((b64, mime, vname, rate)) => {
                                voice_name = vname.clone();
                                let ev = VoiceStreamEvent::Audio {
                                    index: chunks,
                                    text: sentence,
                                    audio_base64: b64,
                                    audio_mime: mime,
                                    voice_name: vname,
                                    speech_rate_wpm: rate,
                                    is_first: chunks == 0,
                                    tier: Some(VoiceReflexTier::Reflex.as_str().to_string()),
                                };
                                if tx.send(ev).is_err() {
                                    return;
                                }
                                chunks += 1;
                            }
                            Err(err) => warn!("Reflex TTS chunk {chunks} failed: {err}"),
                        }
                    }
                }
                let activations = self.collect_voice_activations(prep.activations).await;
                let _ = tx.send(VoiceStreamEvent::Done {
                    reply_text: text,
                    voice_name,
                    speech_rate_wpm,
                    speaker: prep.speaker_match,
                    activations,
                    chunks,
                    tier: Some(VoiceReflexTier::Reflex.as_str().to_string()),
                });
                return;
            }
            Some(ReflexAttempt::Escalate { bridge, reason, invoked_model }) => {
                escalated_from_reflex = invoked_model || bridge.is_some();
                handoff_bridge = bridge.clone();
                let _ = tx.send(VoiceStreamEvent::Handoff {
                    bridge_text: bridge,
                    reason,
                });
            }
            None => {}
        }

        let handoff_ctx = if escalated_from_reflex {
            Some(handoff_bridge.as_deref())
        } else {
            None
        };

        if req.skip_tts {
            let reply_res = tokio::select! {
                _ = tx.closed() => return,
                res = self.process_message_internal(
                    &prep.transcript, None, spk_key, spk_label, true, None,
                    prep.ephemeral_frame.as_ref().map(|g| g.path()), None, handoff_ctx,
                ) => res,
            };
            match reply_res {
                Ok(reply) => {
                    let reply_text = if reply.text.trim().is_empty() { "Got it.".to_string() } else { reply.text };
                    let activations = self.collect_voice_activations(prep.activations).await;
                    let _ = tx.send(VoiceStreamEvent::Done {
                        reply_text, voice_name: "local-silent".to_string(), speech_rate_wpm,
                        speaker: prep.speaker_match, activations, chunks: 0,
                        tier: Some(VoiceReflexTier::Cortex.as_str().to_string()),
                    });
                }
                Err(err) => { let _ = tx.send(VoiceStreamEvent::Error { error: err }); }
            }
            return;
        }

        let (delta_tx, mut delta_rx) = mpsc::unbounded_channel::<String>();
        let (tts_tx, mut tts_rx) = mpsc::unbounded_channel::<(String, VoiceReflexTier)>();
        let tts_tx_acc = tts_tx.clone();

        // Queue any short reflex bridge phrase as chunk 0 immediately while the main brain runs in parallel.
        if let Some(ref bridge_text) = handoff_bridge {
            let _ = tts_tx.send((bridge_text.clone(), VoiceReflexTier::Reflex));
        }

        let acc_handle = tokio::spawn(async move {
            let mut acc = SentenceAccumulator::new();
            let mut emitted_live = 0usize;
            while let Some(delta) = delta_rx.recv().await {
                for sentence in acc.push_delta(&delta) {
                    emitted_live += 1;
                    if tts_tx_acc.send((sentence, VoiceReflexTier::Cortex)).is_err() {
                        return (emitted_live, None);
                    }
                }
            }
            (emitted_live, acc.finish())
        });

        let synth_tx = tx.clone();
        let synth_voice = prep.effective_voice.clone();
        let synth_insula = insula_snap.clone();
        let synth_handle = tokio::spawn(async move {
            let mut index = 0usize;
            let mut last_voice = format!("kokoro:{synth_voice}");
            while let Some((sentence, chunk_tier)) = tts_rx.recv().await {
                if synth_tx.is_closed() { break; }
                match synthesize_local_speech_m4a(&sentence, &synth_insula, Some(&synth_voice)).await {
                    Ok((b64, mime, voice_name, rate)) => {
                        last_voice = voice_name.clone();
                        let ev = VoiceStreamEvent::Audio {
                            index, text: sentence, audio_base64: b64, audio_mime: mime,
                            voice_name, speech_rate_wpm: rate, is_first: index == 0,
                            tier: Some(chunk_tier.as_str().to_string()),
                        };
                        if synth_tx.send(ev).is_err() { break; }
                        index += 1;
                    }
                    Err(err) => warn!("Streaming TTS chunk {index} failed: {err}"),
                }
            }
            (index, last_voice)
        });

        let reply_res = tokio::select! {
            _ = tx.closed() => {
                drop(tts_tx);
                acc_handle.abort();
                synth_handle.abort();
                return;
            }
            res = self.process_message_internal(
                &prep.transcript, None, spk_key, spk_label, true, None,
                prep.ephemeral_frame.as_ref().map(|g| g.path()), Some(delta_tx), handoff_ctx,
            ) => res,
        };

        let (emitted_live, trailing_sentence) = acc_handle.await.unwrap_or((0, None));
        match reply_res {
            Ok(reply) => {
                let reply_text = if reply.text.trim().is_empty() { "Got it.".to_string() } else { reply.text };
                if emitted_live == 0 {
                    for sentence in split_sentences_for_speech(&reply_text) {
                        if tts_tx.send((sentence, VoiceReflexTier::Cortex)).is_err() { break; }
                    }
                } else if let Some(tail) = trailing_sentence {
                    let _ = tts_tx.send((tail, VoiceReflexTier::Cortex));
                }
                drop(tts_tx);
                let (chunks, voice_name) = synth_handle.await.unwrap_or((0, format!("kokoro:{}", prep.effective_voice)));
                let activations = self.collect_voice_activations(prep.activations).await;
                let _ = tx.send(VoiceStreamEvent::Done {
                    reply_text, voice_name, speech_rate_wpm, speaker: prep.speaker_match, activations, chunks,
                    tier: Some(VoiceReflexTier::Cortex.as_str().to_string()),
                });
            }
            Err(err) => {
                drop(tts_tx);
                let _ = synth_handle.await;
                let _ = tx.send(VoiceStreamEvent::Error { error: err });
            }
        }
    }

    /// Synthesize a short voice audition sample for the Settings voice picker.
    pub async fn preview_voice(&self, req: VoicePreviewRequest) -> Result<VoicePreviewResponse, String> {
        let configured = self.settings.effective().tts_voice;
        let voice = resolve_tts_voice(Some(&req.voice), Some(configured.as_str()));
        let phrase = req.text.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(DEFAULT_PREVIEW_PHRASE);
        let insula_snap = self.insula.lock().await.snapshot(Utc::now());
        let (audio_base64, audio_mime, voice_name, _) =
            synthesize_local_speech_m4a(phrase, &insula_snap, Some(&voice)).await?;
        Ok(VoicePreviewResponse { audio_base64, audio_mime, voice_name })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use axum::{extract::State, routing::post, Json, Router};
    use serde_json::{json, Value};
    use tokio::net::TcpListener;
    use tokio::sync::mpsc;

    use crate::config::{save_file_config, AgentProfile, Settings, SubcoreFileConfig};
    use crate::core::voice::VoiceTurnRequest;
    use crate::core::voice_stream::VoiceStreamEvent;
    use crate::AppState;

    #[derive(Clone)]
    struct MockLlmState {
        reflex_reply: String,
        cortex_reply: String,
        reflex_hits: Arc<Mutex<Vec<Value>>>,
        cortex_hits: Arc<Mutex<Vec<Value>>>,
    }

    async fn mock_reflex(State(st): State<MockLlmState>, Json(body): Json<Value>) -> Json<Value> {
        st.reflex_hits.lock().unwrap().push(body);
        Json(json!({ "choices": [{ "message": { "content": st.reflex_reply } }] }))
    }

    async fn mock_cortex(State(st): State<MockLlmState>, Json(body): Json<Value>) -> Json<Value> {
        st.cortex_hits.lock().unwrap().push(body);
        Json(json!({ "choices": [{ "message": { "content": st.cortex_reply } }] }))
    }

    async fn spawn_mock_llm(reflex_reply: &str, cortex_reply: &str) -> (String, MockLlmState) {
        let st = MockLlmState {
            reflex_reply: reflex_reply.to_string(),
            cortex_reply: cortex_reply.to_string(),
            reflex_hits: Arc::new(Mutex::new(Vec::new())),
            cortex_hits: Arc::new(Mutex::new(Vec::new())),
        };
        let app = Router::new()
            .route("/reflex/v1/chat/completions", post(mock_reflex))
            .route("/cortex/v1/chat/completions", post(mock_cortex))
            .with_state(st.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (format!("http://{addr}"), st)
    }

    fn build_voice_test_state(tag: &str, base_url: &str) -> AppState {
        let root = std::env::temp_dir().join(format!(
            "subcore-voice-reflex-{tag}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let mut cfg = SubcoreFileConfig::default();
        cfg.onboarding_completed = true;
        cfg.agent_name = Some("Atlas".to_string());
        cfg.user_name = Some("Alex".to_string());
        cfg.mock_hardware = Some(true);
        cfg.cortex_provider = Some("openai_compat".to_string());
        cfg.cortex_api_url = Some(format!("{base_url}/cortex/v1"));
        cfg.cortex_model = Some("mock-cortex".to_string());
        cfg.voice_reflex_enabled = Some(true);
        cfg.voice_reflex_url = Some(format!("{base_url}/reflex/v1"));
        cfg.voice_reflex_model = Some("mock-reflex".to_string());
        save_file_config(&root.join("subcore.config.json"), &cfg).unwrap();
        let profile = AgentProfile {
            id: format!("test-{tag}"),
            name: "Atlas".to_string(),
            tagline: Some("concise and warm".to_string()),
            accent: "#3b76ff".to_string(),
            is_primary: false,
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        let settings = Settings::for_agent_dir(&Settings::default(), &profile, &root);
        AppState::new(settings).unwrap()
    }

    #[tokio::test]
    async fn reflex_handles_casual_banter_and_persists_continuity_for_main_brain() {
        let (base_url, mock) = spawn_mock_llm("Morning! Coffee kicking in yet?", "Cortex unused").await;
        let state = build_voice_test_state("banter", &base_url);
        let (tx, mut rx) = mpsc::unbounded_channel();

        state
            .process_voice_turn_stream(
                VoiceTurnRequest {
                    transcript: "Hey, good morning!".to_string(),
                    pcm16_base64: None,
                    sample_rate: 16000,
                    speaker_name_hint: Some("Alex".to_string()),
                    voice: None,
                    skip_tts: true,
                    include_live_frame: false,
                    bypass_reflex: false,
                },
                tx,
            )
            .await;

        let mut done_tier = None;
        let mut done_text = None;
        while let Some(ev) = rx.recv().await {
            if let VoiceStreamEvent::Done { reply_text, tier, .. } = ev {
                done_text = Some(reply_text);
                done_tier = tier;
            }
        }
        assert_eq!(done_tier.as_deref(), Some("reflex"));
        assert_eq!(done_text.as_deref(), Some("Morning! Coffee kicking in yet?"));
        assert_eq!(mock.reflex_hits.lock().unwrap().len(), 1);
        assert_eq!(mock.cortex_hits.lock().unwrap().len(), 0);
        // Verify synced persona reached reflex prompt and both turns persisted in SQLite
        let sys = mock.reflex_hits.lock().unwrap()[0]["messages"][0]["content"]
            .as_str()
            .unwrap_or("")
            .to_string();
        assert!(sys.contains("Atlas"));
        let msgs = state.db.get_recent_messages(4).unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].role, "user");
        assert_eq!(msgs[1].content, "Morning! Coffee kicking in yet?");
    }

    #[tokio::test]
    async fn reflex_escalation_emits_handoff_and_passes_bridge_to_main_brain() {
        let (base_url, mock) = spawn_mock_llm(
            "[[ESCALATE: Give me a sec.]]",
            "Looks like you have three open items on deck.",
        )
        .await;
        let state = build_voice_test_state("escalate", &base_url);
        let (tx, mut rx) = mpsc::unbounded_channel();

        state
            .process_voice_turn_stream(
                VoiceTurnRequest {
                    transcript: "What should I tackle first today?".to_string(),
                    pcm16_base64: None,
                    sample_rate: 16000,
                    speaker_name_hint: Some("Alex".to_string()),
                    voice: None,
                    skip_tts: true,
                    include_live_frame: false,
                    bypass_reflex: false,
                },
                tx,
            )
            .await;

        let mut handoff_bridge = None;
        let mut done_tier = None;
        while let Some(ev) = rx.recv().await {
            match ev {
                VoiceStreamEvent::Handoff { bridge_text, .. } => handoff_bridge = bridge_text,
                VoiceStreamEvent::Done { tier, .. } => done_tier = tier,
                _ => {}
            }
        }
        assert_eq!(handoff_bridge.as_deref(), Some("Give me a sec."));
        assert_eq!(done_tier.as_deref(), Some("cortex"));
        assert_eq!(mock.reflex_hits.lock().unwrap().len(), 1);
        assert_eq!(mock.cortex_hits.lock().unwrap().len(), 1);
        let cortex_body = mock.cortex_hits.lock().unwrap()[0].to_string();
        assert!(cortex_body.contains("Give me a sec."));
    }

    #[tokio::test]
    async fn tool_turn_bypasses_reflex_http_and_escalates_directly() {
        let (base_url, mock) = spawn_mock_llm("Should not be called", "Desk lamp is off.").await;
        let state = build_voice_test_state("direct", &base_url);
        let (tx, mut rx) = mpsc::unbounded_channel();

        state
            .process_voice_turn_stream(
                VoiceTurnRequest {
                    transcript: "Turn off the desk lamp".to_string(),
                    pcm16_base64: None,
                    sample_rate: 16000,
                    speaker_name_hint: Some("Alex".to_string()),
                    voice: None,
                    skip_tts: true,
                    include_live_frame: false,
                    bypass_reflex: false,
                },
                tx,
            )
            .await;

        let mut handoff_reason = None;
        while let Some(ev) = rx.recv().await {
            if let VoiceStreamEvent::Handoff { reason, .. } = ev {
                handoff_reason = Some(reason);
            }
        }
        assert_eq!(handoff_reason.as_deref(), Some("tool_or_action"));
        assert_eq!(mock.reflex_hits.lock().unwrap().len(), 0);
        assert_eq!(mock.cortex_hits.lock().unwrap().len(), 1);
    }
}
