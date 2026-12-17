/// Pure-Rust webpage scrape-substance & nav-chrome rejection gate.
///
/// Detects and rejects:
/// 1. Navigation-chrome-only scrapes (e.g., site top menus, mega-menus, sidebar lists,
///    GitHub Gist auth/session banners, support-portal nav headers) with no real article body.
/// 2. Auth walls, cookie/JS/bot-check shells, landing-page CTA shells, and paywall teasers.
/// 3. Self-diagnosed empty-scrape or off-topic keyword-mismatch reflections before they can
///    enter `agent_experiences` (pocketed finds) or `inner_notebook.md`.

const AUTH_OR_SHELL_PHRASES: &[&str] = &[
    "you signed in with another tab or window",
    "you signed out in another tab or window",
    "you switched accounts on another tab or window",
    "reload to refresh your session",
    "instantly share code, notes, and snippets",
    "dismiss alert",
    "search gists",
    "sign in to continue",
    "log in to continue",
    "sign up to continue",
    "create a free account",
    "please sign in",
    "please log in",
    "forgot your password",
    "enable javascript",
    "javascript is disabled",
    "javascript is required",
    "please enable cookies",
    "accept all cookies",
    "manage cookie preferences",
    "cookie preferences",
    "verify you are human",
    "checking your browser",
    "403 forbidden",
    "404 not found",
    "page not found",
    "access denied",
];

const NAV_CHROME_MARKERS: &[&str] = &[
    "skip to content",
    "skip to main content",
    "skip to the content",
    "skip navigation",
    "sign in sign up",
    "sign in get started",
    "account & billing",
    "community forums",
    "hardware warranties",
    "all topics",
    "toggle navigation",
    "open menu",
    "close menu",
    "privacy policy",
    "terms of service",
    "terms of use",
];

const PAYWALL_MARKERS: &[&str] = &[
    "subscribe to read",
    "subscribe to continue reading",
    "this article is for subscribers",
    "already a subscriber",
    "sign in to read the rest",
    "become a member to read",
    "unlock this article",
    "free articles remaining",
    "you have reached your article limit",
];

const PROSE_GLUE_WORDS: &[&str] = &[
    "the", "a", "an", "to", "of", "in", "is", "are", "was", "were", "that", "this", "it",
    "its", "for", "with", "on", "as", "by", "at", "from", "be", "been", "being", "or", "and",
    "but", "not", "have", "has", "had", "can", "could", "will", "would", "should", "may",
    "might", "must", "we", "they", "he", "she", "you", "i", "my", "our", "their", "his", "her",
    "which", "who", "whom", "whose", "when", "where", "while", "if", "so", "than", "then",
    "because", "since", "although", "though", "more", "most", "less", "into", "about", "over",
    "under", "after", "before", "between", "through", "during", "without", "within", "there",
    "here", "what", "how", "why", "do", "does", "did", "one", "two", "all", "some", "no",
    "any", "each", "every", "other", "also", "just", "only", "even", "still", "very", "much",
    "many", "such", "like", "make", "makes", "made", "use", "uses", "used", "using", "don't",
    "doesn't", "didn't", "can't", "won't", "isn't", "aren't", "wasn't", "weren't", "it's",
    "that's", "there's", "i've", "i'm", "we're", "they're", "you're",
];

pub(super) fn is_webpage_scrape_source(source: &str) -> bool {
    matches!(
        source.trim().to_ascii_lowercase().as_str(),
        "hacker_news"
            | "scoped_docs"
            | "url_scrape"
            | "bandcamp_daily"
            | "aquarium_drunkard"
            | "the_quietus"
            | "a_closer_listen"
            | "foxy_digitalis"
            | "post_trash"
            | "public_domain_review"
            | "hyperallergic"
    )
}

fn normalize_quotes(s: &str) -> String {
    s.replace(['\u{2018}', '\u{2019}'], "'")
        .replace(['\u{201C}', '\u{201D}'], "\"")
}

fn extract_raw_words(text: &str) -> Vec<String> {
    let norm = normalize_quotes(text);
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in norm.chars() {
        if ch.is_ascii_alphanumeric() || ch == '\'' {
            cur.push(ch);
        } else if !cur.is_empty() {
            let trimmed = cur.trim_matches('\'');
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
            cur.clear();
        }
    }
    let trimmed = cur.trim_matches('\'');
    if !trimmed.is_empty() {
        out.push(trimmed.to_string());
    }
    out
}

fn is_glue_word(word_low: &str) -> bool {
    PROSE_GLUE_WORDS.contains(&word_low)
}

fn segment_has_auth_or_shell_chrome(seg_low: &str) -> bool {
    AUTH_OR_SHELL_PHRASES.iter().any(|p| seg_low.contains(p))
}

fn count_nav_delimiter_chars(seg: &str) -> usize {
    seg.chars()
        .filter(|c| matches!(c, '|' | '›' | '»' | '•' | '·'))
        .count()
}

/// Returns true if a single punctuation-bounded segment looks like genuine English prose
/// rather than a navigation menu, Title-Case link list, breadcrumb bar, or auth banner.
fn is_real_prose_sentence(seg: &str) -> bool {
    let trimmed = seg.trim();
    if trimmed.len() < 32 {
        return false;
    }
    let low = normalize_quotes(trimmed).to_ascii_lowercase();
    if segment_has_auth_or_shell_chrome(&low) {
        return false;
    }

    let words = extract_raw_words(trimmed);
    let n = words.len();
    // Mega-menus without periods form giant 120+ word unpunctuated runs; reject both too-short
    // labels and runaway unpunctuated link dumps.
    if !(7..=120).contains(&n) {
        return false;
    }

    // Excessive breadcrumb / nav separators relative to words
    let delims = count_nav_delimiter_chars(trimmed);
    if delims >= 4 && (delims as f64) / (n as f64) >= 0.14 {
        return false;
    }

    // Glue/function-word density: real prose uses articles, prepositions, auxiliaries, pronouns.
    let glue_count = words
        .iter()
        .filter(|w| is_glue_word(&w.to_ascii_lowercase()))
        .count();
    let glue_ratio = (glue_count as f64) / (n as f64);
    if glue_ratio < 0.18 {
        return false;
    }

    // Title-Case menu-soup detector: measure uppercase starts among non-initial alphabetic words.
    let mut non_init_alpha = 0usize;
    let mut non_init_cap = 0usize;
    for w in words.iter().skip(1) {
        let mut chars = w.chars();
        if let Some(first) = chars.next() {
            if first.is_ascii_alphabetic() && w.len() >= 2 {
                non_init_alpha += 1;
                if first.is_ascii_uppercase() {
                    non_init_cap += 1;
                }
            }
        }
    }
    if non_init_alpha >= 7 {
        let cap_ratio = (non_init_cap as f64) / (non_init_alpha as f64);
        if cap_ratio >= 0.58 {
            return false;
        }
    }

    // Reject nav-heavy leading clusters that carry multiple nav markers with low prose density.
    let nav_hits = NAV_CHROME_MARKERS
        .iter()
        .filter(|m| low.contains(*m))
        .count();
    if nav_hits >= 2 && glue_ratio < 0.30 {
        return false;
    }

    true
}

#[derive(Debug, Default)]
struct ProseProfile {
    real_sentences: usize,
    real_chars: usize,
    real_words: usize,
    auth_shell_markers: usize,
    nav_markers: usize,
    paywall_markers: usize,
    total_words: usize,
    overall_glue_ratio: f64,
    overall_cap_ratio: f64,
}

fn analyze_prose_profile(text: &str) -> ProseProfile {
    let norm = normalize_quotes(text);
    let low = norm.to_ascii_lowercase();
    let mut profile = ProseProfile::default();

    profile.auth_shell_markers = AUTH_OR_SHELL_PHRASES
        .iter()
        .filter(|p| low.contains(*p))
        .count();
    profile.nav_markers = NAV_CHROME_MARKERS
        .iter()
        .filter(|p| low.contains(*p))
        .count();
    profile.paywall_markers = PAYWALL_MARKERS
        .iter()
        .filter(|p| low.contains(*p))
        .count();

    for seg in norm.split(|c| matches!(c, '.' | '!' | '?' | '\n')) {
        if is_real_prose_sentence(seg) {
            profile.real_sentences += 1;
            profile.real_chars += seg.trim().len();
            profile.real_words += extract_raw_words(seg).len();
        }
    }

    let all_words = extract_raw_words(&norm);
    profile.total_words = all_words.len();
    if !all_words.is_empty() {
        let glue = all_words
            .iter()
            .filter(|w| is_glue_word(&w.to_ascii_lowercase()))
            .count();
        profile.overall_glue_ratio = (glue as f64) / (all_words.len() as f64);

        let mut alpha = 0usize;
        let mut cap = 0usize;
        for w in &all_words {
            if let Some(first) = w.chars().next() {
                if first.is_ascii_alphabetic() && w.len() >= 2 {
                    alpha += 1;
                    if first.is_ascii_uppercase() {
                        cap += 1;
                    }
                }
            }
        }
        if alpha > 0 {
            profile.overall_cap_ratio = (cap as f64) / (alpha as f64);
        }
    }

    profile
}

/// Full webpage scrape gate: returns `true` when extracted page text is nav-chrome-only,
/// an auth/cookie/JS shell, a mega-menu dump, or a paywall teaser with insufficient article prose.
pub(super) fn is_nav_chrome_or_shell(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.len() < 180 {
        return true;
    }

    let p = analyze_prose_profile(trimmed);

    // Must contain at least two genuine prose sentences with real word substance.
    if p.real_sentences < 2 || p.real_chars < 180 || p.real_words < 28 {
        return true;
    }

    // Explicit auth/session/cookie shells (e.g., GitHub Gist reload/sign-in alert chrome)
    if p.auth_shell_markers >= 2 && (p.real_sentences < 3 || p.real_chars < 420) {
        return true;
    }

    // Paywall teaser with minimal body
    if p.paywall_markers >= 1 && p.real_words < 65 {
        return true;
    }

    // Nav/menu chrome dominates the document (>72% non-prose noise in a substantial scrape)
    let prose_ratio = (p.real_chars as f64) / (trimmed.len() as f64);
    if trimmed.len() >= 260 && prose_ratio < 0.28 {
        return true;
    }

    // Whole-document Title-Case mega-menu check (e.g., MIT Sloan / Microsoft Support top nav)
    if p.total_words >= 30 && p.overall_cap_ratio >= 0.56 && p.overall_glue_ratio < 0.18 {
        return true;
    }

    false
}

/// High-confidence check safe for shorter persisted excerpts or notebook lines:
/// returns `true` ONLY when explicit nav/auth chrome or Title-Case mega-menu soup dominates
/// with zero real prose sentences (never false-positives on normal short notes or valid excerpts).
pub(super) fn looks_like_raw_nav_chrome_dump(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.len() < 48 {
        return false;
    }
    let p = analyze_prose_profile(trimmed);
    if p.real_sentences >= 1 && p.auth_shell_markers < 2 {
        return false;
    }
    if p.auth_shell_markers >= 2 {
        return true;
    }
    if (p.auth_shell_markers >= 1 || p.nav_markers >= 2) && p.real_sentences == 0 {
        return true;
    }
    if p.total_words >= 20
        && p.real_sentences == 0
        && p.overall_cap_ratio >= 0.58
        && p.overall_glue_ratio < 0.16
    {
        return true;
    }
    false
}

/// Shared substance + nav-chrome gate for all scraped webpage prose (HN, Culture RSS, Scoped Docs).
pub(super) fn gate_webpage_prose(title: &str, prose: Option<&str>) -> bool {
    let Some(body) = prose.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    if is_nav_chrome_or_shell(body) {
        return false;
    }
    super::content_gate::gate_hacker_news_hit(title, Some(body))
}

/// Detects explicit `SKIP:` responses or reflections where the digest model itself diagnosed
/// a nav-chrome-only scrape, missing body text, paywall stub, or off-topic keyword collision.
pub(super) fn reflection_indicates_empty_or_mismatch(reflection: &str) -> Option<&'static str> {
    let trimmed = reflection.trim();
    if trimmed.is_empty() {
        return Some("empty_reflection");
    }
    let norm = normalize_quotes(trimmed);
    let low = norm.to_ascii_lowercase();

    if low.starts_with("skip:") || low == "skip" {
        return Some("explicit_skip");
    }

    const EMPTY_SCRAPE_PHRASES: &[&str] = &[
        "only contains github gist navigation",
        "only captured the ",
        "only contains navigation chrome",
        "navigation chrome",
        "top navigation menu",
        "site navigation and the article header",
        "site's top navigation",
        "none of the actual article",
        "none of the actual script",
        "none of the actual essay",
        "without any of the actual article",
        "no accompanying article text",
        "no actual article text",
        "no actual content here",
        "no actual text here",
        "no actual substance",
        "no real substance",
        "no substance here",
        "nothing substantive to take away",
        "just a title",
        "only contains the bare title",
        "bare title",
        "scraped landing-page copy",
        "scraped landing page copy",
        "paywalled three-sentence teaser",
    ];
    if EMPTY_SCRAPE_PHRASES.iter().any(|p| low.contains(p)) {
        return Some("empty_or_nav_scrape_reflection");
    }

    const KEYWORD_MISMATCH_PHRASES: &[&str] = &[
        "keyword mismatch",
        "irrelevant keyword match",
        "irrelevant search hit",
        "irrelevant, paywalled",
        "clearly matched on the word",
        "just matched on \"",
        "just matched on '",
        "completely unrelated to ",
        "has nothing to do with ",
        "nothing relevant to ",
        "completely irrelevant to ",
        "unrelated keyword match",
    ];
    if KEYWORD_MISMATCH_PHRASES.iter().any(|p| low.contains(p)) {
        return Some("keyword_mismatch_reflection");
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_github_gist_nav_chrome_only_scrape() {
        let gist_chrome = "Skip to content Search Gists Search Gists Sign in Sign up \
            You signed in with another tab or window. Reload to refresh your session. \
            You signed out in another tab or window. Reload to refresh your session. \
            You switched accounts on another tab or window. Reload to refresh your session. \
            Dismiss alert Instantly share code, notes, and snippets. \
            example-user / README.md Created 2 years ago Star 42 Fork 5 Code Revisions 2 Stars 42 Forks 5 Embed Download ZIP";
        assert!(is_nav_chrome_or_shell(gist_chrome));
        assert!(looks_like_raw_nav_chrome_dump(gist_chrome));
        assert!(!gate_webpage_prose(
            "Show HN: Trivial script to spin up a Debian VM",
            Some(gist_chrome)
        ));
    }

    #[test]
    fn rejects_mit_sloan_mega_menu_nav_chrome_scrape() {
        let sloan_chrome = "Topics Data, AI, & Machine Learning Innovation Leadership Managing Technology \
            Marketing Operations Social Responsibility Strategy Workplace, Teams, & Culture All Topics \
            Our Research Big ideas Research Projects AI-Driven Transformation Artificial Intelligence and Business Strategy \
            Responsible AI Strategic Measurement Executive Education Magazine Podcasts Webinars Special Collections \
            Learning for a Living by Example Author December 2019";
        assert!(is_nav_chrome_or_shell(sloan_chrome));
        assert!(looks_like_raw_nav_chrome_dump(sloan_chrome));
        assert!(!gate_webpage_prose(
            "Learning at work is work, and we must make space for it",
            Some(sloan_chrome)
        ));
    }

    #[test]
    fn rejects_microsoft_support_top_nav_chrome_scrape() {
        let ms_chrome = "Skip to main content Support Microsoft 365 Office Microsoft 365 Outlook Microsoft Teams \
            OneDrive Microsoft Copilot OneNote Windows more ... Surface PC Accessories Xbox PC Gaming HoloLens \
            Surface Hub Hardware warranties Account & billing Community forums Microsoft 365 Admins \
            Small Business Portal Developer Education Report a support scam Product safety";
        assert!(is_nav_chrome_or_shell(ms_chrome));
        assert!(looks_like_raw_nav_chrome_dump(ms_chrome));
        assert!(!gate_webpage_prose(
            "Outlook now ignores Windows Default Browser and opens links in Edge",
            Some(ms_chrome)
        ));
    }

    #[test]
    fn rejects_landing_page_cta_shell_and_paywall_teaser() {
        let landing = "Sign in Get started What do you want to work on today? \
            Auto Add your files or connect data sources Sales & Revenue Marketing Customer Analytics Product More \
            Pricing Docs Changelog Blog Login Sign up Free Trial Enterprise Security";
        assert!(is_nav_chrome_or_shell(landing));

        let paywall = "Few artists have defined experimental psych rock like this duo. \
            Subscribe to continue reading this article. Already a subscriber? Sign in to read the rest.";
        assert!(is_nav_chrome_or_shell(paywall));
    }

    #[test]
    fn accepts_real_essays_even_with_short_skip_link_or_site_header() {
        let homebrew_essay = "Skip to the content. Building a Homebrew Video Game Console \
            This post serves as an introduction to a homebrew video game console made from scratch, using a lot of inspiration from retro consoles and modern projects with a unique hardware architecture. \
            Rather than relying on software emulation, the board drives a dedicated tile renderer and audio synthesizer directly over a shared bus with predictable cycle timing. \
            I started this build with almost no formal electronics background and documented each schematic mistake, oscilloscope trace, and timing bug along the way.";
        assert!(!is_nav_chrome_or_shell(homebrew_essay));
        assert!(!looks_like_raw_nav_chrome_dump(homebrew_essay));
        assert!(gate_webpage_prose(
            "Show HN: A retro video game console built from scratch",
            Some(homebrew_essay)
        ));

        let blog_with_header = "Switch to mobile version ExampleBlog.com Menu About Archives Contact Best posts RSS \
            Maybe the Default Settings Are Too High \
            I have been reading long novels aloud for two months and I am only at the end of the first part. \
            Slowing down to match spoken cadence gives imagery and phrasing enough space to register instead of skimming past them. \
            When we treat every enjoyable activity like an inbox to clear, we strip out the exact texture that made it worth doing in the first place.";
        assert!(!is_nav_chrome_or_shell(blog_with_header));
        assert!(!looks_like_raw_nav_chrome_dump(blog_with_header));
        assert!(gate_webpage_prose(
            "Maybe the default settings are too high",
            Some(blog_with_header)
        ));
    }

    #[test]
    fn detects_self_diagnosed_empty_scrapes_and_keyword_mismatches() {
        assert_eq!(
            reflection_indicates_empty_or_mismatch("SKIP: nav chrome only, no article body"),
            Some("explicit_skip")
        );
        assert_eq!(
            reflection_indicates_empty_or_mismatch(
                "The scraped page only contains GitHub Gist navigation chrome and a header, with none of the actual script or documentation text."
            ),
            Some("empty_or_nav_scrape_reflection")
        );
        assert_eq!(
            reflection_indicates_empty_or_mismatch(
                "The scraped text only captured the Microsoft Support site's top navigation menu, with none of the actual article body."
            ),
            Some("empty_or_nav_scrape_reflection")
        );
        assert_eq!(
            reflection_indicates_empty_or_mismatch(
                "This is a keyword mismatch on \"nav\"—it's an embodied AI paper about Vision-and-Language Navigation rather than UI sidebars."
            ),
            Some("keyword_mismatch_reflection")
        );
        assert_eq!(
            reflection_indicates_empty_or_mismatch(
                "This is an arXiv abstract on quantum cryptography that clearly matched on the word \"ping\" and has nothing to do with audio volume."
            ),
            Some("keyword_mismatch_reflection")
        );
        // Real critical reflections must NOT be false-flagged
        assert_eq!(
            reflection_indicates_empty_or_mismatch(
                "The author explains how promotion committees require a written packet of design docs and peer recs, though the post glosses over how smaller teams calibrate levels."
            ),
            None
        );
        assert_eq!(
            reflection_indicates_empty_or_mismatch(
                "Solid breakdown of Firefox 87 changing the default Referrer Policy to strict-origin-when-cross-origin to stop leaking path and query strings."
            ),
            None
        );
    }
}
