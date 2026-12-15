use std::time::Instant;

use chrono::Utc;
use tokio::sync::mpsc;
use tracing::warn;

use crate::core::associative::AssociativeMemory;
use crate::core::voice::{
    clean_for_speech, decode_pcm16_base64, insula_speech_rate_wpm, synthesize_local_speech_m4a,
    VoiceTurnRequest, VoiceTurnResponse,
};
use crate::core::voice_stream::{
    resolve_tts_voice, split_sentences_for_speech, SentenceAccumulator, VoicePreviewRequest,
    VoicePreviewResponse, VoiceStreamEvent, DEFAULT_PREVIEW_PHRASE,
};
use crate::schemas::{BrainActivationEvent, SpeakerMatchResult};
use crate::sensors::live_vision::VolatileTempFrameGuard;
use crate::{AppState, INSULA_STATE_KV_KEY};

struct PreparedVoiceTurn {
    transcript: String,
    speaker_match: Option<SpeakerMatchResult>,
    activations: Vec<BrainActivationEvent>,
    ephemeral_frame: Option<VolatileTempFrameGuard>,
    effective_voice: String,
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

    /// Non-streaming local voice turn (`POST /api/voice/turn`, preserved for compatibility).
    pub async fn process_voice_turn(&self, req: VoiceTurnRequest) -> Result<VoiceTurnResponse, String> {
        let prep = self.prepare_voice_turn(&req).await?;
        let spk_key = prep.speaker_match.as_ref().map(|m| m.key.as_str());
        let spk_label = prep.speaker_match.as_ref().map(|m| m.label.as_str()).or(req.speaker_name_hint.as_deref());

        let reply = self
            .process_message_internal(
                &prep.transcript, None, spk_key, spk_label, true, None,
                prep.ephemeral_frame.as_ref().map(|g| g.path()), None,
            )
            .await?;

        let reply_text = if reply.text.trim().is_empty() { "Got it.".to_string() } else { reply.text };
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
        })
    }

    /// Low-latency first-sentence streaming voice turn (`POST /api/voice/turn/stream`).
    /// Emits sentence 0 audio over SSE as soon as its boundary completes while remaining
    /// sentences synthesize and queue concurrently.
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
        if let Some(ref speaker) = prep.speaker_match {
            let _ = tx.send(VoiceStreamEvent::Speaker { speaker: speaker.clone() });
        }

        let spk_key = prep.speaker_match.as_ref().map(|m| m.key.as_str());
        let spk_label = prep.speaker_match.as_ref().map(|m| m.label.as_str()).or(req.speaker_name_hint.as_deref());
        let insula_snap = self.insula.lock().await.snapshot(Utc::now());
        let speech_rate_wpm = insula_speech_rate_wpm(&insula_snap);

        if req.skip_tts {
            match self
                .process_message_internal(
                    &prep.transcript, None, spk_key, spk_label, true, None,
                    prep.ephemeral_frame.as_ref().map(|g| g.path()), None,
                )
                .await
            {
                Ok(reply) => {
                    let reply_text = if reply.text.trim().is_empty() { "Got it.".to_string() } else { reply.text };
                    let activations = self.collect_voice_activations(prep.activations).await;
                    let _ = tx.send(VoiceStreamEvent::Done {
                        reply_text, voice_name: "local-silent".to_string(), speech_rate_wpm,
                        speaker: prep.speaker_match, activations, chunks: 0,
                    });
                }
                Err(err) => { let _ = tx.send(VoiceStreamEvent::Error { error: err }); }
            }
            return;
        }

        let (delta_tx, mut delta_rx) = mpsc::unbounded_channel::<String>();
        let (tts_tx, mut tts_rx) = mpsc::unbounded_channel::<String>();
        let tts_tx_acc = tts_tx.clone();

        let acc_handle = tokio::spawn(async move {
            let mut acc = SentenceAccumulator::new();
            let mut emitted_live = 0usize;
            while let Some(delta) = delta_rx.recv().await {
                for sentence in acc.push_delta(&delta) {
                    emitted_live += 1;
                    if tts_tx_acc.send(sentence).is_err() {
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
            while let Some(sentence) = tts_rx.recv().await {
                if synth_tx.is_closed() { break; }
                match synthesize_local_speech_m4a(&sentence, &synth_insula, Some(&synth_voice)).await {
                    Ok((b64, mime, voice_name, rate)) => {
                        last_voice = voice_name.clone();
                        let ev = VoiceStreamEvent::Audio {
                            index, text: sentence, audio_base64: b64, audio_mime: mime,
                            voice_name, speech_rate_wpm: rate, is_first: index == 0,
                        };
                        if synth_tx.send(ev).is_err() { break; }
                        index += 1;
                    }
                    Err(err) => warn!("Streaming TTS chunk {index} failed: {err}"),
                }
            }
            (index, last_voice)
        });

        let reply_res = self
            .process_message_internal(
                &prep.transcript, None, spk_key, spk_label, true, None,
                prep.ephemeral_frame.as_ref().map(|g| g.path()), Some(delta_tx),
            )
            .await;

        let (emitted_live, trailing_sentence) = acc_handle.await.unwrap_or((0, None));
        match reply_res {
            Ok(reply) => {
                let reply_text = if reply.text.trim().is_empty() { "Got it.".to_string() } else { reply.text };
                if emitted_live == 0 {
                    for sentence in split_sentences_for_speech(&reply_text) {
                        if tts_tx.send(sentence).is_err() { break; }
                    }
                } else if let Some(tail) = trailing_sentence {
                    let _ = tts_tx.send(tail);
                }
                drop(tts_tx);
                let (chunks, voice_name) = synth_handle.await.unwrap_or((0, format!("kokoro:{}", prep.effective_voice)));
                let activations = self.collect_voice_activations(prep.activations).await;
                let _ = tx.send(VoiceStreamEvent::Done {
                    reply_text, voice_name, speech_rate_wpm, speaker: prep.speaker_match, activations, chunks,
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
