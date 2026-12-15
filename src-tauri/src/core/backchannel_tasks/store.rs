use super::*;

pub fn tasks_path(root_data_dir: &Path) -> PathBuf {
    root_data_dir.join("backchannel_tasks.json")
}

fn load_store_unlocked(root_data_dir: &Path) -> BackchannelTaskStore {
    let path = tasks_path(root_data_dir);
    fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<BackchannelTaskStore>(&raw).ok())
        .unwrap_or_default()
}

fn save_store_unlocked(root_data_dir: &Path, store: &BackchannelTaskStore) -> Result<(), String> {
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

    let id = store.next_id.max(1);
    store.next_id = id + 1;
    let now = Utc::now().to_rfc3339();
    let assignee_id = clean_opt(input.assignee_id, 64);
    let assignee_name = if assignee_id.is_some() {
        clean_opt(input.assignee_name, 64).or_else(|| assignee_id.clone())
    } else {
        None
    };
    let room_id = clean_opt(input.room_id, 64)
        .unwrap_or_else(|| crate::core::rooms::DEFAULT_ROOM_ID.to_string());
    let task = BackchannelTask {
        id,
        title,
        status: input.status.unwrap_or(TaskStatus::Triage),
        priority: input.priority.unwrap_or(TaskPriority::Normal),
        assignee_id,
        assignee_name,
        note: clean_opt(input.note, MAX_NOTE_CHARS),
        room_id: Some(room_id),
        created_by: clean_opt(Some(input.created_by), 64).unwrap_or_else(|| "User".to_string()),
        created_at: now.clone(),
        updated_at: now,
    };
    store.tasks.push(task.clone());
    prune_store_cap(&mut store.tasks);
    save_store_unlocked(root_data_dir, &store)?;
    Ok(task)
}

pub fn update_task(
    root_data_dir: &Path,
    task_id: u64,
    input: UpdateTaskInput,
) -> Result<BackchannelTask, String> {
    let _guard = task_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut store = load_store_unlocked(root_data_dir);
    let Some(task) = store.tasks.iter_mut().find(|t| t.id == task_id) else {
        return Err(format!("Task #{task_id} not found."));
    };

    if let Some(raw_title) = input.title {
        let clean: String = raw_title.trim().chars().take(MAX_TITLE_CHARS).collect();
        if clean.is_empty() {
            return Err("Task title cannot be empty.".to_string());
        }
        task.title = clean;
    }
    if let Some(status) = input.status {
        task.status = status;
    }
    if let Some(priority) = input.priority {
        task.priority = priority;
    }
    if let Some(assignee_id_opt) = input.assignee_id {
        let cleaned_id = clean_opt(assignee_id_opt, 64);
        task.assignee_id = cleaned_id.clone();
        task.assignee_name = if cleaned_id.is_some() {
            input
                .assignee_name
                .and_then(|n| clean_opt(n, 64))
                .or(cleaned_id)
        } else {
            None
        };
    } else if let Some(assignee_name_opt) = input.assignee_name {
        if task.assignee_id.is_some() {
            task.assignee_name = clean_opt(assignee_name_opt, 64);
        }
    }
    if let Some(note_opt) = input.note {
        task.note = clean_opt(note_opt, MAX_NOTE_CHARS);
    }
    task.updated_at = Utc::now().to_rfc3339();
    let updated = task.clone();
    save_store_unlocked(root_data_dir, &store)?;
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

