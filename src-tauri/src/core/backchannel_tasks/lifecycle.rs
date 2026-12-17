use super::*;

static LIVE_STUDIO_WORK: OnceLock<RwLock<HashMap<String, LiveStudioWork>>> = OnceLock::new();

fn live_studios() -> &'static RwLock<HashMap<String, LiveStudioWork>> {
    LIVE_STUDIO_WORK.get_or_init(|| RwLock::new(HashMap::new()))
}

fn clean_live_field(raw: Option<&str>, max_chars: usize) -> Option<String> {
    raw.map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .map(|s| s.chars().take(max_chars).collect::<String>())
        .filter(|s| !s.is_empty())
}

pub fn register_live_studio(agent_id: &str, active: bool) {
    let id = agent_id.trim();
    if id.is_empty() {
        return;
    }
    if let Ok(mut guard) = live_studios().write() {
        if active {
            guard.entry(id.to_string()).or_insert_with(|| LiveStudioWork {
                agent_id: id.to_string(),
                agent_name: None,
                title: None,
                phase: None,
                step: 0,
                max_steps: 0,
                linked_task_id: None,
                started_at: Some(Utc::now().to_rfc3339()),
                updated_at: Some(Utc::now().to_rfc3339()),
            });
        } else {
            guard.remove(id);
        }
    }
}

pub fn update_live_studio_work(mut work: LiveStudioWork) {
    let id = work.agent_id.trim().to_string();
    if id.is_empty() {
        return;
    }
    work.agent_id = id.clone();
    work.agent_name = clean_live_field(work.agent_name.as_deref(), 64);
    work.title = clean_live_field(work.title.as_deref(), 120);
    work.phase = clean_live_field(work.phase.as_deref(), 120);
    if work.updated_at.is_none() {
        work.updated_at = Some(Utc::now().to_rfc3339());
    }
    if let Ok(mut guard) = live_studios().write() {
        if let Some(prev) = guard.get(&id) {
            if work.linked_task_id.is_none() {
                work.linked_task_id = prev.linked_task_id;
            }
            if work.agent_name.is_none() {
                work.agent_name = prev.agent_name.clone();
            }
            if work.started_at.is_none() {
                work.started_at = prev.started_at.clone();
            }
        }
        guard.insert(id, work);
    }
}

pub fn publish_studio_loop_status(
    agent_id: &str,
    agent_name: &str,
    status: &crate::schemas::StudioLoopStatus,
    linked_task_id: Option<u64>,
) {
    if !status.active {
        register_live_studio(agent_id, false);
        return;
    }
    update_live_studio_work(LiveStudioWork {
        agent_id: agent_id.to_string(),
        agent_name: clean_live_field(Some(agent_name), 64),
        title: status.title.clone(),
        phase: status.phase.clone().or_else(|| status.last_note.clone()),
        step: status.step,
        max_steps: status.max_steps,
        linked_task_id,
        started_at: status.started_at.map(|dt| dt.to_rfc3339()),
        updated_at: Some(Utc::now().to_rfc3339()),
    });
}

pub fn snapshot_live_studio_agents() -> HashSet<String> {
    live_studios()
        .read()
        .map(|g| g.keys().cloned().collect())
        .unwrap_or_default()
}

pub fn snapshot_live_studio_work() -> HashMap<String, LiveStudioWork> {
    live_studios()
        .read()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub(super) fn live_work_map_from_ids(ids: &HashSet<String>) -> HashMap<String, LiveStudioWork> {
    ids.iter()
        .map(|id| {
            (
                id.clone(),
                LiveStudioWork {
                    agent_id: id.clone(),
                    agent_name: None,
                    title: None,
                    phase: None,
                    step: 0,
                    max_steps: 0,
                    linked_task_id: None,
                    started_at: None,
                    updated_at: None,
                },
            )
        })
        .collect()
}

pub fn normalize_pr_url(raw: &str) -> Option<String> {
    let clean = raw
        .trim()
        .trim_matches(|c: char| "()[]<>,.\"'`".contains(c));
    let lower = clean.to_ascii_lowercase();
    let valid_scheme = lower.starts_with("https://") || lower.starts_with("http://");
    let valid_path = lower.contains("/pull/")
        || lower.contains("/pulls/")
        || lower.contains("/merge_requests/")
        || lower.contains("/commit/");
    if valid_scheme && valid_path && !clean.contains(char::is_whitespace) {
        Some(clean.chars().take(MAX_PR_URL_CHARS).collect())
    } else {
        None
    }
}

pub fn extract_first_pr_url(text: &str) -> Option<String> {
    text.split_whitespace().find_map(normalize_pr_url)
}

pub fn format_pr_label(url: &str) -> String {
    let trimmed = url.trim_end_matches('/');
    let segments: Vec<&str> = trimmed.split('/').collect();
    if segments.len() >= 2 {
        let prev = segments[segments.len() - 2];
        let last = segments[segments.len() - 1];
        if (prev.eq_ignore_ascii_case("pull") || prev.eq_ignore_ascii_case("merge_requests"))
            && last.chars().all(|c| c.is_ascii_digit())
            && !last.is_empty()
        {
            return format!("PR #{last}");
        }
    }
    "PR".to_string()
}

fn parse_rfc3339(raw: Option<&str>) -> Option<DateTime<Utc>> {
    raw.and_then(|s| DateTime::parse_from_rfc3339(s.trim()).ok())
        .map(|dt| dt.with_timezone(&Utc))
}

pub fn evaluate_task_health(
    task: &BackchannelTask,
    live_studio_agents: &HashSet<String>,
    now: DateTime<Utc>,
) -> BackchannelTaskView {
    let live_work = live_work_map_from_ids(live_studio_agents);
    evaluate_task_health_with_work(task, &live_work, now)
}

pub fn evaluate_task_health_with_work(
    task: &BackchannelTask,
    live_studio_work: &HashMap<String, LiveStudioWork>,
    now: DateTime<Utc>,
) -> BackchannelTaskView {
    match task.status {
        TaskStatus::Triage => BackchannelTaskView {
            task: task.clone(),
            execution_state: "triage".to_string(),
            is_stale_claim: false,
            stale_minutes: None,
            studio_live: false,
            live_work: None,
        },
        TaskStatus::Done => BackchannelTaskView {
            task: task.clone(),
            execution_state: if task.pr_url.is_some() {
                "pr_linked".to_string()
            } else {
                "completed".to_string()
            },
            is_stale_claim: false,
            stale_minutes: None,
            studio_live: false,
            live_work: None,
        },
        TaskStatus::Active => {
            let matched_live = task
                .execution
                .as_ref()
                .filter(|e| e.state == "running")
                .and_then(|e| live_studio_work.get(&e.agent_id))
                .filter(|w| w.linked_task_id.is_none() || w.linked_task_id == Some(task.id))
                .or_else(|| {
                    live_studio_work
                        .values()
                        .find(|w| w.linked_task_id == Some(task.id))
                });
            if let Some(work) = matched_live {
                let mut enriched = work.clone();
                if enriched.title.is_none() {
                    enriched.title = task
                        .execution
                        .as_ref()
                        .and_then(|e| e.studio_title.clone());
                }
                if enriched.agent_name.is_none() {
                    enriched.agent_name = task.assignee_name.clone();
                }
                if enriched.linked_task_id.is_none() {
                    enriched.linked_task_id = Some(task.id);
                }
                return BackchannelTaskView {
                    task: task.clone(),
                    execution_state: "running".to_string(),
                    is_stale_claim: false,
                    stale_minutes: None,
                    studio_live: true,
                    live_work: Some(enriched),
                };
            }
            if task.pr_url.is_some() {
                return BackchannelTaskView {
                    task: task.clone(),
                    execution_state: "pr_linked".to_string(),
                    is_stale_claim: false,
                    stale_minutes: None,
                    studio_live: false,
                    live_work: None,
                };
            }
            let anchor = task
                .execution
                .as_ref()
                .and_then(|e| parse_rfc3339(e.ended_at.as_deref().or(Some(e.started_at.as_str()))))
                .or_else(|| parse_rfc3339(task.claimed_at.as_deref()))
                .or_else(|| parse_rfc3339(Some(&task.updated_at)));
            let elapsed_mins = anchor.map(|dt| (now - dt).num_minutes().max(0));
            let is_human_owned = task
                .assignee_id
                .as_deref()
                .is_some_and(|id| id.eq_ignore_ascii_case("user"));
            let is_checkpointed = task
                .execution
                .as_ref()
                .is_some_and(|e| e.state == "checkpointed");
            let is_stale_claim = !is_human_owned
                && !is_checkpointed
                && elapsed_mins.is_some_and(|m| m >= STALE_CLAIM_THRESHOLD_MINS);

            let execution_state = if is_stale_claim {
                "stale_claim".to_string()
            } else if let Some(ref exec) = task.execution {
                match exec.state.as_str() {
                    "checkpointed" => "checkpointed".to_string(),
                    "halted" | "failed" | "running" => "halted".to_string(),
                    _ => "unstarted".to_string(),
                }
            } else if is_human_owned {
                "active".to_string()
            } else {
                "unstarted".to_string()
            };

            BackchannelTaskView {
                task: task.clone(),
                execution_state,
                is_stale_claim,
                stale_minutes: if is_stale_claim { elapsed_mins } else { None },
                studio_live: false,
                live_work: None,
            }
        }
    }
}

pub fn list_task_views_with_work(
    root_data_dir: &Path,
    live_studio_work: &HashMap<String, LiveStudioWork>,
    now: DateTime<Utc>,
) -> Vec<BackchannelTaskView> {
    list_tasks(root_data_dir)
        .into_iter()
        .map(|t| evaluate_task_health_with_work(&t, live_studio_work, now))
        .collect()
}

pub fn list_task_views_for_room_with_work(
    root_data_dir: &Path,
    room_id: &str,
    live_studio_work: &HashMap<String, LiveStudioWork>,
    now: DateTime<Utc>,
) -> Vec<BackchannelTaskView> {
    list_tasks_for_room(root_data_dir, room_id)
        .into_iter()
        .map(|t| evaluate_task_health_with_work(&t, live_studio_work, now))
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn validate_transition(
    existing: &BackchannelTask,
    next_status: TaskStatus,
    next_assignee_id: Option<&str>,
    next_note: Option<&str>,
    next_pr_url: Option<&str>,
    actor: &TaskActor,
    live_studio_agents: &HashSet<String>,
    now: DateTime<Utc>,
) -> Result<(), String> {
    if next_status == TaskStatus::Active && next_assignee_id.is_none() {
        return Err(format!("Task #{} requires an assignee to be active.", existing.id));
    }
    if existing.status == TaskStatus::Done && next_status == TaskStatus::Active {
        return Err(format!(
            "Reopen task #{} to triage before starting it again.",
            existing.id
        ));
    }

    if let TaskActor::Agent(agent_id) = actor {
        if existing.status == TaskStatus::Active && next_status == TaskStatus::Active {
            if let (Some(curr), Some(next)) = (existing.assignee_id.as_deref(), next_assignee_id) {
                if !curr.eq_ignore_ascii_case(next) && !curr.eq_ignore_ascii_case(agent_id) {
                    let health = evaluate_task_health(existing, live_studio_agents, now);
                    if !health.is_stale_claim {
                        let owner_label = existing.assignee_name.as_deref().unwrap_or(curr);
                        return Err(format!(
                            "Task #{} is actively claimed by @{owner_label}.",
                            existing.id
                        ));
                    }
                }
            }
        }

        if next_status == TaskStatus::Done && existing.status != TaskStatus::Done {
            let has_pr = next_pr_url.is_some();
            let has_completed_studio = existing
                .execution
                .as_ref()
                .is_some_and(|e| e.state == "completed");
            let has_note = next_note
                .map(|n| n.trim().chars().count() >= 4)
                .unwrap_or(false);

            if existing.status == TaskStatus::Triage && !has_pr {
                return Err(format!(
                    "Claim task #{} before marking it done, or attach a PR URL.",
                    existing.id
                ));
            }
            if !has_pr && !has_completed_studio && !has_note {
                return Err(format!(
                    "Cannot mark task #{} done without a PR link, completed Studio run, or verification note.",
                    existing.id
                ));
            }
            if let Some(curr) = existing.assignee_id.as_deref() {
                if !curr.eq_ignore_ascii_case(agent_id) && !has_pr {
                    let owner_label = existing.assignee_name.as_deref().unwrap_or(curr);
                    return Err(format!(
                        "Task #{} is owned by @{owner_label}; attach a PR link or let the owner close it.",
                        existing.id
                    ));
                }
            }
        }
    }

    Ok(())
}

fn keyword_tokens(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .map(|w| w.to_ascii_lowercase())
        .filter(|w| w.len() >= 4 && !matches!(w.as_str(), "task" | "backchannel" | "subcore" | "studio" | "with" | "from" | "this" | "that" | "into"))
        .collect()
}

pub fn extract_task_id_hint(text: &str) -> Option<u64> {
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut i = 0;
    while i + 5 <= bytes.len() {
        if bytes[i..].starts_with(b"task") {
            let prev_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            if prev_ok {
                let mut j = i + 4;
                while j < bytes.len() && matches!(bytes[j], b' ' | b'#' | b':') {
                    j += 1;
                }
                let start = j;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if j > start {
                    if let Ok(id_str) = std::str::from_utf8(&bytes[start..j]) {
                        if let Ok(id) = id_str.parse::<u64>() {
                            return Some(id);
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

pub fn link_studio_run_to_task(
    root_data_dir: &Path,
    explicit_task_id: Option<u64>,
    agent_id: &str,
    agent_name: &str,
    studio_title: Option<&str>,
    goal: &str,
) -> Option<u64> {
    let _guard = task_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut store = store::load_store_unlocked(root_data_dir);
    let hinted_id = explicit_task_id
        .or_else(|| studio_title.and_then(extract_task_id_hint))
        .or_else(|| extract_task_id_hint(goal));
    let target_idx = if let Some(tid) = hinted_id {
        store.tasks.iter().position(|t| {
            t.id == tid
                && t.status != TaskStatus::Done
                && (explicit_task_id.is_some()
                    || t.assignee_id.is_none()
                    || t.assignee_id
                        .as_deref()
                        .is_some_and(|id| id.eq_ignore_ascii_case(agent_id)))
        })
    } else {
        let query_tokens = keyword_tokens(&format!("{} {}", studio_title.unwrap_or(""), goal));
        let owned_candidates: Vec<usize> = store
            .tasks
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                t.status == TaskStatus::Active
                    && t.assignee_id
                        .as_deref()
                        .is_some_and(|id| id.eq_ignore_ascii_case(agent_id))
                    && t.execution
                        .as_ref()
                        .is_none_or(|e| e.state != "running")
            })
            .map(|(idx, _)| idx)
            .collect();

        let best_overlap = owned_candidates
            .iter()
            .filter_map(|&idx| {
                let title_tokens = keyword_tokens(&store.tasks[idx].title);
                let overlap = title_tokens.intersection(&query_tokens).count();
                (overlap >= 2).then_some((idx, overlap))
            })
            .max_by_key(|(_, overlap)| *overlap)
            .map(|(idx, _)| idx);

        best_overlap.or_else(|| {
            let unlinked: Vec<usize> = owned_candidates
                .into_iter()
                .filter(|&idx| {
                    store.tasks[idx].execution.is_none() && store.tasks[idx].pr_url.is_none()
                })
                .collect();
            match unlinked.as_slice() {
                [only] => Some(*only),
                _ => None,
            }
        })
    }?;

    let now = Utc::now().to_rfc3339();
    let task = &mut store.tasks[target_idx];
    task.status = TaskStatus::Active;
    task.assignee_id = Some(agent_id.to_string());
    task.assignee_name = Some(if agent_name.trim().is_empty() {
        agent_id.to_string()
    } else {
        agent_name.trim().to_string()
    });
    if task.claimed_at.is_none() {
        task.claimed_at = Some(now.clone());
    }
    task.completed_at = None;
    task.execution = Some(TaskExecutionLink {
        agent_id: agent_id.to_string(),
        studio_title: studio_title
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(120).collect()),
        started_at: now.clone(),
        ended_at: None,
        state: "running".to_string(),
    });
    task.updated_at = now;
    let id = task.id;
    let _ = store::save_store_unlocked(root_data_dir, &store);
    Some(id)
}

#[derive(Debug, Clone)]
pub struct StudioEndContext<'a> {
    pub linked_task_id: Option<u64>,
    pub agent_id: &'a str,
    pub finished_title: &'a str,
    pub completed_cleanly: bool,
    pub checkpointed_cleanly: bool,
    pub halted_by_user: bool,
    pub fatigue_aborted: bool,
    pub wrote_any_files: bool,
    pub final_summary: Option<&'a str>,
    pub final_message: Option<&'a str>,
    pub step_ledger: &'a [String],
}

pub fn reconcile_studio_run_end(
    root_data_dir: &Path,
    ctx: StudioEndContext<'_>,
) -> Option<BackchannelTask> {
    let _guard = task_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut store = store::load_store_unlocked(root_data_dir);
    let target_idx = ctx
        .linked_task_id
        .and_then(|tid| store.tasks.iter().position(|t| t.id == tid))
        .or_else(|| {
            store.tasks.iter().position(|t| {
                t.status == TaskStatus::Active
                    && t.execution.as_ref().is_some_and(|e| {
                        e.agent_id.eq_ignore_ascii_case(ctx.agent_id) && e.state == "running"
                    })
            })
        })?;

    let extracted_pr = ctx
        .final_message
        .and_then(extract_first_pr_url)
        .or_else(|| ctx.final_summary.and_then(extract_first_pr_url))
        .or_else(|| ctx.step_ledger.iter().rev().find_map(|s| extract_first_pr_url(s)));

    let now = Utc::now().to_rfc3339();
    let task = &mut store.tasks[target_idx];
    if let Some(pr) = extracted_pr {
        task.pr_url = Some(pr);
    }

    let exec_state = if ctx.completed_cleanly && !ctx.halted_by_user && !ctx.fatigue_aborted {
        "completed"
    } else if ctx.checkpointed_cleanly {
        "checkpointed"
    } else if ctx.halted_by_user {
        "halted"
    } else {
        "failed"
    };

    let started_at = task
        .execution
        .as_ref()
        .map(|e| e.started_at.clone())
        .unwrap_or_else(|| now.clone());
    task.execution = Some(TaskExecutionLink {
        agent_id: ctx.agent_id.to_string(),
        studio_title: Some(ctx.finished_title.chars().take(120).collect()),
        started_at,
        ended_at: Some(now.clone()),
        state: exec_state.to_string(),
    });

    let has_delivery = task.pr_url.is_some()
        || ctx.wrote_any_files
        || ctx
            .final_summary
            .is_some_and(|s| !s.trim().is_empty());

    if exec_state == "completed" && has_delivery && task.status != TaskStatus::Done {
        task.status = TaskStatus::Done;
        task.completed_at = Some(now.clone());
        let summary_note = ctx
            .final_summary
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(MAX_NOTE_CHARS).collect::<String>());
        if let Some(note) = summary_note {
            task.note = Some(note);
        } else if task.note.is_none() {
            task.note = Some("Completed in Studio".to_string());
        }
    }

    task.updated_at = now;
    let updated = task.clone();
    let _ = store::save_store_unlocked(root_data_dir, &store);
    Some(updated)
}

pub const CHECKPOINT_RESUME_COOLDOWN_MINS: i64 = 20;
pub const STALE_RESCUE_THRESHOLD_MINS: i64 = 30;

fn task_overlaps_live_peer_work(
    task: &BackchannelTask,
    self_agent_id: &str,
    live_studio_work: &HashMap<String, LiveStudioWork>,
) -> bool {
    let task_tokens = keyword_tokens(&task.title);
    for work in live_studio_work.values() {
        if work.agent_id.eq_ignore_ascii_case(self_agent_id) {
            continue;
        }
        if work.linked_task_id == Some(task.id) {
            return true;
        }
        if !task_tokens.is_empty() {
            let peer_text = format!(
                "{} {}",
                work.title.as_deref().unwrap_or(""),
                work.phase.as_deref().unwrap_or("")
            );
            let peer_tokens = keyword_tokens(&peer_text);
            if task_tokens.intersection(&peer_tokens).count() >= 2 {
                return true;
            }
        }
    }
    false
}

fn sort_task_indices(tasks: &[BackchannelTask], indices: &mut [usize]) {
    indices.sort_by(|&a, &b| {
        tasks[a]
            .priority
            .sort_rank()
            .cmp(&tasks[b].priority.sort_rank())
            .then_with(|| tasks[a].created_at.cmp(&tasks[b].created_at))
            .then_with(|| tasks[a].id.cmp(&tasks[b].id))
    });
}

/// Atomically select and claim (or resume) the highest-priority open shared Backchannel task
/// for an idle autonomous Studio cycle, guarded by `task_io_lock()` so concurrent agents never
/// double-claim the same task and never collide with live peer Studio work.
///
/// Order: (1) own checkpointed Active task past cooldown, (2) unclaimed Triage task,
/// (3) stale non-human Active task past `STALE_RESCUE_THRESHOLD_MINS`.
pub fn claim_next_autonomous_task(
    root_data_dir: &Path,
    agent_id: &str,
    agent_name: &str,
    live_studio_work: &HashMap<String, LiveStudioWork>,
    now: DateTime<Utc>,
) -> Option<(BackchannelTask, &'static str)> {
    let id_clean = agent_id.trim();
    if id_clean.is_empty() {
        return None;
    }
    let _guard = task_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut store = store::load_store_unlocked(root_data_dir);

    // Do not hoard a second task if this agent already owns a running or unstarted Active task.
    let owns_pending_or_running = store.tasks.iter().any(|t| {
        t.status == TaskStatus::Active
            && t.pr_url.is_none()
            && t.assignee_id.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(id_clean))
            && matches!(t.execution.as_ref().map(|e| e.state.as_str()), None | Some("running"))
    });
    if owns_pending_or_running {
        return None;
    }

    let eff_name: String = if agent_name.trim().is_empty() {
        id_clean.to_string()
    } else {
        agent_name.trim().chars().take(64).collect()
    };
    let now_iso = now.to_rfc3339();

    // 1. Own checkpointed Active task ready to resume after cooldown.
    let mut own_cp: Vec<usize> = store
        .tasks
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            t.status == TaskStatus::Active
                && t.pr_url.is_none()
                && t.assignee_id.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(id_clean))
                && t.execution.as_ref().is_some_and(|e| {
                    e.state == "checkpointed"
                        && parse_rfc3339(e.ended_at.as_deref().or(Some(e.started_at.as_str())))
                            .is_some_and(|dt| (now - dt).num_minutes() >= CHECKPOINT_RESUME_COOLDOWN_MINS)
                })
        })
        .map(|(i, _)| i)
        .collect();
    sort_task_indices(&store.tasks, &mut own_cp);
    if let Some(&idx) = own_cp.first() {
        store.tasks[idx].updated_at = now_iso;
        let out = store.tasks[idx].clone();
        let _ = store::save_store_unlocked(root_data_dir, &store);
        return Some((out, "resumed_task"));
    }

    // 2. Unclaimed Triage task (skipping overlaps with peers' live Studio work).
    let mut triage: Vec<usize> = store
        .tasks
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            t.status == TaskStatus::Triage
                && t.assignee_id.is_none()
                && t.pr_url.is_none()
                && !task_overlaps_live_peer_work(t, id_clean, live_studio_work)
        })
        .map(|(i, _)| i)
        .collect();
    sort_task_indices(&store.tasks, &mut triage);
    if let Some(&idx) = triage.first() {
        let task = &mut store.tasks[idx];
        task.status = TaskStatus::Active;
        task.assignee_id = Some(id_clean.to_string());
        task.assignee_name = Some(eff_name);
        task.claimed_at = Some(now_iso.clone());
        task.completed_at = None;
        task.updated_at = now_iso;
        let out = task.clone();
        let _ = store::save_store_unlocked(root_data_dir, &store);
        return Some((out, "claimed_triage"));
    }

    // 3. Stale non-human Active task abandoned by another agent past STALE_RESCUE_THRESHOLD_MINS.
    let mut stale: Vec<usize> = store
        .tasks
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            t.status == TaskStatus::Active
                && t.pr_url.is_none()
                && t.assignee_id.as_deref().is_some_and(|owner| {
                    !owner.eq_ignore_ascii_case("user") && !owner.eq_ignore_ascii_case(id_clean)
                })
                && !task_overlaps_live_peer_work(t, id_clean, live_studio_work)
                && {
                    let h = evaluate_task_health_with_work(t, live_studio_work, now);
                    h.is_stale_claim && h.stale_minutes.is_some_and(|m| m >= STALE_RESCUE_THRESHOLD_MINS)
                }
        })
        .map(|(i, _)| i)
        .collect();
    sort_task_indices(&store.tasks, &mut stale);
    if let Some(&idx) = stale.first() {
        let task = &mut store.tasks[idx];
        task.assignee_id = Some(id_clean.to_string());
        task.assignee_name = Some(eff_name);
        task.claimed_at = Some(now_iso.clone());
        task.execution = None;
        task.updated_at = now_iso;
        let out = task.clone();
        let _ = store::save_store_unlocked(root_data_dir, &store);
        return Some((out, "rescued_stale_task"));
    }

    None
}
