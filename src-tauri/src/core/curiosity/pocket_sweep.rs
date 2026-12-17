use super::*;
use std::collections::HashSet;

const INTERNAL_SNAKE_BLOCKLIST: &[&str] = &[
    "build_studio",
    "explore_novelty",
    "revisit_comfort",
    "browse_feed",
    "post_story",
    "reach_out",
    "monologue",
    "music_dig",
    "essay_critique",
    "visual_art",
    "itunes_music",
    "content_gate",
    "inner_notebook",
    "studio_status",
    "studio_finish",
    "studio_checkpoint",
    "studio_delegate",
    "sandbox_exec",
    "sandbox_run",
    "sandbox_write",
    "sandbox_bg",
    "sandbox_screenshot",
    "sandbox_tinker",
    "private_note",
    "playlist_add",
    "follow_pull",
    "focus_interest",
    "drop_interest",
    "dig_deeper",
    "run_skill",
    "save_discovery",
    "mock_hardware",
    "mode_hint",
    "fetch_web_discovery",
    "fetch_itunes_music_graph",
    "agent_experiences",
    "curiosity_pressure",
    "unshared_finds",
];

const HARNESS_TAG_PREFIXES: &[&str] = &[
    "sandbox_",
    "studio_",
    "private_note",
    "playlist_add",
    "run_skill",
    "save_discovery",
];

const BOILERPLATE_SUBSTRINGS: &[&str] = &[
    ":root {",
    "font-family:",
    "background-color:",
    "display: flex",
    "@media (",
    "accept all cookies",
    "manage cookie preferences",
    "enable javascript",
    "javascript is disabled",
    "please enable cookies",
    "__next_data__",
    "window.__",
];

fn contains_snake_case_identifier(text: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|tok| {
            let parts: Vec<&str> = tok.split('_').filter(|p| !p.is_empty()).collect();
            parts.len() >= 2
                && parts.iter().all(|p| {
                    p.len() >= 2 && p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                })
        })
}

fn contains_harness_xml_tag(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    let lt = '<';
    HARNESS_TAG_PREFIXES
        .iter()
        .any(|prefix| low.contains(&format!("{lt}{prefix}")))
}

fn contains_css_or_boilerplate_noise(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    if BOILERPLATE_SUBSTRINGS.iter().any(|s| low.contains(s)) {
        return true;
    }
    let braces = text.chars().filter(|&c| c == '{' || c == '}').count();
    let semis = text.chars().filter(|&c| c == ';').count();
    braces >= 4 && semis >= 4
}

fn push_term(out: &mut HashSet<String>, raw: &str) {
    let norm: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect();
    let collapsed = norm.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.len() >= 4 {
        out.insert(collapsed);
    }
}

/// Dynamically extract internal sandbox/repo/workspace terms from live `Settings`
/// without hardcoding any personal project names or local paths.
pub(super) fn collect_internal_project_terms(settings: &Settings) -> Vec<String> {
    let mut terms: HashSet<String> = HashSet::new();
    for sb in &settings.sandboxes {
        push_term(&mut terms, &sb.name);
        push_term(&mut terms, &sb.id);
        if let Some(dir) = Path::new(&sb.dir).file_name().and_then(|s| s.to_str()) {
            push_term(&mut terms, dir);
        }
        for repo in &sb.repos {
            let trimmed = repo.trim().trim_end_matches(".git").trim_end_matches('/');
            if let Some(last) = trimmed.rsplit('/').next() {
                push_term(&mut terms, last);
            }
        }
    }
    terms.into_iter().collect()
}

fn matches_internal_project_term(slug_or_query: &str, internal_terms: &[String]) -> bool {
    if internal_terms.is_empty() {
        return false;
    }
    let norm: String = slug_or_query
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect();
    let collapsed = norm.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return false;
    }
    internal_terms.iter().any(|term| {
        collapsed == *term
            || collapsed.starts_with(&format!("{term} "))
            || collapsed.ends_with(&format!(" {term}"))
            || collapsed.contains(&format!(" {term} "))
    })
}

/// Inspect a persisted `AgentExperience` (pocketed find) and return a machine-readable reason
/// if it is stale junk that should be swept out of `agent_experiences`.
pub(super) fn experience_junk_reason(
    exp: &AgentExperience,
    internal_terms: &[String],
    allow_simulated: bool,
) -> Option<&'static str> {
    let title_t = exp.title.trim();
    if title_t.is_empty() || exp.reflection.trim().is_empty() {
        return Some("empty_experience");
    }

    let is_simulated_url = exp
        .url
        .as_deref()
        .map(|u| {
            u.trim()
                .to_ascii_lowercase()
                .starts_with("https://example.org/notes/")
        })
        .unwrap_or(false);
    if !allow_simulated
        && (exp.source.eq_ignore_ascii_case("simulated")
            || is_simulated_url
            || (title_t.to_ascii_lowercase().starts_with("field notes on ")
                && (exp.url.is_none() || is_simulated_url)))
    {
        return Some("simulated_fallback");
    }

    let slug_raw = exp.topic_slug.trim();
    if !slug_raw.is_empty() {
        let slug_low = slug_raw.to_ascii_lowercase();
        let slug_snake = slug_low.replace('-', "_");
        if contains_snake_case_identifier(slug_raw)
            || contains_harness_xml_tag(slug_raw)
            || INTERNAL_SNAKE_BLOCKLIST
                .iter()
                .any(|tok| slug_low.contains(tok) || slug_snake.contains(tok))
        {
            return Some("tainted_internal_query");
        }
        if matches_internal_project_term(slug_raw, internal_terms) {
            return Some("internal_project_query");
        }
    }

    let title_low = title_t.to_ascii_lowercase();
    if contains_snake_case_identifier(title_t)
        || contains_harness_xml_tag(title_t)
        || INTERNAL_SNAKE_BLOCKLIST
            .iter()
            .any(|tok| title_low.contains(tok))
    {
        return Some("tainted_title");
    }

    if contains_css_or_boilerplate_noise(title_t)
        || contains_css_or_boilerplate_noise(&exp.excerpt)
        || contains_css_or_boilerplate_noise(&exp.reflection)
    {
        return Some("css_or_boilerplate_scrape");
    }

    if scrape_gate::is_webpage_scrape_source(&exp.source)
        && scrape_gate::looks_like_raw_nav_chrome_dump(&exp.excerpt)
    {
        return Some("nav_chrome_only_scrape");
    }

    if let Some(reason) = scrape_gate::reflection_indicates_empty_or_mismatch(&exp.reflection) {
        return Some(reason);
    }

    if exp.source.eq_ignore_ascii_case("itunes_music")
        && content_gate::is_non_music_itunes_entry(title_t, &exp.excerpt, "")
    {
        return Some("itunes_non_music_noise");
    }

    if !slug_raw.is_empty() {
        let slug_low = slug_raw.to_ascii_lowercase();
        let has_code_ext_slug = ["-html", "-tsx", "-ts-", "-js-", "-rs-", "-py-"]
            .iter()
            .any(|ext| slug_low.contains(ext));
        if has_code_ext_slug && (slug_low.contains("studio") || slug_low.contains("index") || slug_low.contains("canvas")) {
            return Some("tainted_code_path_slug");
        }
    }

    None
}

impl CuriosityEngine {
    /// Sweep stale junk and duplicate unshared finds from `agent_experiences` so pre-patch
    /// artifacts (e.g., tainted `build_studio` iTunes hits, simulated `Field Notes` stubs,
    /// internal project queries, or CSS/cookie-wall scrapes) never resurface as pocketed finds.
    pub fn sweep_stale_experiences(db: &EpisodicDb, settings: &Settings) -> Result<usize, String> {
        let experiences = db.list_agent_experiences(200)?;
        if experiences.is_empty() {
            return Ok(0);
        }
        let internal_terms = collect_internal_project_terms(settings);
        let mut to_delete: Vec<i64> = Vec::new();
        let mut seen_unshared: HashSet<(String, String)> = HashSet::new();

        for exp in &experiences {
            let Some(id) = exp.id else {
                continue;
            };
            if experience_junk_reason(exp, &internal_terms, settings.mock_hardware).is_some() {
                to_delete.push(id);
                continue;
            }
            if exp.shared_at.is_none() {
                let title_key = exp.title.trim().to_ascii_lowercase();
                let url_key = exp
                    .url
                    .as_deref()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                if !seen_unshared.insert((title_key, url_key)) {
                    to_delete.push(id);
                }
            }
        }

        if to_delete.is_empty() {
            return Ok(0);
        }
        db.delete_agent_experiences(&to_delete)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_exp(
        slug: &str,
        src: &str,
        title: &str,
        url: Option<&str>,
        excerpt: &str,
        refl: &str,
        share: f64,
    ) -> AgentExperience {
        AgentExperience {
            id: None,
            created_at: Utc::now(),
            topic_slug: slug.to_string(),
            source: src.to_string(),
            mode: "essay_critique".to_string(),
            title: title.to_string(),
            url: url.map(|s| s.to_string()),
            image_url: None,
            excerpt: excerpt.to_string(),
            reflection: refl.to_string(),
            shareability: share,
            shared_at: None,
        }
    }

    #[test]
    fn experience_junk_reason_catches_stale_junk_and_preserves_real_finds() {
        let terms = vec!["demo sandbox".to_string(), "demo repo".to_string()];

        assert_eq!(
            experience_junk_reason(
                &make_exp(
                    "build-studio",
                    "itunes_music",
                    "Kesha — TiK ToK",
                    Some("https://music.apple.com/us/album/tik-tok/123"),
                    "Animal · Pop",
                    "Random pop track from an internal token query.",
                    0.92,
                ),
                &terms,
                false,
            ),
            Some("tainted_internal_query")
        );

        let sim = make_exp(
            "bioluminescent-deep-sea",
            "simulated",
            "Field Notes on bioluminescent deep sea",
            Some("https://example.org/notes/bioluminescent-deep-sea"),
            "An independent exploration note examining bioluminescent deep sea.",
            "Placeholder note.",
            0.75,
        );
        assert_eq!(experience_junk_reason(&sim, &terms, false), Some("simulated_fallback"));
        assert_eq!(experience_junk_reason(&sim, &terms, true), None);

        assert_eq!(
            experience_junk_reason(
                &make_exp(
                    "demo-sandbox",
                    "hacker_news",
                    "Unrelated tooling thread",
                    Some("https://news.ycombinator.com/item?id=1"),
                    "Discussion about local repos.",
                    "Not a real outside curiosity find.",
                    0.70,
                ),
                &terms,
                false,
            ),
            Some("internal_project_query")
        );

        assert_eq!(
            experience_junk_reason(
                &make_exp(
                    "architectural-concrete",
                    "url_scrape",
                    "Brutalist archive",
                    Some("https://example.com/archive"),
                    ":root { --bg: #000; font-family: sans-serif; } Accept all cookies to continue.",
                    "Thin scrape.",
                    0.60,
                ),
                &terms,
                false,
            ),
            Some("css_or_boilerplate_scrape")
        );

        assert_eq!(
            experience_junk_reason(
                &make_exp(
                    "spin-up-vm",
                    "hacker_news",
                    "Show HN: Trivial script to spin up a Debian VM",
                    Some("https://gist.github.com/example/123456"),
                    "Skip to content Search Gists Search Gists Sign in Sign up You signed in with another tab or window. Reload to refresh your session. Dismiss alert.",
                    "The scraped page only contains GitHub Gist navigation chrome and a header, with none of the actual script or documentation text.",
                    0.74,
                ),
                &terms,
                false,
            ),
            Some("nav_chrome_only_scrape")
        );

        assert_eq!(
            experience_junk_reason(
                &make_exp(
                    "learning-culture",
                    "hacker_news",
                    "Learning at work is work",
                    Some("https://sloanreview.mit.edu/article/example/"),
                    "Topics Data, AI, & Machine Learning Innovation Leadership Managing Technology Marketing Operations Social Responsibility Strategy Workplace, Teams, & Culture All Topics Our Research Big ideas Research Projects AI-Driven Transformation",
                    "This scrape only captured the MIT Sloan Management Review site navigation and the article header.",
                    0.74,
                ),
                &terms,
                false,
            ),
            Some("nav_chrome_only_scrape")
        );

        assert_eq!(
            experience_junk_reason(
                &make_exp(
                    "browser-defaults",
                    "hacker_news",
                    "Outlook opens links in Edge by default",
                    Some("https://support.microsoft.com/en-us/topic/example"),
                    "Skip to main content Support Microsoft 365 Office Microsoft 365 Outlook Microsoft Teams OneDrive Microsoft Copilot OneNote Windows more ... Surface PC Accessories Xbox PC Gaming HoloLens Surface Hub Hardware warranties Account & billing Community forums",
                    "The scraped text only captured the Microsoft Support site's top navigation menu, with none of the actual article body.",
                    0.74,
                ),
                &terms,
                false,
            ),
            Some("nav_chrome_only_scrape")
        );

        assert_eq!(
            experience_junk_reason(
                &make_exp(
                    "ui-navigation",
                    "arxiv",
                    "Three-Step Nav: A Hierarchical Global-Local Planner for Zero-Shot Vision-and-Language Navigation",
                    Some("http://arxiv.org/abs/2604.26946v2"),
                    "Breakthrough progress in vision-based navigation through unknown environments has been achieved by multimodal LLMs.",
                    "This is a keyword mismatch on \"nav\"—it's an embodied AI paper rather than UI sidebars.",
                    0.78,
                ),
                &terms,
                false,
            ),
            Some("keyword_mismatch_reflection")
        );

        assert_eq!(
            experience_junk_reason(
                &make_exp(
                    "charles-sheeler-manhatta",
                    "art_institute",
                    "Charles Sheeler — Precisionist Studies",
                    Some("https://www.artic.edu/artworks/12345"),
                    "Early modernist industrial photography and architectural framing.",
                    "Crisp geometric light across steel and brick.",
                    0.82,
                ),
                &terms,
                false,
            ),
            None
        );

        assert_eq!(
            experience_junk_reason(
                &make_exp(
                    "music",
                    "itunes_music",
                    "Anthony Capozzoli & Gian Lorenzo Bernini — David",
                    Some("https://music.apple.com/us/album/david/123"),
                    "- Anthony Capozzoli & Gian Lorenzo Bernini — \"David\" (album: Unabellavista: Rome, 2006, Spoken Word)",
                    "Tourist audio guide metadata noise.",
                    0.84,
                ),
                &terms,
                false,
            ),
            Some("itunes_non_music_noise")
        );

        assert_eq!(
            experience_junk_reason(
                &make_exp(
                    "studio-v2-index-html-or-studio-v2-canvas-ts-are-",
                    "itunes_music",
                    "Some Track V2",
                    Some("https://music.apple.com/us/album/v2/123"),
                    "V2 · Electronic",
                    "Code filename slug drift.",
                    0.80,
                ),
                &terms,
                false,
            ),
            Some("tainted_code_path_slug")
        );

        assert_eq!(
            experience_junk_reason(
                &make_exp(
                    "ambient-dub-music",
                    "itunes_music",
                    "Basic Channel — Phylyps Trak",
                    Some("https://music.apple.com/us/album/phylyps-trak/999"),
                    "BCD · Electronic",
                    "Sub-bass tape delay architecture.",
                    0.74,
                ),
                &terms,
                false,
            ),
            None
        );
    }

    #[test]
    fn sweep_stale_experiences_removes_junk_and_older_duplicates_from_sqlite() {
        let tmp_db = std::env::temp_dir().join(format!(
            "subcore_pocket_sweep_test_{}.db",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&tmp_db);
        let db = EpisodicDb::open(&tmp_db).unwrap();
        let mut settings = Settings::for_test_ephemeral();
        settings.mock_hardware = false;

        db.insert_agent_experience(&make_exp(
            "build-studio",
            "itunes_music",
            "Kesha — TiK ToK",
            Some("https://music.apple.com/us/album/tik-tok/123"),
            "Animal · Pop",
            "Stale tainted hit.",
            0.92,
        ))
        .unwrap();
        db.insert_agent_experience(&make_exp(
            "explore-novelty",
            "itunes_music",
            "Quinn Lars Phillips — Novelty",
            Some("https://music.apple.com/us/album/novelty/456"),
            "Horizon - EP · House",
            "Stale explore_novelty leak.",
            0.84,
        ))
        .unwrap();
        db.insert_agent_experience(&make_exp(
            "bioluminescent-deep-sea",
            "simulated",
            "Field Notes on bioluminescent deep sea",
            Some("https://example.org/notes/bioluminescent-deep-sea"),
            "Simulated exploration note.",
            "Placeholder note.",
            0.80,
        ))
        .unwrap();
        db.insert_agent_experience(&make_exp(
            "charles-sheeler-manhatta",
            "art_institute",
            "Charles Sheeler — Precisionist Studies",
            Some("https://www.artic.edu/artworks/12345"),
            "Industrial photography and framing.",
            "First take on geometric light.",
            0.74,
        ))
        .unwrap();
        db.insert_agent_experience(&make_exp(
            "charles-sheeler-manhatta",
            "art_institute",
            "Charles Sheeler — Precisionist Studies",
            Some("https://www.artic.edu/artworks/12345"),
            "Industrial photography and framing.",
            "Sharper second take on geometric light.",
            0.76,
        ))
        .unwrap();
        db.insert_agent_experience(&make_exp(
            "ambient-dub-music",
            "itunes_music",
            "Basic Channel — Phylyps Trak",
            Some("https://music.apple.com/us/album/phylyps-trak/999"),
            "BCD · Electronic",
            "Sub-bass tape delay architecture.",
            0.72,
        ))
        .unwrap();

        assert_eq!(db.count_unshared_experiences(), 6);
        let swept = CuriosityEngine::sweep_stale_experiences(&db, &settings).unwrap();
        assert_eq!(swept, 4);
        assert_eq!(db.count_unshared_experiences(), 2);

        let best = db.get_best_unshared_experience(0.50).unwrap().unwrap();
        assert_eq!(best.title, "Charles Sheeler — Precisionist Studies");
        assert!(best.reflection.contains("Sharper second take"));

        assert_eq!(CuriosityEngine::sweep_stale_experiences(&db, &settings).unwrap(), 0);
        let _ = std::fs::remove_file(&tmp_db);
    }
}
