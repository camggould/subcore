use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("subcore_tasks_{tag}_{nanos}"))
}

#[test]
fn creates_updates_sorts_and_deletes_tasks() {
    let dir = temp_dir("crud");
    let t1 = create_task(
        &dir,
        CreateTaskInput {
            title: "Audit mobile header".into(),
            priority: Some(TaskPriority::Normal),
            created_by: "Human".into(),
            ..Default::default()
        },
    )
    .expect("create t1");
    let t2 = create_task(
        &dir,
        CreateTaskInput {
            title: "Fix seatbelt hook".into(),
            priority: Some(TaskPriority::High),
            status: Some(TaskStatus::Active),
            assignee_id: Some("alpha".into()),
            assignee_name: Some("Alpha".into()),
            note: Some("PR #18".into()),
            room_id: None,
            created_by: "Alpha".into(),
        },
    )
    .expect("create t2");

    // Duplicate open title rejected
    assert!(create_task(
        &dir,
        CreateTaskInput {
            title: "  audit mobile header ".into(),
            created_by: "Beta".into(),
            ..Default::default()
        }
    )
    .is_err());

    let listed = list_tasks(&dir);
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].id, t2.id); // Active precedes Triage
    assert_eq!(listed[1].id, t1.id);

    let updated = update_task(
        &dir,
        t1.id,
        UpdateTaskInput {
            status: Some(TaskStatus::Done),
            note: Some(Some("Shipped".into())),
            ..Default::default()
        },
    )
    .expect("update t1");
    assert_eq!(updated.status, TaskStatus::Done);
    assert_eq!(updated.note.as_deref(), Some("Shipped"));

    let removed = clear_done_tasks(&dir).expect("clear done");
    assert_eq!(removed, 1);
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
    let out2 = apply_task_tags(&dir, &cmds2, "alpha", "Alpha", "User");
    assert_eq!(out2.len(), 2);

    let tasks = list_tasks(&dir);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].status, TaskStatus::Done);
    assert_eq!(tasks[0].assignee_id.as_deref(), Some("alpha"));
    assert_eq!(tasks[0].note.as_deref(), Some("Green tests"));

    // Reopen and unassign via owner="unassigned"
    let raw3 = "Handing back.\n<task id=\"1\" action=\"triage\" owner=\"unassigned\" />";
    let (clean3, cmds3) = extract_task_tags(raw3);
    assert_eq!(clean3, "Handing back.");
    let _ = apply_task_tags(&dir, &cmds3, "alpha", "Alpha", "User");
    let tasks3 = list_tasks(&dir);
    assert_eq!(tasks3[0].status, TaskStatus::Triage);
    assert_eq!(tasks3[0].assignee_id, None);
    assert_eq!(tasks3[0].assignee_name, None);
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
    let empty = format_tasks_prompt_block(&dir);
    assert!(empty.contains("no open tasks"));

    let _ = create_task(
        &dir,
        CreateTaskInput {
            title: "Trim sidebar clutter".into(),
            priority: Some(TaskPriority::High),
            status: Some(TaskStatus::Active),
            assignee_id: Some("alpha".into()),
            assignee_name: Some("Alpha".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let populated = format_tasks_prompt_block(&dir);
    assert!(populated.contains("#1 [active · @Alpha · high] Trim sidebar clutter"));
    let _ = fs::remove_dir_all(dir);
}
