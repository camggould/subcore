mod patterns;

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};

use crate::core::atelier::{Atelier, CraftLesson};
use crate::db::EpisodicDb;

pub const AUTO_DISTILL_ORIGIN: &str = "auto_distill";
pub const MAX_LESSONS_PER_RUN: usize = 2;
pub const MAX_AUTO_DISTILLED_LESSONS: usize = 8;
pub const MAX_TOTAL_CRAFT_LESSONS: usize = 24;

const MAX_LESSON_CHARS: usize = 240;
const JACCARD_DEDUP_THRESHOLD: f64 = 0.65;

/// Concrete per-step execution telemetry captured during a Studio run for post-run distillation.
#[derive(Debug, Clone, Default)]
pub struct StudioStepObservation {
    pub step: usize,
    pub execution_log: String,
    pub step_error: Option<String>,
    pub timed_out: bool,
}

/// Summary of a completed or failed Studio run passed to the post-run distillation hook.
#[derive(Debug, Clone)]
pub struct StudioRunDistillInput<'a> {
    pub title: &'a str,
    pub arc_slug: Option<&'a str>,
    pub completed_cleanly: bool,
    pub checkpointed_cleanly: bool,
    pub halted_by_user: bool,
    pub fatigue_aborted: bool,
    pub final_error: Option<&'a str>,
    pub steps: &'a [StudioStepObservation],
}

/// Candidate failure lesson extracted deterministically from Studio step logs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DistilledCandidate {
    /// Stable canonical key used for exact deduplication and reinforcement.
    pub pattern_key: String,
    /// Relative priority (higher wins when capped to `MAX_LESSONS_PER_RUN`).
    pub priority: u8,
    /// Concise actionable guidance for future Studio runs.
    pub summary: String,
    /// True for durable environment/repo/guardrail constraints worth recording on a single hit;
    /// false for ordinary edit-compile-test errors recorded only when repeated or unresolved.
    pub durable: bool,
}

/// Returns true if a sandbox execution log (or single action block) contains a command/tool failure.
pub fn execution_log_has_failure(log: &str) -> bool {
    if log.is_empty() {
        return false;
    }
    if log.contains("EXEC BLOCKED")
        || log.contains("BG DAEMON BLOCKED")
        || log.contains("EXEC FAILED")
        || log.contains("RUN FAILED")
        || log.contains("WRITE FAILED")
        || log.contains("WRITE ERROR")
        || log.contains("BG DAEMON FAILED")
        || log.contains("SCREENSHOT FAILED")
        || log.contains("timed_out=true")
        || log.contains("FAILED (")
    {
        return true;
    }
    has_nonzero_exit_code(log)
}

fn has_nonzero_exit_code(text: &str) -> bool {
    let mut rest = text;
    while let Some(idx) = rest.find("exit Some(") {
        let after = &rest[idx + "exit Some(".len()..];
        if let Some(end) = after.find(')') {
            if let Ok(code) = after[..end].trim().parse::<i32>() {
                if code != 0 {
                    return true;
                }
            }
            rest = &after[end + 1..];
        } else {
            break;
        }
    }
    false
}

/// Deterministically extract up to `MAX_LESSONS_PER_RUN` concrete, deduplicated failure lessons
/// from a Studio run's step telemetry. Pure Rust, zero LLM calls.
pub fn extract_failure_lessons(input: &StudioRunDistillInput<'_>) -> Vec<DistilledCandidate> {
    let mut by_key: HashMap<String, (DistilledCandidate, usize)> = HashMap::new();

    for obs in input.steps {
        let mut step_keys: HashSet<String> = HashSet::new();

        for block in obs.execution_log.split("\n---\n") {
            let trimmed = block.trim();
            if trimmed.is_empty() || !execution_log_has_failure(trimmed) {
                continue;
            }
            for cand in patterns::extract_candidates_from_block(trimmed) {
                register_candidate(&mut by_key, &mut step_keys, cand);
            }
        }

        if let Some(ref err) = obs.step_error {
            if let Some(cand) = patterns::extract_candidate_from_step_error(err, obs.timed_out) {
                register_candidate(&mut by_key, &mut step_keys, cand);
            }
        }
    }

    if let Some(err) = input.final_error {
        let mut final_keys = HashSet::new();
        let is_timeout = patterns::looks_like_timeout(err);
        if let Some(cand) = patterns::extract_candidate_from_step_error(err, is_timeout) {
            register_candidate(&mut by_key, &mut final_keys, cand);
        }
    }

    let unresolved_run = (!input.completed_cleanly
        && !input.checkpointed_cleanly
        && !input.halted_by_user)
        || input.fatigue_aborted;
    let mut ranked: Vec<(DistilledCandidate, usize)> = by_key
        .into_values()
        .filter(|(cand, hits)| cand.durable || *hits >= 2 || unresolved_run)
        .collect();

    ranked.sort_by(|(a, a_hits), (b, b_hits)| {
        b.priority
            .cmp(&a.priority)
            .then_with(|| b_hits.cmp(a_hits))
            .then_with(|| a.pattern_key.cmp(&b.pattern_key))
    });

    ranked
        .into_iter()
        .take(MAX_LESSONS_PER_RUN)
        .map(|(mut c, _)| {
            c.summary = sanitize_lesson_text(&c.summary);
            c
        })
        .filter(|c| c.summary.len() >= 12)
        .collect()
}

/// Extract concrete failure lessons from a Studio run and persist them into `AtelierState`
/// with exact pattern-key deduplication, semantic Jaccard deduplication against manual/legacy
/// lessons, and two-tier caps. Returns the newly recorded or reinforced lessons.
pub fn distill_and_record_run_lessons(
    db: &EpisodicDb,
    input: &StudioRunDistillInput<'_>,
    now: DateTime<Utc>,
) -> Vec<CraftLesson> {
    let candidates = extract_failure_lessons(input);
    if candidates.is_empty() {
        return Vec::new();
    }

    let mut state = Atelier::load(db);
    let source_arc = input
        .arc_slug
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let t = input.title.trim();
            if t.is_empty() { None } else { Some(t) }
        })
        .map(|s| s.chars().take(80).collect::<String>());

    let mut recorded = Vec::new();

    for cand in candidates {
        let cand_tokens = lesson_tokens(&cand.summary);

        // 1. Exact pattern_key match -> reinforce in place and bump to most-recent.
        if let Some(idx) = state
            .craft_lessons
            .iter()
            .position(|l| l.pattern_key.as_deref() == Some(cand.pattern_key.as_str()))
        {
            let mut existing = state.craft_lessons.remove(idx);
            existing.occurrences = existing.occurrences.max(1).saturating_add(1);
            existing.created_at = now;
            if existing.origin.as_deref() == Some(AUTO_DISTILL_ORIGIN) {
                existing.summary = cand.summary;
            }
            if source_arc.is_some() {
                existing.source_arc = source_arc.clone();
            }
            recorded.push(existing.clone());
            state.craft_lessons.push(existing);
            continue;
        }

        // 2. Semantic Jaccard overlap against lessons without a distinct pattern_key
        //    (e.g., manual `<craft_note>` or legacy entries) so we never duplicate human wisdom
        //    while keeping distinct failure keys separate.
        if let Some(idx) = state.craft_lessons.iter().position(|l| {
            l.pattern_key.is_none()
                && jaccard(&lesson_tokens(&l.summary), &cand_tokens) > JACCARD_DEDUP_THRESHOLD
        }) {
            if state.craft_lessons[idx].origin.as_deref() == Some(AUTO_DISTILL_ORIGIN) {
                let mut existing = state.craft_lessons.remove(idx);
                existing.occurrences = existing.occurrences.max(1).saturating_add(1);
                existing.created_at = now;
                existing.pattern_key = Some(cand.pattern_key);
                recorded.push(existing.clone());
                state.craft_lessons.push(existing);
            }
            continue;
        }

        // 3. Insert fresh distilled lesson.
        let lesson = CraftLesson {
            summary: cand.summary,
            source_arc: source_arc.clone(),
            created_at: now,
            origin: Some(AUTO_DISTILL_ORIGIN.to_string()),
            pattern_key: Some(cand.pattern_key),
            occurrences: 1,
        };
        recorded.push(lesson.clone());
        state.craft_lessons.push(lesson);
    }

    enforce_lesson_caps(&mut state.craft_lessons);
    Atelier::save(db, &state);
    recorded
}

/// Enforce separate auto-distilled and global caps so automated failure notes never evict
/// hand-authored `<craft_note>` insights.
pub fn enforce_lesson_caps(lessons: &mut Vec<CraftLesson>) {
    while lessons
        .iter()
        .filter(|l| l.origin.as_deref() == Some(AUTO_DISTILL_ORIGIN))
        .count()
        > MAX_AUTO_DISTILLED_LESSONS
    {
        if let Some(pos) = lessons
            .iter()
            .position(|l| l.origin.as_deref() == Some(AUTO_DISTILL_ORIGIN))
        {
            lessons.remove(pos);
        } else {
            break;
        }
    }

    while lessons.len() > MAX_TOTAL_CRAFT_LESSONS {
        if let Some(pos) = lessons
            .iter()
            .position(|l| l.origin.as_deref() == Some(AUTO_DISTILL_ORIGIN))
        {
            lessons.remove(pos);
        } else {
            lessons.remove(0);
        }
    }
}

/// Select lessons for Studio prompt injection (newest-first input) while capping auto-distilled
/// slots when manual `<craft_note>` lessons are present, then backfilling unused slots.
pub fn select_lessons_for_prompt<'a>(
    lessons_newest_first: &'a [CraftLesson],
    max_total: usize,
    max_auto: usize,
) -> Vec<&'a CraftLesson> {
    let mut picked: Vec<&'a CraftLesson> = Vec::with_capacity(max_total);
    let mut auto_picked = 0usize;
    let mut deferred_auto: Vec<&'a CraftLesson> = Vec::new();

    for lesson in lessons_newest_first {
        if picked.len() >= max_total {
            break;
        }
        let is_auto = lesson.origin.as_deref() == Some(AUTO_DISTILL_ORIGIN);
        if is_auto {
            if auto_picked < max_auto {
                picked.push(lesson);
                auto_picked += 1;
            } else {
                deferred_auto.push(lesson);
            }
        } else {
            picked.push(lesson);
        }
    }

    for extra in deferred_auto {
        if picked.len() >= max_total {
            break;
        }
        picked.push(extra);
    }

    picked
}

/// Format a craft lesson cleanly for prompt injection, surfacing recurrence count on repeated traps.
pub fn format_lesson_for_prompt(lesson: &CraftLesson) -> String {
    if lesson.origin.as_deref() == Some(AUTO_DISTILL_ORIGIN) && lesson.occurrences >= 2 {
        format!("{} (seen {}x)", lesson.summary, lesson.occurrences)
    } else {
        lesson.summary.clone()
    }
}

fn register_candidate(
    by_key: &mut HashMap<String, (DistilledCandidate, usize)>,
    step_keys: &mut HashSet<String>,
    cand: DistilledCandidate,
) {
    let first_in_step = step_keys.insert(cand.pattern_key.clone());
    by_key
        .entry(cand.pattern_key.clone())
        .and_modify(|(existing, hits)| {
            if first_in_step {
                *hits = hits.saturating_add(1);
            }
            if cand.priority > existing.priority {
                *existing = cand.clone();
            }
        })
        .or_insert((cand, 1));
}

/// Strip ANSI sequences, redact local user home directory prefixes, collapse whitespace,
/// and bound length cleanly so distilled lessons never leak host paths or noisy formatting.
pub fn sanitize_lesson_text(raw: &str) -> String {
    let no_ansi = strip_ansi(raw);
    let redacted = redact_home_paths(&no_ansi);
    let collapsed = redacted.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() > MAX_LESSON_CHARS {
        format!(
            "{}…",
            collapsed.chars().take(MAX_LESSON_CHARS - 1).collect::<String>()
        )
    } else {
        collapsed
    }
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' && chars.peek() == Some(&'[') {
            let _ = chars.next();
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn redact_home_paths(s: &str) -> String {
    let mut current = s.to_string();
    for prefix in ["/Users/", "/home/"] {
        let mut rebuilt = String::with_capacity(current.len());
        let mut rest = current.as_str();
        while let Some(idx) = rest.find(prefix) {
            rebuilt.push_str(&rest[..idx]);
            let after_prefix = &rest[idx + prefix.len()..];
            let seg_len = after_prefix
                .find(|c: char| c == '/' || c.is_whitespace() || c == '\'' || c == '"' || c == '`')
                .unwrap_or(after_prefix.len());
            if seg_len > 0 && after_prefix[seg_len..].starts_with('/') {
                rebuilt.push_str("~/");
                rest = &after_prefix[seg_len + 1..];
            } else {
                rebuilt.push_str(prefix);
                rest = after_prefix;
            }
        }
        rebuilt.push_str(rest);
        current = rebuilt;
    }
    current
}

fn lesson_tokens(text: &str) -> HashSet<String> {
    const STOP: &[&str] = &[
        "the", "and", "for", "with", "that", "this", "from", "into", "your", "have", "use",
        "run", "not", "instead", "before", "after", "when", "avoid", "keep",
    ];
    text.to_ascii_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() >= 3 && !STOP.contains(t))
        .map(str::to_string)
        .collect()
}

fn jaccard(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let inter = a.intersection(b).count() as f64;
    let union = a.union(b).count() as f64;
    if union <= 0.0 { 0.0 } else { inter / union }
}

#[cfg(test)]
mod tests;
