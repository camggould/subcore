use super::*;

#[test]
fn find_live_xml_tag_skips_inline_backticks_and_fenced_code() {
    let text = "Without emitting `<studio_delegate>` tag, nothing spawns.\n\
                ```xml\n<studio_delegate title=\"Example\" goal=\"Nope\">demo</studio_delegate>\n```\n\
                <studio_delegate title=\"Real\" goal=\"Wire triggers\">Auditing now</studio_delegate>";
    let idx = find_live_xml_tag(text, "<studio_delegate").expect("must find live tag");
    assert!(text[idx..].starts_with("<studio_delegate title=\"Real\""));
}

#[test]
fn prompt_summary_reports_idle_and_active_evidence() {
    let idle = TurnExecutionEvidence::default();
    assert_eq!(idle.prompt_summary(), "no_tools_or_studio_triggers_ran");

    let active = TurnExecutionEvidence {
        active_studio_running: true,
        cortex_ran_tools: true,
        ..Default::default()
    };
    let summary = active.prompt_summary();
    assert!(summary.contains("studio_already_running=true"));
    assert!(summary.contains("ran_cli_tools=true"));
}
