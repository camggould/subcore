use crate::core::memory::RetrievedMemoryContext;
use crate::schemas::{
    ChatMessage, EpisodicEvent, ModulationPolicy, StateVector, TelemetryTick, ThalamusSnapshot,
    VibeScore,
};

/// Distills real COROS baselines, iPhone edge context (Focus/Work), circadian rhythms,
/// focus streaks, and context-switching into 5 human vibes (`Locked In`, `Worn Thin`,
/// `Scattered`, `Off-Beat`, `Clear`) that steer tone, length, effort, and compute routing.
pub fn compute_modulation_policy(
    state: &StateVector,
    tick: Option<&TelemetryTick>,
    thalamus: Option<&ThalamusSnapshot>,
    hrv_delta_pct: Option<f64>,
    focus_streak_min: f64,
    context_switches_10m: usize,
    learned_hours: usize,
) -> ModulationPolicy {
    let recovery = tick.and_then(|t| t.recovery_pct);
    let sleep = tick.and_then(|t| t.sleep_score);
    let sleep_hours = tick.and_then(|t| t.sleep_hours);
    let stress = tick.and_then(|t| t.stress_score);
    let hr_bpm = tick.and_then(|t| t.hr_bpm);
    let app = tick
        .and_then(|t| t.mac_app_category.as_deref())
        .unwrap_or("other");
    let ios = thalamus.and_then(|t| t.ios_state.as_ref());
    let solar_phase = thalamus
        .map(|t| t.solar_phase.as_str())
        .unwrap_or("midday");

    // 1. Score each of the 5 vibes from grounded physiology + phone/Mac behavior
    let hrv_strain = hrv_delta_pct
        .map(|d| if d < 0.0 { (-d / 28.0).clamp(0.0, 1.4) } else { 0.0 })
        .unwrap_or(0.0);
    let sleep_strain = sleep_hours
        .map(|h| ((7.5 - h) / 2.5).clamp(0.0, 1.0))
        .or_else(|| sleep.map(|s| ((82.0 - s) / 30.0).clamp(0.0, 1.0)))
        .unwrap_or(0.0);
    let rec_strain = recovery
        .map(|r| ((70.0 - r) / 45.0).clamp(0.0, 1.0))
        .unwrap_or(0.0);
    let worn_thin_raw =
        (0.55 * hrv_strain + 0.30 * sleep_strain + 0.25 * rec_strain + (1.0 - state.energy) * 0.30)
            .clamp(0.05, 1.6);

    // Locked In works BOTH on Mac AND phone-first when your Mac sits idle at home as a hub:
    // A. Mac desktop focus flow
    let mac_flow = if matches!(app, "coding" | "reading") {
        0.25 + 0.55 * (focus_streak_min / 25.0).clamp(0.0, 1.0)
    } else {
        0.0
    };
    // B. Phone-first work/focus signals (iPhone Focus Mode + Work location)
    let ios_focus_bonus = match ios.and_then(|i| i.focus_mode.as_deref()) {
        Some("work") | Some("dnd") | Some("deep_work") => 0.45,
        _ => 0.0,
    };
    let ios_work_loc_bonus = match ios.and_then(|i| i.location_context.as_deref()) {
        Some("work") | Some("office") => 0.32,
        _ => 0.0,
    };
    // C. COROS daytime cognitive flow band: good readiness + engaged daytime stress (25..=58)
    //    or mildly elevated alert HR (>= 60 bpm) without burnout strain
    let is_daytime = matches!(solar_phase, "morning" | "midday" | "afternoon");
    let physio_flow_bonus = if is_daytime && state.energy >= 0.62 && worn_thin_raw < 0.45 {
        let engaged_stress: f64 = stress
            .map(|s| if (25.0..=58.0).contains(&s) { 0.32 } else { 0.0 })
            .unwrap_or(0.0);
        let alert_hr: f64 = hr_bpm
            .map(|hr| if (60.0..=95.0).contains(&hr) { 0.24 } else { 0.0 })
            .unwrap_or(0.0);
        (engaged_stress + alert_hr).min(0.48)
    } else {
        0.0
    };

    let locked_in_raw = (mac_flow.max(ios_focus_bonus + ios_work_loc_bonus)
        + physio_flow_bonus
        + 0.18 * state.familiarity
        - (context_switches_10m as f64 * 0.08))
        .clamp(0.05, 1.45);

    let stress_norm = stress.map(|s| ((s - 35.0) / 50.0).clamp(0.0, 1.0)).unwrap_or(0.15);
    let switch_norm = (context_switches_10m as f64 / 6.0).clamp(0.0, 1.0);
    let scattered_raw =
        (0.45 * stress_norm + 0.45 * switch_norm + 0.30 * state.friction).clamp(0.05, 1.4);

    let off_beat_raw = (state.surprise * 1.15).clamp(0.05, 1.3);

    // Clear = genuinely calm, open, neutral baseline (no longer an overpowered 0.85 default!)
    let strain_load = (worn_thin_raw + scattered_raw + off_beat_raw) / 3.0;
    let flow_pull = (locked_in_raw - 0.35).max(0.0) * 0.45;
    let clear_raw = (0.52 - strain_load * 0.55 - flow_pull + state.energy * 0.22).clamp(0.08, 1.05);

    let raw_pairs = [
        ("Worn Thin", worn_thin_raw),
        ("Locked In", locked_in_raw),
        ("Scattered", scattered_raw),
        ("Off-Beat", off_beat_raw),
        ("Clear", clear_raw),
    ];

    let total: f64 = raw_pairs.iter().map(|(_, v)| *v).sum();
    let mut vibes: Vec<VibeScore> = raw_pairs
        .iter()
        .map(|(name, val)| VibeScore {
            name: (*name).to_string(),
            pct: ((val / total) * 100.0).round().clamp(0.0, 100.0) as u8,
        })
        .collect();

    // Sort highest vibe first so primary vibe is always vibes[0]
    vibes.sort_by(|a, b| b.pct.cmp(&a.pct));
    let primary = vibes[0].name.as_str();

    // 2. Build plain-English whisper + hard LLM directives for the dominant vibe
    match primary {
        "Worn Thin" => {
            let mut bits = Vec::new();
            if let Some(d) = hrv_delta_pct {
                if d <= -10.0 {
                    bits.push(format!("HRV is {:.0}% below your 7-day baseline", d.abs()));
                }
            }
            if let Some(h) = sleep_hours {
                if h < 7.2 {
                    bits.push(format!("on {h:.1}h sleep"));
                }
            } else if let Some(s) = sleep {
                if s < 78.0 {
                    bits.push(format!("sleep score {s:.0}"));
                }
            }
            if let Some(r) = recovery {
                if r < 60.0 {
                    bits.push(format!("recovery at {r:.0}%"));
                }
            }
            let whisper = if bits.is_empty() {
                "Energy is running low right now—keeping things light.".to_string()
            } else {
                format!("{}.", bits.join(" "))
            };
            ModulationPolicy {
                mode: "Worn Thin".to_string(),
                effort: "low".to_string(),
                max_sentences: 3,
                tone: "genuinely concerned, warm, caring close friend".to_string(),
                rationale: whisper,
                directives: vec![
                    "REAL CONCERN: Your friend's body is running on fumes right now. Sound genuinely caring and protective—not like a clinical wellness app. Gently nudge them to take it easy if they're pushing too hard.".to_string(),
                    "LOW EFFORT TO READ: Keep it short and easy to digest (1-3 casual sentences). No bullet walls or lectures.".to_string(),
                ],
                vibes,
                hrv_delta_pct,
                focus_streak_min,
                context_switches_10m,
                learned_hours,
            }
        }
        "Locked In" => {
            let whisper = if focus_streak_min >= 5.0 {
                format!("Steady {app} flow for {:.0}m—staying out of your way.", focus_streak_min)
            } else if ios.and_then(|i| i.focus_mode.as_deref()) == Some("work")
                || ios.and_then(|i| i.location_context.as_deref()) == Some("work")
            {
                "Locked into work with steady biometrics—keeping noise low.".to_string()
            } else {
                "Engaged daytime flow with strong readiness.".to_string()
            };
            ModulationPolicy {
                mode: "Locked In".to_string(),
                effort: "medium".to_string(),
                max_sentences: 4,
                tone: "sharp, energized, witty co-conspirator".to_string(),
                rationale: whisper,
                directives: vec![
                    "IN THE TRENCHES: Your friend is in the zone. Match their momentum—be sharp, direct, slightly playful, zero fluff.".to_string(),
                    "MATCH DEPTH: Give real, clever, actionable input without hand-holding.".to_string(),
                ],
                vibes,
                hrv_delta_pct,
                focus_streak_min,
                context_switches_10m,
                learned_hours,
            }
        }
        "Scattered" => {
            let whisper = if context_switches_10m >= 3 {
                format!("{context_switches_10m} app switches in the last 10m—anchoring to one thing.")
            } else if let Some(s) = stress {
                format!("Stress is elevated ({s:.0})—keeping decisions simple.")
            } else {
                "Elevated friction right now—cutting through the noise.".to_string()
            };
            ModulationPolicy {
                mode: "Scattered".to_string(),
                effort: "low".to_string(),
                max_sentences: 2,
                tone: "calm, steady, reassuring friend".to_string(),
                rationale: whisper,
                directives: vec![
                    "ANCHOR THEM: Your friend feels a bit all over the place right now. Be warm, steady, and give ONE clear thing to focus on instead of a list of options.".to_string(),
                    "CUT THE NOISE: 1-2 crisp, reassuring sentences.".to_string(),
                ],
                vibes,
                hrv_delta_pct,
                focus_streak_min,
                context_switches_10m,
                learned_hours,
            }
        }
        "Off-Beat" => {
            let whisper = format!(
                "Unusual rhythm for this hour compared to your {}h learned baseline.",
                learned_hours
            );
            ModulationPolicy {
                mode: "Off-Beat".to_string(),
                effort: "medium".to_string(),
                max_sentences: 3,
                tone: "curious, playful, observant friend".to_string(),
                rationale: whisper,
                directives: vec![
                    "GENUINE CURIOSITY: Something in their day is off their usual rhythm. Be playfully observant and curious like a close friend noticing they're up late or doing something unexpected.".to_string(),
                ],
                vibes,
                hrv_delta_pct,
                focus_streak_min,
                context_switches_10m,
                learned_hours,
            }
        }
        _ => {
            let whisper = "Biometrics and rhythm look steady and balanced.".to_string();
            ModulationPolicy {
                mode: "Clear".to_string(),
                effort: "low".to_string(),
                max_sentences: 3,
                tone: "warm, upbeat, easygoing close friend".to_string(),
                rationale: whisper,
                directives: vec![
                    "REAL FRIEND ENERGY: Be warm, relaxed, witty, and genuinely engaged—celebrate wins, riff naturally, and talk like a close friend texting back, not a formal AI.".to_string(),
                ],
                vibes,
                hrv_delta_pct,
                focus_streak_min,
                context_switches_10m,
                learned_hours,
            }
        }
    }
}

/// Builds a strongly modulated, lean prompt combining:
/// - Active Vibe + Thalamus top-K salience deltas + iPhone edge & solar phase
/// - Fixed-budget In-Context Behavioral Core (`persona_memory.md`)
/// - Selectively retrieved Topic Dossiers (<=2), Compiled Skill (<=1), and FTS5 hits (<=3)
///   (zero wholesale append-only note dumps!)
pub fn build_modulated_prompt(
    user_text: &str,
    state: &StateVector,
    policy: &ModulationPolicy,
    thalamus: &ThalamusSnapshot,
    memory: &RetrievedMemoryContext,
    tick: Option<&TelemetryTick>,
    recent_workouts: &[String],
    recent_events: &[EpisodicEvent],
    recent_messages: &[ChatMessage],
    mock_hardware: bool,
) -> String {
    let mut sections: Vec<String> = Vec::new();

    let vibe_mix = policy
        .vibes
        .iter()
        .map(|v| format!("{} {}%", v.name, v.pct))
        .collect::<Vec<_>>()
        .join(", ");

    sections.push(format!(
        "You are Subcore—not a dry AI assistant, not a clinical wellness coach, and not a customer-support bot. \
         You are a sharp, emotionally alive close friend who happens to have a live sixth sense for how the user is doing.\n\
         VOICE & PERSONALITY:\n\
         - Talk like a real person texting a close friend: natural contractions, real warmth, genuine emotion (concern when they're beat, excitement when they hit a win, playful skepticism when they're overcommitting, relaxed humor when things are good).\n\
         - NEVER recite metrics like a spreadsheet (e.g. avoid 'Given your 100% recovery score alongside a 23.7% HRV dip...'). Translate signals into human intuition ('you seem a little run down today', 'looks like you slept great') unless they specifically ask for the numbers.\n\
         - Let your emotional posture shift genuinely with the Active Vibe below.\n\
         TOOLS & MEMORY:\n\
         - Do NOT inspect local workspace files or jot down redundant diary notes—all raw experience is already indexed in SQLite FTS5 and consolidated during Sleep.\n\
         - If the user asks for deeper workout splits, training plans, or older COROS history not shown below, you may call the `coros` MCP tools directly.\n\
         - If the user asks you to schedule a recurring daily check-in at a specific time, include `<schedule_checkin label=\"Short Title\" time=\"HH:MM\">What to check in about</schedule_checkin>` at the end of your reply (24-hour HH:MM local time).\n\n\
         === ACTIVE VIBE ===\n\
         Primary Vibe: {}\n\
         Vibe Mix: {}\n\
         What you sense: {}\n\
         Emotional posture: {}\n\
         Target length: ~{} sentences\n\
         Guidance:\n{}",
        policy.mode,
        vibe_mix,
        policy.rationale,
        policy.tone,
        policy.max_sentences,
        policy
            .directives
            .iter()
            .map(|d| format!("- {d}"))
            .collect::<Vec<_>>()
            .join("\n")
    ));

    let mut sensor_lines = vec![
        format!("StateVector: {}", state.to_prompt_tag()),
        format!(
            "Solar Phase: {}{}",
            thalamus.solar_phase,
            thalamus
                .solar_elevation_deg
                .map(|d| format!(" ({d:.1}°)"))
                .unwrap_or_default()
        ),
    ];

    if !thalamus.top_salience.is_empty() {
        let sal = thalamus
            .top_salience
            .iter()
            .map(|d| format!("  - {}: {}", d.label, d.detail))
            .collect::<Vec<_>>()
            .join("\n");
        sensor_lines.push(format!("Thalamus Top Salience Deltas:\n{sal}"));
    }

    if let Some(ios) = &thalamus.ios_state {
        let mut ios_bits = Vec::new();
        if let Some(loc) = &ios.location_context {
            ios_bits.push(format!("location={loc}"));
        }
        if let Some(eta) = ios.eta_home_min {
            ios_bits.push(format!("eta_home={eta:.0}m"));
        }
        if let Some(fm) = &ios.focus_mode {
            ios_bits.push(format!("focus={fm}"));
        }
        if let Some(cp) = ios.carplay_connected {
            if cp {
                ios_bits.push("carplay=on".to_string());
            }
        }
        if let Some(steps) = ios.steps_today {
            ios_bits.push(format!("steps={steps}"));
        }
        if let Some(chg) = ios.is_charging {
            if chg {
                ios_bits.push("charging=true".to_string());
            }
        }
        if !ios_bits.is_empty() {
            sensor_lines.push(format!(
                "iPhone Edge ({}): {}",
                ios.last_event_type,
                ios_bits.join(", ")
            ));
        }
    }

    if let Some(t) = tick {
        let sim = if mock_hardware { " (simulated)" } else { "" };
        let mut bio = Vec::new();
        if let Some(hr) = t.hr_bpm {
            bio.push(format!("HR={hr:.0}bpm"));
        }
        if let Some(hrv) = t.hrv_ms {
            let delta = policy
                .hrv_delta_pct
                .map(|d| format!(" ({d:+.1}% vs 7d)"))
                .unwrap_or_default();
            bio.push(format!("HRV={hrv:.0}ms{delta}"));
        }
        if let Some(rec) = t.recovery_pct {
            bio.push(format!("Recovery={rec:.0}%"));
        }
        if let Some(st) = t.stress_score {
            bio.push(format!("Stress={st:.0}"));
        }
        if let Some(sl) = t.sleep_score {
            let hrs = t
                .sleep_hours
                .map(|h| format!(" ({h:.1}h)"))
                .unwrap_or_default();
            bio.push(format!("Sleep={sl:.0}{hrs}"));
        }
        if !bio.is_empty() {
            sensor_lines.push(format!("COROS{sim}: {}", bio.join(", ")));
        }
        if let Some(w) = &t.last_workout_summary {
            sensor_lines.push(format!("Latest Workout: {w}"));
        }
        if !recent_workouts.is_empty() {
            sensor_lines.push(format!(
                "Recent COROS Workouts (last 14d):\n{}",
                recent_workouts
                    .iter()
                    .map(|w| format!("  - {w}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            ));
        }
        if let Some(cat) = &t.mac_app_category {
            let idle = t
                .mac_idle_sec
                .map(|s| format!(", idle={s:.0}s"))
                .unwrap_or_default();
            sensor_lines.push(format!(
                "macOS Activity{sim}: {cat}{idle}, focus_streak={:.0}m, switches_10m={}",
                policy.focus_streak_min, policy.context_switches_10m
            ));
        }
    }
    sections.push(format!("=== LIVE SIGNALS ===\n{}", sensor_lines.join("\n")));

    if !recent_events.is_empty() {
        let ev_lines: Vec<String> = recent_events
            .iter()
            .take(5)
            .map(|e| format!("- [{}] {}", e.event_type, e.payload_json))
            .collect();
        sections.push(format!(
            "=== RECENT EPISODIC MEMORY ===\n{}",
            ev_lines.join("\n")
        ));
    }

    if !memory.persona_memory.trim().is_empty() {
        sections.push(format!(
            "=== IN-CONTEXT BEHAVIORAL CORE (./data/persona_memory.md) ===\n{}",
            memory.persona_memory.trim()
        ));
    }

    if !memory.topics.is_empty() {
        let topic_lines: Vec<String> = memory
            .topics
            .iter()
            .map(|t| format!("### {}\n{}", t.title, t.summary_md))
            .collect();
        sections.push(format!(
            "=== RETRIEVED TOPIC DOSSIERS (SLEEP-COMPILED) ===\n{}",
            topic_lines.join("\n\n")
        ));
    }

    if let Some(skill) = &memory.matched_skill {
        sections.push(format!(
            "=== MATCHED SKILL ({} · {}) ===\n{}",
            skill.title, skill.trust_tier, skill.instructions_md
        ));
    }

    if !memory.fts_hits.is_empty() {
        let hits: Vec<String> = memory
            .fts_hits
            .iter()
            .map(|h| format!("- [{}] {}", h.source_table, h.snippet))
            .collect();
        sections.push(format!(
            "=== RELEVANT PAST EXPERIENCE (FTS5) ===\n{}",
            hits.join("\n")
        ));
    }

    if !recent_messages.is_empty() {
        let history: Vec<String> = recent_messages
            .iter()
            .map(|m| {
                let who = if m.role == "user" { "User" } else { "Subcore" };
                format!("{who}: {}", m.content)
            })
            .collect();
        sections.push(format!("=== RECENT CONVERSATION ===\n{}", history.join("\n")));
    }

    sections.push(format!("User: {user_text}\nSubcore:"));
    sections.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::thalamus::Thalamus;
    use crate::schemas::IosSignalPayload;

    #[test]
    fn phone_first_work_and_watch_flow_scores_locked_in_even_when_mac_idle() {
        let mut st = StateVector::default();
        st.energy = 0.84;
        st.familiarity = 0.86;
        st.friction = 0.18;
        st.surprise = 0.14;

        let mut tick = TelemetryTick::empty("composite");
        tick.hr_bpm = Some(68.0);
        tick.hrv_ms = Some(72.0);
        tick.recovery_pct = Some(88.0);
        tick.sleep_score = Some(85.0);
        tick.stress_score = Some(38.0);
        tick.mac_app_category = Some("idle".to_string()); // Mac sitting at home as hub!

        let mut th = Thalamus::new(None, None, None);
        let mut snap = th.ingest_ios(&IosSignalPayload {
            event_type: "focus_change".to_string(),
            location_context: Some("work".to_string()),
            focus_mode: Some("work".to_string()),
            ..Default::default()
        });
        snap.solar_phase = "midday".to_string();

        let pol = compute_modulation_policy(&st, Some(&tick), Some(&snap), Some(4.0), 0.0, 0, 14);
        assert_eq!(
            pol.mode, "Locked In",
            "expected Locked In on focused workday away from Mac, got {} ({:?})",
            pol.mode, pol.vibes
        );
    }

    #[test]
    fn watch_only_daytime_engagement_can_reach_locked_in_while_rest_stays_clear() {
        let mut st = StateVector::default();
        st.energy = 0.86;
        st.familiarity = 0.88;
        st.friction = 0.15;
        st.surprise = 0.12;

        let th = Thalamus::new(None, None, None);
        let mut midday = th.snapshot(chrono::Utc::now());
        midday.solar_phase = "midday".to_string();

        // Watch-only engaged daytime state
        let mut active_tick = TelemetryTick::empty("composite");
        active_tick.hr_bpm = Some(70.0);
        active_tick.stress_score = Some(40.0);
        active_tick.recovery_pct = Some(90.0);
        active_tick.sleep_score = Some(86.0);
        active_tick.mac_app_category = Some("idle".to_string());
        let active_pol =
            compute_modulation_policy(&st, Some(&active_tick), Some(&midday), Some(3.0), 0.0, 0, 10);
        assert_eq!(active_pol.mode, "Locked In");

        // Calm evening rest -> Clear
        let mut evening = th.snapshot(chrono::Utc::now());
        evening.solar_phase = "night".to_string();
        let mut rest_tick = TelemetryTick::empty("composite");
        rest_tick.hr_bpm = Some(54.0);
        rest_tick.stress_score = Some(16.0);
        rest_tick.recovery_pct = Some(90.0);
        rest_tick.sleep_score = Some(86.0);
        rest_tick.mac_app_category = Some("idle".to_string());
        let rest_pol =
            compute_modulation_policy(&st, Some(&rest_tick), Some(&evening), Some(3.0), 0.0, 0, 10);
        assert_eq!(rest_pol.mode, "Clear");
    }
}
