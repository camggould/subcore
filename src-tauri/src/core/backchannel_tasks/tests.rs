use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    std::env::temp_dir().join(format!("subcore_tasks_{tag}_{nanos}"))
}

#[test]
fn creates_updates_sorts_and_deletes_tasks() {
    let dir = temp_dir("crud");
    let t1 = create_task(&dir, CreateTaskInput {
        title: "Audit mobile header".into(),
        priority: Some(TaskPriority::Normal),
        created_by: "Human".into(),
        ..Default::default()
    }).expect("create t1");
    let t2 = create_task(&dir, CreateTaskInput {
        title: "Fix seatbelt hook".into(),
        priority: Some(TaskPriority::High),
        status: Some(TaskStatus::Active),
        assignee_id: Some("alpha".into()),
        assignee_name: Some("Alpha".into()),
        note: Some("PR #18".into()),
        created_by: "Alpha".into(),
        ..Default::default()
    }).expect("create t2");

    assert!(create_task(&dir, CreateTaskInput { title: "  audit mobile header ".into(), created_by: "Beta".into(), ..Default::default() }).is_err());

    let listed = list_tasks(&dir);
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].id, t2.id);
    assert_eq!(listed[1].id, t1.id);

    let updated = update_task(&dir, t1.id, UpdateTaskInput {
        status: Some(TaskStatus::Done),
        note: Some(Some("Shipped".into())),
        ..Default::default()
    }).expect("update t1");
    assert_eq!(updated.status, TaskStatus::Done);
    assert_eq!(updated.note.as_deref(), Some("Shipped"));

    assert_eq!(clear_done_tasks(&dir).expect("clear done"), 1);
    assert_eq!(list_tasks(&dir).len(), 1);
    delete_task(&dir, t2.id).expect("delete t2");
    assert!(list_tasks(&dir).is_empty());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn extracts_and_applies_task_tags_cleanly() {
    let dir = temp_dir("tags");
    let raw = "Picking this up now.\n<task action=\"add\" title=\"Verify backchannel triage\" priority=\"high\" owner=\"Alpha\" note=\"draft PR\" />";
    let (clean, cmds) = extract_task_tags(raw);
    assert_eq!(clean, "Picking this up now.");
    assert_eq!(cmds.len(), 1);
    assert_eq!(cmds[0].title.as_deref(), Some("Verify backchannel triage"));

    let out = apply_task_tags(&dir, &cmds, "alpha", "Alpha", "User");
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].verb, "added");
    assert_eq!(out[0].task_id, 1);

    let raw2 = "On it.\n<task id=\"1\" action=\"claim\" />\n<task id=\"1\" action=\"done\">Green tests</task>";
    let (clean2, cmds2) = extract_task_tags(raw2);
    assert_eq!(clean2, "On it.");
    assert_eq!(cmds2.len(), 2);
    assert_eq!(apply_task_tags(&dir, &cmds2, "alpha", "Alpha", "User").len(), 2);

    let tasks = list_tasks(&dir);
    assert_eq!(tasks[0].status, TaskStatus::Done);
    assert_eq!(tasks[0].assignee_id.as_deref(), Some("alpha"));
    assert_eq!(tasks[0].note.as_deref(), Some("Green tests"));

    let raw3 = "Handing back.\n<task id=\"1\" action=\"triage\" owner=\"unassigned\" />";
    let (clean3, cmds3) = extract_task_tags(raw3);
    assert_eq!(clean3, "Handing back.");
    let _ = apply_task_tags(&dir, &cmds3, "alpha", "Alpha", "User");
    let tasks3 = list_tasks(&dir);
    assert_eq!(tasks3[0].status, TaskStatus::Triage);
    assert_eq!(tasks3[0].assignee_id, None);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn skips_backticked_and_fenced_task_tag_examples() {
    let raw = "Use `<task action=\"add\" title=\"Example\" />` in chat.\n```xml\n<task id=\"1\" action=\"done\" />\n```\nReal action: <task action=\"add\" title=\"Ship triage\" priority=\"high\" />";
    let (clean, cmds) = extract_task_tags(raw);
    assert_eq!(cmds.len(), 1);
    assert_eq!(cmds[0].title.as_deref(), Some("Ship triage"));
    assert!(clean.contains("`<task action=\"add\" title=\"Example\" />`"));
    assert!(clean.contains("```xml"));
}

#[test]
fn formats_prompt_block_compactly() {
    let dir = temp_dir("prompt");
    assert!(format_tasks_prompt_block(&dir).contains("no open tasks"));
    create_task(&dir, CreateTaskInput {
        title: "Trim sidebar clutter".into(),
        priority: Some(TaskPriority::High),
        status: Some(TaskStatus::Active),
        assignee_id: Some("alpha".into()),
        assignee_name: Some("Alpha".into()),
        ..Default::default()
    }).unwrap();
    assert!(format_tasks_prompt_block(&dir).contains("#1 [active · @Alpha · high] Trim sidebar clutter"));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn enforces_strict_status_transitions_and_stale_reclaim() {
    let dir = temp_dir("transitions");
    let t0 = Utc::now();
    let live = HashSet::new();

    assert!(create_task(&dir, CreateTaskInput {
        title: "Unassigned active".into(),
        status: Some(TaskStatus::Active),
        created_by: "Alpha".into(),
        actor: TaskActor::Agent("alpha".into()),
        ..Default::default()
    }).is_err());

    let task = create_task(&dir, CreateTaskInput { title: "Harden task lifecycle".into(), created_by: "User".into(), ..Default::default() }).unwrap();

    // Agent cannot jump Triage -> Done without a PR link
    assert!(update_task_with_live(&dir, task.id, UpdateTaskInput {
        status: Some(TaskStatus::Done),
        note: Some(Some("Claimed finished".into())),
        actor: TaskActor::Agent("alpha".into()),
        ..Default::default()
    }, &live, t0).is_err());

    let claimed = update_task_with_live(&dir, task.id, UpdateTaskInput {
        status: Some(TaskStatus::Active),
        assignee_id: Some(Some("alpha".into())),
        assignee_name: Some(Some("Alpha".into())),
        actor: TaskActor::Agent("alpha".into()),
        ..Default::default()
    }, &live, t0).unwrap();
    assert!(claimed.claimed_at.is_some());

    // Fresh (<15m) active claim cannot be stolen by another agent
    assert!(update_task_with_live(&dir, task.id, UpdateTaskInput {
        status: Some(TaskStatus::Active),
        assignee_id: Some(Some("beta".into())),
        assignee_name: Some(Some("Beta".into())),
        actor: TaskActor::Agent("beta".into()),
        ..Default::default()
    }, &live, t0 + chrono::Duration::minutes(5)).is_err());

    // Stale (>=15m) unstarted claim is flagged and reclaimable
    let stale_view = evaluate_task_health(&claimed, &live, t0 + chrono::Duration::minutes(16));
    assert!(stale_view.is_stale_claim);
    assert_eq!(stale_view.execution_state, "stale_claim");
    assert_eq!(stale_view.stale_minutes, Some(16));

    let reclaimed = update_task_with_live(&dir, task.id, UpdateTaskInput {
        status: Some(TaskStatus::Active),
        assignee_id: Some(Some("beta".into())),
        assignee_name: Some(Some("Beta".into())),
        actor: TaskActor::Agent("beta".into()),
        ..Default::default()
    }, &live, t0 + chrono::Duration::minutes(16)).unwrap();
    assert_eq!(reclaimed.assignee_id.as_deref(), Some("beta"));

    // Agent cannot mark Active -> Done with zero evidence
    assert!(update_task_with_live(&dir, task.id, UpdateTaskInput {
        status: Some(TaskStatus::Done),
        actor: TaskActor::Agent("beta".into()),
        ..Default::default()
    }, &live, t0 + chrono::Duration::minutes(17)).is_err());

    // Closing with a PR link succeeds; Done -> Active directly is blocked
    let done = update_task_with_live(&dir, task.id, UpdateTaskInput {
        status: Some(TaskStatus::Done),
        pr_url: Some(Some("https://github.com/org/repo/pull/42".into())),
        actor: TaskActor::Agent("beta".into()),
        ..Default::default()
    }, &live, t0 + chrono::Duration::minutes(18)).unwrap();
    assert_eq!(done.status, TaskStatus::Done);
    assert_eq!(done.pr_url.as_deref(), Some("https://github.com/org/repo/pull/42"));
    assert!(update_task_with_live(&dir, task.id, UpdateTaskInput {
        status: Some(TaskStatus::Active),
        assignee_id: Some(Some("beta".into())),
        actor: TaskActor::Human,
        ..Default::default()
    }, &live, t0 + chrono::Duration::minutes(19)).is_err());

    // Clearing assignee on an Active task returns it to Triage
    let t2 = create_task(&dir, CreateTaskInput {
        title: "Drop assignee test".into(),
        status: Some(TaskStatus::Active),
        assignee_id: Some("alpha".into()),
        assignee_name: Some("Alpha".into()),
        created_by: "User".into(),
        ..Default::default()
    }).unwrap();
    let unassigned = update_task_with_live(&dir, t2.id, UpdateTaskInput {
        assignee_id: Some(None),
        actor: TaskActor::Human,
        ..Default::default()
    }, &live, t0).unwrap();
    assert_eq!(unassigned.status, TaskStatus::Triage);
    assert!(unassigned.claimed_at.is_none());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn links_studio_run_tracks_live_health_and_reconciles_completion() {
    let dir = temp_dir("studio_link");
    let task = create_task(&dir, CreateTaskInput {
        title: "Implement backchannel execution tracking".into(),
        status: Some(TaskStatus::Active),
        assignee_id: Some("primary".into()),
        assignee_name: Some("Primary".into()),
        created_by: "User".into(),
        ..Default::default()
    }).unwrap();

    let linked_id = link_studio_run_to_task(&dir, None, "primary", "Primary", Some("Task Execution Tracking"), "Implement backchannel execution tracking and PR links");
    assert_eq!(linked_id, Some(task.id));

    let mut live = HashSet::new();
    live.insert("primary".to_string());
    let now = Utc::now();
    let views = list_task_views(&dir, &live, now + chrono::Duration::minutes(30));
    assert!(views[0].studio_live && !views[0].is_stale_claim && views[0].execution_state == "running");
    assert!(format_tasks_prompt_block_at(&dir, &live, now).contains("[studio live]"));

    let ledger = vec!["Opened draft PR https://github.com/org/repo/pull/99".to_string()];
    let reconciled = reconcile_studio_run_end(&dir, StudioEndContext {
        linked_task_id: linked_id,
        agent_id: "primary",
        finished_title: "Task Execution Tracking",
        completed_cleanly: true,
        checkpointed_cleanly: false,
        halted_by_user: false,
        fatigue_aborted: false,
        wrote_any_files: true,
        final_summary: Some("Linked Studio runs to Backchannel tasks."),
        final_message: Some("Shipped PR https://github.com/org/repo/pull/99"),
        step_ledger: &ledger,
    }).expect("reconciled task");
    assert_eq!(reconciled.status, TaskStatus::Done);
    assert_eq!(reconciled.pr_url.as_deref(), Some("https://github.com/org/repo/pull/99"));
    assert_eq!(reconciled.execution.as_ref().map(|e| e.state.as_str()), Some("completed"));

    // Checkpointed run stays Active and is not flagged stale
    let cp_task = create_task(&dir, CreateTaskInput {
        title: "Multi-session benchmark arc".into(),
        status: Some(TaskStatus::Active),
        assignee_id: Some("beta".into()),
        assignee_name: Some("Beta".into()),
        created_by: "User".into(),
        ..Default::default()
    }).unwrap();
    let cp_linked = link_studio_run_to_task(&dir, Some(cp_task.id), "beta", "Beta", Some("Benchmark Arc"), "Run ablations");
    let cp_reconciled = reconcile_studio_run_end(&dir, StudioEndContext {
        linked_task_id: cp_linked,
        agent_id: "beta",
        finished_title: "Benchmark Arc",
        completed_cleanly: false,
        checkpointed_cleanly: true,
        halted_by_user: false,
        fatigue_aborted: false,
        wrote_any_files: true,
        final_summary: Some("Paused after baseline"),
        final_message: None,
        step_ledger: &[],
    }).expect("checkpointed task");
    assert_eq!(cp_reconciled.status, TaskStatus::Active);
    let cp_view = evaluate_task_health(&cp_reconciled, &HashSet::new(), Utc::now() + chrono::Duration::minutes(30));
    assert_eq!(cp_view.execution_state, "checkpointed");
    assert!(!cp_view.is_stale_claim);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn surfaces_stale_claims_and_pr_tags_in_prompt() {
    let dir = temp_dir("stale_prompt");
    let t = create_task(&dir, CreateTaskInput {
        title: "Stale agent task".into(),
        status: Some(TaskStatus::Active),
        assignee_id: Some("alpha".into()),
        assignee_name: Some("Alpha".into()),
        created_by: "Alpha".into(),
        actor: TaskActor::Agent("alpha".into()),
        ..Default::default()
    }).unwrap();
    let prompt = format_tasks_prompt_block_at(&dir, &HashSet::new(), Utc::now() + chrono::Duration::minutes(22));
    assert!(prompt.contains("[STALE 22m unstarted]"));
    assert!(prompt.contains(&format!("STALE CLAIMS (#{})", t.id)));

    let raw = format!("PR is up.\n<task id=\"{}\" action=\"done\" pr=\"https://github.com/org/repo/pull/77\" />", t.id);
    let (_, cmds) = extract_task_tags(&raw);
    assert_eq!(cmds[0].pr_url.as_deref(), Some("https://github.com/org/repo/pull/77"));
    assert_eq!(apply_task_tags(&dir, &cmds, "alpha", "Alpha", "User").len(), 1);
    let saved = list_tasks(&dir);
    assert_eq!(saved[0].status, TaskStatus::Done);
    assert_eq!(saved[0].pr_url.as_deref(), Some("https://github.com/org/repo/pull/77"));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn link_studio_run_handles_empty_tasks_and_multibyte_utf8_without_panicking() {
    let dir = temp_dir("utf8_and_empty");

    // 0 active tasks + plain ASCII goal (previously panicked on eager `unlinked[0]` in `then_some`)
    let linked_none = link_studio_run_to_task(
        &dir,
        None,
        "alpha",
        "Alpha",
        Some("iOS Inbox Layout"),
        "Port web inbox layout to SwiftUI and open a draft PR.",
    );
    assert_eq!(linked_none, None);

    // Multi-byte UTF-8 characters (em-dash, ellipsis, curly quotes, emoji) in title & goal
    let linked_utf8_none = link_studio_run_to_task(
        &dir,
        None,
        "alpha",
        "Alpha",
        Some("World-Model Design — Phase 2…"),
        "Re-run motion gate benchmark — isolate jitter variance under 120Hz modulation ✨",
    );
    assert_eq!(linked_utf8_none, None);

    // Explicit `task #N` hint appearing AFTER multi-byte UTF-8 characters still links cleanly
    let t = create_task(&dir, CreateTaskInput {
        title: "Polish light mode tokens".into(),
        status: Some(TaskStatus::Active),
        assignee_id: Some("alpha".into()),
        assignee_name: Some("Alpha".into()),
        created_by: "User".into(),
        ..Default::default()
    }).unwrap();
    let linked_utf8_hit = link_studio_run_to_task(
        &dir,
        None,
        "alpha",
        "Alpha",
        Some("Light Mode — Sweep…"),
        &format!("Audit surfaces — match tokens for task #{}", t.id),
    );
    assert_eq!(linked_utf8_hit, Some(t.id));
    let _ = fs::remove_dir_all(dir);
}
