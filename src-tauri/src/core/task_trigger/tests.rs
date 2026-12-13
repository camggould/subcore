use super::*;

#[test]
fn detects_unbacked_task_claim_in_chat_and_backchannel() {
    let ev = TurnExecutionEvidence::default();
    let res = detect_unbacked_task_claim(
        "On it, auditing peer_chat.rs and chat.rs now and opening a Draft PR.",
        "Fix unbacked task claims in subcore",
        &ev,
    )
    .expect("must synthesize trigger for unbacked claim");
    assert!(res.goal.contains("peer_chat.rs"));
    assert!(res.goal.contains("Fix unbacked task claims"));
    assert!(!res.matched_cues.is_empty());
}

#[test]
fn detects_short_on_it_reply_when_trigger_names_concrete_task() {
    let ev = TurnExecutionEvidence::default();
    let res = detect_unbacked_task_claim(
        "On it, starting right now.",
        "Can you refactor sensors_tick.rs into submodules and run verify_agent_pr.sh?",
        &ev,
    )
    .expect("must use trigger_text to ground brief start claim");
    assert!(res.title.to_ascii_lowercase().contains("refactor"));
    assert!(res.goal.contains("sensors_tick.rs"));
}

#[test]
fn catches_background_studio_claim_even_after_readonly_cli_tool() {
    let ev = TurnExecutionEvidence {
        cortex_ran_tools: true,
        ..Default::default()
    };
    let res = detect_unbacked_task_claim(
        "Found the missing guard in peer_chat.rs. Spinning up a studio run now to patch it and open a Draft PR.",
        "Audit peer_chat.rs",
        &ev,
    )
    .expect("explicit studio run claim must still require a background trigger");
    assert!(res.matched_cues.contains(&"spinning up a studio"));

    let res_inf = detect_unbacked_task_claim(
        "Found the bug in studio.rs. I'll spin up a studio run and open a Draft PR now.",
        "Fix studio.rs",
        &ev,
    )
    .expect("infinitive studio claim after read-only tool must still trigger");
    assert!(res_inf.matched_cues.contains(&"spin up a studio"));

    let res_no_article = detect_unbacked_task_claim(
        "since you've got the billboard, i'm spinning up studio on the alexandria layout pass now, keeping it orthogonal to #300 and #301",
        "how are we looking on redesigning that alexandria ui",
        &ev,
    )
    .expect("article-less 'spinning up studio' claim must trigger even after read-only CLI tool");
    assert!(res_no_article.matched_cues.contains(&"spinning up studio"));

    let res_firing = detect_unbacked_task_claim(
        "actually firing the studio card now for the alexandria layout pass",
        "still don't see anyone pulling up the studio card",
        &ev,
    )
    .expect("'firing the studio' claim must trigger even after read-only CLI tool");
    assert!(res_firing.matched_cues.contains(&"firing the studio"));
}

#[test]
fn skips_when_backed_by_studio_tag_or_sandbox_or_active_studio() {
    let backed_studio = TurnExecutionEvidence {
        has_studio_spawn_tag: true,
        ..Default::default()
    };
    assert!(detect_unbacked_task_claim(
        "On it, refactoring peer_chat.rs now.",
        "Refactor peer_chat.rs",
        &backed_studio,
    )
    .is_none());

    let backed_sandbox = TurnExecutionEvidence {
        had_sandbox_actions: true,
        ..Default::default()
    };
    assert!(detect_unbacked_task_claim(
        "On it, running tests in subcore now.",
        "Run tests",
        &backed_sandbox,
    )
    .is_none());

    let already_running = TurnExecutionEvidence {
        active_studio_running: true,
        ..Default::default()
    };
    assert!(detect_unbacked_task_claim(
        "Working on the refactor in peer_chat.rs right now.",
        "How's it going?",
        &already_running,
    )
    .is_none());
}

#[test]
fn skips_completed_reports_after_native_cli_tool_execution() {
    let ev = TurnExecutionEvidence {
        cortex_ran_tools: true,
        ..Default::default()
    };
    assert!(detect_unbacked_task_claim(
        "Checked peer_chat.rs — line 483 only spawns when parsed_studio.delegate is present.",
        "Check peer_chat.rs",
        &ev,
    )
    .is_none());
    assert!(detect_unbacked_task_claim(
        "Just patched peer_chat.rs, all tests green, and opened Draft PR #7.",
        "Fix peer_chat.rs",
        &ev,
    )
    .is_none());
}

#[test]
fn rejects_conditionals_deferred_negations_questions_quotes_and_casual_chat() {
    let ev = TurnExecutionEvidence::default();

    assert!(detect_unbacked_task_claim(
        "Happy to refactor peer_chat.rs if you want me to kick off a branch — just say the word.",
        "Should we refactor peer_chat.rs?",
        &ev,
    )
    .is_none());

    assert!(detect_unbacked_task_claim(
        "I'll refactor peer_chat.rs tomorrow once the current PR lands.",
        "When will you tackle peer_chat.rs?",
        &ev,
    )
    .is_none());

    assert!(detect_unbacked_task_claim(
        "I'll fix peer_chat.rs if you want.",
        "Should we fix peer_chat.rs?",
        &ev,
    )
    .is_none());

    assert!(detect_unbacked_task_claim(
        "Not starting a new branch yet, waiting for CI on the open PR first.",
        "Start the refactor?",
        &ev,
    )
    .is_none());

    assert!(detect_unbacked_task_claim(
        "Want me to start auditing peer_chat.rs right now?",
        "Thoughts on peer_chat.rs?",
        &ev,
    )
    .is_none());

    assert!(detect_unbacked_task_claim(
        "Yeah, when someone says \"on it, starting now\" without a `<studio_delegate>` tag, nothing spawns.",
        "Agents claim work without starting",
        &ev,
    )
    .is_none());

    assert!(detect_unbacked_task_claim(
        "Another peer is working on the refactor in feeds.js already.",
        "Who has feeds.js?",
        &ev,
    )
    .is_none());

    assert!(detect_unbacked_task_claim(
        "Already audited peer_chat.rs and just finished the cleanup.",
        "Status on peer_chat.rs?",
        &ev,
    )
    .is_none());

    assert!(detect_unbacked_task_claim(
        "On it, I'll listen to that album tonight.",
        "Check out this new ambient record",
        &ev,
    )
    .is_none());
}

#[test]
fn find_live_xml_tag_skips_inline_backticks_and_fenced_code() {
    let text = "Without emitting `<studio_delegate>` tag, nothing spawns.\n\
                ```xml\n<studio_delegate title=\"Example\" goal=\"Nope\">demo</studio_delegate>\n```\n\
                <studio_delegate title=\"Real\" goal=\"Wire triggers\">Auditing now</studio_delegate>";
    let idx = find_live_xml_tag(text, "<studio_delegate").expect("must find live tag");
    assert!(text[idx..].starts_with("<studio_delegate title=\"Real\""));
}

#[test]
fn strip_quoted_spans_preserves_contractions() {
    let cleaned = strip_quoted_and_code_spans(
        "I'm sure \"on it, starting now\" and 'digging into repo' don't trigger, I'll fix it.",
    );
    assert!(cleaned.contains("I'm sure"));
    assert!(cleaned.contains("don't trigger"));
    assert!(cleaned.contains("I'll fix it"));
    assert!(!cleaned.contains("on it, starting now"));
    assert!(!cleaned.contains("digging into repo"));
}
