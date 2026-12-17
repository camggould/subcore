use super::*;

fn temp_db(tag: &str) -> (std::path::PathBuf, EpisodicDb) {
    let dir = std::env::temp_dir().join(format!(
        "subcore_distill_{tag}_{}",
        Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let db = EpisodicDb::open(&dir.join("test.db")).unwrap();
    (dir, db)
}

fn clean_input<'a>(title: &'a str, steps: &'a [StudioStepObservation]) -> StudioRunDistillInput<'a> {
    StudioRunDistillInput {
        title,
        arc_slug: None,
        completed_cleanly: true,
        checkpointed_cleanly: false,
        halted_by_user: false,
        fatigue_aborted: false,
        final_error: None,
        steps,
    }
}

#[test]
fn ignores_successful_grep_outputs_and_transient_single_step_compile_typos() {
    let steps = vec![
        StudioStepObservation {
            step: 1,
            execution_log: "EXEC `grep FAIL: scripts/verify_agent_pr.sh` (exit Some(0), timed_out=false):\nSTDOUT:\nFAIL: hardcoded local user home path found in diff.\nSTDERR:\n".to_string(),
            ..Default::default()
        },
        StudioStepObservation {
            step: 2,
            execution_log: "EXEC `cargo test --lib` (exit Some(101), timed_out=false):\nSTDERR:\nerror[E0425]: cannot find value `foo` in this scope\n --> src/core/atelier.rs:12:5\n".to_string(),
            ..Default::default()
        },
        StudioStepObservation {
            step: 3,
            execution_log: "EXEC `cargo test --lib -- --test-threads=1` (exit Some(0), timed_out=false):\nSTDOUT:\ntest result: ok. 12 passed\n".to_string(),
            ..Default::default()
        },
    ];

    let extracted = extract_failure_lessons(&clean_input("Clean Run", &steps));
    assert!(
        extracted.is_empty(),
        "successful grep + resolved 1-step typo should produce zero lessons, got: {extracted:?}"
    );
}

#[test]
fn extracts_durable_pr_gate_and_sqlite_lock_failures_with_per_run_cap() {
    let steps = vec![
        StudioStepObservation {
            step: 1,
            execution_log: "EXEC `scripts/verify_agent_pr.sh` (exit Some(1), timed_out=false):\nSTDOUT:\nFAIL: oversized file 'src-tauri/src/app/studio.rs' (1635 lines) grew by +142 net lines (> 100 cap).\nFAIL: hardcoded local user home path found in diff.\n".to_string(),
            ..Default::default()
        },
        StudioStepObservation {
            step: 2,
            execution_log: "EXEC `cargo test --lib` (exit Some(101), timed_out=false):\nSTDOUT:\ntest core::atelier::tests::sample ... FAILED\ntest result: FAILED.\nSTDERR:\nError: database is locked\n".to_string(),
            ..Default::default()
        },
        StudioStepObservation {
            step: 3,
            execution_log: "EXEC `git push origin main` (exit Some(1), timed_out=false):\nSTDOUT:\nEXEC BLOCKED (`git push origin main`): Blocked by contribution guardrail: pushing to protected branch main\n".to_string(),
            ..Default::default()
        },
    ];

    let mut input = clean_input("PR Hygiene Run", &steps);
    input.arc_slug = Some("pr-hygiene");
    let extracted = extract_failure_lessons(&input);
    assert_eq!(extracted.len(), MAX_LESSONS_PER_RUN);
    assert_eq!(extracted[0].pattern_key, "repo:guardrail:protected_branch");
    assert_eq!(extracted[1].pattern_key, "repo:verify_pr:home_path");
}

#[test]
fn distills_repeated_or_unresolved_compile_errors_timeouts_and_zsh_missing_cmds() {
    let steps = vec![
        StudioStepObservation {
            step: 1,
            execution_log: "EXEC `cargo check` (exit Some(101), timed_out=false):\nSTDERR:\nerror[E0308]: mismatched types\n --> src/core/studio_distill.rs:44:9\n".to_string(),
            ..Default::default()
        },
        StudioStepObservation {
            step: 2,
            execution_log: "EXEC `cargo check` (exit Some(101), timed_out=false):\nSTDERR:\nerror[E0308]: mismatched types\n --> src/core/studio_distill.rs:51:9\n".to_string(),
            ..Default::default()
        },
        StudioStepObservation {
            step: 3,
            step_error: Some("agy print timeout after 5m0s".to_string()),
            timed_out: true,
            ..Default::default()
        },
    ];

    let input = StudioRunDistillInput {
        title: "Timed Out Run",
        arc_slug: None,
        completed_cleanly: false,
        checkpointed_cleanly: false,
        halted_by_user: false,
        fatigue_aborted: false,
        final_error: Some("agy print timeout after 5m0s"),
        steps: &steps,
    };

    let extracted = extract_failure_lessons(&input);
    assert_eq!(extracted.len(), 2);
    assert_eq!(extracted[0].pattern_key, "studio:step_timeout");
    assert_eq!(extracted[1].pattern_key, "toolchain:rustc:E0308");
    assert!(extracted[1].summary.contains("studio_distill.rs"));

    let zsh_steps = vec![StudioStepObservation {
        step: 1,
        execution_log: "EXEC `rg foo` (exit Some(127), timed_out=false):\nSTDERR:\nzsh:1: command not found: rg\n".to_string(),
        ..Default::default()
    }];
    let zsh_out = extract_failure_lessons(&clean_input("Zsh Missing", &zsh_steps));
    assert_eq!(zsh_out.len(), 1);
    assert_eq!(zsh_out[0].pattern_key, "toolchain:missing_cmd:rg");
    assert!(zsh_out[0].summary.contains("`rg`"));
}

#[test]
fn deduplicates_reinforces_and_caps_auto_lessons_without_evicting_manual_notes() {
    let (dir, db) = temp_db("caps");
    let now = Utc::now();

    let manual_notes = [
        "Beat-locked timeline shaders require integer frame divisors at 30fps.",
        "Reconcile backchannel commitments before flipping studio_status.active false.",
        "Continual energy-based models need inhibitory weight protection during pruning.",
    ];
    for note in manual_notes {
        Atelier::record_craft_lesson(&db, note, Some("craft"), now);
    }

    let step_lock = vec![StudioStepObservation {
        step: 1,
        execution_log: "EXEC `cargo test --lib` (exit Some(101), timed_out=false):\nSTDERR:\ndatabase is locked\n".to_string(),
        ..Default::default()
    }];
    let mut run = clean_input("Run A", &step_lock);
    run.arc_slug = Some("tests");

    let first = distill_and_record_run_lessons(&db, &run, now);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].occurrences, 1);

    let second = distill_and_record_run_lessons(&db, &run, now);
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].occurrences, 2);
    assert!(format_lesson_for_prompt(&second[0]).ends_with("(seen 2x)"));

    for i in 0..12 {
        let steps = vec![StudioStepObservation {
            step: 1,
            execution_log: format!(
                "EXEC `tool_{i} --check` (exit Some(127), timed_out=false):\nSTDERR:\nsh: tool_{i}: command not found\n"
            ),
            ..Default::default()
        }];
        distill_and_record_run_lessons(&db, &clean_input("Flood", &steps), now);
    }

    let state = Atelier::load(&db);
    let auto_count = state
        .craft_lessons
        .iter()
        .filter(|l| l.origin.as_deref() == Some(AUTO_DISTILL_ORIGIN))
        .count();
    let manual_count = state
        .craft_lessons
        .iter()
        .filter(|l| l.origin.is_none())
        .count();

    assert_eq!(auto_count, MAX_AUTO_DISTILLED_LESSONS);
    assert_eq!(
        manual_count, 3,
        "manual <craft_note> lessons must survive auto-distill cap"
    );

    let snap = Atelier::snapshot(&db);
    let selected = select_lessons_for_prompt(&snap.craft_lessons, 6, 3);
    assert_eq!(selected.len(), 6);
    assert_eq!(selected.iter().filter(|l| l.origin.is_none()).count(), 3);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn skips_duplicate_when_manual_craft_note_already_covers_lesson_and_sanitizes_paths() {
    let (dir, db) = temp_db("manual_dedup");
    let now = Utc::now();

    Atelier::record_craft_lesson(
        &db,
        "Rust unit tests hit SQLite lock contention; always run cargo test --lib -- --test-threads=1.",
        Some("manual"),
        now,
    );

    let steps = vec![StudioStepObservation {
        step: 1,
        execution_log: "EXEC `cargo test --lib` (exit Some(101), timed_out=false):\nSTDERR:\ndatabase is locked\n".to_string(),
        ..Default::default()
    }];
    let recorded = distill_and_record_run_lessons(&db, &clean_input("Dup Check", &steps), now);
    assert!(recorded.is_empty(), "should not duplicate an existing manual <craft_note>");
    assert_eq!(Atelier::load(&db).craft_lessons.len(), 1);

    let fake_home = concat!("/", "Users", "/", "demo", "/project/src/main.rs");
    let raw = format!("\x1b[31mError\x1b[0m at {fake_home}   failed\nline two");
    assert_eq!(
        sanitize_lesson_text(&raw),
        "Error at ~/project/src/main.rs failed line two"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
