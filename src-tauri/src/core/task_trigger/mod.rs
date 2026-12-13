//! Claim-to-Trigger Enforcement for Cortex Replies.
//!
//! Prevents "vaporware" turns where an agent claims in 1-on-1 chat or Backchannel
//! that it is starting, auditing, refactoring, or spinning up background work
//! without actually emitting `<studio_delegate>` or executing a real tool.
//!
//! Pure-Rust, deterministic, 0-token, and system-agnostic: inspects the turn's
//! execution evidence alongside the reply prose and synthesizes a grounded
//! Studio trigger only when an unbacked task-start commitment is detected.

/// Execution evidence collected during a single chat or Backchannel turn.
#[derive(Debug, Clone, Default)]
pub struct TurnExecutionEvidence {
    /// Whether a Studio loop was already active before this turn started.
    pub active_studio_running: bool,
    /// Whether the reply emitted `<studio_delegate>`, `<studio_start>`, `<studio_status>`, or `<continue_work>`.
    pub has_studio_spawn_tag: bool,
    /// Whether the reply emitted `<studio_finish>`.
    pub has_studio_finish_tag: bool,
    /// Whether the reply emitted `<studio_steer>`.
    pub has_studio_steer_tag: bool,
    /// Whether any sandbox XML tag (`<sandbox_write>`, `<sandbox_exec>`, etc.) executed.
    pub had_sandbox_actions: bool,
    /// Whether any myelinated `<run_skill>` executed.
    pub ran_skills: bool,
    /// Whether `<rebuild_app>` or `<deploy_ios>` was dispatched.
    pub dispatched_deploy_or_rebuild: bool,
    /// Whether the underlying CLI cortex invoked any native tool during this turn.
    pub cortex_ran_tools: bool,
    /// Whether a deferred/agency trigger (`<follow_pull>`, `<ping_later>`, `<schedule_checkin>`, `<intend>`, `<bluesky_scroll>`) fired.
    pub had_deferred_trigger: bool,
}

/// Concrete Studio task parameters synthesized from an unbacked task-start claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SynthesizedStudioTrigger {
    pub title: String,
    pub goal: String,
    pub phase: String,
    pub matched_cues: Vec<&'static str>,
}

impl SynthesizedStudioTrigger {
    pub fn audit_json(&self, channel: &str, spawned: bool) -> String {
        serde_json::json!({
            "channel": channel,
            "title": self.title,
            "goal": self.goal,
            "cues": self.matched_cues,
            "spawned": spawned,
        })
        .to_string()
    }
}

/// Find the byte offset of a live XML opening tag `open_prefix` (e.g. `"<studio_delegate"`),
/// skipping occurrences quoted inside fenced code blocks (`` ``` ``) or inline backticks (`` ` ``).
/// Ensures a valid tag-name boundary immediately follows `open_prefix` unless it already ends with `>`.
pub fn find_live_xml_tag(s: &str, open_prefix: &str) -> Option<usize> {
    if open_prefix.is_empty() || s.len() < open_prefix.len() {
        return None;
    }
    let bytes = s.as_bytes();
    let prefix_ends_gt = open_prefix.ends_with('>');
    let mut i = 0usize;
    let mut in_fence = false;
    let mut in_inline_code = false;

    while i < bytes.len() {
        if bytes[i..].starts_with(b"```") {
            in_fence = !in_fence;
            i += 3;
            continue;
        }
        if !in_fence && bytes[i] == b'`' {
            in_inline_code = !in_inline_code;
            i += 1;
            continue;
        }
        if !in_fence && !in_inline_code && s.is_char_boundary(i) && s[i..].starts_with(open_prefix)
        {
            let after = i + open_prefix.len();
            let boundary_ok = prefix_ends_gt
                || after >= bytes.len()
                || matches!(bytes[after] as char, ' ' | '\t' | '\n' | '\r' | '>' | '/');
            if boundary_ok {
                return Some(i);
            }
        }
        let ch_len = s[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        i += ch_len;
    }
    None
}

/// Strip fenced code blocks, inline backtick spans, and quoted prose (`"..."` / `'...'`)
/// while preserving apostrophes inside contractions (`I'm`, `I'll`, `don't`).
/// Prevents meta-discussion quoting `"on it, starting now"` from triggering false positives.
pub fn strip_quoted_and_code_spans(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let n = chars.len();
    let mut i = 0usize;

    while i < n {
        let (_, ch) = chars[i];
        if ch == '`' && i + 2 < n && chars[i + 1].1 == '`' && chars[i + 2].1 == '`' {
            i += 3;
            while i + 2 < n
                && !(chars[i].1 == '`' && chars[i + 1].1 == '`' && chars[i + 2].1 == '`')
            {
                i += 1;
            }
            i = (i + 3).min(n);
            out.push(' ');
            continue;
        }
        if ch == '`' {
            if let Some(rel_end) = chars[i + 1..].iter().position(|(_, c)| *c == '`') {
                i = i + 1 + rel_end + 1;
                out.push(' ');
                continue;
            }
        }
        if ch == '"' || ch == '“' {
            let close = if ch == '“' { '”' } else { '"' };
            if let Some(rel_end) = chars[i + 1..].iter().position(|(_, c)| *c == close) {
                i = i + 1 + rel_end + 1;
                out.push(' ');
                continue;
            }
        }
        if ch == '\'' || ch == '‘' {
            let prev_alnum = i > 0 && chars[i - 1].1.is_alphanumeric();
            if !prev_alnum {
                let close = if ch == '‘' { '’' } else { '\'' };
                if let Some(rel_end) = chars[i + 1..].iter().position(|(_, c)| *c == close) {
                    let end_idx = i + 1 + rel_end;
                    let next_alnum = end_idx + 1 < n && chars[end_idx + 1].1.is_alphanumeric();
                    if !next_alnum {
                        i = end_idx + 1;
                        out.push(' ');
                        continue;
                    }
                }
            }
        }
        out.push(ch);
        i += 1;
    }
    out
}

fn contains_word_phrase(haystack: &str, phrase: &str) -> bool {
    let bytes = haystack.as_bytes();
    let mut from = 0usize;
    while let Some(rel) = haystack[from..].find(phrase) {
        let pos = from + rel;
        let end = pos + phrase.len();
        let left_ok = pos == 0 || !bytes[pos - 1].is_ascii_alphanumeric();
        let right_ok = end >= bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        from = pos + 1;
    }
    false
}

/// Find `phrase` at ASCII word boundaries in `clause`, rejecting matches immediately preceded by
/// third-person, second-person, or negation phrasing (e.g. `"they're working on"`, `"is starting"`).
fn match_first_person_cue(clause: &str, phrase: &str) -> bool {
    const DISALLOWED_PREFIX_TAILS: &[&str] = &[
        "you're ", "you are ", "youre ", "they're ", "they are ", "theyre ",
        "he's ", "she's ", "someone ", "somebody ", "agents ", "agent ", "peer ",
        "is ", "are ", "was ", "were ", "not ", "never ", "don't ", "dont ",
        "won't ", "wont ", "can't ", "cant ", "cannot ", "isn't ", "aren't ",
        "without ", "instead of ", "before ", "after ", "stop ", "stopped ",
    ];

    let bytes = clause.as_bytes();
    let starts_first_person = phrase.starts_with("i'm ")
        || phrase.starts_with("im ")
        || phrase.starts_with("i'll ")
        || phrase.starts_with("ill ")
        || phrase.starts_with("i will ");

    let mut from = 0usize;
    while let Some(rel) = clause[from..].find(phrase) {
        let pos = from + rel;
        let end = pos + phrase.len();
        let left_ok = pos == 0 || !bytes[pos - 1].is_ascii_alphanumeric();
        let right_ok = end >= bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if left_ok && right_ok {
            if starts_first_person {
                return true;
            }
            let prefix = &clause[..pos];
            if !DISALLOWED_PREFIX_TAILS.iter().any(|t| prefix.ends_with(t)) {
                return true;
            }
        }
        from = pos + 1;
    }
    false
}

fn clause_is_conditional_deferred_or_negated(clause: &str) -> bool {
    const REJECT_SUBSTRINGS: &[&str] = &[
        "if you want", "if you'd like", "if youd like", "if you need", "if we want",
        "want me to", "should i ", "shall i ", "do you want", "would you like",
        "let me know if", "just say the word", "say the word", "happy to ",
        "once you ", "when you're ready", "when you are ready", "before i start",
        "waiting for ", "waiting on ", "not starting", "not spinning", "not kicking",
        "not firing", "not working on", "haven't started", "havent started",
        "didn't start", "didnt start", "won't start", "wont start", "can't start",
        "cant start", "cannot start", "won't touch", "wont touch", "not touching",
        "holding off", "skipping ", "stopped cleanly", "no need to",
        "already fixed", "already pushed", "already opened", "already ran",
        "already wired", "already checked", "already audited", "just pushed",
        "just fixed", "just opened", "just merged", "just finished",
        "finished refactoring", "finished auditing", "all tests green", "tests passed",
    ];
    if REJECT_SUBSTRINGS.iter().any(|p| clause.contains(p)) {
        return true;
    }
    const DEFERRED_WORDS: &[&str] = &[
        "later", "tomorrow", "tonight", "eventually", "next time", "in a bit",
    ];
    DEFERRED_WORDS.iter().any(|w| contains_word_phrase(clause, w))
}

/// Check whether either the agent's reply or the triggering prompt references a concrete
/// engineering, code, repo, build, or research work target (prevents casual chat banter like
/// `"On it, I'll listen to that album tonight"` from spawning Studio).
pub fn has_concrete_work_target(reply_text: &str, trigger_text: &str) -> bool {
    let combined_raw = format!("{reply_text}\n{trigger_text}");
    let combined = combined_raw.to_ascii_lowercase();

    const PATH_EXTS: &[&str] = &[
        ".rs", ".js", ".mjs", ".ts", ".tsx", ".py", ".sh", ".swift", ".html", ".css", ".sql",
        ".toml", ".json", ".md", "src-tauri/", "web/js/", "scripts/", "agent/",
    ];
    if PATH_EXTS.iter().any(|ext| combined.contains(ext)) {
        return true;
    }

    let mut rest = combined_raw.as_str();
    while let Some(s) = rest.find('`') {
        let after = &rest[s + 1..];
        if let Some(e) = after.find('`') {
            let span = after[..e].trim();
            if span.len() >= 3
                && !span.contains(' ')
                && (span.contains('_')
                    || span.contains('/')
                    || span.contains('.')
                    || span.contains('-'))
            {
                return true;
            }
            rest = &after[e + 1..];
        } else {
            break;
        }
    }

    const WORK_TERMS: &[&str] = &[
        "pr", "draft pr", "pull request", "branch", "repo", "repository", "codebase",
        "commit", "refactor", "audit", "fix", "bug", "patch", "test", "tests", "verify",
        "build", "compile", "cargo", "script", "module", "pipeline", "endpoint", "api",
        "ui", "shader", "benchmark", "bench", "ablation", "experiment", "sandbox",
        "studio", "deploy", "site", "ios", "rust", "typescript", "javascript", "python",
        "schema", "migration", "hook", "trigger", "parser", "handler", "worker", "daemon",
        "crash", "error", "issue", "ticket", "docs", "readme", "debug", "implement",
        "wire", "wiring", "subcore", "layout", "redesign", "component", "modal",
        "feature", "view", "screen", "pass", "card", "widget", "dashboard",
    ];
    WORK_TERMS.iter().any(|t| contains_word_phrase(&combined, t))
}

/// Returns true when the reply reports an already-completed deliverable (opened PR, pushed commit,
/// finished patch) rather than promising to start ongoing work.
fn looks_like_completed_work_report(stripped_lower: &str) -> bool {
    const DONE_MARKERS: &[&str] = &[
        "opened draft pr",
        "opened pr #",
        "opened a draft pr",
        "opened pull request",
        "github.com/",
        "just patched",
        "just fixed",
        "just pushed",
        "already fixed",
        "already pushed",
        "already merged",
        "all tests green",
        "tests pass",
        "pushed to ",
        "committed to ",
    ];
    DONE_MARKERS.iter().any(|m| stripped_lower.contains(m))
}

fn extract_declarative_clauses(prose: &str) -> Vec<String> {
    let chars: Vec<char> = prose.chars().collect();
    let mut clauses = Vec::new();
    let mut cur = String::new();
    for (i, &ch) in chars.iter().enumerate() {
        let is_sentence_period = ch == '.'
            && !chars
                .get(i + 1)
                .is_some_and(|next| next.is_alphanumeric());
        match ch {
            '?' => cur.clear(),
            '!' | ';' | '\n' => {
                let t = cur.trim().to_string();
                if !t.is_empty() {
                    clauses.push(t);
                }
                cur.clear();
            }
            '.' if is_sentence_period => {
                let t = cur.trim().to_string();
                if !t.is_empty() {
                    clauses.push(t);
                }
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    let tail = cur.trim().to_string();
    if !tail.is_empty() {
        clauses.push(tail);
    }
    clauses
}

/// Detect when a reply claims to start or run background/multi-step work without any backing
/// trigger or tool execution, and synthesize a grounded Studio run payload.
pub fn detect_unbacked_task_claim(
    reply_text: &str,
    trigger_text: &str,
    evidence: &TurnExecutionEvidence,
) -> Option<SynthesizedStudioTrigger> {
    if evidence.active_studio_running
        || evidence.has_studio_spawn_tag
        || evidence.has_studio_finish_tag
        || evidence.dispatched_deploy_or_rebuild
        || evidence.had_sandbox_actions
        || evidence.ran_skills
    {
        return None;
    }

    let trimmed = reply_text.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("quiet")
        || trimmed.eq_ignore_ascii_case("pass")
        || trimmed.eq_ignore_ascii_case("silence")
        || trimmed.split_whitespace().count() < 3
    {
        return None;
    }

    // Tier 1: Explicit ongoing/background run claims (require a real background trigger even if
    // the cortex ran a read-only CLI tool earlier in the turn).
    const STRONG_BACKGROUND_CUES: &[&str] = &[
        "firing up a studio", "firing up studio", "firing up the studio",
        "firing an actual studio", "firing the studio", "firing studio",
        "fire up a studio", "fire up studio", "fire up the studio",
        "spinning up a studio", "spinning up studio", "spinning up the studio",
        "spin up a studio", "spin up studio", "spin up the studio",
        "starting a studio", "starting studio", "starting the studio",
        "start a studio", "start studio", "start the studio",
        "kicking off a studio", "kicking off studio", "kicking off the studio",
        "kick off a studio", "kick off studio", "launching a studio", "launching studio",
        "running a studio", "running studio", "opening a studio", "opening studio",
        "opening the studio", "pulling up studio", "pulling up the studio",
        "handing this to studio", "handing that to studio", "handing it to studio",
        "starting a background", "spinning up a background",
        "kicking off a background", "launching a background", "running in the background",
        "firing up a branch", "spinning up a branch", "cutting a branch", "opening a branch",
        "opening a draft pr", "i'll open a draft pr", "ill open a draft pr", "opening a pr now",
        "starting the refactor now", "starting a refactor now", "kicking off the refactor",
        "kicking off the fix", "kicking off the audit", "kicking off the build",
        "starting work on", "starting the layout", "starting the pass",
        "i'll report back", "ill report back", "will report back",
        "i'll ping you when", "ill ping you when",
        "let you know when it's done", "let you know once it's",
    ];

    // Tier 2: Immediate task-start claims (unbacked whenever zero tools/triggers fired in-turn).
    const IMMEDIATE_START_CUES: &[&str] = &[
        "i'm on it", "im on it", "on it", "starting now", "starting right now",
        "starting on", "starting work on", "getting started on", "getting started now",
        "kicking off", "firing up", "spinning up", "launching", "diving into",
        "digging into", "jumping into", "hopping into", "pulling up", "heading into",
        "working on it", "working on that", "working on the", "getting on it",
        "getting on that", "picking this up", "taking this now", "grabbing this",
        "looking into it now", "looking into this now", "checking it now",
        "checking the repo", "checking the code", "auditing",
        "i'll start", "ill start", "i will start", "i'll dig", "ill dig",
        "i'll audit", "ill audit", "i'll refactor", "ill refactor",
        "i'll fix", "ill fix", "i'll wire", "ill wire", "i'll implement", "ill implement",
        "i'll build", "ill build", "i'll debug", "ill debug", "i'll investigate",
        "ill investigate", "i'll patch", "ill patch", "i'll clean up", "ill clean up",
        "i'll write tests", "ill write tests", "i'll run the", "ill run the",
        "i'll open a pr", "ill open a pr", "i'll look into", "ill look into",
        "i'm going to fix", "im going to fix", "i'm going to refactor", "im going to refactor",
        "i'm going to audit", "im going to audit", "i'm going to wire", "im going to wire",
        "i'm going to build", "im going to build", "i'm going to implement", "im going to implement",
        "i'm going to debug", "im going to debug", "i'm going to investigate", "im going to investigate",
        "i'm going to patch", "im going to patch", "i'm going to open", "im going to open",
        "i'm going to look into", "im going to look into",
        "fixing it now", "wiring it up", "wiring this up", "building it now",
        "refactoring it now", "patching it now", "testing it now", "running it now",
    ];

    let stripped_prose = strip_quoted_and_code_spans(trimmed).to_ascii_lowercase();
    let clauses = extract_declarative_clauses(&stripped_prose);
    if clauses.is_empty() {
        return None;
    }

    let completed_report =
        evidence.cortex_ran_tools && looks_like_completed_work_report(&stripped_prose);
    if completed_report {
        return None;
    }

    let allow_immediate = !evidence.had_deferred_trigger;
    let mut matched: Vec<&'static str> = Vec::new();

    for clause in &clauses {
        if clause_is_conditional_deferred_or_negated(clause) {
            continue;
        }
        for &cue in STRONG_BACKGROUND_CUES {
            if match_first_person_cue(clause, cue) && !matched.contains(&cue) {
                matched.push(cue);
            }
        }
        if allow_immediate {
            for &cue in IMMEDIATE_START_CUES {
                if match_first_person_cue(clause, cue) && !matched.contains(&cue) {
                    matched.push(cue);
                }
            }
        }
    }

    if matched.is_empty() || !has_concrete_work_target(trimmed, trigger_text) {
        return None;
    }

    Some(SynthesizedStudioTrigger {
        title: synthesize_title(trimmed, trigger_text),
        goal: synthesize_goal(trimmed, trigger_text),
        phase: synthesize_phase(trimmed),
        matched_cues: matched,
    })
}

fn trim_leading_filler(s: &str) -> &str {
    let mut cur = s.trim();
    const LEADERS: &[&str] = &[
        "i'm on it", "im on it", "on it", "starting now", "got it",
        "sure", "okay", "ok", "yeah", "yep", "alright", "fair",
    ];
    for _ in 0..3 {
        let low = cur.to_ascii_lowercase();
        let mut stripped = false;
        for leader in LEADERS {
            if low.starts_with(leader) {
                let rest = cur[leader.len()..].trim_start_matches(|c: char| {
                    matches!(c, ',' | '.' | '!' | ':' | ';' | '-' | '—' | ' ')
                });
                if rest.split_whitespace().count() >= 2 {
                    cur = rest;
                    stripped = true;
                    break;
                }
            }
        }
        if !stripped {
            break;
        }
    }
    cur
}

fn clip_words(s: &str, max_chars: usize) -> String {
    let clean: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() <= max_chars {
        return clean;
    }
    let mut out = String::new();
    for word in clean.split_whitespace() {
        if !out.is_empty() && out.chars().count() + 1 + word.chars().count() > max_chars {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    if out.is_empty() {
        clean.chars().take(max_chars).collect()
    } else {
        out
    }
}

fn first_sentence_span(s: &str) -> &str {
    let bytes = s.as_bytes();
    for (idx, ch) in s.char_indices() {
        let is_end = match ch {
            '!' | '?' | '\n' => true,
            '.' => !bytes
                .get(idx + 1)
                .is_some_and(|b| b.is_ascii_alphanumeric()),
            _ => false,
        };
        if is_end {
            let head = s[..idx].trim();
            if !head.is_empty() {
                return head;
            }
        }
    }
    s.trim()
}

fn synthesize_title(reply_text: &str, trigger_text: &str) -> String {
    let reply_core = trim_leading_filler(reply_text);
    let candidate_src = if reply_core.split_whitespace().count() >= 4
        && has_concrete_work_target(reply_core, "")
    {
        reply_core
    } else if !trigger_text.trim().is_empty() {
        trigger_text.trim()
    } else {
        reply_core
    };
    let first_sentence = first_sentence_span(candidate_src);
    let clipped = clip_words(first_sentence, 48);
    let mut chars = clipped.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => "Background Task".to_string(),
    }
}

fn synthesize_phase(reply_text: &str) -> String {
    let core = trim_leading_filler(reply_text);
    let first = first_sentence_span(core);
    let first = if first.is_empty() {
        "Starting claimed task"
    } else {
        first
    };
    let clipped = clip_words(first, 68);
    if clipped.is_empty() {
        "Auto-triggered background task".to_string()
    } else {
        format!("Auto-triggered: {clipped}")
    }
}

fn synthesize_goal(reply_text: &str, trigger_text: &str) -> String {
    let req_snip: String = trigger_text
        .trim()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(360)
        .collect();
    let reply_snip: String = reply_text
        .trim()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(360)
        .collect();
    if req_snip.is_empty() || req_snip.eq_ignore_ascii_case(&reply_snip) {
        format!(
            "Auto-triggered from unbacked task-start claim in chat/Backchannel.\n\
             Committed work: {reply_snip}\n\
             Execute this task end-to-end, verify your changes, and report concrete results via <studio_finish>."
        )
    } else {
        format!(
            "Auto-triggered from unbacked task-start claim in chat/Backchannel.\n\
             Request: {req_snip}\n\
             Committed work: {reply_snip}\n\
             Execute this task end-to-end, verify your changes, and report concrete results via <studio_finish>."
        )
    }
}

#[cfg(test)]
mod tests;
