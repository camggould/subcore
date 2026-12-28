use std::collections::HashSet;

use super::content_gate;

/// Pure-Rust phrase-context query analyzer and post-fetch topic-relevance filter.
///
/// Prevents ambiguous single-word terms (`"nav"`, `"default"`, `"spin-up"`, `"work"`, `"card"`,
/// `"menu"`, `"avatar"`, `"top"`, `"bar"`, `"project"`, `"blur"`) and context-collapsed dev/UI
/// task phrases (`"CreateTaskInput default"`, `"studio work"`, `"unclip sidebar left nav"`,
/// `"draft PR #68 project"`) from triggering off-topic searches or passing post-fetch relevance
/// on a single ambiguous keyword collision.

const EXTRA_TASK_NOISE_WORDS: &[&str] = &[
    "rebase", "rebuild", "redeploy", "worktree", "backchannel", "subcortex", "codebase",
    "unclip", "tabber", "ios", "macos", "xcode", "swiftui", "tauri", "dmg", "ipa",
    "devicectl", "ota", "ping", "pinging", "pinged", "facetime", "restart", "recovery",
    "handoff", "handoffs", "triage", "dedup", "dedupe", "refactor", "refactoring",
    "bugfix", "hotfix", "lint", "linter", "checkout", "stash", "upstream", "origin",
    "main", "master", "yank", "yanking", "gut", "gutting", "reskin", "auto-reply",
    "autoreply", "hook", "hooks",
];

const EXTRA_PARTICLES: &[&str] = &[
    "up", "down", "off", "onto", "upon", "via", "per", "now", "yet", "too", "still",
    "even", "before", "after", "until", "through", "across", "around", "between",
    "without", "within", "during", "me", "my", "him", "his", "her", "she", "he", "us",
    "did", "does", "do", "got", "get", "getting", "put", "away", "back", "let", "lets",
];

/// Ambiguous English / UI-chrome / dev-task words that are valid as **phrase-context
/// modifiers** alongside a specific domain anchor (e.g. `"default mode network"`,
/// `"spin glass physics"`, `"volumetric portrait avatar"`), but MUST NOT anchor a query
/// or satisfy post-fetch relevance on their own.
const AMBIGUOUS_MODIFIER_WORDS: &[&str] = &[
    "nav", "default", "defaults", "defaulted", "spin", "spinning", "work", "works",
    "working", "project", "projects", "draft", "drafts", "drafting", "card", "cards",
    "menu", "menus", "avatar", "avatars", "top", "bar", "bars", "left", "right",
    "blur", "fade", "strip", "strips", "button", "buttons", "divider", "collapse",
    "collapsed", "title", "titles", "header", "headers", "footer", "footers",
    "badge", "badges", "tab", "tabs", "list", "lists", "panel", "toolbar", "dropdown",
    "modal", "popover", "tooltip", "scroll", "padding", "margin", "spacing", "layout",
    "theme", "border", "shadow", "width", "height", "volume", "skipped", "skip",
    "skipping", "redundant", "whole", "force", "forced", "remove", "removed",
    "removing", "delete", "deleted", "add", "adding", "update", "updated", "fix",
    "fixes", "fixed", "fixing", "clean", "cleanup", "polish", "polishing", "trim",
    "trimming", "drop", "dropping", "wrap", "wrapping", "clip", "clipping", "pin",
    "pinning", "hide", "hiding", "show", "showing", "move", "moving", "turn",
    "turning", "wire", "wiring", "tighten", "optimize", "troubleshooting", "integrate",
    "pulling", "pivoting", "signing", "hang", "hanging", "task", "tasks", "issue",
    "issues", "bug", "bugs", "error", "errors", "item", "items", "entry", "entries",
    "page", "pages", "site", "view", "views", "screen", "window", "section", "block",
    "box", "line", "lines", "text", "word", "words", "name", "names", "label",
    "labels", "icon", "icons", "image", "images", "photo", "status", "state", "mode",
    "type", "kind", "form", "part", "piece", "thing", "things", "stuff", "note",
    "notes", "notebook", "notebooks", "file", "files", "folder", "path", "link",
    "links", "url", "code", "script", "app", "apps", "core", "base", "root", "data",
    "info", "help", "support", "guide", "docs", "doc", "report", "summary", "review",
    "idea", "ideas", "thought", "thoughts", "plan", "step", "steps", "way", "time",
    "day", "week", "year", "place", "group", "team", "user", "users", "people",
    "person", "message", "messages", "reply", "replies", "chat", "call", "send",
    "share", "auto", "live", "active", "free", "fast", "slow", "short", "long",
    "deep", "quick", "brief", "fresh", "recent", "late", "early", "daily", "weekly",
    "extra", "missing", "broken", "stale", "empty", "blank", "simple", "basic",
    "general", "common", "standard", "normal", "single", "full", "horizontal",
    "vertical", "row", "column", "sliding", "session", "experience", "light", "lights",
    "office", "home", "today", "tonight", "tomorrow", "yesterday", "lately", "soon",
    "later", "always", "never", "maybe", "probably", "actually", "basically", "really",
    "please", "thanks", "instead", "something", "anything", "everything", "nothing",
    "someone", "anyone", "everyone", "change", "changes", "check", "checks", "pass",
    "passing", "finish", "finished", "done", "complete", "start", "starting", "stop",
    "run", "running", "sync", "load", "loading", "save", "saving", "read", "reading",
    "write", "writing", "edit", "editing", "copy", "paste", "search", "find", "look",
    "watch", "play", "playing", "retry", "reset", "clear", "flush", "sweep", "popup",
    "hud", "arena", "feature", "setting", "settings", "option", "options", "config",
    "make", "making", "novelty", "explore", "exploring", "revisit", "comfort",
];

#[derive(Debug, Clone)]
pub(super) struct QueryContext {
    pub raw_substantive_count: usize,
    pub stripped_noise_count: usize,
    pub kept_tokens: Vec<String>,
    pub specific_anchors: Vec<String>,
    pub context_modifiers: Vec<String>,
    pub bigrams: Vec<(String, String)>,
    pub sanitized_query: String,
}

#[derive(Debug, Clone)]
pub(super) struct TopicRelevance {
    pub accepted: bool,
    #[cfg_attr(not(test), allow(dead_code))]
    pub specific_matched: usize,
    #[cfg_attr(not(test), allow(dead_code))]
    pub modifier_matched: usize,
    #[cfg_attr(not(test), allow(dead_code))]
    pub bigram_or_proximity_hit: bool,
    #[cfg_attr(not(test), allow(dead_code))]
    pub score: f64,
    #[cfg_attr(not(test), allow(dead_code))]
    pub reason: &'static str,
}

fn is_particle(low: &str) -> bool {
    content_gate::is_stopword(low) || EXTRA_PARTICLES.contains(&low)
}

fn is_task_or_harness_noise(low: &str) -> bool {
    if content_gate::is_harness_noise(low) || EXTRA_TASK_NOISE_WORDS.contains(&low) {
        return true;
    }
    if low.contains('-') {
        let parts: Vec<&str> = low.split('-').filter(|p| !p.is_empty()).collect();
        if !parts.is_empty()
            && parts
                .iter()
                .any(|p| content_gate::is_harness_noise(p) || EXTRA_TASK_NOISE_WORDS.contains(p))
            && parts.iter().all(|p| {
                content_gate::is_harness_noise(p)
                    || EXTRA_TASK_NOISE_WORDS.contains(p)
                    || AMBIGUOUS_MODIFIER_WORDS.contains(p)
                    || is_particle(p)
                    || matches!(*p, "pre" | "post" | "re")
            })
        {
            return true;
        }
    }
    false
}

fn is_ambiguous_modifier(low: &str) -> bool {
    if AMBIGUOUS_MODIFIER_WORDS.contains(&low) || is_particle(low) {
        return true;
    }
    if low.contains('-') {
        let parts: Vec<&str> = low.split('-').filter(|p| !p.is_empty()).collect();
        if !parts.is_empty()
            && parts
                .iter()
                .all(|p| AMBIGUOUS_MODIFIER_WORDS.contains(p) || is_particle(p))
        {
            return true;
        }
    }
    false
}

fn is_issue_or_handle_token(raw: &str) -> bool {
    (raw.starts_with('@') && raw.len() >= 2)
        || raw.starts_with('`')
        || raw.ends_with('`')
        || raw
            .strip_prefix('#')
            .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
}

fn strip_bracket_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut depth = 0usize;
    for ch in input.chars() {
        match ch {
            '[' => depth += 1,
            ']' => {
                if depth > 0 {
                    depth -= 1;
                    out.push(' ');
                }
            }
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

fn parse_query_tokens(raw_query: &str, is_music: bool) -> Option<QueryContext> {
    let raw = raw_query.trim();
    if raw.is_empty() || (raw.starts_with('<') && raw.ends_with('>') && raw.len() >= 3) {
        return None;
    }

    let debracketed = strip_bracket_tags(raw);
    let (cleaned_actions, stripped_actions) =
        content_gate::strip_internal_action_phrases(&debracketed);
    let mut raw_substantive_count = stripped_actions;
    let mut stripped_noise_count = stripped_actions;
    let mut kept_tokens: Vec<String> = Vec::new();
    let mut specific_anchors: Vec<String> = Vec::new();
    let mut context_modifiers: Vec<String> = Vec::new();
    let mut ordered_terms: Vec<String> = Vec::new();

    for piece in cleaned_actions.split_whitespace() {
        let trimmed = piece.trim_matches(|c: char| {
            matches!(
                c,
                '"' | ',' | ';' | ':' | '(' | ')' | '{' | '}' | '!' | '?' | '.' | '<' | '>'
            )
        });
        if trimmed.is_empty() {
            continue;
        }
        if is_issue_or_handle_token(trimmed) || content_gate::is_code_or_path_token(trimmed) {
            raw_substantive_count += 1;
            stripped_noise_count += 1;
            continue;
        }
        let clean: String = trimmed
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '\'' | '-' | '&'))
            .collect();
        let low = clean
            .to_ascii_lowercase()
            .trim_matches(|c: char| matches!(c, '\'' | '-'))
            .to_string();
        if low.is_empty() || low.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if is_task_or_harness_noise(&low) {
            raw_substantive_count += 1;
            stripped_noise_count += 1;
            continue;
        }

        kept_tokens.push(clean);
        if is_particle(&low) || low.len() < 2 {
            continue;
        }
        raw_substantive_count += 1;

        let is_mod = is_ambiguous_modifier(&low) || (is_music && content_gate::is_itunes_collision(&low));
        let sub_parts: Vec<String> = low
            .split('-')
            .filter(|p| p.len() >= 2 && !is_particle(p))
            .map(str::to_string)
            .collect();
        let parts = if sub_parts.is_empty() { vec![low] } else { sub_parts };

        for part in parts {
            if is_task_or_harness_noise(&part) {
                continue;
            }
            ordered_terms.push(part.clone());
            let part_is_mod = is_mod
                || is_ambiguous_modifier(&part)
                || (is_music && content_gate::is_itunes_collision(&part));
            if part_is_mod {
                if !context_modifiers.contains(&part) {
                    context_modifiers.push(part);
                }
            } else if part.len() >= 3 && !specific_anchors.contains(&part) {
                specific_anchors.push(part);
            }
        }
    }

    while kept_tokens.first().is_some_and(|t| is_particle(&t.to_ascii_lowercase())) {
        kept_tokens.remove(0);
    }
    while kept_tokens.last().is_some_and(|t| is_particle(&t.to_ascii_lowercase())) {
        kept_tokens.pop();
    }

    let bigrams = ordered_terms
        .windows(2)
        .map(|w| (w[0].clone(), w[1].clone()))
        .collect();
    let sanitized_query = kept_tokens.join(" ");
    Some(QueryContext {
        raw_substantive_count,
        stripped_noise_count,
        kept_tokens,
        specific_anchors,
        context_modifiers,
        bigrams,
        sanitized_query,
    })
}

/// Analyze a raw curiosity query and enforce phrase-context quality before external search.
pub(super) fn analyze_query_context(raw_query: &str, is_music: bool) -> Option<QueryContext> {
    let ctx = parse_query_tokens(raw_query, is_music)?;
    if ctx.kept_tokens.is_empty() || ctx.sanitized_query.is_empty() || ctx.specific_anchors.is_empty() {
        return None;
    }
    if ctx.specific_anchors.len() == 1
        && ctx.context_modifiers.is_empty()
        && ctx.specific_anchors[0].len() < 4
    {
        return None;
    }
    // Reject context collapse where stripped code/harness tokens dominated the query and
    // left fewer than two specific topical anchors (e.g. `"CreateTaskInput default"`).
    if ctx.stripped_noise_count > 0 && ctx.specific_anchors.len() < 2 {
        let noise_dominant = ctx.stripped_noise_count >= 2
            || ctx.stripped_noise_count * 2 >= ctx.raw_substantive_count;
        if noise_dominant {
            return None;
        }
    }
    Some(ctx)
}

/// Build a focused 2-3 word fallback query centered on specific anchors (plus nearest
/// modifier for phrase context) rather than blindly truncating to the first 3 words.
pub(super) fn focused_retry_query(raw_query: &str) -> Option<String> {
    let ctx = analyze_query_context(raw_query, false)?;
    if ctx.kept_tokens.len() <= 3 {
        return None;
    }
    let anchor_set: HashSet<&str> = ctx.specific_anchors.iter().map(String::as_str).collect();
    let mut picked: Vec<String> = Vec::new();
    for tok in &ctx.kept_tokens {
        if tok.to_ascii_lowercase().split('-').any(|p| anchor_set.contains(p))
            && !picked.iter().any(|p| p.eq_ignore_ascii_case(tok))
        {
            picked.push(tok.clone());
            if picked.len() >= 3 {
                break;
            }
        }
    }
    if picked.len() < 2 {
        if let Some(pos) = ctx
            .kept_tokens
            .iter()
            .position(|t| t.to_ascii_lowercase().split('-').any(|p| anchor_set.contains(p)))
        {
            let start = pos.saturating_sub(1);
            let end = (pos + 2).min(ctx.kept_tokens.len());
            picked = ctx.kept_tokens[start..end]
                .iter()
                .filter(|t| !is_particle(&t.to_ascii_lowercase()))
                .cloned()
                .collect();
        }
    }
    if picked.len() < 2 {
        return None;
    }
    let candidate = picked.join(" ");
    if candidate.eq_ignore_ascii_case(&ctx.sanitized_query) {
        return None;
    }
    analyze_query_context(&candidate, false).map(|c| c.sanitized_query)
}

fn token_matches_anchor(anchor: &str, token: &str) -> bool {
    if token == anchor {
        return true;
    }
    if anchor.len() >= 4 {
        if let Some(rest) = token.strip_prefix(anchor) {
            if matches!(rest, "s" | "es" | "ed" | "ing" | "er" | "ers" | "al" | "ic") {
                return true;
            }
        }
        if let Some(rest) = anchor.strip_prefix(token) {
            if token.len() >= 4 && matches!(rest, "s" | "es" | "ed" | "ing" | "er" | "ers") {
                return true;
            }
        }
        if let Some(stem) = anchor.strip_suffix('e') {
            if stem.len() >= 4 {
                if let Some(rest) = token.strip_prefix(stem) {
                    if matches!(rest, "ing" | "ed" | "er" | "ers" | "ion" | "ions" | "ive") {
                        return true;
                    }
                }
            }
        }
    }
    anchor.len() >= 6 && token.len() >= 6 && token.starts_with(&anchor[..6])
}

fn matches_in_slice(anchor: &str, tokens: &[String]) -> usize {
    tokens.iter().filter(|t| token_matches_anchor(anchor, t)).count()
}

fn has_proximity_cooccurrence(bigrams: &[(String, String)], doc_tokens: &[String]) -> bool {
    const WINDOW: usize = 10;
    for (a, b) in bigrams {
        let mut a_pos = Vec::new();
        let mut b_pos = Vec::new();
        for (idx, tok) in doc_tokens.iter().enumerate() {
            if token_matches_anchor(a, tok) {
                a_pos.push(idx);
            }
            if token_matches_anchor(b, tok) {
                b_pos.push(idx);
            }
        }
        if a_pos
            .iter()
            .any(|&pa| b_pos.iter().any(|&pb| pa != pb && pa.abs_diff(pb) <= WINDOW))
        {
            return true;
        }
    }
    false
}

/// Evaluate post-fetch topic relevance of a candidate hit against the raw & sanitized query.
pub(super) fn evaluate_topic_relevance(
    raw_query: &str,
    clean_query: &str,
    title: &str,
    body: &str,
) -> TopicRelevance {
    let Some(ctx) = analyze_query_context(raw_query, false).or_else(|| {
        let raw_collapsed = parse_query_tokens(raw_query, false)
            .is_some_and(|p| p.stripped_noise_count > 0 || p.specific_anchors.is_empty());
        if raw_collapsed {
            None
        } else {
            analyze_query_context(clean_query, false)
        }
    }) else {
        return TopicRelevance {
            accepted: false,
            specific_matched: 0,
            modifier_matched: 0,
            bigram_or_proximity_hit: false,
            score: 0.0,
            reason: "ambiguous_or_collapsed_query",
        };
    };

    let title_tokens = content_gate::word_tokens(title);
    let body_prefix: String = body.chars().take(2400).collect();
    let body_tokens = content_gate::word_tokens(&body_prefix);
    let mut combined = Vec::with_capacity(title_tokens.len() + body_tokens.len());
    combined.extend(title_tokens.iter().cloned());
    combined.extend(body_tokens.iter().cloned());

    let mut specific_matched = 0usize;
    let mut specific_title_matched = 0usize;
    let mut specific_body_freq = 0usize;
    for anchor in &ctx.specific_anchors {
        let t_hits = matches_in_slice(anchor, &title_tokens);
        let b_hits = matches_in_slice(anchor, &body_tokens);
        if t_hits > 0 {
            specific_title_matched += 1;
        }
        if t_hits > 0 || b_hits > 0 {
            specific_matched += 1;
            specific_body_freq += b_hits;
        }
    }

    let modifier_matched = ctx
        .context_modifiers
        .iter()
        .filter(|m| matches_in_slice(m, &combined) > 0)
        .count();
    let total_terms = ctx.specific_anchors.len() + ctx.context_modifiers.len();
    let matched_terms = specific_matched + modifier_matched;
    let bigram_or_proximity_hit = has_proximity_cooccurrence(&ctx.bigrams, &combined);

    let max_weight = (ctx.specific_anchors.len() as f64) + 0.30 * (ctx.context_modifiers.len() as f64);
    let raw_score = (specific_matched as f64)
        + 0.30 * (modifier_matched as f64)
        + if bigram_or_proximity_hit { 0.35 } else { 0.0 };
    let score = if max_weight > 0.0 {
        (raw_score / max_weight).min(1.0)
    } else {
        0.0
    };

    if specific_matched == 0 {
        return TopicRelevance {
            accepted: false,
            specific_matched,
            modifier_matched,
            bigram_or_proximity_hit,
            score,
            reason: "no_specific_anchor_match",
        };
    }

    let (accepted, reason) = if total_terms <= 1 {
        if specific_title_matched >= 1 || specific_body_freq >= 2 {
            (true, "single_specific_anchor_confirmed")
        } else {
            (false, "single_anchor_passing_mention")
        }
    } else if total_terms == 2 {
        if matched_terms >= 2 {
            (true, "two_term_phrase_matched")
        } else {
            (false, "partial_two_term_collision")
        }
    } else {
        let coverage = (matched_terms as f64) / (total_terms as f64);
        if matched_terms >= 2
            && (specific_matched >= 2 || bigram_or_proximity_hit || coverage >= 0.50)
        {
            (true, "multi_term_context_matched")
        } else {
            (false, "weak_multi_term_overlap")
        }
    };

    TopicRelevance {
        accepted,
        specific_matched,
        modifier_matched,
        bigram_or_proximity_hit,
        score,
        reason,
    }
}

pub(super) fn is_topic_relevant(raw_query: &str, clean_query: &str, title: &str, body: &str) -> bool {
    evaluate_topic_relevance(raw_query, clean_query, title, body).accepted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_ambiguous_single_words_and_context_collapsed_dev_queries() {
        let rejected = [
            "nav", "default", "spin-up", "spin up", "work", "studio work", "spin up studio",
            "CreateTaskInput default", "unclip sidebar left nav", "yanking the whole avatar strip",
            "Studio work to remove auto-reply buttons from iOS menu",
            "force rebuild button on skipped card", "remove top bar divider redundant title collapse",
            "draft PR #68 project", "rebase PR #92 onto origin/main",
            "ping teammate to fix facetime volume", "blur fade", "revisit_comfort",
            "drafting pre-commit hook", "codebase refactor", "hang out with her",
            "<optimize base screen experience>", "@example.com",
        ];
        for q in rejected {
            assert!(
                analyze_query_context(q, false).is_none(),
                "expected query '{q}' to be rejected, got {:?}",
                analyze_query_context(q, false)
            );
        }
    }

    #[test]
    fn preserves_real_phrase_context_topics_containing_ambiguous_modifiers() {
        let accepted = [
            "default mode network", "spin glass physics", "hard disk platter spin-up",
            "zero-shot vision language navigation", "volumetric portrait avatar",
            "radial pie menu ergonomics", "deep work attention residue",
            "continual learning and adaptive systems", "ambient electronic and experimental music",
            "artificial life and dynamical systems", "local-first software and systems engineering",
            "predictive coding and active inference", "circadian biology and sleep",
            "computational neuroscience", "running and endurance training",
            "distance running physiology", "coffee and espresso",
            "reservoir computing echo state networks", "brutalist architecture",
            "bioluminescent deep sea",
        ];
        for q in accepted {
            assert!(analyze_query_context(q, false).is_some(), "valid topic '{q}' rejected");
        }
        assert!(analyze_query_context("music and production", true).is_some());
        assert_eq!(
            analyze_query_context("build_studio Boards of Canada", true)
                .map(|c| c.sanitized_query)
                .as_deref(),
            Some("Boards of Canada")
        );
    }

    #[test]
    fn post_fetch_filter_rejects_observed_false_positive_notebook_entries() {
        let false_positives: &[(&str, &str, &str)] = &[
            ("unclip sidebar left nav", "Three-Step Nav: A Hierarchical Global-Local Planner for Zero-Shot Vision-and-Language Navigation",
             "Three-Step Nav is a hierarchical global-local planner for zero-shot vision-and-language navigation in embodied indoor environments."),
            ("CreateTaskInput default", "Congress votes to make open government data the default in the United States",
             "The U.S. Congress passed H.R. 4174 making open government data the default across federal agencies."),
            ("CreateTaskInput default", "Firefox 87 trims HTTP Referrers by default to protect user privacy",
             "Starting with Firefox 87, Mozilla changed the default HTTP Referrer Policy to strict-origin-when-cross-origin."),
            ("CreateTaskInput default", "I noticed some disturbing privacy defaults in Windows 10",
             "During setup, a prominent default button nudges users past a link hiding opt-out telemetry privacy toggles."),
            ("CreateTaskInput default", "Maybe the default settings are too high",
             "Our default pace for reading or eating is too fast; deliberately slowing down gives everyday habits more texture."),
            ("spin up studio", "Spin-up",
             "Spin-up is the acceleration of hard disk drive platters or optical discs from rest to operational speed, typically 2,400 to 15,000 RPM."),
            ("spin up studio", "Show HN: Trivial script to spin up a Debian MIPS|PPC|arm|x86|x64 VM",
             "A small shell script using QEMU to boot cross-architecture Debian virtual machines for testing builds."),
            ("studio work", "Workweek and weekend",
             "The workweek and weekend divide the seven-day calendar into workdays Monday through Friday and weekend rest days."),
            ("studio work", "Why I Quit Google to Work for Myself",
             "Leaving a large tech company after four years, focusing on how promotion committees evaluate written promo packets."),
            ("studio work", "Google Tried to Patent My Work After a Job Interview",
             "A hardware researcher building interactive paper-and-electronics books describes an IP dispute after an interview."),
            ("studio work", "Assessing Visual Quality of Omnidirectional Videos",
             "Subjective and objective visual quality assessment methods for encoded 360-degree omnidirectional video."),
            ("yanking the whole avatar strip", "X-Avatar: Expressive Human Avatars",
             "X-Avatar is a 3D digital human model trained on 3D scans and RGB-D data using part-aware forward skinning driven by SMPL-X."),
            ("yanking the whole avatar strip", "360° Volumetric Portrait Avatar",
             "Reconstructs a full 360-degree portrait avatar from a single-camera video of a rotating subject without 3DMM landmarks."),
            ("Studio work to remove auto-reply buttons from iOS menu", "Inventions on Menu and Toolbar Coordination",
             "Dropdown menus save screen space while toolbars provide single-click shortcuts; this survey summarizes five desktop patents."),
            ("force rebuild button on skipped card", "CARD: Contact-Anchored Retargeting for Dexterous Manipulation",
             "Contact-anchored motion retargeting for anthropomorphic robot hands performing dexterous object manipulation."),
            ("remove top bar divider redundant title collapse", "Top-Quark Physics after Evidence for Toponium",
             "CMS and ATLAS report a five-sigma excess of top-quark pairs at threshold consistent with a pseudoscalar bound state."),
            ("remove top bar divider redundant title collapse", "Relating bottom quark mass in DR-bar and MS-bar regularization schemes",
             "Two-loop perturbative conversion between running bottom quark mass definitions in DR-bar and MS-bar schemes."),
            ("draft PR #68 project", "Drax Project",
             "Drax Project is a New Zealand pop and R&B band formed in 2014 in Wellington, known for their single Woke Up Late."),
            ("draft PR #68 project", "Drago Project",
             "Drago Canarias is a regional political party in the Canary Islands formed from the Proyecto Drago civic association."),
            ("rebase PR #92 onto origin/main", "Neutral Gas Accretion onto Nearby Galaxies",
             "A survey of starless neutral hydrogen gas clouds in the Local Group examining circumgalactic gas accretion onto spiral galaxies."),
            ("ping teammate to fix facetime volume", "Eavesdropping on the \"Ping-Pong\" Quantum Communication Protocol Freely in a Noise Channel",
             "We analyze eavesdropping attacks against the deterministic Ping-Pong quantum direct communication protocol over noisy channels."),
            ("ping teammate to fix facetime volume", "Parameter identifiability of a respiratory mechanics model in an idealized preterm infant",
             "Tests structural identifiability of a four-equation nonlinear tidal volume respiratory mechanics model for a preterm infant."),
            ("blur fade", "Learning to Synthesize Motion Blur",
             "We train a neural network to synthesize realistic camera motion blur from sharp photographs and optical flow estimates."),
        ];

        for &(query, title, body) in false_positives {
            let eval = evaluate_topic_relevance(query, query, title, body);
            assert!(
                !eval.accepted,
                "false positive slipped through: query='{query}' title='{title}' reason={} score={:.2}",
                eval.reason, eval.score
            );
        }
    }

    #[test]
    fn post_fetch_filter_accepts_on_topic_articles_and_disambiguates_shared_terms() {
        let dmn = evaluate_topic_relevance(
            "default mode network",
            "default mode network",
            "Default mode network",
            "In neuroscience, the default mode network is a large-scale brain network active during wakeful rest.",
        );
        assert!(dmn.accepted && dmn.specific_matched >= 1 && dmn.modifier_matched >= 2 && dmn.bigram_or_proximity_hit && dmn.score > 0.7);
        assert!(!is_topic_relevant(
            "default mode network",
            "default mode network",
            "Firefox 87 trims HTTP Referrers by default to protect user privacy",
            "Mozilla changed the default HTTP Referrer Policy to strict-origin-when-cross-origin.",
        ));

        assert!(is_topic_relevant(
            "zero-shot vision language navigation",
            "zero-shot vision language navigation",
            "Three-Step Nav: A Hierarchical Global-Local Planner for Zero-Shot Vision-and-Language Navigation",
            "A hierarchical planner for zero-shot vision-and-language navigation in embodied indoor environments.",
        ));
        assert!(is_topic_relevant(
            "hard disk platter spin-up",
            "hard disk platter spin-up",
            "Spin-up",
            "Spin-up is the acceleration of hard disk drive platters from rest to operational rotational speed.",
        ));
        assert!(!is_topic_relevant(
            "spin glass physics",
            "spin glass physics",
            "Spin-up",
            "Spin-up is the acceleration of hard disk drive platters from rest to operational rotational speed.",
        ));
        assert!(is_topic_relevant(
            "spin glass physics",
            "spin glass physics",
            "Spin glass",
            "In condensed matter physics, a spin glass is a disordered magnetic state characterized by frustrated interactions.",
        ));
        assert!(is_topic_relevant(
            "volumetric portrait avatar",
            "volumetric portrait avatar",
            "360° Volumetric Portrait Avatar",
            "Reconstructs a full 360-degree volumetric portrait avatar from single-camera video of a rotating subject.",
        ));
        assert!(is_topic_relevant(
            "continual learning and adaptive systems",
            "continual learning and adaptive systems",
            "Meta-Learning Representations for Continual Learning",
            "Neural networks suffer from catastrophic forgetting during continual learning unless representations support online adaptation.",
        ));
        assert!(is_topic_relevant(
            "dub techno",
            "dub techno",
            "Dub techno",
            "Dub techno combines Detroit techno rhythms with the spacious tape delay and reverb aesthetics of Jamaican dub.",
        ));
        assert!(is_topic_relevant(
            "research-backed life simplification subtraction",
            "research-backed life simplification subtraction",
            "Why people systematically overlook subtractive changes",
            "A Nature study by Adams et al. shows people default to additive solutions rather than subtraction when simplifying systems.",
        ));
    }

    #[test]
    fn focused_retry_query_anchors_on_specific_terms() {
        let retry = focused_retry_query("maybe default mode network neuroscience dynamics").unwrap();
        assert!(retry.contains("network") && retry.contains("neuroscience"), "got '{retry}'");
        assert!(focused_retry_query("studio work").is_none());
        assert!(focused_retry_query("dub techno").is_none());
    }
}
