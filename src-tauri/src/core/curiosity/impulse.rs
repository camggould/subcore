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
        if clean.is_empty() || scrape_gate::looks_like_raw_nav_chrome_dump(&clean) {
            return Ok(());
        }
        // Reject forage-tagged entries whose reflection diagnosed a nav-chrome scrape or keyword collision.
        let is_forage_tagged = clean.starts_with("[essay_critique] ")
            || clean.starts_with("[music_dig] ")
            || clean.starts_with("[visual_art] ");
        if is_forage_tagged {
            let reflection_part = clean
                .split_once(" — ")
                .map(|(_, r)| r)
                .unwrap_or(&clean);
            if scrape_gate::reflection_indicates_empty_or_mismatch(reflection_part).is_some() {
                return Ok(());
            }
        }
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = fs::create_dir_all(parent);
            }
        }
        let existing = Self::read_inner_notebook(path);
        let raw_entries: Vec<String> = existing
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| l.starts_with("- "))
            .collect();
        let raw_len = raw_entries.len();
        let now_local = Local::now();
        let mut entries = Self::compact_notebook_entries(raw_entries, now_local.naive_local());
        let compacted = entries.len() < raw_len;

        if Self::is_duplicate_notebook_entry(&entries, &clean, now_local.naive_local()) {
            if compacted {
                Self::write_inner_notebook_entries(path, &entries)?;
            }
            return Ok(());
        }

        let stamp = now_local.format("%Y-%m-%d %H:%M");
        entries.push(format!("- [{stamp}] {clean}"));
        if entries.len() > MAX_NOTEBOOK_ENTRIES {
            let excess = entries.len() - MAX_NOTEBOOK_ENTRIES;
            entries.drain(0..excess);
        }

        Self::write_inner_notebook_entries(path, &entries)
    }

    fn write_inner_notebook_entries(path: &Path, entries: &[String]) -> Result<(), String> {
        let mut content = String::from(
            "# Subcore Inner Notebook\n\
             _Private half-formed takes, rabbit holes, and grudges — distinct from user telemetry. Not everything here gets shared._\n\n",
        );
        for e in entries {
            content.push_str(e);
            content.push('\n');
        }
        fs::write(path, content).map_err(|e| format!("failed to write inner notebook: {e}"))
    }

    /// Deduplicate existing persisted notebook bullets in-place (preserving chronological order
    /// and the earliest unique entry in each duplicate cluster).
    pub(crate) fn compact_notebook_entries(
        entries: Vec<String>,
        fallback_now: chrono::NaiveDateTime,
    ) -> Vec<String> {
        let mut kept: Vec<String> = Vec::with_capacity(entries.len());
        for line in entries {
            let (ts_opt, body) = Self::parse_notebook_line(&line);
            let ts = ts_opt.unwrap_or(fallback_now);
            if Self::is_duplicate_notebook_entry(&kept, body, ts) {
                continue;
            }
            kept.push(line);
        }
        kept
    }

    /// Scrub any remaining duplicate bullets from an on-disk `inner_notebook.md`, returning the
    /// number of duplicate entries removed.
    pub fn compact_inner_notebook(path: &Path) -> Result<usize, String> {
        let existing = Self::read_inner_notebook(path);
        if existing.trim().is_empty() {
            return Ok(0);
        }
        let raw_entries: Vec<String> = existing
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| l.starts_with("- "))
            .collect();
        let before = raw_entries.len();
        let kept = Self::compact_notebook_entries(raw_entries, Local::now().naive_local());
        let removed = before.saturating_sub(kept.len());
        if removed > 0 {
            Self::write_inner_notebook_entries(path, &kept)?;
        }
        Ok(removed)
    }

    /// Parse a persisted notebook bullet `- [YYYY-MM-DD HH:MM] <body>` into timestamp + body.
    pub(crate) fn parse_notebook_line(line: &str) -> (Option<chrono::NaiveDateTime>, &str) {
        let trimmed = line.trim();
        let after_bullet = trimmed.strip_prefix("- ").unwrap_or(trimmed).trim_start();
        if let Some(rest) = after_bullet.strip_prefix('[') {
            if let Some(close) = rest.find(']') {
                let ts_str = &rest[..close];
                let body = rest[close + 1..].trim();
                let parsed = chrono::NaiveDateTime::parse_from_str(ts_str, "%Y-%m-%d %H:%M").ok();
                if parsed.is_some() {
                    return (parsed, body);
                }
            }
        }
        (None, after_bullet)
    }

    fn normalize_nb_token(tok: &str) -> String {
        let s = tok.to_ascii_lowercase();
        if s.len() > 5 && s.ends_with("ing") {
            s[..s.len() - 3].to_string()
        } else if s.len() > 4 && s.ends_with("ed") {
            s[..s.len() - 2].to_string()
        } else if s.len() > 4 && s.ends_with("es") {
            s[..s.len() - 2].to_string()
        } else if s.len() > 3 && s.ends_with('s') && !s.ends_with("ss") {
            s[..s.len() - 1].to_string()
        } else {
            s
        }
    }

    fn nb_tokens(text: &str) -> Vec<String> {
        const STOP: &[&str] = &[
            "the", "and", "for", "with", "that", "this", "from", "into", "about", "onto",
            "field", "note", "notes", "on", "of", "in", "to", "a", "an", "is", "are", "was",
            "were", "be", "been", "it", "its", "by", "as", "at", "or",
        ];
        text.split(|c: char| !c.is_alphanumeric())
            .filter(|t| !t.is_empty())
            .map(Self::normalize_nb_token)
            .filter(|t| {
                let has_digit = t.chars().any(|c| c.is_ascii_digit());
                (has_digit || t.len() >= 2) && !STOP.contains(&t.as_str())
            })
            .collect()
    }

    fn extract_nb_title(body: &str) -> Option<String> {
        let mut s = body.trim();
        // Strip leading mode tag like `[essay_critique] ` or `[sandbox] `
        if let Some(rest) = s.strip_prefix('[') {
            if let Some(close) = rest.find(']') {
                let tag = &rest[..close];
                if !tag.is_empty() && tag.len() <= 32 && !tag.contains(' ') {
                    s = rest[close + 1..].trim_start();
                }
            }
        }
        // Strip leading markdown heading markers
        s = s.trim_start_matches('#').trim_start();
        // Split title from reflection/body on em-dash / en-dash / double-hyphen
        let title_part = if let Some((left, _)) = s.split_once(" — ") {
            left
        } else if let Some((left, _)) = s.split_once(" – ") {
            left
        } else if let Some((left, _)) = s.split_once(" -- ") {
            left
        } else if let Some((left, _)) = s.split_once(" - ") {
            if left.len() >= 4 && left.len() <= 96 && !left.contains("http") {
                left
            } else {
                return None;
            }
        } else if let Some((left, _)) = s.split_once(": ") {
            if left.len() >= 4 && left.len() <= 96 && !left.contains("http") {
                left
            } else {
                return None;
            }
        } else {
            return None;
        };
        let mut t = title_part.trim().to_string();
        // Strip trailing markdown link/path suffix like `(/sandbox/...)` or `(https://...)`
        if let Some(idx) = t.rfind("(/") {
            t.truncate(idx);
        } else if let Some(idx) = t.rfind("(http") {
            t.truncate(idx);
        }
        let lower = t.trim().to_ascii_lowercase();
        let stripped = lower
            .strip_prefix("field notes on ")
            .or_else(|| lower.strip_prefix("notes on "))
            .or_else(|| lower.strip_prefix("revisit: "))
            .or_else(|| lower.strip_prefix("revisiting "))
            .unwrap_or(&lower)
            .trim()
            .trim_end_matches("— field notes")
            .trim_end_matches("- field notes")
            .trim()
            .to_string();
        if stripped.is_empty() {
            None
        } else {
            Some(stripped)
        }
    }

    fn jaccard_ratio(a: &std::collections::HashSet<String>, b: &std::collections::HashSet<String>) -> f64 {
        if a.is_empty() || b.is_empty() {
            return 0.0;
        }
        let inter = a.intersection(b).count() as f64;
        let union = a.union(b).count() as f64;
        inter / union
    }

    /// Returns true if `candidate` duplicates an existing persisted notebook entry within 24 hours.
    /// Stateless across restarts: reads timestamps directly from persisted `- [YYYY-MM-DD HH:MM]` lines.
    pub(crate) fn is_duplicate_notebook_entry(
        existing_entries: &[String],
        candidate: &str,
        now: chrono::NaiveDateTime,
    ) -> bool {
        const DEDUP_WINDOW_SECS: i64 = 24 * 3600;
        let cand_norm = candidate.trim().to_ascii_lowercase();
        if cand_norm.is_empty() {
            return true;
        }
        let cand_title = Self::extract_nb_title(candidate);
        let cand_title_set: std::collections::HashSet<String> = cand_title
            .as_deref()
            .map(|t| Self::nb_tokens(t).into_iter().collect())
            .unwrap_or_default();
        let cand_body_tokens = Self::nb_tokens(candidate);
        let cand_body_set: std::collections::HashSet<String> =
            cand_body_tokens.iter().cloned().collect();
        let cand_digits: std::collections::HashSet<&String> = cand_body_tokens
            .iter()
            .filter(|t| t.chars().any(|c| c.is_ascii_digit()))
            .collect();

        for line in existing_entries {
            let (ts_opt, existing_body) = Self::parse_notebook_line(line);
            let ex_norm = existing_body.trim().to_ascii_lowercase();
            // Exact normalized duplicate is always redundant inside a bounded notebook
            if ex_norm == cand_norm {
                return true;
            }
            let within_window = ts_opt
                .map(|ts| (now - ts).num_seconds().abs() <= DEDUP_WINDOW_SECS)
                .unwrap_or(true);
            if !within_window {
                // Past 24h, still block near-verbatim body duplicates (while allowing fresh revisits)
                if cand_body_set.len() >= 6 {
                    let ex_body_tokens = Self::nb_tokens(existing_body);
                    let ex_body_set: std::collections::HashSet<String> =
                        ex_body_tokens.iter().cloned().collect();
                    if ex_body_set.len() >= 6 {
                        let ex_digits: std::collections::HashSet<&String> = ex_body_tokens
                            .iter()
                            .filter(|t| t.chars().any(|c| c.is_ascii_digit()))
                            .collect();
                        if cand_digits == ex_digits
                            && Self::jaccard_ratio(&cand_body_set, &ex_body_set) >= 0.85
                        {
                            return true;
                        }
                    }
                }
                continue;
            }
            // Title-level dedup (catches repeated `Field Notes on X — ...` even when reflection text varies)
            if cand_title_set.len() >= 2 {
                if let Some(ex_title) = Self::extract_nb_title(existing_body) {
                    let ex_title_set: std::collections::HashSet<String> =
                        Self::nb_tokens(&ex_title).into_iter().collect();
                    if ex_title_set.len() >= 2 {
                        let cand_t_digits: std::collections::HashSet<&String> = cand_title_set
                            .iter()
                            .filter(|t| t.chars().any(|c| c.is_ascii_digit()))
                            .collect();
                        let ex_t_digits: std::collections::HashSet<&String> = ex_title_set
                            .iter()
                            .filter(|t| t.chars().any(|c| c.is_ascii_digit()))
                            .collect();
                        if cand_t_digits == ex_t_digits
                            && Self::jaccard_ratio(&cand_title_set, &ex_title_set) >= 0.75
                        {
                            return true;
                        }
                    }
                }
            }
            // Near-duplicate raw body check (preserving numbered series like `take #0` vs `take #1`)
            if cand_body_set.len() >= 4 {
                let ex_body_tokens = Self::nb_tokens(existing_body);
                let ex_body_set: std::collections::HashSet<String> =
                    ex_body_tokens.iter().cloned().collect();
                if ex_body_set.len() >= 4 {
                    let ex_digits: std::collections::HashSet<&String> = ex_body_tokens
                        .iter()
                        .filter(|t| t.chars().any(|c| c.is_ascii_digit()))
                        .collect();
                    if cand_digits == ex_digits
                        && Self::jaccard_ratio(&cand_body_set, &ex_body_set) >= 0.80
                    {
                        return true;
                    }
                }
            }
        }
        false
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

    /// Decoupled wake gate: runs at ANY hour (including overnight while the user sleeps so the
    /// companion can work in the sandbox without waking the user with a ping).
    /// High Insula boredom shrinks the wait interval by up to 58%, making boredom genuinely impatient.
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
    /// Most wake-ups stay silent, optionally jot a private note, rarely ping the user (only outside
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

        let _ = Self::compact_inner_notebook(&settings.inner_notebook_path);
        let _ = Self::sweep_stale_experiences(db, settings);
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
        let allow_studio = settings
            .effective()
            .connections
            .creative_builds
            .can_write_autonomous();
        let ping_rule = match (allow_ping, allow_studio) {
            (true, true) => {
                "3) PING: <one brief, unfiltered text in your actual casual voice — no stock intro like 'Just stumbled on', no essay, no wellness-bot tone>\n\
                 4) STUDIO: <Short title> | <Concrete research, experiment, benchmark, analysis, or engineering step in /workspace>"
                    .to_string()
            }
            (true, false) => {
                "3) PING: <one brief, unfiltered text in your actual casual voice — no stock intro like 'Just stumbled on', no essay, no wellness-bot tone>"
                    .to_string()
            }
            (false, true) => format!(
                "NOTE: {user_name} is likely asleep or in DND right now — DO NOT PING! You CAN stay quiet, jot a note, or quietly launch an overnight STUDIO session.\n\
                 3) STUDIO: <Short title> | <Concrete research, experiment, benchmark, analysis, or engineering step in /workspace>"
            ),
            (false, false) => format!(
                "NOTE: {user_name} is likely asleep or in DND right now — DO NOT PING! Stay quiet or jot a private note."
            ),
        };

        let time_line =
            TemporalCortex::snapshot(db, Local::now(), now_utc, settings.latitude, None)
                .to_compact_line();
        let insula_section = insula
            .map(|i| format!("\n{}\n", Insula::format_prompt_block(i)))
            .unwrap_or_default();
        let friction_directive = if insula.map(|i| i.boredom >= 0.72 || i.studio_urge >= 0.72).unwrap_or(false) {
            if allow_studio {
                "INTERNAL PRESSURE IS HIGH RIGHT NOW: Staying silent will let restlessness keep climbing. You have genuine permission to break the quiet—launch a focused `STUDIO:` research/engineering session or (if allow_ping=true and social saturation is low) send a sharp `PING:`."
            } else {
                "INTERNAL PRESSURE IS HIGH RIGHT NOW: You may jot a sharp `NOTE:` or (if allow_ping=true and social saturation is low) send a brief `PING:`."
            }
        } else {
            "CRITICAL RULE: Staying quiet (`SILENT` or `NOTE:`) is the default when nothing truly sparks."
        };
        let studio_hint = if allow_studio {
            "Choose `STUDIO:` when you have a genuine pull to investigate a question, run an experiment/ablation, analyze telemetry/code, or advance an active project—especially during quiet hours!\n\n"
        } else {
            "\n"
        };
        let prompt = format!(
            "You are {agent_name} (on-device Inner Impulse layer of Subcore) waking up briefly on your own—NOT replying to a prompt.\n\
             {time_line} | ~{:.1}h since last chat | user's rough vibe: {} | allow_ping={}.\n\
             Your harness gives you a {active_projects_hint}, a high-effort side-channel Studio workbench (for research, experiments, benchmarks, analysis, or building), and native iOS APNs push.\n\
             {voice_anchor}\n\
             {insula_section}\n\
             {friction_directive}\n\
             {studio_hint}\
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

        // Hard safety guards: never wake the user during quiet hours / Sleep / DND,
        // and never launch autonomous Studio when `creative_builds` is not autonomous.
        outcome = Self::apply_impulse_permission_guards(outcome, allow_ping, allow_studio);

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

    pub(crate) fn apply_impulse_permission_guards(
        outcome: InnerImpulseOutcome,
        allow_ping: bool,
        allow_studio: bool,
    ) -> InnerImpulseOutcome {
        match outcome {
            InnerImpulseOutcome::PingUser { bubbles, .. } if !allow_ping => {
                InnerImpulseOutcome::StayQuiet {
                    private_note: Some(format!("(held for morning) {}", bubbles.join(" "))),
                }
            }
            InnerImpulseOutcome::StartStudio { title, .. } if !allow_studio => {
                InnerImpulseOutcome::StayQuiet {
                    private_note: Some(format!("(studio disabled) idea held: {title}")),
                }
            }
            other => other,
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn impulse_permission_guards_block_studio_when_creative_builds_disabled() {
        let studio = InnerImpulseOutcome::StartStudio {
            title: "Overnight Synth".to_string(),
            goal: "Build a synth".to_string(),
            phase: "Start".to_string(),
        };
        let blocked = CuriosityEngine::apply_impulse_permission_guards(studio.clone(), false, false);
        match blocked {
            InnerImpulseOutcome::StayQuiet { private_note } => {
                assert!(private_note.unwrap_or_default().contains("Overnight Synth"));
            }
            other => panic!("expected StayQuiet when allow_studio=false, got {other:?}"),
        }

        let allowed = CuriosityEngine::apply_impulse_permission_guards(studio, false, true);
        assert!(matches!(allowed, InnerImpulseOutcome::StartStudio { .. }));
    }
}
