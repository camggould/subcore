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
    let empty_work = HashMap::new();
    assert!(format_tasks_prompt_block_with_live_work(&dir, &empty_work, &[], None, Utc::now()).contains("no open tasks"));
    create_task(&dir, CreateTaskInput {
        title: "Trim sidebar clutter".into(),
        priority: Some(TaskPriority::High),
        status: Some(TaskStatus::Active),
        assignee_id: Some("alpha".into()),
        assignee_name: Some("Alpha".into()),
        ..Default::default()
    }).unwrap();
    assert!(format_tasks_prompt_block_with_live_work(&dir, &empty_work, &[], None, Utc::now()).contains("#1 [active · @Alpha · high] Trim sidebar clutter"));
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
    let live_work = lifecycle::live_work_map_from_ids(&live);
    let now = Utc::now();
    let views = list_task_views_with_work(&dir, &live_work, now + chrono::Duration::minutes(30));
    assert!(views[0].studio_live && !views[0].is_stale_claim && views[0].execution_state == "running");
    assert!(format_tasks_prompt_block_with_live_work(&dir, &live_work, &[], None, now).contains("[studio live]"));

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
    let prompt = format_tasks_prompt_block_with_live_work(&dir, &HashMap::new(), &[], None, Utc::now() + chrono::Duration::minutes(22));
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

#[test]
fn exposes_live_work_in_task_views_and_prompt_without_duplicates() {
    let dir = temp_dir("live_work_prompt");
    let t1 = create_task(
        &dir,
        CreateTaskInput {
            title: "Wire live status into task board".into(),
            status: Some(TaskStatus::Active),
            assignee_id: Some("alpha".into()),
            assignee_name: Some("Alpha".into()),
            created_by: "User".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let t2 = create_task(
        &dir,
        CreateTaskInput {
            title: "Older active task".into(),
            status: Some(TaskStatus::Active),
            assignee_id: Some("alpha".into()),
            assignee_name: Some("Alpha".into()),
            created_by: "User".into(),
            ..Default::default()
        },
    )
    .unwrap();
    // Simulate older task t2 previously left running, then alpha linked a new Studio run to t1.
    let _ = link_studio_run_to_task(&dir, Some(t2.id), "alpha", "Alpha", Some("Old Run"), "Old goal");
    let linked = link_studio_run_to_task(
        &dir,
        Some(t1.id),
        "alpha",
        "Alpha",
        Some("Live Task Status"),
        "Expose live agent work status on the task board",
    );
    assert_eq!(linked, Some(t1.id));

    let mut live_work = HashMap::new();
    live_work.insert(
        "alpha".to_string(),
        LiveStudioWork {
            agent_id: "alpha".to_string(),
            agent_name: Some("Alpha".to_string()),
            title: Some("Live Task Status".to_string()),
            phase: Some("Updating Backchannel UI".to_string()),
            step: 4,
            max_steps: 20,
            linked_task_id: Some(t1.id),
            started_at: Some(Utc::now().to_rfc3339()),
            updated_at: Some(Utc::now().to_rfc3339()),
        },
    );
    live_work.insert(
        "beta".to_string(),
        LiveStudioWork {
            agent_id: "beta".to_string(),
            agent_name: Some("Beta".to_string()),
            title: Some("Audio Pipeline Audit".to_string()),
            phase: Some("Running unit tests".to_string()),
            step: 2,
            max_steps: 10,
            linked_task_id: None,
            started_at: Some(Utc::now().to_rfc3339()),
            updated_at: Some(Utc::now().to_rfc3339()),
        },
    );

    let now = Utc::now();
    let views = list_task_views_with_work(&dir, &live_work, now);
    let v1 = views.iter().find(|v| v.task.id == t1.id).unwrap();
    let v2 = views.iter().find(|v| v.task.id == t2.id).unwrap();
    assert!(v1.studio_live);
    assert_eq!(
        v1.live_work.as_ref().and_then(|w| w.phase.as_deref()),
        Some("Updating Backchannel UI")
    );
    assert_eq!(v1.live_work.as_ref().map(|w| (w.step, w.max_steps)), Some((4, 20)));
    // t2 must NOT steal alpha's live_work since alpha's linked_task_id is t1.
    assert!(!v2.studio_live);
    assert!(v2.live_work.is_none());

    let room_activity = vec![
        crate::core::backchannel::BackchannelAgentActivity {
            agent_id: "gamma".to_string(),
            name: "Gamma".to_string(),
            accent: "#38bdf8".to_string(),
            avatar_url: None,
            kind: "tool".to_string(),
            label: "Inspecting logs".to_string(),
            steps: vec![],
            started_at_ms: 1,
            updated_at_ms: 1,
        },
        crate::core::backchannel::BackchannelAgentActivity {
            agent_id: "beta".to_string(),
            name: "Beta".to_string(),
            accent: "#f59e0b".to_string(),
            avatar_url: None,
            kind: "typing".to_string(),
            label: "Replying".to_string(),
            steps: vec![],
            started_at_ms: 1,
            updated_at_ms: 1,
        },
        crate::core::backchannel::BackchannelAgentActivity {
            agent_id: "delta".to_string(),
            name: "Delta".to_string(),
            accent: "#a78bfa".to_string(),
            avatar_url: None,
            kind: "typing".to_string(),
            label: "Drafting reply".to_string(),
            steps: vec![],
            started_at_ms: 1,
            updated_at_ms: 1,
        },
    ];

    let prompt = format_tasks_prompt_block_with_live_work(
        &dir,
        &live_work,
        &room_activity,
        Some("delta"),
        now,
    );
    assert!(prompt.contains("[studio live] (step 4/20 · Updating Backchannel UI)"));
    assert!(prompt.contains("LIVE AGENT WORK:"));
    assert!(prompt.contains("- @Beta: Studio \"Audio Pipeline Audit\" (step 2/10 · Running unit tests)"));
    assert!(prompt.contains("- @Gamma: Inspecting logs"));
    assert!(!prompt.contains("- @Alpha: Studio"));
    assert!(!prompt.contains("- @Beta: Replying"));
    assert!(!prompt.contains("@Delta"));

    let summary = format_live_peer_work_summary(&live_work, Some("alpha")).unwrap();
    assert!(!summary.contains("@Alpha"));
    assert!(summary.contains("@Beta"));
    assert!(summary.contains("step 2/10"));

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn task_tags_persist_pinned_spec_criteria_and_room_scoping_without_clobbering_spec() {
    let dir = temp_dir("pinned_spec");
    let raw = r#"Tracking this cleanly.
<task action="add" title="Fix context amnesia" owner="Alpha" priority="high" status="active" spec="Inject rolling room digest in src-tauri/src/app/peer_chat.rs" criteria="No persistent LLM sessions; Pass ./scripts/verify_agent_pr.sh" />"#;
    let (clean, cmds) = extract_task_tags(raw);
    assert_eq!(clean, "Tracking this cleanly.");
    assert_eq!(cmds.len(), 1);
    assert_eq!(
        cmds[0].spec.as_deref(),
        Some("Inject rolling room digest in src-tauri/src/app/peer_chat.rs")
    );
    assert_eq!(
        cmds[0].acceptance_criteria.as_ref().map(Vec::len),
        Some(2)
    );

    let outcomes = apply_task_tags_in_room(&dir, &cmds, "alpha", "Alpha", "User", Some("memory-lab"));
    assert_eq!(outcomes.len(), 1);
    let task_id = outcomes[0].task_id;

    // Add a task in another room owned by someone else to verify room scoping.
    let _other = create_task(
        &dir,
        CreateTaskInput {
            title: "Unrelated design task".into(),
            status: Some(TaskStatus::Active),
            assignee_id: Some("beta".into()),
            assignee_name: Some("Beta".into()),
            room_id: Some("design".into()),
            created_by: "User".into(),
            ..Default::default()
        },
    )
    .unwrap();

    let prompt = format_tasks_prompt_block_with_live_work_in_room(
        &dir,
        Some("memory-lab"),
        &HashMap::new(),
        &[],
        Some("alpha"),
        Utc::now(),
    );
    assert!(prompt.contains("Fix context amnesia"));
    assert!(prompt.contains("spec: Inject rolling room digest in src-tauri/src/app/peer_chat.rs"));
    assert!(prompt.contains("criteria: No persistent LLM sessions; Pass ./scripts/verify_agent_pr.sh"));
    assert!(prompt.contains("refs: src-tauri/src/app/peer_chat.rs"));
    assert!(!prompt.contains("Unrelated design task"));

    // 1-on-1 DM pinned task block surfaces this agent's active task spec, criteria, and refs.
    let dm_pinned = format_pinned_agent_tasks_block(&dir, "alpha").expect("pinned active task");
    assert!(dm_pinned.contains("YOUR PINNED ACTIVE TASKS"));
    assert!(dm_pinned.contains("[#memory-lab · high] Fix context amnesia"));
    assert!(dm_pinned.contains("spec: Inject rolling room digest in src-tauri/src/app/peer_chat.rs"));
    assert!(dm_pinned.contains("criteria: No persistent LLM sessions; Pass ./scripts/verify_agent_pr.sh"));
    assert!(dm_pinned.contains("refs: src-tauri/src/app/peer_chat.rs"));
    assert!(format_pinned_agent_tasks_block(&dir, "gamma").is_none());

    // Completing Studio run writes summary to `note` while preserving pinned `spec` and `acceptance_criteria`.
    let closed = reconcile_studio_run_end(
        &dir,
        StudioEndContext {
            linked_task_id: Some(task_id),
            agent_id: "alpha",
            finished_title: "Fix context amnesia",
            completed_cleanly: true,
            checkpointed_cleanly: false,
            halted_by_user: false,
            fatigue_aborted: false,
            wrote_any_files: true,
            final_summary: Some("Shipped rolling digest and tests"),
            final_message: None,
            step_ledger: &[],
        },
    )
    .expect("reconciled task");
    assert_eq!(closed.status, TaskStatus::Done);
    assert_eq!(closed.note.as_deref(), Some("Shipped rolling digest and tests"));
    assert_eq!(
        closed.spec.as_deref(),
        Some("Inject rolling room digest in src-tauri/src/app/peer_chat.rs")
    );
    assert_eq!(closed.acceptance_criteria.len(), 2);

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn secondary_agent_task_owner_resolution_matches_primary_display_name() {
    let dir = temp_dir("primary_owner_lookup");
    crate::config::save_agent_registry(
        &dir,
        &crate::config::AgentRegistry {
            active_id: "primary".into(),
            agents: vec![
                crate::config::AgentProfile {
                    id: "primary".into(),
                    name: "Alpha".into(),
                    tagline: None,
                    accent: "#38bdf8".into(),
                    is_primary: true,
                    created_at: "2026-01-01T00:00:00Z".into(),
                },
                crate::config::AgentProfile {
                    id: "beta".into(),
                    name: "Beta".into(),
                    tagline: None,
                    accent: "#34d399".into(),
                    is_primary: false,
                    created_at: "2026-01-01T00:00:00Z".into(),
                },
            ],
        },
    )
    .unwrap();

    let (_clean, cmds) =
        extract_task_tags(r#"<task action="add" title="Check sidebar" owner="Alpha" />"#);
    let outcomes = apply_task_tags(&dir, &cmds, "beta", "Beta", "User");
    assert_eq!(outcomes.len(), 1);
    let tasks = list_tasks(&dir);
    assert_eq!(tasks[0].assignee_id.as_deref(), Some("primary"));
    assert_eq!(tasks[0].assignee_name.as_deref(), Some("Alpha"));

    let _ = fs::remove_dir_all(dir);
}
