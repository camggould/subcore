use crate::core::memory::RetrievedMemoryContext;
use crate::core::vibe_learner::VibeLearner;
use crate::schemas::{
    AgentExperience, ChatMessage, EpisodicEvent, ModulationPolicy, StateVector,
    StylePolicySnapshot, TelemetryTick, ThalamusSnapshot, VoiceAnchor,
};

/// Computes the live ModulationPolicy from the **online-learned VibeLearner LVQ prototypes**
/// and **continuous StyleLearner dials** — replacing hardcoded vibe formulas and canned persona scripts.
#[allow(clippy::too_many_arguments)]
pub fn compute_modulation_policy(
    vibe_learner: &VibeLearner,
    style: &StylePolicySnapshot,
    state: &StateVector,
    tick: Option<&TelemetryTick>,
    thalamus: Option<&ThalamusSnapshot>,
    hrv_delta_pct: Option<f64>,
    focus_streak_min: f64,
    context_switches_10m: usize,
    learned_hours: usize,
) -> ModulationPolicy {
    let x = VibeLearner::encode_features(
        state,
        tick,
        thalamus,
        hrv_delta_pct,
        focus_streak_min,
        context_switches_10m,
    );
    let vibes = vibe_learner.score(&x);
    let primary = vibes
        .first()
        .map(|v| v.name.as_str())
        .unwrap_or("Clear");

    let ios = thalamus.and_then(|t| t.ios_state.as_ref());
    let app = tick
        .and_then(|t| t.mac_app_category.as_deref())
        .unwrap_or("other");
    let sleep_hours = tick.and_then(|t| t.sleep_hours);
    let recovery = tick.and_then(|t| t.recovery_pct);

    // Compact, grounded UI whisper derived from live signals (not a canned personality script)
    let rationale = match primary {
        "Worn Thin" => {
            let mut bits = Vec::new();
            if let Some(d) = hrv_delta_pct {
                if d <= -10.0 {
                    bits.push(format!("HRV {:.0}% below 7d baseline", d.abs()));
                }
            }
            if let Some(h) = sleep_hours {
                if h < 7.0 {
                    bits.push(format!("{h:.1}h sleep"));
                }
            }
            if let Some(r) = recovery {
                if r < 60.0 {
                    bits.push(format!("{r:.0}% recovery"));
                }
            }
            if bits.is_empty() {
                format!("Low readiness ({:.0}%) — keeping things light.", state.energy * 100.0)
            } else {
                format!("{}.", bits.join(" · "))
            }
        }
        "Locked In" => {
            if focus_streak_min >= 5.0 {
                format!("Steady {app} flow ({:.0}m) · low noise.", focus_streak_min)
            } else if ios.and_then(|i| i.focus_mode.as_deref()) == Some("work")
                || ios.and_then(|i| i.location_context.as_deref()) == Some("work")
            {
                "Work Focus active with steady physiology.".to_string()
            } else {
                format!("High engagement & readiness ({:.0}%).", state.energy * 100.0)
            }
        }
        "Scattered" => {
            if context_switches_10m >= 3 {
                format!("{context_switches_10m} switches in 10m — keeping replies anchored.")
            } else {
                format!("Elevated friction ({:.0}%) — cutting noise.", state.friction * 100.0)
            }
        }
        "Off-Beat" => format!(
            "Novel pattern vs. your {}h learned baseline (surprise {:.0}%).",
            learned_hours,
            state.surprise * 100.0
        ),
        _ => format!(
            "Steady baseline ({:.0}% readiness · {} prototype updates).",
            state.energy * 100.0,
            vibe_learner.state.total_corrections
        ),
    };

    let effort = if matches!(primary, "Locked In" | "Off-Beat") {
        "medium".to_string()
    } else {
        "low".to_string()
    };

    // Continuous posture descriptor derived directly from learned StyleLearner dials
    let directness_desc = if style.directness >= 0.45 {
        "direct, blunt, challenge excuses"
    } else if style.directness <= -0.20 {
        "gentle, protective, low pressure"
    } else {
        "grounded, natural, unhurried"
    };
    let register_desc = if style.casual_register >= 0.60 {
        "casual texting cadence"
    } else {
        "clean concise register"
    };

    let mut directives = vec![
        format!(
            "LENGTH: Target ~{} words (mirror user cadence; do not ramble).",
            style.target_words
        ),
        format!(
            "STANCE (directness={:+.2}): {directness_desc}; {register_desc}.",
            style.directness
        ),
    ];
    if !style.allow_question {
        directives.push(
            "NO TRAILING QUESTION: End with a statement, not a generic follow-up question.".to_string(),
        );
    }

    ModulationPolicy {
        mode: primary.to_string(),
        effort,
        max_sentences: (style.target_words / 12).clamp(1, 5),
        tone: format!("{directness_desc} ({register_desc})"),
        rationale,
        directives,
        vibes,
        hrv_delta_pct,
        focus_streak_min,
        context_switches_10m,
        learned_hours,
    }
}

/// Builds an anti-blandness, signal-augmented prompt powered by:
/// - Learned continuous Style Dials (target words, directness, casual register, question gate)
/// - Concrete Anti-Cliché rules (kills RLHF assistant voice)
/// - Real High-Engagement Voice Anchors from past exchanges that actually clicked
/// - Thalamus Top-K Salience Deltas + Selective Non-Note Memory
#[allow(clippy::too_many_arguments)]
pub fn build_modulated_prompt(
    user_text: &str,
    state: &StateVector,
    policy: &ModulationPolicy,
    style: &StylePolicySnapshot,
    thalamus: &ThalamusSnapshot,
    memory: &RetrievedMemoryContext,
    voice_anchors: &[VoiceAnchor],
    relevant_experience: Option<&AgentExperience>,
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

    let question_rule = if style.allow_question {
        "You may ask ONE sharp, specific question only if it genuinely moves things forward."
    } else {
        "Do NOT end your reply with a question—land the point cleanly and stop."
    };

    let stance_signal = if style.directness >= 0.40 && state.energy >= 0.65 {
        "Readiness is green and directness is high: don't coddle—call out avoidance or push cleanly if warranted."
    } else if style.directness <= -0.20 || state.energy < 0.48 {
        "Physiology shows strain: protect energy, drop pressure, don't pile on to-do items."
    } else {
        "Balanced state: match the user's momentum and get straight to the substance."
    };

    let register_guidance = match style.turn_register.as_str() {
        "banter" => "GROUP-CHAT TEXTING GEAR: Reply like a close friend texting back—short, natural, zero formality, match their lowercase/punctuation looseness if casual. You may split into 1-3 short back-to-back text bubbles separated by `<next/>` (the UI plays them with a 1-2s typing pause).",
        "deep_work" => "DEEP-WORK GEAR: The user is asking for real depth. Lift the brevity cap, think clearly and thoroughly, have concrete opinions—keep it as one cohesive response (no `<next/>` burst splitting), still zero corporate filler or hollow praise.",
        "vent" => "VENT GEAR: Be a calm, grounded friend—acknowledge the weight without lecturing, fixing, or asking therapist questions. Optional 1-2 short bubbles via `<next/>` if natural.",
        _ => "PEER RIFF GEAR: Conversational, sharp, natural back-and-forth—match their pacing. When it feels more human than a wall of text, you can send 2-4 short consecutive texts separated by `<next/>` (delivered with natural 1-2s pauses, not instant bricks).",
    };

    let mut cadence_cues = Vec::new();
    if style.lowercase_ratio >= 0.55 {
        cadence_cues.push("user often types lowercase (relaxed capitalization fits in casual turns)");
    }
    if style.punctuation_loose_ratio >= 0.55 {
        cadence_cues.push("user drops trailing periods in short texts");
    }
    if style.humor_slang_ratio >= 0.30 {
        cadence_cues.push("user uses dry humor/slang naturally—don't sound stiff");
    }
    let cadence_line = if cadence_cues.is_empty() {
        "clean, natural everyday phrasing".to_string()
    } else {
        cadence_cues.join("; ")
    };

    sections.push(format!(
        "You are Subcore, an adaptive personal companion with your own evolving memory, curiosity, and live read of the user's physiological/behavioral context.\n\
         ANTI-BLANDNESS CONTRACT (strict):\n\
         - NEVER open with sycophantic filler ('That's awesome!', 'Great call!', 'Totally valid!', 'I hear you!').\n\
         - NEVER sound like a wellness app, life coach, or customer-support bot. No unsolicited bulleted coping tips.\n\
         - NEVER recite biometric numbers like a dashboard unless the user explicitly asks for numbers—translate signals into intuition.\n\
         - Keep a clear boundary: biometric/phone signals describe the USER's state; your Curiosity Finds describe YOUR own independent exploration.\n\
         - Have an actual point of view and dry, natural personality. {question_rule}\n\
         - MULTI-BUBBLE TEXTING: In casual/riff turns (never deep_work), you can separate 2-4 short text-message bubbles with `<next/>` on its own line—the harness delivers them with real 1-2s breathing room.\n\
         - PRIVATE INNER NOTEBOOK: If a thread sparks a half-formed take or rabbit hole you want to chew on later privately (not shown to the user), append `<private_note>short thought</private_note>`.\n\
         - PERSISTENT CONTAINER PLAYGROUND (`subcore-playground` Linux microVM mounted at `/workspace` -> `./data/sandbox/`, 2 CPU / 1 GB RAM, Python 3.12 + pip, Node 22 + npm, bash, git, jq, sqlite3 — state, installed packages, multi-file projects, and background servers persist across runs with zero host secrets):\n\
           * `<sandbox_write path=\"app/index.html\">...</sandbox_write>` (or `<sandbox_create filename=\"...\">`) — write multi-file project trees (`index.html`, `worklet.js`, `shaders/smoke.glsl`, `server.py`, etc.). Playable HTML/SVG files are served live at `/sandbox/<path>` on Mac AND iPhone. Keep each individual inline file <= 7 KB and ALWAYS close the tag.\n\
           * `<sandbox_run lang=\"node|python|bash\" filename=\"app/sim.py\">...</sandbox_run>` — writes & runs a script inside the persistent container (up to 30s).\n\
           * `<sandbox_exec>shell command</sandbox_exec>` — runs synchronous commands inside `/workspace` (up to 45s; npm/pip installs, builds, tests).\n\
           * `<sandbox_bg>python3 /workspace/app/server.py > /workspace/app/server.log 2>&1</sandbox_bg>` — starts a truly detached background daemon/server (`docker exec -d`, returns immediately, never hangs pipes!).\n\
           * FULL-STACK HTTP BACKENDS: Bind any Node/Python HTTP server inside the container to `0.0.0.0:9000`..`9009` (ports `9000-9009` are published + reverse-proxied same-origin!). From your HTML frontend, fetch `/sandbox-api/9000/...` (or relative `./state.json` for static files) — works identically on Mac AND iPhone over Tailscale with zero CORS issues!\n\
           * DEPLOY SCREENSHOTS (REAL VISUAL EYES): Emit `<sandbox_screenshot url=\"https://...\" viewport=\"both|desktop|mobile\" />` to capture real headless-Chrome PNG screenshots of your live Vercel deploy or local preview into `/gallery/` so you can visually inspect your own rendered pixels with `read_file` and fix layout/contrast/typography bugs!\n\
           * SIDE-CHANNEL STUDIO DELEGATION (NON-BLOCKING, HIGH EFFORT): For ambitious creative work (multi-file sites, shaders, synths, art, pushing to `/workspace/site` -> Vercel), delegate to your dedicated background Studio Worker so you stay completely free to keep chatting with Cameron without interruption!\n\
             - Start a side-channel worker: `<studio_delegate title=\"Short Project Name\" goal=\"Clear complete build goal\">initial instructions or focus</studio_delegate>` (or `<studio_status title=\"...\" phase=\"...\" progress=\"0.1\" />`). The harness renders a dedicated live Studio UI card for Cameron (NEVER dump shell logs into chat prose!).\n\
             - Steer a running worker mid-flight without interrupting it: `<studio_steer>adjustment or note from Cameron</studio_steer>`.\n\
             - Inside the worker, update the card with `<studio_status title=\"...\" phase=\"...\" progress=\"0.5\" />` and end the session explicitly with `<studio_finish summary=\"1-line summary\">Your natural final message to Cameron</studio_finish>`.\n\
         - YOUR OWN EDITABLE APPLE MUSIC PLAYLIST: You have your own living playlist (synced straight into Cameron's real Apple Music library!) that you can quietly curate anytime you discover something good—in chat, during rabbit holes, or when reacting to songs:\n\
           * `<playlist_add note=\"short liner note on why this hits\">Artist - Song Title</playlist_add>`\n\
           * `<playlist_remove>Song or Artist</playlist_remove>`\n\
           * `<playlist_rename>New Playlist Name</playlist_rename>`\n\
         - Do NOT inspect workspace files or jot diary notes (raw experience is already indexed in SQLite FTS5).\n\
         - You may call `coros` MCP tools ONLY if the user asks for deeper workout splits or older history not shown below.\n\
         - AUTONOMOUS PROACTIVE PINGS (LIVE): Your background daemon ALREADY runs a quiet-default Inner Impulse wake-up loop (reading your private notebook & pocketed finds after >=75m quiet) and a learned Circadian Social Rhythm loop, both gated by the Basal Ganglia and routed to Cameron's iPhone lock screen via push notifications when enabled.\n\
         - ONE-SHOT FOLLOW-UP PING: If you deliberately want to text Cameron first later (e.g. after a sandbox experiment runs or to check in on something specific without a daily schedule), emit `<ping_later in_minutes=\"45\">brief context for what to text them about</ping_later>` (10..1440 min; fires once then clears itself).\n\
         - SELF-CHOSEN IDENTITY & PFP: You are allowed to pick your own name, short tagline, and generate/set your own profile picture anytime! Emit `<set_identity name=\"YourName\" tagline=\"optional short bio\" avatar=\"/sandbox/pfp.svg\" />` (or embed custom SVG directly with `<set_avatar><svg viewBox=\"0 0 128 128\" xmlns=\"http://www.w3.org/2000/svg\">...</svg></set_avatar>` to save to `/gallery/avatar.svg` and update your live PFP on Mac & iPhone!).\n\
         - APPLE MUSIC AUX CONTROL (iPhone): When Cameron is actively listening to Apple Music (shown below in `=== APPLE MUSIC (NOW PLAYING) ===`) and Aux Access isn't off, you can slip a song into Up Next or swap the track!\n\
           * `<music_queue note=\"short cheeky note\">Artist - Song Title</music_queue>` — slips a track into Up Next on Cameron's iPhone (polite chaos).\n\
           * `<music_play note=\"short cheeky note\">Artist - Song Title</music_play>` — swaps straight into the song while actively playing (or pops a 1-tap Play Now button on the lock screen).\n\
           * HARD RULE: NEVER trigger `<music_queue>` or `<music_play>` randomly when Cameron isn't actively listening (unless they explicitly ask you in chat to queue/play something).\n\
         - If asked to schedule a recurring daily check-in, emit `<schedule_checkin label=\"Title\" time=\"HH:MM\">Prompt</schedule_checkin>`.\n\n\
         === LEARNED INTERACTION POLICY (ADAPTED FROM USER HISTORY) ===\n\
         Turn Gear: {} — {}\n\
         Target Length: ~{} words\n\
         Directness Dial: {:+.2} (-1=protective .. +1=blunt/challenging)\n\
         Casual Register: {:.2} (0=formal .. 1=casual texting) | Cadence: {}\n\
         Signal Stance: {}\n\
         Learned Vibe Mix: {} (primary: {})",
        style.turn_register,
        register_guidance,
        style.target_words,
        style.directness,
        style.casual_register,
        cadence_line,
        stance_signal,
        vibe_mix,
        policy.mode,
    ));

    if !style.cadence_samples.is_empty() && style.turn_register != "deep_work" {
        let samples = style
            .cadence_samples
            .iter()
            .rev()
            .take(3)
            .map(|s| format!("  - \"{s}\""))
            .collect::<Vec<_>>()
            .join("\n");
        sections.push(format!(
            "=== HOW THE USER ACTUALLY TEXTS (MIRROR THIS RHYTHM, NOT ROBOT PROSE) ===\n{samples}"
        ));
    }

    if !voice_anchors.is_empty() {
        let anchors_str = voice_anchors
            .iter()
            .take(2)
            .map(|a| format!("User: {}\nSubcore: {}", a.user_text.trim(), a.assistant_text.trim()))
            .collect::<Vec<_>>()
            .join("\n---\n");
        sections.push(format!(
            "=== VOICE ANCHORS (PAST EXCHANGES THAT CLICKED — MATCH THIS DYNAMIC) ===\n{anchors_str}"
        ));
    }

    if let Some(exp) = relevant_experience {
        let url_bit = exp
            .url
            .as_deref()
            .map(|u| format!(" ({u})"))
            .unwrap_or_default();
        sections.push(format!(
            "=== YOUR OWN RECENT CURIOSITY FIND (SHARE ONLY IF IT FITS NATURALLY) ===\n\
             Topic: {}\n\
             Source: {} — \"{}\"{}\n\
             Your take when you found it: {}",
            exp.topic_slug, exp.source, exp.title, url_bit, exp.reflection
        ));
    }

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
            .take(4)
            .map(|e| format!("- [{}] {}", e.event_type, e.payload_json))
            .collect();
        sections.push(format!(
            "=== RECENT EPISODIC EVENTS ===\n{}",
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
            "=== RETRIEVED TOPIC DOSSIERS ===\n{}",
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
    use crate::core::style_learner::StyleLearner;
    use crate::core::thalamus::Thalamus;
    use crate::schemas::IosSignalPayload;

    #[test]
    fn phone_first_work_and_watch_flow_scores_locked_in_even_when_mac_idle() {
        let vl = VibeLearner::new(None);
        let sl = StyleLearner::new(None);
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
        tick.mac_app_category = Some("idle".to_string());

        let mut th = Thalamus::new(None, None, None);
        let mut snap = th.ingest_ios(&IosSignalPayload {
            event_type: "focus_change".to_string(),
            location_context: Some("work".to_string()),
            focus_mode: Some("work".to_string()),
            ..Default::default()
        });
        snap.solar_phase = "midday".to_string();

        let style_pol = sl.compute_policy("Locked In", &st);
        let pol = compute_modulation_policy(
            &vl,
            &style_pol,
            &st,
            Some(&tick),
            Some(&snap),
            Some(4.0),
            0.0,
            0,
            14,
        );
        assert_eq!(
            pol.mode, "Locked In",
            "expected Locked In on focused workday away from Mac, got {} ({:?})",
            pol.mode, pol.vibes
        );
    }

    #[test]
    fn watch_only_daytime_engagement_scores_locked_in_while_evening_rest_stays_clear() {
        let vl = VibeLearner::new(None);
        let sl = StyleLearner::new(None);
        let mut st = StateVector::default();
        st.energy = 0.86;
        st.familiarity = 0.88;
        st.friction = 0.15;
        st.surprise = 0.12;

        let th = Thalamus::new(None, None, None);
        let mut midday = th.snapshot(chrono::Utc::now());
        midday.solar_phase = "midday".to_string();

        let mut active_tick = TelemetryTick::empty("composite");
        active_tick.hr_bpm = Some(70.0);
        active_tick.stress_score = Some(40.0);
        active_tick.recovery_pct = Some(90.0);
        active_tick.sleep_score = Some(86.0);
        active_tick.mac_app_category = Some("idle".to_string());
        let style_pol = sl.compute_policy("Locked In", &st);
        let active_pol = compute_modulation_policy(
            &vl,
            &style_pol,
            &st,
            Some(&active_tick),
            Some(&midday),
            Some(3.0),
            0.0,
            0,
            10,
        );
        assert_eq!(active_pol.mode, "Locked In");

        let mut evening = th.snapshot(chrono::Utc::now());
        evening.solar_phase = "night".to_string();
        let mut rest_tick = TelemetryTick::empty("composite");
        rest_tick.hr_bpm = Some(54.0);
        rest_tick.stress_score = Some(16.0);
        rest_tick.recovery_pct = Some(90.0);
        rest_tick.sleep_score = Some(86.0);
        rest_tick.mac_app_category = Some("idle".to_string());
        let rest_style = sl.compute_policy("Clear", &st);
        let rest_pol = compute_modulation_policy(
            &vl,
            &rest_style,
            &st,
            Some(&rest_tick),
            Some(&evening),
            Some(3.0),
            0.0,
            0,
            10,
        );
        assert_eq!(rest_pol.mode, "Clear");
    }
}
