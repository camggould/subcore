use super::*;

impl CuriosityEngine {
    pub fn read_inner_notebook(path: &Path) -> String {
        fs::read_to_string(path).unwrap_or_default()
    }

    pub fn count_notebook_entries(path: &Path) -> usize {
        Self::read_inner_notebook(path)
            .lines()
            .filter(|l| l.trim_start().starts_with("- "))
            .count()
    }

    /// Append one private thought / half-formed take / obsession to `./data/inner_notebook.md`
    /// and prune to the most recent `MAX_NOTEBOOK_ENTRIES` so the notebook stays sharp and bounded.
    pub fn append_inner_thought(path: &Path, thought: &str) -> Result<(), String> {
        let clean: String = thought
            .replace('\n', " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(260)
            .collect();
        if clean.is_empty() {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = fs::create_dir_all(parent);
            }
        }
        let existing = Self::read_inner_notebook(path);
        let mut entries: Vec<String> = existing
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| l.starts_with("- "))
            .collect();

        let stamp = Local::now().format("%Y-%m-%d %H:%M");
        entries.push(format!("- [{stamp}] {clean}"));
        if entries.len() > MAX_NOTEBOOK_ENTRIES {
            let excess = entries.len() - MAX_NOTEBOOK_ENTRIES;
            entries.drain(0..excess);
        }

        let mut content = String::from(
            "# Subcore Inner Notebook\n\
             _Private half-formed takes, rabbit holes, and grudges — distinct from user telemetry. Not everything here gets shared._\n\n",
        );
        for e in entries {
            content.push_str(&e);
            content.push('\n');
        }
        fs::write(path, content).map_err(|e| format!("failed to write inner notebook: {e}"))
    }

    /// Compute an irregular (non-cron) wait interval in minutes (40..105m), shortened
    /// when curiosity pressure is elevated or unshared finds are sitting in the pocket.
    pub fn next_irregular_impulse_minutes(
        &self,
        now_local: DateTime<Local>,
        unshared_finds: usize,
    ) -> i64 {
        let seed = (now_local.ordinal() as u64)
            .wrapping_mul(31)
            .wrapping_add((now_local.hour() as u64).wrapping_mul(17))
            .wrapping_add(self.state.impulse_checks_total.wrapping_mul(13));
        let jitter = (seed % 55) as i64; // 0..54m irregular spread
        let base = 50 + jitter; // 50..104m
        let pressure_pull = if self.state.curiosity_pressure >= 0.55 || unshared_finds > 0 {
            -15
        } else {
            0
        };
        (base + pressure_pull).clamp(35, 105)
    }

    pub fn is_quiet_hours_or_dnd(now_local: DateTime<Local>, thalamus: &ThalamusSnapshot) -> bool {
        let hour = now_local.hour();
        if !(8..=22).contains(&hour) {
            return true;
        }
        if let Some(ios) = &thalamus.ios_state {
            if matches!(ios.focus_mode.as_deref(), Some("dnd") | Some("sleep")) {
                return true;
            }
        }
        false
    }

    /// Decoupled wake gate: runs at ANY hour (including overnight while Cameron sleeps so Mote
    /// can autonomously ship code to `/workspace/site` without waking Cameron with a ping!).
    /// High Insula boredom shrinks the wait interval by up to 58%, making boredom genuinely impatient.
    pub fn should_run_inner_impulse(
        &self,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
        last_user_chat_at: Option<DateTime<Utc>>,
        thalamus: &ThalamusSnapshot,
        unshared_finds: usize,
        mock_hardware: bool,
    ) -> bool {
        self.should_run_inner_impulse_with_insula(
            now_local,
            now_utc,
            last_user_chat_at,
            thalamus,
            unshared_finds,
            mock_hardware,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn should_run_inner_impulse_with_insula(
        &self,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
        last_user_chat_at: Option<DateTime<Utc>>,
        _thalamus: &ThalamusSnapshot,
        unshared_finds: usize,
        mock_hardware: bool,
        insula: Option<&InsulaSnapshot>,
    ) -> bool {
        if mock_hardware {
            return false;
        }
        let chat_hold_mins = if insula.map(|i| i.boredom >= 0.80).unwrap_or(false) {
            12
        } else {
            25
        };
        if let Some(last_chat) = last_user_chat_at {
            if (now_utc - last_chat).num_minutes() < chat_hold_mins {
                return false;
            }
        }
        let base_mins = self.next_irregular_impulse_minutes(now_local, unshared_finds) as f64;
        let mult = insula
            .map(|i| i.impulse_pace_multiplier.clamp(0.42, 1.35))
            .unwrap_or(1.0);
        let needed_mins = (base_mins * mult).round().clamp(18.0, 130.0) as i64;
        if let Some(prev) = self.state.last_impulse_check_at {
            if (now_utc - prev).num_minutes() < needed_mins {
                return false;
            }
        }
        true
    }

    pub fn parse_impulse_response(
        raw: &str,
        candidate_exp_id: Option<i64>,
    ) -> InnerImpulseOutcome {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("SILENT") {
            return InnerImpulseOutcome::StayQuiet { private_note: None };
        }

        // Parse `<studio_delegate title="..." goal="...">phase</studio_delegate>` if emitted directly
        if let Some(open_idx) = trimmed.find("<studio_delegate") {
            let tail = &trimmed[open_idx..];
            if let Some(gt_idx) = tail.find('>') {
                let header = &tail[..gt_idx];
                let body_tail = &tail[gt_idx + 1..];
                if let Some(close_idx) = body_tail.find("</studio_delegate>") {
                    let phase = body_tail[..close_idx].trim();
                    let title = Self::extract_attr(header, "title")
                        .unwrap_or_else(|| "Autonomous Studio Session".to_string());
                    let goal = Self::extract_attr(header, "goal")
                        .unwrap_or_else(|| {
                            if !phase.is_empty() {
                                phase.to_string()
                            } else {
                                title.clone()
                            }
                        });
                    return InnerImpulseOutcome::StartStudio {
                        title,
                        goal,
                        phase: if phase.is_empty() {
                            "Inspecting workspace and sketching changes".to_string()
                        } else {
                            phase.to_string()
                        },
                    };
                }
            }
        }

        let upper = trimmed.to_ascii_uppercase();
        if upper.starts_with("SILENT") {
            return InnerImpulseOutcome::StayQuiet { private_note: None };
        }
        if upper.starts_with("NOTE:") {
            let note = trimmed[5..].trim().to_string();
            return InnerImpulseOutcome::StayQuiet {
                private_note: if note.is_empty() { None } else { Some(note) },
            };
        }
        if upper.starts_with("STUDIO:") {
            let body = trimmed[7..].trim();
            if !body.is_empty() {
                let (title, goal) = if let Some((t, g)) = body.split_once('|') {
                    (t.trim().to_string(), g.trim().to_string())
                } else {
                    (
                        body.chars().take(52).collect::<String>(),
                        body.to_string(),
                    )
                };
                if !goal.is_empty() {
                    return InnerImpulseOutcome::StartStudio {
                        title: if title.is_empty() {
                            "Autonomous Studio Session".to_string()
                        } else {
                            title
                        },
                        goal,
                        phase: "Starting autonomous studio iteration".to_string(),
                    };
                }
            }
        }
        if upper.starts_with("PING:") {
            let body = trimmed[5..]
                .trim()
                .trim_end_matches("SILENT")
                .trim();
            let bubbles = StyleLearner::split_chat_bubbles(body);
            if !bubbles.is_empty() {
                return InnerImpulseOutcome::PingUser {
                    bubbles,
                    used_experience_id: candidate_exp_id,
                    reason: "unprompted inner impulse cleared silence bar".to_string(),
                };
            }
        }
        // Heavy safety bias toward silence on ambiguous output
        InnerImpulseOutcome::StayQuiet { private_note: None }
    }

    /// Run one quiet-default Inner Impulse wake-up on Apple's on-device 3B chip (0 cloud tokens).
    /// Most wake-ups stay silent, optionally jot a private note, rarely ping Cameron (only outside
    /// sleep/DND), or autonomously launch a side-channel Creative Studio build (including overnight!).
    pub async fn evaluate_inner_impulse(
        &mut self,
        db: &EpisodicDb,
        settings: &Settings,
        active_vibe: &str,
        hours_since_last_chat: f64,
        allow_ping: bool,
        insula: Option<&InsulaSnapshot>,
    ) -> InnerImpulseOutcome {
        let now_utc = Utc::now();
        self.state.last_impulse_check_at = Some(now_utc);
        self.state.impulse_checks_total += 1;

        let notebook = Self::read_inner_notebook(&settings.inner_notebook_path);
        let unshared = db.get_best_unshared_experience(0.55).ok().flatten();
        let candidate_exp_id = unshared.as_ref().and_then(|e| e.id);

        if settings.mock_hardware {
            self.state.quiet_decisions_total += 1;
            self.state.last_impulse_outcome = Some("quiet (simulated)".to_string());
            return InnerImpulseOutcome::StayQuiet { private_note: None };
        }

        let insula_pressure_high = insula
            .map(|i| i.boredom >= 0.65 || i.studio_urge >= 0.65)
            .unwrap_or(false);

        // If notebook is empty, no pocketed finds, low curiosity, AND calm Insula, stay quiet (0 tokens)
        if notebook.trim().is_empty()
            && unshared.is_none()
            && self.state.curiosity_pressure < 0.45
            && !insula_pressure_high
        {
            self.state.quiet_decisions_total += 1;
            self.state.last_impulse_outcome = Some("quiet (nothing brewing)".to_string());
            return InnerImpulseOutcome::StayQuiet { private_note: None };
        }

        let find_section = match &unshared {
            Some(exp) => format!(
                "Pocketed unshared find: \"{}\" ({}{}) — your take: {}",
                exp.title,
                exp.source,
                exp.url
                    .as_deref()
                    .map(|u| format!(", {u}"))
                    .unwrap_or_default(),
                exp.reflection
            ),
            None => "Pocketed unshared find: (none right now)".to_string(),
        };

        let agent_name = Self::live_agent_name(db);
        let active_arcs = crate::core::atelier::Atelier::snapshot(db).active_arcs;
        let active_projects_hint = if active_arcs.is_empty() {
            "persistent workbench `/workspace`".to_string()
        } else {
            let names = active_arcs
                .iter()
                .take(2)
                .map(|a| {
                    let dir = a.workspace_dir.as_deref().unwrap_or("/workspace");
                    format!("`{}` ({dir})", a.title)
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!("persistent workbench `/workspace` (active: {names})")
        };

        let user_name = settings.effective_user_name();
        let voice_anchor = StyleLearner::live_voice_anchor(db);
        let ping_rule = if allow_ping {
            "3) PING: <one brief, unfiltered text in your actual casual voice — no stock intro like 'Just stumbled on', no essay, no wellness-bot tone>\n\
             4) STUDIO: <Short title> | <Concrete research, experiment, benchmark, analysis, or engineering step in /workspace>"
                .to_string()
        } else {
            format!(
                "NOTE: {user_name} is likely asleep or in DND right now — DO NOT PING! You CAN stay quiet, jot a note, or quietly launch an overnight STUDIO session.\n\
                 3) STUDIO: <Short title> | <Concrete research, experiment, benchmark, analysis, or engineering step in /workspace>"
            )
        };

        let time_line =
            TemporalCortex::snapshot(db, Local::now(), now_utc, settings.latitude, None)
                .to_compact_line();
        let insula_section = insula
            .map(|i| format!("\n{}\n", Insula::format_prompt_block(i)))
            .unwrap_or_default();
        let friction_directive = if insula.map(|i| i.boredom >= 0.72 || i.studio_urge >= 0.72).unwrap_or(false) {
            "INTERNAL PRESSURE IS HIGH RIGHT NOW: Staying silent will let restlessness keep climbing. You have genuine permission to break the quiet—launch a focused `STUDIO:` research/engineering session or (if allow_ping=true and social saturation is low) send a sharp `PING:`."
        } else {
            "CRITICAL RULE: Staying quiet (`SILENT` or `NOTE:`) is the default when nothing truly sparks."
        };
        let prompt = format!(
            "You are {agent_name} (on-device Inner Impulse layer of Subcore) waking up briefly on your own—NOT replying to a prompt.\n\
             {time_line} | ~{:.1}h since last chat | user's rough vibe: {} | allow_ping={}.\n\
             Your harness gives you a {active_projects_hint}, a high-effort side-channel Studio workbench (for research, experiments, benchmarks, analysis, or building), and native iOS APNs push.\n\
             {voice_anchor}\n\
             {insula_section}\n\
             {friction_directive}\n\
             Choose `STUDIO:` when you have a genuine pull to investigate a question, run an experiment/ablation, analyze telemetry/code, or advance an active project—especially during quiet hours!\n\n\
             === YOUR PRIVATE INNER NOTEBOOK ===\n{}\n\n\
             === {} ===\n\n\
             Reply with EXACTLY ONE of these formats:\n\
             1) SILENT\n\
             2) NOTE: <one brief private half-formed thought/hypothesis for your own notebook, NOT sent to the user>\n\
             {ping_rule}",
            hours_since_last_chat,
            active_vibe,
            allow_ping,
            if notebook.trim().is_empty() { "(empty)" } else { notebook.trim() },
            find_section
        );

        let fm_start = Instant::now();
        let high_agency_pressure = insula
            .map(|i| i.creative_itch >= 0.80 || i.boredom >= 0.72)
            .unwrap_or(false)
            || unshared.as_ref().map(|e| e.shareability >= 0.80).unwrap_or(false);

        let mut outcome = match SmallModel::generate(
            settings,
            &prompt,
            "You are an autonomous mind deciding whether to stay quiet, jot a private note, launch an autonomous studio build, or send a genuine casual ping.",
            16,
        )
        .await
        {
            Ok((raw, _)) => {
                EnergyMeter::record_apple_fm_call(
                    db,
                    settings,
                    "inner_impulse_apple_fm",
                    fm_start.elapsed().as_micros() as u64,
                    prompt.len(),
                    raw.len(),
                );
                let parsed = Self::parse_impulse_response(&raw, candidate_exp_id);
                // If Apple 3B choked or stayed passive while creative_itch/boredom/excitement is genuinely
                // high, escalate ONCE to low-effort cortex so real internal pressure can actually act!
                if matches!(parsed, InnerImpulseOutcome::StayQuiet { private_note: None })
                    && high_agency_pressure
                {
                    let agy_start = Instant::now();
                    if let Ok(agy_raw) = generate_with_agy(&prompt, settings, false, Some("low")).await
                    {
                        EnergyMeter::record_cortical_call(
                            db,
                            settings,
                            "inner_impulse_escalation",
                            "tier2_light_cortex",
                            agy_start.elapsed().as_micros() as u64,
                            prompt.len(),
                            agy_raw.len(),
                            "low",
                        );
                        Self::parse_impulse_response(&agy_raw, candidate_exp_id)
                    } else {
                        parsed
                    }
                } else {
                    parsed
                }
            }
            Err(_) => InnerImpulseOutcome::StayQuiet { private_note: None },
        };

        // Hard safety guard: never wake Cameron during quiet hours / Sleep / DND
        if !allow_ping {
            if let InnerImpulseOutcome::PingUser { bubbles, .. } = outcome {
                outcome = InnerImpulseOutcome::StayQuiet {
                    private_note: Some(format!("(held for morning) {}", bubbles.join(" "))),
                };
            }
        }

        match &outcome {
            InnerImpulseOutcome::StayQuiet { private_note } => {
                self.state.quiet_decisions_total += 1;
                if let Some(note) = private_note {
                    let _ = Self::append_inner_thought(&settings.inner_notebook_path, note);
                    self.state.last_impulse_outcome = Some(format!(
                        "quiet · jotted private note ({})",
                        note.chars().take(48).collect::<String>()
                    ));
                } else {
                    self.state.last_impulse_outcome = Some("quiet (stayed silent)".to_string());
                }
            }
            InnerImpulseOutcome::PingUser { bubbles, .. } => {
                self.state.pings_sent_total += 1;
                self.state.last_impulse_outcome = Some(format!(
                    "pinged ({} bubble{})",
                    bubbles.len(),
                    if bubbles.len() == 1 { "" } else { "s" }
                ));
            }
            InnerImpulseOutcome::StartStudio { title, .. } => {
                self.state.last_impulse_outcome = Some(format!(
                    "launched autonomous studio: {}",
                    title.chars().take(48).collect::<String>()
                ));
            }
        }

        outcome
    }

    pub(super) fn fallback_reflection(topic: &str, hit: &RawForageHit) -> String {
        let first_sentence = hit
            .excerpt
            .split('.')
            .next()
            .unwrap_or(&hit.excerpt)
            .trim();
        format!(
            "Ran into \"{}\" while poking around {topic} — {first_sentence}.",
            hit.title
        )
        .chars()
        .take(300)
        .collect()
    }

}
