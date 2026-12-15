use super::*;

pub fn tasks_path(root_data_dir: &Path) -> PathBuf {
    root_data_dir.join("backchannel_tasks.json")
}

pub(super) fn load_store_unlocked(root_data_dir: &Path) -> BackchannelTaskStore {
    let path = tasks_path(root_data_dir);
    fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<BackchannelTaskStore>(&raw).ok())
        .unwrap_or_default()
}

pub(super) fn save_store_unlocked(
    root_data_dir: &Path,
    store: &BackchannelTaskStore,
) -> Result<(), String> {
    fs::create_dir_all(root_data_dir)
        .map_err(|e| format!("failed to create backchannel tasks dir: {e}"))?;
    let path = tasks_path(root_data_dir);
    let json = serde_json::to_string_pretty(store)
        .map_err(|e| format!("failed to serialize backchannel tasks: {e}"))?;
    fs::write(&path, json).map_err(|e| format!("failed to write {}: {e}", path.display()))
}

fn clean_opt(raw: Option<String>, max_chars: usize) -> Option<String> {
    raw.map(|s| s.trim().chars().take(max_chars).collect::<String>())
        .filter(|s| !s.is_empty())
}

fn clean_criteria(raw: Option<Vec<String>>) -> Vec<String> {
    let Some(items) = raw else {
        return Vec::new();
    };
    let joined = items.join("\n");
    crate::core::short_term_memory::parse_criteria_list(&joined)
}

fn collect_task_refs(
    title: &str,
    spec: Option<&str>,
    note: Option<&str>,
    criteria: &[String],
    existing: &[String],
) -> Vec<String> {
    let mut combined = String::from(title);
    if let Some(s) = spec {
        combined.push('\n');
        combined.push_str(s);
    }
    if let Some(n) = note {
        combined.push('\n');
        combined.push_str(n);
    }
    for c in criteria {
        combined.push('\n');
        combined.push_str(c);
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for r in crate::core::short_term_memory::extract_technical_refs(
        &combined,
        crate::core::short_term_memory::MAX_TASK_CONTEXT_REFS,
    )
    .into_iter()
    .chain(existing.iter().cloned())
    {
        if seen.insert(r.to_ascii_lowercase()) {
            out.push(r);
            if out.len() >= crate::core::short_term_memory::MAX_TASK_CONTEXT_REFS {
                break;
            }
        }
    }
    out
}

fn sort_tasks(tasks: &mut [BackchannelTask]) {
    tasks.sort_by(|a, b| {
        a.status
            .sort_rank()
            .cmp(&b.status.sort_rank())
            .then_with(|| {
                if a.status == TaskStatus::Done {
                    b.updated_at.cmp(&a.updated_at)
                } else {
                    a.priority
                        .sort_rank()
                        .cmp(&b.priority.sort_rank())
                        .then_with(|| b.updated_at.cmp(&a.updated_at))
                }
            })
            .then_with(|| b.id.cmp(&a.id))
    });
}

fn prune_store_cap(tasks: &mut Vec<BackchannelTask>) {
    while tasks.len() > MAX_BACKCHANNEL_TASKS {
        if let Some(pos) = tasks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.status == TaskStatus::Done)
            .min_by(|(_, a), (_, b)| a.updated_at.cmp(&b.updated_at))
            .map(|(i, _)| i)
        {
            tasks.remove(pos);
        } else {
            tasks.remove(0);
        }
    }
}

pub fn list_tasks(root_data_dir: &Path) -> Vec<BackchannelTask> {
    let _guard = task_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut tasks = load_store_unlocked(root_data_dir).tasks;
    sort_tasks(&mut tasks);
    tasks
}

pub fn list_tasks_for_room(root_data_dir: &Path, room_id: &str) -> Vec<BackchannelTask> {
    let target = room_id.trim();
    let target = if target.is_empty() {
        crate::core::rooms::DEFAULT_ROOM_ID
    } else {
        target
    };
    list_tasks(root_data_dir)
        .into_iter()
        .filter(|t| t.effective_room_id() == target)
        .collect()
}

pub fn create_task(
    root_data_dir: &Path,
    input: CreateTaskInput,
) -> Result<BackchannelTask, String> {
    let title: String = input.title.trim().chars().take(MAX_TITLE_CHARS).collect();
    if title.is_empty() {
        return Err("Task title cannot be empty.".to_string());
    }
    let _guard = task_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut store = load_store_unlocked(root_data_dir);
    let norm_title = title.to_ascii_lowercase();
    if let Some(existing) = store
        .tasks
        .iter()
        .find(|t| t.status != TaskStatus::Done && t.title.trim().to_ascii_lowercase() == norm_title)
    {
        return Err(format!("Task #{} already tracks this item.", existing.id));
    }

    let status = input.status.unwrap_or(TaskStatus::Triage);
    let assignee_id = clean_opt(input.assignee_id, 64);
    let assignee_name = if assignee_id.is_some() {
        clean_opt(input.assignee_name, 64).or_else(|| assignee_id.clone())
    } else {
        None
    };
    let note = clean_opt(input.note, MAX_NOTE_CHARS);
    let spec = clean_opt(input.spec, crate::core::short_term_memory::MAX_TASK_SPEC_CHARS);
    let acceptance_criteria = clean_criteria(input.acceptance_criteria);
    let context_refs = collect_task_refs(&title, spec.as_deref(), note.as_deref(), &acceptance_criteria, &[]);
    let pr_url = match clean_opt(input.pr_url, MAX_PR_URL_CHARS) {
        Some(raw) => Some(
            normalize_pr_url(&raw)
                .ok_or_else(|| format!("Invalid PR URL '{raw}'. Expected an http(s) pull request or commit URL."))?,
        ),
        None => note
            .as_deref()
            .and_then(extract_first_pr_url)
            .or_else(|| spec.as_deref().and_then(extract_first_pr_url)),
    };
    if status == TaskStatus::Active && assignee_id.is_none() {
        return Err("Active tasks require an assignee.".to_string());
    }
    if status == TaskStatus::Done && matches!(input.actor, TaskActor::Agent(_)) && pr_url.is_none() {
        return Err("Cannot create a task directly as done without a PR link.".to_string());
    }

    let id = store.next_id.max(1);
    store.next_id = id + 1;
    let now = Utc::now().to_rfc3339();
    let room_id = clean_opt(input.room_id, 64)
        .unwrap_or_else(|| crate::core::rooms::DEFAULT_ROOM_ID.to_string());
    let task = BackchannelTask {
        id,
        title,
        status,
        priority: input.priority.unwrap_or(TaskPriority::Normal),
        assignee_id,
        assignee_name,
        note,
        spec,
        acceptance_criteria,
        context_refs,
        room_id: Some(room_id),
        claimed_at: (status == TaskStatus::Active).then(|| now.clone()),
        completed_at: (status == TaskStatus::Done).then(|| now.clone()),
        pr_url,
        execution: None,
        created_by: clean_opt(Some(input.created_by), 64).unwrap_or_else(|| "User".to_string()),
        created_at: now.clone(),
        updated_at: now,
    };
    store.tasks.push(task.clone());
    prune_store_cap(&mut store.tasks);
    save_store_unlocked(root_data_dir, &store)?;
    maybe_notify_external_assignee(&task, &input.actor);
    Ok(task)
}

pub fn update_task(
    root_data_dir: &Path,
    task_id: u64,
    input: UpdateTaskInput,
) -> Result<BackchannelTask, String> {
    let live = snapshot_live_studio_agents();
    update_task_with_live(root_data_dir, task_id, input, &live, Utc::now())
}

pub fn update_task_with_live(
    root_data_dir: &Path,
    task_id: u64,
    input: UpdateTaskInput,
    live_studio_agents: &HashSet<String>,
    now: DateTime<Utc>,
) -> Result<BackchannelTask, String> {
    let _guard = task_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut store = load_store_unlocked(root_data_dir);
    let Some(task) = store.tasks.iter_mut().find(|t| t.id == task_id) else {
        return Err(format!("Task #{task_id} not found."));
    };

    let next_title = if let Some(raw_title) = input.title {
        let clean: String = raw_title.trim().chars().take(MAX_TITLE_CHARS).collect();
        if clean.is_empty() {
            return Err("Task title cannot be empty.".to_string());
        }
        Some(clean)
    } else {
        None
    };

    let (next_assignee_id, next_assignee_name) = if let Some(assignee_id_opt) = input.assignee_id {
        let cleaned_id = clean_opt(assignee_id_opt, 64);
        let cleaned_name = if cleaned_id.is_some() {
            input
                .assignee_name
                .and_then(|n| clean_opt(n, 64))
                .or_else(|| cleaned_id.clone())
        } else {
            None
        };
        (cleaned_id, cleaned_name)
    } else if let Some(assignee_name_opt) = input.assignee_name {
        let name = if task.assignee_id.is_some() {
            clean_opt(assignee_name_opt, 64)
        } else {
            None
        };
        (task.assignee_id.clone(), name)
    } else {
        (task.assignee_id.clone(), task.assignee_name.clone())
    };

    let next_note = match input.note {
        Some(note_opt) => clean_opt(note_opt, MAX_NOTE_CHARS),
        None => task.note.clone(),
    };
    let next_spec = match input.spec {
        Some(spec_opt) => clean_opt(spec_opt, crate::core::short_term_memory::MAX_TASK_SPEC_CHARS),
        None => task.spec.clone(),
    };
    let next_criteria = match input.acceptance_criteria {
        Some(items) => clean_criteria(Some(items)),
        None => task.acceptance_criteria.clone(),
    };
    let eff_title_for_refs = next_title.as_deref().unwrap_or(&task.title);
    let next_refs = collect_task_refs(
        eff_title_for_refs,
        next_spec.as_deref(),
        next_note.as_deref(),
        &next_criteria,
        &task.context_refs,
    );
    let next_pr_url = match input.pr_url {
        Some(Some(raw)) if !raw.trim().is_empty() => Some(
            normalize_pr_url(&raw)
                .ok_or_else(|| format!("Invalid PR URL '{raw}'. Expected an http(s) pull request or commit URL."))?,
        ),
        Some(_) => None,
        None => task
            .pr_url
            .clone()
            .or_else(|| next_note.as_deref().and_then(extract_first_pr_url))
            .or_else(|| next_spec.as_deref().and_then(extract_first_pr_url)),
    };

    let next_status = match input.status {
        Some(s) => s,
        None if task.status == TaskStatus::Active && next_assignee_id.is_none() => TaskStatus::Triage,
        None => task.status,
    };

    validate_transition(
        task,
        next_status,
        next_assignee_id.as_deref(),
        next_note.as_deref(),
        next_pr_url.as_deref(),
        &input.actor,
        live_studio_agents,
        now,
    )?;

    let prev_status = task.status;
    let owner_changed = task.assignee_id != next_assignee_id;
    let now_iso = now.to_rfc3339();

    if let Some(clean_title) = next_title {
        task.title = clean_title;
    }
    task.status = next_status;
    if let Some(priority) = input.priority {
        task.priority = priority;
    }
    task.assignee_id = next_assignee_id;
    task.assignee_name = next_assignee_name;
    task.note = next_note;
    task.spec = next_spec;
    task.acceptance_criteria = next_criteria;
    task.context_refs = next_refs;
    task.pr_url = next_pr_url;

    match next_status {
        TaskStatus::Triage => {
            task.claimed_at = None;
            task.completed_at = None;
            task.execution = None;
        }
        TaskStatus::Active => {
            if prev_status != TaskStatus::Active || owner_changed || task.claimed_at.is_none() {
                task.claimed_at = Some(now_iso.clone());
            }
            if owner_changed {
                task.execution = None;
            }
            task.completed_at = None;
        }
        TaskStatus::Done => {
            if prev_status != TaskStatus::Done || task.completed_at.is_none() {
                task.completed_at = Some(now_iso.clone());
            }
            if let Some(ref mut exec) = task.execution {
                if exec.state == "running" {
                    exec.state = "completed".to_string();
                    exec.ended_at = Some(now_iso.clone());
                }
            }
        }
    }

    task.updated_at = now_iso;
    let updated = task.clone();
    save_store_unlocked(root_data_dir, &store)?;
    maybe_notify_external_assignee(&updated, &input.actor);
    Ok(updated)
}

pub fn delete_task(root_data_dir: &Path, task_id: u64) -> Result<(), String> {
    let _guard = task_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut store = load_store_unlocked(root_data_dir);
    let before = store.tasks.len();
    store.tasks.retain(|t| t.id != task_id);
    if store.tasks.len() == before {
        return Err(format!("Task #{task_id} not found."));
    }
    save_store_unlocked(root_data_dir, &store)
}

pub fn clear_done_tasks(root_data_dir: &Path) -> Result<usize, String> {
    let _guard = task_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut store = load_store_unlocked(root_data_dir);
    let before = store.tasks.len();
    store.tasks.retain(|t| t.status != TaskStatus::Done);
    let removed = before.saturating_sub(store.tasks.len());
    if removed > 0 {
        save_store_unlocked(root_data_dir, &store)?;
    }
    Ok(removed)
}

/// Release any non-done tasks assigned to a deleted agent back into unassigned triage,
/// preserving completed task history intact.
pub fn unassign_tasks_for_agent(root_data_dir: &Path, agent_id: &str) -> Result<usize, String> {
    let target = agent_id.trim();
    if target.is_empty() || !tasks_path(root_data_dir).exists() {
        return Ok(0);
    }
    let _guard = task_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut store = load_store_unlocked(root_data_dir);
    let now_iso = Utc::now().to_rfc3339();
    let mut unassigned = 0usize;
    for task in &mut store.tasks {
        if task.status == TaskStatus::Done {
            continue;
        }
        if task.assignee_id.as_deref() == Some(target) {
            task.assignee_id = None;
            task.assignee_name = None;
            task.claimed_at = None;
            task.execution = None;
            if task.status == TaskStatus::Active {
                task.status = TaskStatus::Triage;
            }
            task.updated_at = now_iso.clone();
            unassigned += 1;
        }
    }
    if unassigned > 0 {
        save_store_unlocked(root_data_dir, &store)?;
    }
    Ok(unassigned)
}

