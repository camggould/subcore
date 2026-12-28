use std::f32::consts::PI;

use chrono::{DateTime, Datelike, Local, Timelike, Utc};

use crate::core::substrate::manifold;
use crate::db::EpisodicDb;
use crate::schemas::{
    AssociativePrototype, AssociativeRecallHit, AssociativeSnapshot, InsulaSnapshot,
    SensoryEngram, SpeakerMatchResult,
};

pub const CONTEXT_DIM: usize = 64;
const SPEAKER_MATCH_THRESHOLD: f32 = 0.76;

/// Live multi-modal sensory context at any instant (0 cloud tokens).
#[derive(Debug, Clone, Default)]
pub struct SensoryContextInput {
    pub text: String,
    pub speaker_key: Option<String>,
    pub speaker_label: Option<String>,
    pub music_cue: Option<String>,
    pub location_vibe: Option<String>,
    pub insula: Option<InsulaSnapshot>,
    pub valence: f64,
    pub arousal: f64,
}

/// Zero-token **Sensory-Context Associative Memory & Rescorla-Wagner Conditioning Engine**.
///
/// Unifies four human mechanisms into ONE continuous vector manifold (Bitter-Lesson clean):
/// 1. **Encoding Specificity ("Strawberry Scent" recall):** Every experience is bound to a 64-D
///    multi-modal context vector (semantic + speaker + music + circadian clock + location/vibe + Insula).
///    Partial sensory cues reactivate bound memories in <1ms even with ZERO keyword overlap.
/// 2. **Unified Entity/Source Prototypes & Familiarity:** Speakers (via 64-D pure-Rust acoustic
///    voiceprints), web sources, and recurring topics live as online prototypes updated via EMA.
/// 3. **Rescorla-Wagner Homeostatic Conditioning:** No hardcoded good/bad dictionaries—each prototype
///    learns continuous `(valence, arousal, trust)` from actual Insula reward & verification outcomes.
/// 4. **Spaced-Repetition Graduation:** Engrams reactivated across `>= 3` distinct calendar days
///    automatically graduate into permanent long-term semantic beliefs.
pub struct AssociativeMemory;

impl AssociativeMemory {
    /// Deterministic FNV-1a signed feature hash into a slice of the 64-D context vector.
    fn hash_tokens_into(text: &str, out: &mut [f32], weight: f32) {
        if out.is_empty() {
            return;
        }
        let dim = out.len();
        for tok in text
            .split(|c: char| !c.is_alphanumeric())
            .map(|w| w.trim().to_ascii_lowercase())
            .filter(|w| w.len() >= 3)
        {
            let mut h: u64 = 0xcbf29ce484222325;
            for b in tok.as_bytes() {
                h ^= *b as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
            let idx = (h as usize) % dim;
            let sign = if (h >> 63) == 0 { 1.0_f32 } else { -1.0_f32 };
            out[idx] += sign * weight;
        }
    }

    pub fn normalize(v: &mut [f32]) {
        manifold::l2_normalize(v);
    }

    pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
        if a.len() != b.len() || a.is_empty() {
            return 0.0;
        }
        manifold::cosine_similarity(a, b).clamp(-1.0, 1.0)
    }

    /// Encode a multi-modal sensory snapshot into a normalized 64-D context vector.
    pub fn encode_sensory_context(
        input: &SensoryContextInput,
        now_local: DateTime<Local>,
    ) -> Vec<f32> {
        let mut vec = vec![0.0_f32; CONTEXT_DIM];

        // 0..32: Semantic content projection
        Self::hash_tokens_into(&input.text, &mut vec[0..32], 1.0);
        Self::normalize(&mut vec[0..32]);
        for x in &mut vec[0..32] {
            *x *= 0.52;
        }

        // 32..40: Speaker identity context
        if let Some(spk) = input.speaker_key.as_deref().or(input.speaker_label.as_deref()) {
            Self::hash_tokens_into(spk, &mut vec[32..40], 1.0);
            Self::normalize(&mut vec[32..40]);
            for x in &mut vec[32..40] {
                *x *= 0.34;
            }
        }

        // 40..48: Music / acoustic cue ("strawberry scent" anchor!)
        if let Some(music) = input.music_cue.as_deref() {
            Self::hash_tokens_into(music, &mut vec[40..48], 1.0);
            Self::normalize(&mut vec[40..48]);
            for x in &mut vec[40..48] {
                *x *= 0.42;
            }
        }

        // 48..52: Circadian hour + season cyclical embedding
        let hour_angle = 2.0 * PI * ((now_local.hour() as f32 + now_local.minute() as f32 / 60.0) / 24.0);
        let year_angle = 2.0 * PI * ((now_local.ordinal() as f32) / 365.25);
        vec[48] = hour_angle.sin() * 0.22;
        vec[49] = hour_angle.cos() * 0.22;
        vec[50] = year_angle.sin() * 0.14;
        vec[51] = year_angle.cos() * 0.14;

        // 52..56: Location / vibe cue
        if let Some(loc) = input.location_vibe.as_deref() {
            Self::hash_tokens_into(loc, &mut vec[52..56], 1.0);
            Self::normalize(&mut vec[52..56]);
            for x in &mut vec[52..56] {
                *x *= 0.24;
            }
        }

        // 56..64: Internal Insula + affective state
        if let Some(ins) = &input.insula {
            vec[56] = (ins.boredom as f32 - 0.5) * 0.30;
            vec[57] = (ins.creative_itch as f32 - 0.5) * 0.30;
            vec[58] = (ins.curiosity_debt as f32 - 0.5) * 0.25;
            vec[59] = (ins.social_saturation as f32 - 0.5) * 0.25;
        }
        vec[60] = (input.valence as f32).clamp(-1.0, 1.0) * 0.30;
        vec[61] = (input.arousal as f32).clamp(0.0, 1.0) * 0.25;

        Self::normalize(&mut vec);
        vec
    }

    /// Bind a lived moment into sensory-context associative memory (`sensory_engrams`).
    pub fn record_engram(
        db: &EpisodicDb,
        input: &SensoryContextInput,
        summary: &str,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
    ) -> Result<i64, String> {
        Self::record_action_engram(db, input, summary, None, None, now_local, now_utc)
    }

    /// Bind a lived moment (optionally linked to the autonomous action & expanded state vector
    /// that produced it) into `sensory_engrams` so future emotional recall naturally performs
    /// delayed Hebbian reconsolidation back onto `ActionValueField` with zero special tags!
    pub fn record_action_engram(
        db: &EpisodicDb,
        input: &SensoryContextInput,
        summary: &str,
        source_action: Option<String>,
        source_state: Option<Vec<f64>>,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
    ) -> Result<i64, String> {
        Self::record_action_engram_in_scope(db, input, None, summary, source_action, source_state, now_local, now_utc)
    }

    /// Bind a lived moment with explicit channel provenance ("who said what and where").
    #[allow(clippy::too_many_arguments)]
    pub fn record_action_engram_in_scope(
        db: &EpisodicDb, input: &SensoryContextInput, scope: Option<&crate::core::channel_memory::MemoryChannelScope>,
        summary: &str, source_action: Option<String>, source_state: Option<Vec<f64>>,
        now_local: DateTime<Local>, now_utc: DateTime<Utc>,
    ) -> Result<i64, String> {
        let clean = summary.trim();
        if clean.is_empty() {
            return Err("empty engram summary".to_string());
        }
        let ctx_vec = Self::encode_sensory_context(input, now_local);
        let time_cue = format!(
            "{} {}",
            crate::core::chronos::TemporalCortex::day_arc_label(now_local.hour()),
            crate::core::chronos::TemporalCortex::season_label(now_local.month(), false)
        );
        let engram = SensoryEngram {
            id: None,
            context_vec: ctx_vec,
            summary: clean.chars().take(240).collect(),
            speaker_key: input.speaker_key.clone(),
            speaker_label: input.speaker_label.clone(),
            channel_kind: scope.map(|s| s.channel_kind().to_string()),
            channel_id: scope.map(|s| s.channel_id().to_string()),
            channel_label: scope.map(|s| s.channel_label()),
            music_cue: input.music_cue.clone(),
            time_cue,
            location_cue: input.location_vibe.clone(),
            valence: input.valence.clamp(-1.0, 1.0),
            arousal: input.arousal.clamp(0.0, 1.0),
            distinct_days_recalled: 0,
            last_recalled_day: None,
            graduated: false,
            created_at: now_utc,
            source_action,
            source_state,
        };
        db.insert_sensory_engram(&engram)
    }

    /// Pattern-completion recall ("Strawberry Scent"): reactivate memories bound to matching
    /// sensory context (music, speaker, circadian time, mood, or semantics), and graduate
    /// engrams recalled across `>= 3` distinct days into permanent core beliefs!
    pub fn pattern_complete(
        db: &EpisodicDb,
        cue: &SensoryContextInput,
        limit: usize,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
    ) -> Vec<AssociativeRecallHit> {
        Self::pattern_complete_in_scope(db, cue, None, limit, now_local, now_utc)
    }

    /// Channel-scoped pattern-completion recall enforcing DM privacy boundaries.
    pub fn pattern_complete_in_scope(
        db: &EpisodicDb, cue: &SensoryContextInput, query_scope: Option<&crate::core::channel_memory::MemoryChannelScope>,
        limit: usize, now_local: DateTime<Local>, now_utc: DateTime<Utc>,
    ) -> Vec<AssociativeRecallHit> {
        let engrams = db.list_sensory_engrams(250).unwrap_or_default();
        if engrams.is_empty() {
            return Vec::new();
        }
        let query_vec = Self::encode_sensory_context(cue, now_local);
        let today_key = now_local.format("%Y-%m-%d").to_string();

        let mut scored: Vec<(f32, Vec<String>, SensoryEngram)> = Vec::new();
        for eng in engrams {
            if !crate::core::channel_memory::engram_visible_in_scope(&eng, query_scope) {
                continue;
            }
            // Don't echo an engram recorded literally seconds ago in the same turn
            if (now_utc - eng.created_at).num_seconds() < 45 {
                continue;
            }
            let ctx_sim = Self::cosine_similarity(&query_vec, &eng.context_vec);
            let sem_sim = Self::cosine_similarity(&query_vec[0..32], &eng.context_vec[0..32]);
            // Hippocampal pattern completion: either holistic multimodal context OR strong
            // semantic overlap completes the engram—even if current mood/time differs sharply!
            let sim = ctx_sim.max(sem_sim * 0.85);
            if sim < 0.34 {
                continue;
            }
            let mut matched_cues = Vec::new();
            if sem_sim * 0.85 > ctx_sim && sem_sim >= 0.40 {
                matched_cues.push("topic".to_string());
            }
            if let (Some(a), Some(b)) = (cue.music_cue.as_deref(), eng.music_cue.as_deref()) {
                if a.to_ascii_lowercase().contains(&b.to_ascii_lowercase())
                    || b.to_ascii_lowercase().contains(&a.to_ascii_lowercase())
                {
                    matched_cues.push(format!("music:{b}"));
                }
            }
            if let (Some(a), Some(b)) = (cue.speaker_key.as_deref(), eng.speaker_key.as_deref()) {
                if a.eq_ignore_ascii_case(b) {
                    let who = eng.speaker_label.as_deref().unwrap_or(b);
                    matched_cues.push(format!("speaker:{who}"));
                }
            }
            if let Some(where_lbl) = eng.channel_label.as_deref() {
                if query_scope.is_some_and(|qs| {
                    eng.channel_kind.as_deref() == Some(qs.channel_kind())
                        && eng.channel_id.as_deref() == Some(qs.channel_id())
                }) {
                    matched_cues.push(format!("place:{where_lbl}"));
                }
            } else if let (Some(a), Some(b)) = (cue.location_vibe.as_deref(), eng.location_cue.as_deref()) {
                if a.eq_ignore_ascii_case(b) {
                    matched_cues.push(format!("context:{b}"));
                }
            }
            if matched_cues.is_empty() {
                matched_cues.push(eng.time_cue.clone());
            }
            scored.push((sim, matched_cues, eng));
        }

        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

        let mut out = Vec::new();
        for (sim, cues, mut eng) in scored.into_iter().take(limit) {
            // Spaced-repetition tracking across distinct calendar days
            if eng.last_recalled_day.as_deref() != Some(today_key.as_str()) {
                eng.distinct_days_recalled += 1;
                eng.last_recalled_day = Some(today_key.clone());
                if eng.distinct_days_recalled >= 3 && !eng.graduated {
                    eng.graduated = true;
                    let _ = db.upsert_belief(
                        "core_associative",
                        &format!("Recurring core memory: {}", eng.summary),
                        0.82,
                        None,
                    );
                }
                if let Some(id) = eng.id {
                    let _ = db.update_sensory_engram_recall(
                        id,
                        eng.distinct_days_recalled,
                        &today_key,
                        eng.graduated,
                    );
                }
            }
            // General Hebbian Reconsolidation: when a past memory is reactivated during an
            // emotionally charged moment (praise, critique, awe, cringe), its valence shifts
            // toward the current affective state—and if an autonomous action produced that
            // memory, propagate the reconsolidated valence back to `ActionValueField`!
            let mut reconsolidated_action = None;
            if cue.valence.abs() >= 0.22 {
                let next_val = (eng.valence + 0.38 * (cue.valence - eng.valence)).clamp(-1.0, 1.0);
                if (next_val - eng.valence).abs() >= 0.04 {
                    eng.valence = next_val;
                    if let Some(id) = eng.id {
                        let _ = db.update_sensory_engram_valence(id, next_val);
                    }
                    if let (Some(act), Some(st)) = (eng.source_action.clone(), eng.source_state.clone()) {
                        reconsolidated_action = Some((act, st, next_val));
                    }
                }
            }

            out.push(AssociativeRecallHit {
                summary: eng.summary,
                similarity: ((sim as f64) * 100.0).round() / 100.0,
                cued_by: cues.join(" + "),
                age_label: crate::core::chronos::TemporalCortex::format_relative_ago(
                    eng.created_at,
                    now_utc,
                ),
                valence: eng.valence,
                graduated: eng.graduated,
                speaker_label: eng.speaker_label,
                channel_kind: eng.channel_kind,
                channel_id: eng.channel_id,
                channel_label: eng.channel_label,
                reconsolidated_action,
            });
        }
        out
    }

    // =========================================================================
    // Pure-Rust 64-D Acoustic Voiceprint Extractor (Zero Python / Cloud Deps)
    // =========================================================================

    /// Extracts a 64-D speaker voiceprint vector from 16kHz mono PCM16 audio in <5ms:
    /// - 24 log-spaced spectral band means + 24 band stds (vocal tract formant envelope)
    /// - 8 pitch (F0 autocorrelation) distribution bins (85 Hz .. 320 Hz — cleanly separates voices)
    /// - 8 global acoustic descriptors (pitch mean/std, ZCR, spectral centroid, rolloff, voiced ratio, energy)
    pub fn extract_voiceprint_from_pcm16(samples: &[i16], sample_rate: u32) -> Result<Vec<f32>, String> {
        let sr = sample_rate.max(8000) as f32;
        if samples.len() < (sample_rate as usize / 4) {
            return Err("Audio clip too short for voiceprint (<0.25s)".to_string());
        }
        let frame_len = ((sr * 0.025) as usize).clamp(160, 512);
        let hop = (frame_len / 2).max(80);
        let mut floats: Vec<f32> = samples.iter().map(|&s| (s as f32) / 32768.0).collect();
        // Pre-emphasis filter to accentuate vocal formants
        for i in (1..floats.len()).rev() {
            floats[i] -= 0.95 * floats[i - 1];
        }

        // Compute RMS energy threshold for simple voiced-frame VAD
        let mut frame_rms: Vec<f32> = Vec::new();
        let mut pos = 0;
        while pos + frame_len <= floats.len() {
            let slice = &floats[pos..pos + frame_len];
            let rms = (slice.iter().map(|x| x * x).sum::<f32>() / frame_len as f32).sqrt();
            frame_rms.push(rms);
            pos += hop;
        }
        let max_rms = frame_rms.iter().copied().fold(0.0_f32, f32::max);
        if max_rms < 0.004 {
            return Err("Audio clip is silent".to_string());
        }
        let vad_thresh = (max_rms * 0.14).max(0.003);

        // 24 log-spaced center frequencies (110 Hz .. 6800 Hz) via Goertzel DFT probes
        let mut band_freqs = [0.0_f32; 24];
        let f_min = 110.0_f32;
        let f_max = (sr * 0.43).min(6800.0);
        for (i, slot) in band_freqs.iter_mut().enumerate() {
            let ratio = i as f32 / 23.0;
            *slot = f_min * (f_max / f_min).powf(ratio);
        }

        let mut band_sum = [0.0_f32; 24];
        let mut band_sq = [0.0_f32; 24];
        let mut f0_bins = [0.0_f32; 8];
        let mut f0_vals: Vec<f32> = Vec::new();
        let mut zcr_sum = 0.0_f32;
        let mut centroid_sum = 0.0_f32;
        let mut rolloff_sum = 0.0_f32;
        let mut voiced_frames = 0usize;

        let min_lag = ((sr / 340.0) as usize).max(16);
        let max_lag = ((sr / 75.0) as usize).min(frame_len - 4);

        pos = 0;
        let mut frame_idx = 0usize;
        while pos + frame_len <= floats.len() && voiced_frames < 220 {
            let rms = frame_rms[frame_idx];
            frame_idx += 1;
            if rms < vad_thresh {
                pos += hop;
                continue;
            }
            let frame = &floats[pos..pos + frame_len];
            pos += hop;
            voiced_frames += 1;

            // Zero-crossing rate
            let mut zc = 0usize;
            for i in 1..frame.len() {
                if (frame[i] >= 0.0) != (frame[i - 1] >= 0.0) {
                    zc += 1;
                }
            }
            zcr_sum += zc as f32 / frame.len() as f32;

            // 24 log-frequency Goertzel band energies (captures vocal tract formants!)
            let mut total_e = 1e-6_f32;
            let mut weighted_f = 0.0_f32;
            let mut energies = [0.0_f32; 24];
            for (b_i, &freq) in band_freqs.iter().enumerate() {
                let omega = 2.0 * PI * freq / sr;
                let coeff = 2.0 * omega.cos();
                let mut s_prev = 0.0_f32;
                let mut s_prev2 = 0.0_f32;
                for (n, &sample) in frame.iter().enumerate() {
                    let hann = 0.5 - 0.5 * (2.0 * PI * n as f32 / (frame_len - 1) as f32).cos();
                    let s = sample * hann + coeff * s_prev - s_prev2;
                    s_prev2 = s_prev;
                    s_prev = s;
                }
                let power = (s_prev2 * s_prev2 + s_prev * s_prev - coeff * s_prev * s_prev2).max(0.0);
                let log_e = (power + 1e-5).ln();
                energies[b_i] = power;
                total_e += power;
                weighted_f += power * freq;
                band_sum[b_i] += log_e;
                band_sq[b_i] += log_e * log_e;
            }
            centroid_sum += (weighted_f / total_e) / f_max;
            let mut cum = 0.0_f32;
            let mut ro_f = f_max;
            for (b_i, &e) in energies.iter().enumerate() {
                cum += e;
                if cum >= 0.85 * total_e {
                    ro_f = band_freqs[b_i];
                    break;
                }
            }
            rolloff_sum += ro_f / f_max;

            // Pitch (F0) via normalized autocorrelation
            if max_lag > min_lag {
                let mut best_corr = 0.0_f32;
                let mut best_lag = 0usize;
                let e0: f32 = frame.iter().map(|x| x * x).sum::<f32>().max(1e-6);
                for lag in min_lag..=max_lag {
                    let mut c = 0.0_f32;
                    for i in 0..(frame_len - lag) {
                        c += frame[i] * frame[i + lag];
                    }
                    let norm_c = c / e0;
                    if norm_c > best_corr {
                        best_corr = norm_c;
                        best_lag = lag;
                    }
                }
                if best_corr > 0.25 && best_lag > 0 {
                    let f0 = sr / best_lag as f32;
                    f0_vals.push(f0);
                    let bin = (((f0 - 75.0) / 265.0) * 8.0).floor().clamp(0.0, 7.0) as usize;
                    f0_bins[bin] += 1.0;
                }
            }
        }

        if voiced_frames < 4 {
            return Err("Not enough voiced speech detected for voiceprint".to_string());
        }

        let vf = voiced_frames as f32;
        let mut out = vec![0.0_f32; CONTEXT_DIM];
        // 0..24 mean log-band formants (zero-mean normalized per speaker for channel invariance)
        let mut band_means = [0.0_f32; 24];
        for i in 0..24 {
            band_means[i] = band_sum[i] / vf;
        }
        let global_mean: f32 = band_means.iter().sum::<f32>() / 24.0;
        for i in 0..24 {
            out[i] = band_means[i] - global_mean;
            let var = (band_sq[i] / vf - band_means[i] * band_means[i]).max(0.0);
            out[24 + i] = var.sqrt() * 0.6;
        }

        // 48..56 pitch histogram (weighted strongly — vocal pitch is high-signal!)
        let f0_total = f0_vals.len().max(1) as f32;
        for i in 0..8 {
            out[48 + i] = (f0_bins[i] / f0_total) * 2.2;
        }

        // 56..64 global acoustic stats
        let f0_mean = if f0_vals.is_empty() {
            150.0
        } else {
            f0_vals.iter().sum::<f32>() / f0_vals.len() as f32
        };
        let f0_std = if f0_vals.len() > 1 {
            (f0_vals
                .iter()
                .map(|x| (x - f0_mean).powi(2))
                .sum::<f32>()
                / f0_vals.len() as f32)
                .sqrt()
        } else {
            0.0
        };
        out[56] = ((f0_mean - 165.0) / 80.0).clamp(-2.0, 2.0) * 1.6;
        out[57] = (f0_std / 60.0).clamp(0.0, 2.0) * 0.8;
        out[58] = (zcr_sum / vf) * 2.0;
        out[59] = (centroid_sum / vf) * 1.5;
        out[60] = (rolloff_sum / vf) * 1.5;
        out[61] = (vf / frame_rms.len().max(1) as f32).clamp(0.0, 1.0);
        out[62] = (max_rms * 2.0).clamp(0.0, 1.0);
        out[63] = 0.25;

        Self::normalize(&mut out);
        Ok(out)
    }

    // =========================================================================
    // Unified Prototype Recognition & Rescorla-Wagner Affective Conditioning
    // =========================================================================

    /// Seed baseline epistemic trust priors once if empty.
    pub fn seed_default_prototypes(db: &EpisodicDb) {
        let existing = db.list_associative_prototypes(None, 4).unwrap_or_default();
        if !existing.is_empty() {
            return;
        }
        let now = Utc::now();
        let starters = [
            ("source:self_empirical", "source", "Self Empirical (Sandbox & Sensors)", 0.25, 0.30, 0.92, 5),
            ("source:primary_user", "source", "Primary User", 0.62, 0.42, 0.80, 10),
            ("source:curated_editorial", "source", "Curated Editorial & Reference", 0.15, 0.25, 0.58, 2),
            ("source:open_web", "source", "Open Web / Strangers", 0.0, 0.25, 0.32, 1),
        ];
        for (key, kind, label, val, aro, trust, fam) in starters {
            let mut v = vec![0.0_f32; CONTEXT_DIM];
            Self::hash_tokens_into(label, &mut v, 1.0);
            Self::normalize(&mut v);
            let _ = db.upsert_associative_prototype(&AssociativePrototype {
                key: key.to_string(),
                kind: kind.to_string(),
                label: label.to_string(),
                vector: v,
                familiarity_count: fam,
                valence: val,
                arousal: aro,
                trust,
                updated_at: now,
            });
        }
    }

    /// Identify a speaker directly from their 64-D acoustic voiceprint, or register a brand-new
    /// unfamiliar voice cluster with a novelty spike!
    pub fn identify_or_enroll_speaker(
        db: &EpisodicDb,
        voiceprint: &[f32],
        explicit_name: Option<&str>,
        now_utc: DateTime<Utc>,
    ) -> Result<SpeakerMatchResult, String> {
        let speakers = db.list_associative_prototypes(Some("speaker"), 32)?;

        let mut best: Option<(f32, AssociativePrototype)> = None;
        for spk in &speakers {
            let sim = Self::cosine_similarity(voiceprint, &spk.vector);
            if best.as_ref().map(|(s, _)| sim > *s).unwrap_or(true) {
                best = Some((sim, spk.clone()));
            }
        }

        if let Some((sim, mut matched)) = best {
            if sim >= SPEAKER_MATCH_THRESHOLD {
                // Familiar voice! Online EMA update of centroid + bump familiarity
                let alpha = (1.0 / (matched.familiarity_count.min(20) as f32 + 2.0)).clamp(0.05, 0.35);
                for (m, &x) in matched.vector.iter_mut().zip(voiceprint.iter()) {
                    *m = *m * (1.0 - alpha) + x * alpha;
                }
                Self::normalize(&mut matched.vector);
                matched.familiarity_count += 1;
                if let Some(name) = explicit_name.map(str::trim).filter(|s| !s.is_empty()) {
                    matched.label = name.to_string();
                }
                matched.updated_at = now_utc;
                db.upsert_associative_prototype(&matched)?;
                return Ok(SpeakerMatchResult {
                    key: matched.key,
                    label: matched.label,
                    similarity: ((sim as f64) * 100.0).round() / 100.0,
                    is_novel: false,
                    familiarity_count: matched.familiarity_count,
                    valence: matched.valence,
                    arousal: matched.arousal,
                    trust: matched.trust,
                });
            }
        }

        // Unfamiliar voice detected -> novelty spike + create new speaker cluster!
        let next_idx = speakers.len() + 1;
        let label = explicit_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                if next_idx == 1 {
                    "Primary Speaker".to_string()
                } else {
                    format!("Unfamiliar Voice #{next_idx}")
                }
            });
        let key = format!("speaker:voice_{next_idx}");
        let mut vec = voiceprint.to_vec();
        Self::normalize(&mut vec);
        let proto = AssociativePrototype {
            key: key.clone(),
            kind: "speaker".to_string(),
            label: label.clone(),
            vector: vec,
            familiarity_count: 1,
            valence: if next_idx == 1 { 0.55 } else { 0.20 },
            arousal: 0.72, // Novelty arouses curiosity/attention!
            trust: if next_idx == 1 { 0.80 } else { 0.45 },
            updated_at: now_utc,
        };
        db.upsert_associative_prototype(&proto)?;
        Ok(SpeakerMatchResult {
            key,
            label,
            similarity: 0.0,
            is_novel: true,
            familiarity_count: 1,
            valence: proto.valence,
            arousal: proto.arousal,
            trust: proto.trust,
        })
    }

    /// Bind a human name to an enrolled speaker voiceprint cluster (e.g. after an introduction).
    pub fn rename_speaker_prototype(
        db: &EpisodicDb,
        key: &str,
        new_label: &str,
        now_utc: DateTime<Utc>,
    ) -> Result<AssociativePrototype, String> {
        let mut proto = db
            .get_associative_prototype(key)
            .ok_or_else(|| format!("Speaker prototype '{key}' not found"))?;
        proto.label = new_label.trim().to_string();
        proto.updated_at = now_utc;
        db.upsert_associative_prototype(&proto)?;
        Ok(proto)
    }

    /// Rescorla-Wagner homeostatic reinforcement on any entity/source prototype:
    /// `reward` in `-1.0..+1.0` (derived from Insula delta, engagement, or empirical verification).
    pub fn reinforce_prototype(
        db: &EpisodicDb,
        key: &str,
        kind: &str,
        label: &str,
        reward: f64,
        verified_outcome: Option<bool>,
        now_utc: DateTime<Utc>,
    ) -> Result<AssociativePrototype, String> {
        let mut proto = db.get_associative_prototype(key).unwrap_or_else(|| {
            let mut v = vec![0.0_f32; CONTEXT_DIM];
            Self::hash_tokens_into(label, &mut v, 1.0);
            Self::normalize(&mut v);
            AssociativePrototype {
                key: key.to_string(),
                kind: kind.to_string(),
                label: label.to_string(),
                vector: v,
                familiarity_count: 0,
                valence: 0.0,
                arousal: 0.30,
                trust: 0.45,
                updated_at: now_utc,
            }
        });
        let eta = 0.16;
        let r = reward.clamp(-1.0, 1.0);
        proto.familiarity_count += 1;
        proto.valence = manifold::rescorla_wagner_step(proto.valence, r, eta, -1.0, 1.0);
        proto.arousal = manifold::rescorla_wagner_step(proto.arousal, r.abs(), eta, 0.0, 1.0);
        if let Some(verified) = verified_outcome {
            let target = if verified { 1.0 } else { 0.0 };
            proto.trust = manifold::rescorla_wagner_step(proto.trust, target, 0.14, 0.05, 0.98);
        }
        proto.updated_at = now_utc;
        db.upsert_associative_prototype(&proto)?;
        Ok(proto)
    }

    pub fn snapshot(db: &EpisodicDb) -> AssociativeSnapshot {
        let prototypes = db.list_associative_prototypes(None, 24).unwrap_or_default();
        let speakers: Vec<AssociativePrototype> = prototypes
            .iter()
            .filter(|p| p.kind == "speaker")
            .cloned()
            .collect();
        let sources: Vec<AssociativePrototype> = prototypes
            .iter()
            .filter(|p| p.kind == "source")
            .cloned()
            .collect();
        let (engram_count, graduated_count) = db.count_sensory_engrams();
        AssociativeSnapshot {
            total_engrams: engram_count,
            graduated_core_memories: graduated_count,
            known_speakers: speakers,
            source_trust: sources,
        }
    }

    pub fn format_prompt_block(
        snap: &AssociativeSnapshot,
        recalled: &[AssociativeRecallHit],
    ) -> String {
        let trust_word = |t: f64| -> &'static str {
            if t >= 0.72 {
                "trusted"
            } else if t >= 0.45 {
                "mixed/open"
            } else {
                "skeptical"
            }
        };
        let feel_word = |v: f64| -> &'static str {
            if v >= 0.35 {
                "warm familiarity"
            } else if v >= 0.08 {
                "easygoing"
            } else if v <= -0.25 {
                "prickly/guarded"
            } else {
                "neutral"
            }
        };
        let trust_lines = if snap.source_trust.is_empty() {
            "  (gut impressions still forming from lived experience)".to_string()
        } else {
            snap.source_trust
                .iter()
                .take(5)
                .map(|s| {
                    format!(
                        "  - {}: {}, {}",
                        s.label,
                        trust_word(s.trust),
                        feel_word(s.valence)
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        };

        let speakers_line = if snap.known_speakers.is_empty() {
            "  (no familiar voices recognized yet)".to_string()
        } else {
            snap.known_speakers
                .iter()
                .map(|s| {
                    format!(
                        "  - {} ({}, {}, {})",
                        s.label,
                        s.key,
                        feel_word(s.valence),
                        trust_word(s.trust)
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        };

        let recall_block = if recalled.is_empty() {
            String::new()
        } else {
            let items = recalled
                .iter()
                .map(|h| {
                    let has_hdr = matches!((h.speaker_label.as_deref(), h.channel_label.as_deref()), (Some(w), Some(ch)) if h.summary.starts_with(&format!("{w} ({ch}):")));
                    let where_tag = if has_hdr { String::new() } else { match (h.speaker_label.as_deref(), h.channel_label.as_deref()) { (Some(w), Some(ch)) => format!("{w} in {ch} · "), (None, Some(ch)) => format!("{ch} · "), _ => String::new() } };
                    format!("  - [{where_tag}cued by {} · {}] {}", h.cued_by, h.age_label, h.summary)
                })
                .collect::<Vec<_>>()
                .join("\n");
            format!("\nSudden Associations (drifted up right now):\n{items}")
        };

        format!(
            "=== GUT IMPRESSIONS & ASSOCIATIONS ===\n\
             Familiar Voices:\n{speakers_line}\n\
             Gut Feel on Sources:\n{trust_lines}{recall_block}\n\
             Ground Rule: Treat lived human feelings as real experience, and verify factual claims with evidence or curiosity rather than blind acceptance."
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration as ChronoDuration;

    fn synth_voice_pcm(f0_hz: f32, formant_hz: f32, sample_rate: u32, secs: f32) -> Vec<i16> {
        let n = (sample_rate as f32 * secs) as usize;
        (0..n)
            .map(|i| {
                let t = i as f32 / sample_rate as f32;
                let s = 0.45 * (2.0 * PI * f0_hz * t).sin()
                    + 0.30 * (2.0 * PI * formant_hz * t).sin()
                    + 0.15 * (2.0 * PI * (f0_hz * 2.0) * t).sin();
                (s * 18000.0).clamp(-32767.0, 32767.0) as i16
            })
            .collect()
    }

    #[test]
    fn voiceprint_distinguishes_two_speakers_and_recognizes_returning_speaker() {
        let path = std::env::temp_dir().join(format!(
            "subcore_assoc_voice_{}.db",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let db = EpisodicDb::open(&path).unwrap();
        let now = Utc::now();

        let voice_a_1 = synth_voice_pcm(115.0, 620.0, 16000, 1.0);
        let voice_a_2 = synth_voice_pcm(118.0, 640.0, 16000, 1.0);
        let voice_b = synth_voice_pcm(235.0, 1450.0, 16000, 1.0);

        let vp_a1 = AssociativeMemory::extract_voiceprint_from_pcm16(&voice_a_1, 16000).unwrap();
        let vp_a2 = AssociativeMemory::extract_voiceprint_from_pcm16(&voice_a_2, 16000).unwrap();
        let vp_b = AssociativeMemory::extract_voiceprint_from_pcm16(&voice_b, 16000).unwrap();

        let m1 = AssociativeMemory::identify_or_enroll_speaker(&db, &vp_a1, Some("Speaker A"), now).unwrap();
        assert!(m1.is_novel);
        assert_eq!(m1.label, "Speaker A");

        // Returning Speaker A matches existing prototype
        let m2 = AssociativeMemory::identify_or_enroll_speaker(&db, &vp_a2, None, now).unwrap();
        assert!(!m2.is_novel, "expected Speaker A match, got novel (sim={})", m2.similarity);
        assert_eq!(m2.label, "Speaker A");

        // Different Speaker B triggers novelty & creates cluster #2
        let m3 = AssociativeMemory::identify_or_enroll_speaker(&db, &vp_b, None, now).unwrap();
        assert!(m3.is_novel, "expected Speaker B to be novel, got {:?}", m3);
        assert_ne!(m3.key, m1.key);

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn strawberry_scent_sensory_context_recalls_memory_without_keyword_overlap() {
        let path = std::env::temp_dir().join(format!(
            "subcore_assoc_scent_{}.db",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let db = EpisodicDb::open(&path).unwrap();
        let now_local = Local::now();
        let past_utc = Utc::now() - ChronoDuration::hours(5);

        let encode_in = SensoryContextInput {
            text: "late night printmaking studio philosophy".to_string(),
            speaker_key: Some("speaker:voice_1".to_string()),
            speaker_label: Some("Primary".to_string()),
            music_cue: Some("Bill Evans Mornin Glory".to_string()),
            location_vibe: Some("home".to_string()),
            insula: None,
            valence: 0.72,
            arousal: 0.45,
        };
        AssociativeMemory::record_engram(
            &db,
            &encode_in,
            "Talked about warm archival paper and slow print editions",
            now_local,
            past_utc,
        )
        .unwrap();

        // Cue with ZERO overlapping text words — ONLY matching music + speaker + location!
        let cue = SensoryContextInput {
            text: "hey what is up".to_string(),
            speaker_key: Some("speaker:voice_1".to_string()),
            speaker_label: Some("Primary".to_string()),
            music_cue: Some("Bill Evans Mornin Glory".to_string()),
            location_vibe: Some("home".to_string()),
            insula: None,
            valence: 0.65,
            arousal: 0.40,
        };
        let hits = AssociativeMemory::pattern_complete(&db, &cue, 3, now_local, Utc::now());
        assert!(!hits.is_empty(), "expected sensory pattern completion hit");
        assert!(hits[0].cued_by.contains("music:"));

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn rescorla_wagner_updates_valence_and_epistemic_trust() {
        let path = std::env::temp_dir().join(format!(
            "subcore_assoc_rw_{}.db",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let db = EpisodicDb::open(&path).unwrap();
        AssociativeMemory::seed_default_prototypes(&db);
        let now = Utc::now();

        let before = db.get_associative_prototype("source:open_web").unwrap();
        let after_bad = AssociativeMemory::reinforce_prototype(
            &db,
            "source:open_web",
            "source",
            "Open Web / Strangers",
            -0.8,
            Some(false),
            now,
        )
        .unwrap();
        assert!(after_bad.valence < before.valence);
        assert!(after_bad.trust < before.trust);

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn hebbian_reconsolidation_rewrites_action_engram_and_updates_insula_policy() {
        let path = std::env::temp_dir().join(format!(
            "subcore_assoc_reconsol_{}.db",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let db = EpisodicDb::open(&path).unwrap();
        let now_local = Local::now();
        let past_utc = Utc::now() - ChronoDuration::hours(6);

        let mut ins = crate::core::insula::Insula::new(None);
        let build_state = ins.policy_features();
        let q_before = ins
            .score_actions()
            .into_iter()
            .find(|(a, _)| a == "build_studio")
            .unwrap()
            .1;

        // Autonomous Studio action writes a positive-valence engram linked to its action + state
        let action_ctx = SensoryContextInput {
            text: "Shipped overnight website edition subcore-art workbench chrome".to_string(),
            speaker_key: None,
            speaker_label: None,
            music_cue: None,
            location_vibe: Some("studio".to_string()),
            insula: None,
            valence: 0.72,
            arousal: 0.60,
        };
        AssociativeMemory::record_action_engram(
            &db,
            &action_ctx,
            "Studio build: overnight website edition on subcore-art workbench chrome",
            Some("build_studio".to_string()),
            Some(build_state.clone()),
            now_local,
            past_utc,
        )
        .unwrap();

        // Hours later, user pushes back with negative valence about that exact website chrome
        let critique_cue = SensoryContextInput {
            text: "your overnight website edition reverted back to sloppy workbench chrome".to_string(),
            speaker_key: Some("source:primary_user".to_string()),
            speaker_label: Some("Primary".to_string()),
            music_cue: None,
            location_vibe: Some("home active".to_string()),
            insula: None,
            valence: -0.82,
            arousal: 0.75,
        };
        let hits = AssociativeMemory::pattern_complete(&db, &critique_cue, 3, now_local, Utc::now());
        assert!(!hits.is_empty(), "expected semantic recall despite opposite valence");
        let recon = hits[0]
            .reconsolidated_action
            .as_ref()
            .expect("expected Hebbian reconsolidation payload for action-linked engram");
        assert_eq!(recon.0, "build_studio");
        assert!(
            recon.2 < 0.30,
            "reconsolidated valence should drop sharply from +0.72 toward -0.82, got {}",
            recon.2
        );

        // Verify persisted engram valence was rewritten in SQLite
        let stored = db.list_sensory_engrams(10).unwrap();
        assert!((stored[0].valence - recon.2).abs() < 1e-4);

        // Propagating reconsolidated outcome back into Insula lowers Q(build_studio | build_state)
        for _ in 0..4 {
            ins.observe_outcome_at_features(&recon.0, &recon.1, recon.2 - 0.5, false);
        }
        let q_after = ins
            .score_actions()
            .into_iter()
            .find(|(a, _)| a == "build_studio")
            .unwrap()
            .1;
        assert!(
            q_after < q_before,
            "delayed Hebbian reconsolidation must lower Q(build_studio): before={q_before:.3}, after={q_after:.3}"
        );

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn default_source_prototypes_are_domain_neutral() {
        let path = std::env::temp_dir().join(format!(
            "subcore_assoc_seed_{}.db",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let db = EpisodicDb::open(&path).unwrap();
        AssociativeMemory::seed_default_prototypes(&db);

        let editorial = db
            .get_associative_prototype("source:curated_editorial")
            .expect("expected curated_editorial default prototype");
        let lower = editorial.label.to_ascii_lowercase();
        assert!(!lower.contains("art"), "label={}", editorial.label);
        assert!(!lower.contains("music"), "label={}", editorial.label);

        let _ = std::fs::remove_file(path);
    }
}
