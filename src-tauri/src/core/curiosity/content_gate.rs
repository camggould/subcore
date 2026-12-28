use std::collections::{HashMap, HashSet};

/// Pure-Rust query sanitizer and content-substance gate for Subcore's curiosity foraging loop.
///
/// Prevents:
/// 1. Internal harness/code identifiers, paths, flags, and generic collision words
///    (`build_studio`, `music_dig`, `essay_critique`, `season`, snake_case/camelCase symbols)
///    from leaking into external searches (iTunes, Hacker News, Wikipedia, ArXiv).
/// 2. Empty Hacker News metadata-only stubs and unparsed `[pdf]` / `[video]` shells.
/// 3. Wikipedia disambiguation pages, stub banners, and boilerplate-only summaries.
/// 4. Literalist iTunes catalog scatter and TV/film soundtrack (`Season N`, `OST`) drift.
/// 5. Zero-delta repeat hops in multi-hop rabbit holes.

const HARNESS_NOISE_WORDS: &[&str] = &[
    "subcore", "workspace", "sandbox", "harness", "autopilot", "checkpoint",
    "digger", "foraging", "forage", "pipeline", "organism", "unclaimed",
    "bench", "benchmark", "daemon", "regression", "audit", "sanitizer",
    "sanitize", "preflight", "telemetry", "stdin", "stdout", "stderr",
    "json", "jsonl", "sqlite", "sqlite3", "localhost", "vercel", "playoff",
    "playoffs", "bracket", "brackets", "toggle", "pause", "resume", "hotkey",
    "spacebar", "sidebar", "topbar", "navbar", "viewport", "mobile", "desktop",
    "css", "html", "svg", "dom", "cli", "repo", "repos", "commit", "commits",
    "branch", "merge", "merges", "patch", "patches", "diff", "pr", "prs",
    "unittest", "pytest", "mocha", "npm", "pip", "node", "python", "python3",
    "mjs", "tsx", "jsx", "ts", "js", "py", "md", "sh", "zsh", "bash",
    "prompt", "prompts", "llm", "agent", "agents", "subagent", "tool", "tools",
    "skill", "skills", "cron", "webhook", "apns", "debug", "debugging",
    "stub", "stubs", "snippet", "snippets", "metadata", "wrapper", "filter",
    "filtering", "query", "queries", "critique", "dig", "studio", "build",
    "rebase", "rebuild", "redeploy", "worktree", "backchannel", "subcortex",
    "unclip", "tabber", "ios", "macos", "xcode", "swiftui", "tauri", "dmg",
    "ipa", "devicectl", "ota", "bypass", "ping", "pinging", "pinged",
    "facetime", "restart", "recovery", "handoff", "handoffs", "triage",
    "dedup", "dedupe", "refactor", "bugfix", "hotfix", "lint", "linter",
    "checkout", "stash", "upstream",
];

/// Generic English / UI / dev-task nouns and verbs that are valid modifiers inside a specific
/// topic phrase (e.g. `"default mode network"`, `"jupyter notebook"`), but MUST NOT qualify as
/// standalone query anchors or satisfy relevance matching on their own.
const GENERIC_COLLISION_WORDS: &[&str] = &[
    "work", "works", "working", "default", "defaults", "project", "projects",
    "task", "tasks", "draft", "drafts", "spin", "spinning", "card", "cards",
    "bar", "bars", "tab", "tabs", "list", "lists", "menu", "menus", "nav",
    "title", "titles", "header", "headers", "footer", "footers", "button",
    "buttons", "badge", "badges", "strip", "strips", "divider", "collapse",
    "collapsed", "toolbar", "dropdown", "modal", "popover", "tooltip",
    "remove", "removed", "removing", "delete", "add", "adding", "update",
    "change", "changes", "force", "forced", "pass", "passing", "check",
    "checks", "clean", "cleanup", "polish", "polishing", "fix", "fixes",
    "fixed", "bug", "bugs", "finish", "finished", "done", "complete",
    "simple", "basic", "general", "common", "standard", "normal", "main",
    "origin", "core", "base", "root", "item", "items", "entry", "entries",
    "page", "pages", "site", "view", "views", "screen", "window", "panel",
    "section", "block", "box", "line", "lines", "text", "word", "words",
    "name", "names", "label", "labels", "icon", "icons", "image", "images",
    "photo", "avatar", "avatars", "status", "state", "mode", "type", "kind",
    "form", "part", "piece", "thing", "things", "stuff", "note", "notes",
    "notebook", "notebooks", "file", "files", "folder", "path", "link",
    "links", "url", "code", "script", "app", "apps", "system", "systems",
    "model", "models", "data", "info", "help", "support", "guide", "docs",
    "doc", "manual", "report", "summary", "review", "idea", "ideas",
    "thought", "thoughts", "plan", "step", "steps", "way", "time", "day",
    "week", "year", "life", "world", "home", "place", "group", "team",
    "user", "users", "people", "person", "human", "issue", "issues",
    "problem", "error", "warning", "alert", "message", "messages", "reply",
    "replies", "chat", "call", "send", "share", "auto", "live", "active",
    "free", "fast", "slow", "short", "long", "deep", "quick", "brief",
    "fresh", "recent", "late", "early", "daily", "weekly", "redundant",
    "extra", "missing", "broken", "stale", "empty", "blank", "yank",
    "yanking", "gut", "gutting", "trim", "trimming", "drop", "dropping",
    "wrap", "wrapping", "clip", "clipping", "pin", "pinning", "hang",
    "hanging", "move", "moving", "turn", "turning", "show", "showing",
    "hide", "hiding", "sync", "load", "loading", "save", "saving", "read",
    "reading", "write", "writing", "edit", "editing", "copy", "paste",
    "search", "find", "look", "watch", "play", "playing", "skip", "skipped",
    "retry", "reset", "clear", "flush", "sweep", "layout", "style", "theme",
    "color", "colors", "font", "size", "width", "height", "border", "shadow",
    "blur", "fade", "session", "volume", "scroll", "padding", "margin",
    "spacing", "experience", "optimize", "troubleshooting", "arena",
    "today", "tonight", "tomorrow", "yesterday", "lately", "soon", "later",
    "always", "never", "maybe", "probably", "actually", "basically", "really",
    "please", "thanks", "instead", "around", "something", "anything",
    "everything", "nothing", "someone", "anyone", "everyone",
];

const ITUNES_COLLISION_WORDS: &[&str] = &[
    "studio", "pulling", "curtain", "live", "session", "record", "records", "sound",
    "music", "song", "songs", "track", "tracks", "album", "albums", "art", "work",
    "time", "new", "api", "build", "test", "share", "open", "system", "model",
    "learning", "code", "note", "notes", "paper", "review", "guide", "making",
    "design", "local", "tool", "tools", "data", "web", "world", "home", "life",
    "love", "day", "night", "light", "dark", "red", "blue", "black", "white",
    "one", "two", "zero", "full", "send", "real",
    "season", "seasons", "history", "pause", "resume", "toggle", "playoff",
    "playoffs", "bracket", "league", "arena", "match", "round", "score", "scores",
    "episode", "episodes", "series", "television", "tv", "show", "soundtrack",
    "ost", "theme", "trailer", "part", "pt", "vol", "volume", "chapter",
    "remix", "mix", "edit", "version", "single", "demo", "draft", "feat",
    "ft", "original", "official", "audio", "video", "radio", "extended",
    "best", "top", "hits", "collection", "greatest", "essential", "playlist",
    "focus", "energy", "mood", "feel", "mind", "quiet", "noise", "signal",
    "check", "audit", "fix", "fixed", "bug", "error", "step", "run", "running",
    "start", "stop", "next", "last", "first", "second", "third", "final",
    "recent", "today", "tonight", "winter", "summer", "spring", "autumn", "fall",
    "year", "years", "week", "month", "hour", "minute", "repeat", "repeating",
    "shadow", "shadows", "death", "dead", "ghost", "dream", "dreams",
    "novelty", "explore", "exploring", "revisit", "comfort", "monologue", "impulse",
];

const STOPWORDS: &[&str] = &[
    "the", "and", "for", "that", "with", "this", "from", "are", "was", "were", "have",
    "has", "had", "not", "but", "you", "your", "our", "out", "into", "over", "about",
    "what", "when", "where", "which", "who", "how", "why", "its", "can", "will", "just",
    "more", "than", "then", "also", "only", "been", "being", "their", "there", "here",
    "they", "them", "these", "those", "some", "such", "all", "any", "each", "very",
    "of", "in", "on", "at", "to", "by", "as", "is", "it", "be", "or", "an", "so", "if",
    "up", "down", "off", "onto", "upon", "via", "per", "get", "got", "let", "put", "set",
    "run", "use", "used", "make", "made", "take", "keep", "give", "go", "going", "come",
    "leave", "pull", "push", "open", "close", "closed", "start", "stop", "end", "still",
    "already", "again", "now", "too", "much", "many", "most", "other", "own", "same",
    "whole", "full", "both", "few", "first", "last", "next", "new", "old", "big", "small",
    "tiny", "little", "good", "bad", "real", "right", "left", "top", "bottom", "high",
    "low", "back", "front", "through",
];

const CODE_FILE_EXTS: &[&str] = &[
    ".py", ".js", ".mjs", ".cjs", ".ts", ".tsx", ".jsx", ".rs", ".json", ".jsonl",
    ".html", ".css", ".md", ".txt", ".sh", ".sql", ".db", ".yaml", ".yml", ".toml",
    ".lock", ".log", ".pdf",
];

const KEBAB_CODE_PREFIXES: &[&str] = &[
    "subcore-", "studio-", "build-", "music-", "essay-", "digger-", "sandbox-",
    "workspace-", "organism-", "unclaimed-", "bench-", "test-", "web-", "eval-", "agent-",
];

const INTERNAL_ACTION_OR_MODE_PHRASES: &[&str] = &[
    "explore novelty",
    "revisit comfort",
    "browse feed",
    "post story",
    "build studio",
    "reach out",
    "music dig",
    "essay critique",
    "sandbox tinker",
    "follow pull",
    "focus interest",
    "drop interest",
    "dig deeper",
    "save discovery",
    "private note",
    "playlist add",
    "studio delegate",
    "itunes music",
    "inner notebook",
    "curiosity pressure",
    "unshared finds",
    "agent experiences",
];

const INTERNAL_SNAKE_ACTIONS: &[&str] = &[
    "explore_novelty",
    "revisit_comfort",
    "browse_feed",
    "post_story",
    "build_studio",
    "reach_out",
    "music_dig",
    "essay_critique",
    "visual_art",
    "sandbox_tinker",
    "follow_pull",
    "focus_interest",
    "drop_interest",
    "dig_deeper",
    "save_discovery",
    "private_note",
    "playlist_add",
    "studio_delegate",
    "itunes_music",
    "inner_notebook",
];

const INTERNAL_STANDALONE_ACTIONS: &[&str] = &["monologue", "rest"];

fn norm_action_piece(raw: &str) -> String {
    raw.trim_matches(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-'))
        .to_ascii_lowercase()
        .replace(['_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Strip internal agency/curiosity action & mode tags (snake_case, kebab-case, or space-separated,
/// e.g. `explore_novelty`, `explore-novelty`, `explore novelty`, `revisit comfort`, `build_studio`)
/// from a raw query string and return `(cleaned, stripped_count)`.
pub(super) fn strip_internal_action_phrases(raw: &str) -> (String, usize) {
    let words: Vec<&str> = raw.split_whitespace().collect();
    let mut kept: Vec<&str> = Vec::with_capacity(words.len());
    let mut stripped = 0usize;
    let mut i = 0usize;
    while i < words.len() {
        let w = words[i];
        let w_low = w
            .trim_matches(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-'))
            .to_ascii_lowercase();
        if w_low == "visual_art" || w_low == "visual-art" {
            stripped += 1;
            i += 1;
            continue;
        }
        let one_norm = norm_action_piece(w);
        if INTERNAL_ACTION_OR_MODE_PHRASES.contains(&one_norm.as_str())
            || (words.len() == 1 && INTERNAL_STANDALONE_ACTIONS.contains(&one_norm.as_str()))
        {
            stripped += 1;
            i += 1;
            continue;
        }
        if i + 1 < words.len() {
            let pair = format!("{one_norm} {}", norm_action_piece(words[i + 1]));
            if INTERNAL_ACTION_OR_MODE_PHRASES.contains(&pair.as_str()) {
                stripped += 1;
                i += 2;
                continue;
            }
        }
        kept.push(w);
        i += 1;
    }
    (kept.join(" "), stripped)
}

pub(super) fn is_internal_action_or_mode_tag(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let low = trimmed.to_ascii_lowercase();
    if INTERNAL_SNAKE_ACTIONS.iter().any(|s| low.contains(s)) || low == "visual-art" {
        return true;
    }
    let (cleaned, stripped) = strip_internal_action_phrases(trimmed);
    if stripped == 0 {
        return false;
    }
    cleaned
        .split_whitespace()
        .all(|w| {
            let lw = w
                .trim_matches(|c: char| !c.is_ascii_alphanumeric())
                .to_ascii_lowercase();
            lw.is_empty() || is_itunes_collision(&lw) || is_stopword(&lw)
        })
}

pub(super) fn is_bare_novelty_or_action_query(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    if is_internal_action_or_mode_tag(trimmed) {
        return true;
    }
    let (stripped, _) = strip_internal_action_phrases(trimmed);
    let toks = word_tokens(&stripped);
    !toks.is_empty()
        && toks.iter().all(|t| {
            matches!(
                t.as_str(),
                "novelty" | "explore" | "exploring" | "revisit" | "comfort"
                    | "music" | "song" | "songs" | "track" | "tracks" | "album" | "albums"
            ) || is_stopword(t)
        })
}

pub(super) fn is_harness_noise(low: &str) -> bool {
    HARNESS_NOISE_WORDS.contains(&low)
}

pub(super) fn is_generic_collision(low: &str) -> bool {
    GENERIC_COLLISION_WORDS.contains(&low)
}

pub(super) fn is_itunes_collision(low: &str) -> bool {
    is_harness_noise(low) || is_generic_collision(low) || ITUNES_COLLISION_WORDS.contains(&low)
}

pub(super) fn is_stopword(low: &str) -> bool {
    STOPWORDS.contains(&low)
}

fn has_camel_case(tok: &str) -> bool {
    let mut seen_lower = false;
    for ch in tok.chars() {
        if ch.is_ascii_lowercase() {
            seen_lower = true;
        } else if ch.is_ascii_uppercase() && seen_lower {
            return true;
        }
    }
    false
}

fn is_version_token(low: &str) -> bool {
    let Some(rest) = low.strip_prefix('v') else {
        return false;
    };
    !rest.is_empty()
        && rest.chars().next().is_some_and(|c| c.is_ascii_digit())
        && rest.chars().all(|c| c.is_ascii_digit() || c == '.')
}

pub(super) fn is_code_or_path_token(raw: &str) -> bool {
    let low = raw.to_ascii_lowercase();
    if low.starts_with("http://") || low.starts_with("https://") || low.starts_with("www.") {
        return true;
    }
    if raw.starts_with('-') && raw.len() >= 2 {
        return true;
    }
    if raw.contains('/') || raw.contains('\\') || raw.contains('<') || raw.contains('>') {
        return true;
    }
    if raw.contains('_') {
        return true;
    }
    if CODE_FILE_EXTS.iter().any(|ext| low.ends_with(ext)) {
        return true;
    }
    if has_camel_case(raw) {
        return true;
    }
    if KEBAB_CODE_PREFIXES.iter().any(|p| low.starts_with(p)) {
        return true;
    }
    if is_version_token(&low) {
        return true;
    }
    false
}

/// Strictly sanitize an outbound foraging query before hitting external search APIs.
/// Delegates to `query_relevance::analyze_query_context` so code/harness stripping cannot
/// collapse a dev task (`"CreateTaskInput default"`, `"studio work"`) into an ambiguous
/// single-word query (`"default"`, `"work"`, `"nav"`, `"spin-up"`).
pub(super) fn sanitize_query(raw_query: &str, is_music: bool) -> Option<String> {
    super::query_relevance::analyze_query_context(raw_query, is_music).map(|ctx| ctx.sanitized_query)
}

pub(super) fn word_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() || ch == '\'' {
            cur.push(ch.to_ascii_lowercase());
        } else if !cur.is_empty() {
            if cur.len() > 1 {
                out.push(std::mem::take(&mut cur));
            } else {
                cur.clear();
            }
        }
    }
    if cur.len() > 1 {
        out.push(cur);
    }
    out
}

fn substantive_tokens(text: &str) -> Vec<String> {
    word_tokens(text)
        .into_iter()
        .filter(|w| !is_stopword(w) && !w.chars().all(|c| c.is_ascii_digit()))
        .collect()
}

fn count_prose_sentences(text: &str) -> usize {
    text.split(|c| matches!(c, '.' | '!' | '?'))
        .filter(|seg| word_tokens(seg).len() >= 7)
        .count()
}

fn contains_empty_substance_wrapper(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    low.contains("no actual substance here")
        || low.contains("no substance here")
        || low.contains("just a hacker news title")
        || low.contains("just a hn title")
        || low.contains("no body text available")
        || low.contains("no article text extracted")
        || low.contains("empty hn stub")
        || low.contains("empty wikipedia stub")
}

/// Gate a Hacker News hit: requires real extracted webpage prose (rejects metadata-only
/// shells, unparsed `[pdf]`/`[video]` links without extracted text, and thin bodies).
pub(super) fn gate_hacker_news_hit(title: &str, prose: Option<&str>) -> bool {
    let Some(body) = prose.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    if contains_empty_substance_wrapper(body) || super::scrape_gate::is_nav_chrome_or_shell(body) {
        return false;
    }

    let title_low = title.to_ascii_lowercase();
    let is_media_shell = title_low.contains("[pdf]")
        || title_low.contains("[video]")
        || title_low.contains("[audio]");

    let title_toks: HashSet<String> = substantive_tokens(title).into_iter().collect();
    let body_toks = substantive_tokens(body);
    let novel_count = body_toks.iter().filter(|t| !title_toks.contains(*t)).count();
    let sents = count_prose_sentences(body);

    if body.len() < 220 || novel_count < 24 {
        return false;
    }
    if is_media_shell && sents < 3 {
        return false;
    }
    sents >= 2
}

/// Gate a Wikipedia summary: rejects disambiguation pages, stub banners, and thin stubs.
pub(super) fn gate_wikipedia_extract(title: &str, extract: &str) -> bool {
    let body = extract.trim();
    if body.len() < 200 {
        return false;
    }
    let combined_low = format!("{title}\n{body}").to_ascii_lowercase();

    // Disambiguation detection
    if combined_low.contains("(disambiguation)")
        || combined_low.contains("may refer to:")
        || combined_low.contains("can refer to:")
        || combined_low.contains("might refer to:")
        || combined_low.contains("commonly refer to:")
        || combined_low.contains("most often refer to:")
        || combined_low.contains("disambiguation page lists articles")
    {
        return false;
    }

    // Stub banner detection
    if combined_low.contains("article is a stub")
        || combined_low.contains("help wikipedia by expanding it")
        || combined_low.contains("this section is empty")
        || contains_empty_substance_wrapper(body)
    {
        return false;
    }

    let title_toks: HashSet<String> = substantive_tokens(title).into_iter().collect();
    let body_toks = substantive_tokens(body);
    let novel_count = body_toks.iter().filter(|t| !title_toks.contains(*t)).count();
    let sents = count_prose_sentences(body);

    novel_count >= 22 && sents >= 2
}

/// Gate an ArXiv abstract for minimum prose substance.
pub(super) fn gate_arxiv_abstract(title: &str, summary: &str) -> bool {
    let body = summary.trim();
    if body.len() < 200 {
        return false;
    }
    let title_toks: HashSet<String> = substantive_tokens(title).into_iter().collect();
    let body_toks = substantive_tokens(body);
    let novel_count = body_toks.iter().filter(|t| !title_toks.contains(*t)).count();
    let sents = count_prose_sentences(body);
    novel_count >= 20 && sents >= 2
}

#[derive(Debug, Clone)]
pub(super) struct ItunesTrackEntry {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
}

fn is_explicit_soundtrack_query(query: &str) -> bool {
    let low = query.to_ascii_lowercase();
    [
        "soundtrack",
        "film score",
        "composer",
        "ost",
        "morricone",
        "sakamoto",
        "zimmer",
        "badalamenti",
        "hisaishi",
        "vangelis",
        "tangerine dream",
    ]
    .iter()
    .any(|kw| low.contains(kw))
}

pub(super) fn is_soundtrack_noise_entry(title: &str, album: &str, genre: &str) -> bool {
    let low = format!("{title} {album} {genre}").to_ascii_lowercase();
    if low.contains("original television soundtrack")
        || low.contains("original tv soundtrack")
        || low.contains("original motion picture soundtrack")
        || low.contains("original series soundtrack")
        || low.contains("original netflix soundtrack")
        || low.contains("original hbo soundtrack")
        || low.contains("original film soundtrack")
        || low.contains("tv soundtrack")
        || low.contains("television soundtrack")
        || low.contains("soundtrack from the")
        || low.contains("bridgerton")
    {
        return true;
    }
    let toks = word_tokens(&low);
    if toks.iter().any(|t| t == "ost") {
        return true;
    }
    // Detect "season <number>" (e.g., "Season 2")
    for pair in toks.windows(2) {
        if pair[0] == "season" && pair[1].chars().all(|c| c.is_ascii_digit()) {
            return true;
        }
    }
    false
}

fn shannon_entropy(labels: &[String]) -> f64 {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    let mut total = 0usize;
    for l in labels {
        let s = l.trim();
        if !s.is_empty() {
            *counts.entry(s).or_insert(0) += 1;
            total += 1;
        }
    }
    if total <= 1 {
        return 0.0;
    }
    let t = total as f64;
    counts
        .values()
        .map(|&c| {
            let p = (c as f64) / t;
            -p * p.log2()
        })
        .sum()
}

const NON_MUSIC_ITUNES_GENRES: &[&str] = &[
    "spoken word", "comedy", "novelty", "audiobook", "audiobooks", "podcast", "podcasts",
    "karaoke", "holiday", "christmas", "education", "travel", "health & fitness",
    "religion & spirituality", "fitness & workout",
];

const NON_MUSIC_ITUNES_HINTS: &[&str] = &[
    "audio guide", "walking tour", "guided tour", "museum guide",
    "exam prep", "study guide", "certification",
];

pub(super) fn is_non_music_itunes_entry(title: &str, album: &str, genre: &str) -> bool {
    if is_soundtrack_noise_entry(title, album, genre) {
        return true;
    }
    let genre_low = genre.trim().to_ascii_lowercase();
    if NON_MUSIC_ITUNES_GENRES.iter().any(|g| genre_low == *g) {
        return true;
    }
    let low = format!("{title} {album} {genre_low}").to_ascii_lowercase();
    NON_MUSIC_ITUNES_HINTS.iter().any(|h| low.contains(h))
}

fn is_explicit_non_music_query(query: &str) -> bool {
    let low = query.to_ascii_lowercase();
    ["spoken word", "comedy", "stand-up", "audiobook", "podcast", "holiday", "christmas"]
        .iter()
        .any(|kw| low.contains(kw))
}

pub(super) fn itunes_artist_matches_query(clean_query: &str, artist: &str) -> bool {
    let q_anchors: HashSet<String> = word_tokens(clean_query)
        .into_iter()
        .filter(|t| !is_itunes_collision(t) && !is_stopword(t))
        .collect();
    if q_anchors.is_empty() {
        return false;
    }
    let artist_toks: HashSet<String> = word_tokens(artist).into_iter().collect();
    let hits = q_anchors.iter().filter(|q| artist_toks.contains(*q)).count();
    if q_anchors.len() <= 2 {
        hits == q_anchors.len()
    } else {
        hits >= 2 && hits * 3 >= q_anchors.len() * 2
    }
}

/// Gate an iTunes Search API result set against TV/film soundtrack drift, spoken-word/comedy/
/// novelty metadata noise, high-entropy keyword scatter, and missing artist anchors.
pub(super) fn gate_itunes_results(clean_query: &str, entries: &[ItunesTrackEntry]) -> bool {
    if entries.is_empty() {
        return false;
    }
    let explicit_ost = is_explicit_soundtrack_query(clean_query);
    let explicit_non_music = is_explicit_non_music_query(clean_query);

    let genres: Vec<String> = entries
        .iter()
        .map(|e| e.genre.trim().to_ascii_lowercase())
        .filter(|g| !g.is_empty())
        .collect();
    let artists: Vec<String> = entries
        .iter()
        .map(|e| e.artist.trim().to_ascii_lowercase())
        .filter(|a| !a.is_empty())
        .collect();

    let soundtrack_hits = entries
        .iter()
        .filter(|e| is_soundtrack_noise_entry(&e.title, &e.album, &e.genre))
        .count();
    let soundtrack_ratio = (soundtrack_hits as f64) / (entries.len() as f64);

    if !explicit_ost && entries.len() >= 2 && soundtrack_ratio >= 0.40 {
        return false;
    }

    let non_music_hits = entries
        .iter()
        .filter(|e| is_non_music_itunes_entry(&e.title, &e.album, &e.genre))
        .count();
    let non_music_ratio = (non_music_hits as f64) / (entries.len() as f64);
    if !explicit_ost && !explicit_non_music && non_music_ratio >= 0.35 {
        return false;
    }

    let genre_entropy = shannon_entropy(&genres);
    let top_artist_share = if artists.is_empty() {
        0.0
    } else {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for a in &artists {
            *counts.entry(a.as_str()).or_insert(0) += 1;
        }
        let max_c = counts.values().copied().max().unwrap_or(0);
        (max_c as f64) / (artists.len() as f64)
    };

    if entries.len() >= 4 && genre_entropy >= 2.0 && top_artist_share < 0.35 {
        return false;
    }

    // Require strict multi-anchor artist matching regardless of genre entropy so pure track-title
    // keyword-literalism hits (e.g. house songs named "Novelty", comedy novelty tracks) and
    // partial first/last-name collisions cannot leak through iTunes search.
    let artist_hits = artists
        .iter()
        .filter(|a| itunes_artist_matches_query(clean_query, a))
        .count();
    if artist_hits == 0 {
        return false;
    }

    true
}

fn jaccard_4grams(a: &str, b: &str) -> f64 {
    let ta = word_tokens(a);
    let tb = word_tokens(b);
    if ta.is_empty() || tb.is_empty() {
        return 0.0;
    }
    if ta.len() < 4 || tb.len() < 4 {
        let sa: HashSet<&str> = ta.iter().map(String::as_str).collect();
        let sb: HashSet<&str> = tb.iter().map(String::as_str).collect();
        let inter = sa.intersection(&sb).count();
        let uni = sa.union(&sb).count();
        return if uni == 0 { 0.0 } else { (inter as f64) / (uni as f64) };
    }
    let sa: HashSet<(&str, &str, &str, &str)> = ta
        .windows(4)
        .map(|w| (w[0].as_str(), w[1].as_str(), w[2].as_str(), w[3].as_str()))
        .collect();
    let sb: HashSet<(&str, &str, &str, &str)> = tb
        .windows(4)
        .map(|w| (w[0].as_str(), w[1].as_str(), w[2].as_str(), w[3].as_str()))
        .collect();
    let inter = sa.intersection(&sb).count();
    let uni = sa.union(&sb).count();
    if uni == 0 {
        0.0
    } else {
        (inter as f64) / (uni as f64)
    }
}

/// Verify that a fetched Wikipedia / HN / ArXiv / RSS hit actually matches the query's
/// specific topic context rather than a single ambiguous keyword or fuzzy typo collision.
pub(super) fn is_relevant_to_query(query: &str, title: &str, body: &str) -> bool {
    super::query_relevance::is_topic_relevant(query, query, title, body)
}

/// Variant preserving the original unsanitized query alongside the sanitized search string
/// so post-fetch relevance can detect context collapse and enforce multi-anchor coherence.
pub(super) fn is_relevant_to_query_with_raw(
    raw_query: &str,
    clean_query: &str,
    title: &str,
    body: &str,
) -> bool {
    super::query_relevance::is_topic_relevant(raw_query, clean_query, title, body)
}

/// Detect zero-delta repeat hops in multi-hop foraging (e.g. Hop 3 repeating Hop 1's abstract).
pub(super) fn is_zero_delta_repeat(candidate: &str, prior_texts: &[String]) -> bool {
    if prior_texts.is_empty() {
        return false;
    }
    let max_sim = prior_texts
        .iter()
        .map(|p| jaccard_4grams(candidate, p))
        .fold(0.0_f64, f64::max);
    if max_sim >= 0.80 {
        return true;
    }
    let mut prior_vocab: HashSet<String> = HashSet::new();
    for p in prior_texts {
        prior_vocab.extend(substantive_tokens(p));
    }
    let cand_toks = substantive_tokens(candidate);
    if cand_toks.is_empty() {
        return true;
    }
    let novel = cand_toks.iter().filter(|t| !prior_vocab.contains(*t)).count();
    let novel_ratio = (novel as f64) / (cand_toks.len() as f64);
    novel_ratio < 0.18
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_query_blocks_internal_harness_and_collision_tokens() {
        assert_eq!(sanitize_query("build_studio", true), None);
        assert_eq!(sanitize_query("build_studio season", true), None);
        assert_eq!(sanitize_query("music_dig", true), None);
        assert_eq!(sanitize_query("essay_critique", false), None);
        assert_eq!(sanitize_query("season", true), None);
        assert_eq!(sanitize_query("data/sandbox/engine.js --sanitize", false), None);
        assert_eq!(sanitize_query("fetchWebArtifact", false), None);
    }

    #[test]
    fn sanitize_query_preserves_real_music_and_research_topics() {
        assert_eq!(
            sanitize_query("Boards of Canada", true).as_deref(),
            Some("Boards of Canada")
        );
        assert_eq!(
            sanitize_query("build_studio Boards of Canada", true).as_deref(),
            Some("Boards of Canada")
        );
        assert_eq!(
            sanitize_query("reservoir computing echo state networks", false).as_deref(),
            Some("reservoir computing echo state networks")
        );
    }

    #[test]
    fn hacker_news_gate_rejects_empty_and_pdf_stubs() {
        assert!(!gate_hacker_news_hit("Some Interesting Paper [pdf]", None));
        assert!(!gate_hacker_news_hit(
            "Some Paper [pdf]",
            Some("Short blurb without real extracted sentences.")
        ));
        let good_prose = "Reservoir computing treats a fixed nonlinear dynamical system as a high-dimensional temporal feature map. \
            Instead of backpropagating gradients through recurrent weights across time, only a linear readout layer is trained on the reservoir state. \
            This dramatically reduces training energy while preserving rich fading memory for time-series prediction and control tasks.";
        assert!(gate_hacker_news_hit("Reservoir Computing", Some(good_prose)));
    }

    #[test]
    fn wikipedia_gate_rejects_disambiguation_and_stub_banners() {
        assert!(!gate_wikipedia_extract(
            "Mercury (disambiguation)",
            "Mercury may refer to: Mercury (planet), Mercury (element), or Freddie Mercury."
        ));
        assert!(!gate_wikipedia_extract(
            "Obscure Town",
            "Obscure Town is a small village located in the northern valley with forty residents. This geography article is a stub. You can help Wikipedia by expanding it."
        ));
        let good_wiki = "Dub techno is a subgenre of techno music characterized by the combination of Detroit techno rhythms with the spacious delay and reverb aesthetics of Jamaican dub. \
            Pioneered in Berlin during the early nineteen-nineties by Moritz von Oswald and Mark Ernestus under the Basic Channel imprint, the style relies on filtered chord stabs and tape hiss. \
            Its hypnotic minimalism influenced decades of electronic ambient and club production worldwide.";
        assert!(gate_wikipedia_extract("Dub techno", good_wiki));
    }

    #[test]
    fn itunes_gate_rejects_soundtrack_drift_and_genre_scatter() {
        let ost_drift = vec![
            ItunesTrackEntry {
                title: "Wildest Dreams".into(),
                artist: "Duomo".into(),
                album: "Bridgerton Season 1 (Original Television Soundtrack)".into(),
                genre: "Soundtrack".into(),
            },
            ItunesTrackEntry {
                title: "Wrecking Ball".into(),
                artist: "Midnite String Quartet".into(),
                album: "Bridgerton Season 2 OST".into(),
                genre: "Soundtrack".into(),
            },
        ];
        assert!(!gate_itunes_results("bridgerton strings", &ost_drift));

        let scattered = vec![
            ItunesTrackEntry { title: "Alpha".into(), artist: "Artist One".into(), album: "A".into(), genre: "Pop".into() },
            ItunesTrackEntry { title: "Beta".into(), artist: "Artist Two".into(), album: "B".into(), genre: "Country".into() },
            ItunesTrackEntry { title: "Gamma".into(), artist: "Artist Three".into(), album: "C".into(), genre: "Metal".into() },
            ItunesTrackEntry { title: "Delta".into(), artist: "Artist Four".into(), album: "D".into(), genre: "Classical".into() },
            ItunesTrackEntry { title: "Epsilon".into(), artist: "Artist Five".into(), album: "E".into(), genre: "Jazz".into() },
        ];
        assert!(!gate_itunes_results("crystalline", &scattered));

        let coherent = vec![
            ItunesTrackEntry { title: "Roygbiv".into(), artist: "Boards of Canada".into(), album: "Music Has the Right to Children".into(), genre: "Electronic".into() },
            ItunesTrackEntry { title: "Turquoise Hexagon Sun".into(), artist: "Boards of Canada".into(), album: "Music Has the Right to Children".into(), genre: "Electronic".into() },
            ItunesTrackEntry { title: "Dayvan Cowboy".into(), artist: "Boards of Canada".into(), album: "The Campfire Headphase".into(), genre: "Electronic".into() },
        ];
        assert!(gate_itunes_results("Boards of Canada", &coherent));
    }

    #[test]
    fn relevance_gate_blocks_fuzzy_mismatches() {
        assert!(!is_relevant_to_query(
            "trim the fat",
            "TimTheTatman",
            "Timothy John Betar, better known as TimTheTatman, is an American streamer and internet personality."
        ));
        assert!(!is_relevant_to_query(
            "research-backed life simplification subtraction",
            "Tour Tips From Armand Hammer",
            "Billy Woods and ELUCID talk about life on the road, vinyl pressings, and touring across Europe."
        ));
        assert!(is_relevant_to_query(
            "research-backed life simplification subtraction",
            "Why people systematically overlook subtractive changes",
            "A Nature study by Adams et al. shows people default to additive solutions rather than subtraction when simplifying systems."
        ));
    }

    #[test]
    fn sanitize_query_blocks_generic_keyword_collisions_and_dev_task_phrases() {
        assert_eq!(sanitize_query("studio work", false), None);
        assert_eq!(sanitize_query("CreateTaskInput default", false), None);
        assert_eq!(sanitize_query("spin up studio", false), None);
        assert_eq!(sanitize_query("draft PR #68 project", false), None);
        assert_eq!(sanitize_query("unclip sidebar left nav", false), None);
        assert_eq!(sanitize_query("force rebuild button on skipped card", false), None);
        assert_eq!(
            sanitize_query("remove top bar divider redundant title collapse", false),
            None
        );
        assert_eq!(sanitize_query("rebuild notebook", false), None);

        // Internal curiosity/agency tags must be blocked in snake_case, kebab-case, and space forms
        for internal in [
            "explore_novelty",
            "explore-novelty",
            "explore novelty",
            "explore novelty music",
            "revisit_comfort",
            "revisit-comfort",
            "revisit comfort",
            "browse_feed",
            "browse-feed",
            "browse feed",
            "post_story",
            "post story",
            "build_studio",
            "build studio",
            "reach_out",
            "reach out",
            "monologue",
            "music_dig",
            "music dig",
            "visual_art",
            "follow_pull",
        ] {
            assert_eq!(
                sanitize_query(internal, false),
                None,
                "expected internal tag '{internal}' to be rejected for general queries"
            );
            assert_eq!(
                sanitize_query(internal, true),
                None,
                "expected internal tag '{internal}' to be rejected for music queries"
            );
        }
        // Genuine human topics must still pass cleanly
        assert!(sanitize_query("visual art history", false).is_some());
        assert!(sanitize_query("Hiroshi Yoshimura", true).is_some());
        assert!(sanitize_query("ambient electronic and experimental", true).is_some());
        assert_eq!(sanitize_query("rebase PR 92 onto origin main", false), None);
        assert_eq!(sanitize_query("yanking the whole avatar strip", false), None);
        assert_eq!(sanitize_query("close all tabs finish task leave on time", false), None);
        assert_eq!(sanitize_query("<optimize base screen experience>", false), None);
        assert_eq!(sanitize_query("revisit_comfort", false), None);

        // Generic modifiers paired with real domain anchors MUST still pass
        assert_eq!(
            sanitize_query("default mode network", false).as_deref(),
            Some("default mode network")
        );
        assert_eq!(
            sanitize_query("jupyter notebook", false).as_deref(),
            Some("jupyter notebook")
        );
        assert_eq!(
            sanitize_query("continual learning and adaptive systems", false).as_deref(),
            Some("continual learning and adaptive systems")
        );
    }

    #[test]
    fn relevance_gate_blocks_generic_word_and_arxiv_collisions() {
        assert!(!is_relevant_to_query(
            "draft project",
            "Drax Project",
            "Drax Project are a New Zealand pop and R&B band formed in Wellington in 2014."
        ));
        assert!(!is_relevant_to_query(
            "studio work",
            "Workweek and weekend",
            "The weekdays and weekend are the complementary parts of the week devoted to labour and rest."
        ));
        assert!(!is_relevant_to_query(
            "unclip sidebar left nav",
            "Three-Step Nav: A Hierarchical Global-Local Planner for Zero-Shot Vision-and-Language Navigation",
            "Breakthrough progress in vision-based navigation through unknown environments has been achieved by multimodal LLMs."
        ));
        assert!(!is_relevant_to_query(
            "eminem music",
            "Positivity-Preserving Analysis of Numerical Schemes for Ideal Magnetohydrodynamics",
            "Numerical schemes provably preserving the positivity of density and pressure are desirable for MHD."
        ));
        assert!(is_relevant_to_query(
            "continual learning and adaptive systems",
            "Meta-Learning Representations for Continual Learning",
            "A continual learning agent should build on existing knowledge to adapt quickly while minimizing catastrophic forgetting."
        ));
    }

    #[test]
    fn repeat_hop_gate_catches_verbatim_abstracts() {
        let hop1 = "Liquid time-constant neural networks model continuous-time dynamical systems using ordinary differential equations whose time constants vary with input state.".to_string();
        assert!(is_zero_delta_repeat(&hop1, &[hop1.clone()]));
        let hop2 = "Analog electronic synthesizers shape harmonic timbres with voltage-controlled low-pass filters, envelope generators, and resonant feedback loops.";
        assert!(!is_zero_delta_repeat(hop2, &[hop1]));
    }
}
