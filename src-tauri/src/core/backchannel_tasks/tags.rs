use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskTagCommand {
    pub id: Option<u64>,
    pub action: Option<String>,
    pub title: Option<String>,
    pub status: Option<String>,
    pub priority: Option<String>,
    pub owner: Option<String>,
    pub note: Option<String>,
    pub spec: Option<String>,
    pub acceptance_criteria: Option<Vec<String>>,
    pub pr_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct TaskTagOutcome {
    pub verb: String,
    pub task_id: u64,
    pub title: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignee_id: Option<String>,
}

fn extract_tag_attr(tag: &str, attr: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    for quote in ['"', '\''] {
        let needle = format!("{attr}={quote}");
        if let Some(pos) = lower.find(&needle) {
            let start = pos + needle.len();
            if let Some(rel_end) = tag[start..].find(quote) {
                return Some(tag[start..start + rel_end].trim().to_string());
            }
        }
    }
    None
}

/// Extract `<task ... />` and `<task ...>optional note</task>` tags from an agent reply.
pub fn extract_task_tags(reply: &str) -> (String, Vec<TaskTagCommand>) {
    let mut current = reply.to_string();
    let mut commands = Vec::new();
    for _ in 0..6 {
        let lower = current.to_ascii_lowercase();
        let Some(start) = crate::core::task_trigger::find_live_xml_tag(&lower, "<task") else { break };
        let Some(rel_gt) = current[start..].find('>') else { break };
        let open_end = start + rel_gt + 1;
        let open_tag = current[start..open_end].to_string();
        let (body, after) = if open_tag.trim_end().ends_with("/>") {
            (None, open_end)
        } else if let Some(rel_close) = current[open_end..].to_ascii_lowercase().find("</task>") {
            let inner = current[open_end..open_end + rel_close].trim().to_string();
            (if inner.is_empty() { None } else { Some(inner) }, open_end + rel_close + "</task>".len())
        } else {
            (None, open_end)
        };

        let non_empty = |k| extract_tag_attr(&open_tag, k).filter(|s| !s.is_empty());
        let id = extract_tag_attr(&open_tag, "id").and_then(|s| s.parse::<u64>().ok());
        let title = non_empty("title");
        let criteria_raw = non_empty("criteria")
            .or_else(|| non_empty("acceptance"))
            .or_else(|| non_empty("ac"));
        let acceptance_criteria = criteria_raw
            .as_deref()
            .map(crate::core::short_term_memory::parse_criteria_list)
            .filter(|v| !v.is_empty());
        if id.is_some() || title.is_some() {
            commands.push(TaskTagCommand {
                id,
                action: non_empty("action"),
                title,
                status: non_empty("status"),
                priority: non_empty("priority"),
                owner: extract_tag_attr(&open_tag, "owner").or_else(|| extract_tag_attr(&open_tag, "assignee")),
                note: non_empty("note").or(body),
                spec: non_empty("spec"),
                acceptance_criteria,
                pr_url: non_empty("pr_url")
                    .or_else(|| non_empty("pr"))
                    .or_else(|| non_empty("url")),
            });
        }
        current = format!("{} {}", current[..start].trim_end(), current[after..].trim_start()).trim().to_string();
    }
    (current, commands)
}

fn resolve_owner(
    root_data_dir: &Path,
    owner_query: &str,
    self_agent_id: &str,
    self_agent_name: &str,
    user_name: &str,
) -> Option<(String, String)> {
    let q = owner_query.trim().trim_start_matches('@');
    if q.is_empty() || ["none", "unassigned", "clear"].iter().any(|k| q.eq_ignore_ascii_case(k)) {
        return None;
    }
    if ["me", "self", self_agent_id, self_agent_name].iter().any(|k| q.eq_ignore_ascii_case(k)) {
        return Some((self_agent_id.to_string(), self_agent_name.to_string()));
    }
    let uname = user_name.trim();
    if q.eq_ignore_ascii_case("user") || q.eq_ignore_ascii_case("human") || (!uname.is_empty() && q.eq_ignore_ascii_case(uname)) {
        return Some(("user".to_string(), if uname.is_empty() { "User".to_string() } else { uname.to_string() }));
    }
    let reg = read_agent_registry(root_data_dir);
    for agent in reg.agents {
        if agent.id.eq_ignore_ascii_case(q) || agent.name.eq_ignore_ascii_case(q) {
            return Some((agent.id, agent.name));
        }
    }
    Some((q.to_ascii_lowercase(), q.to_string()))
}

pub fn apply_task_tags(
    root_data_dir: &Path,
    commands: &[TaskTagCommand],
    self_agent_id: &str,
    self_agent_name: &str,
    user_name: &str,
) -> Vec<TaskTagOutcome> {
    apply_task_tags_in_room(
        root_data_dir,
        commands,
        self_agent_id,
        self_agent_name,
        user_name,
        None,
    )
}

pub fn apply_task_tags_in_room(
    root_data_dir: &Path,
    commands: &[TaskTagCommand],
    self_agent_id: &str,
    self_agent_name: &str,
    user_name: &str,
    room_id: Option<&str>,
) -> Vec<TaskTagOutcome> {
    let mut outcomes = Vec::new();
    for cmd in commands {
        let action = cmd.action.as_deref().unwrap_or("").trim().to_ascii_lowercase();
        if action == "delete" || action == "remove" {
            if let Some(id) = cmd.id.filter(|&id| delete_task(root_data_dir, id).is_ok()) {
                outcomes.push(TaskTagOutcome {
                    verb: "deleted".into(),
                    task_id: id,
                    title: String::new(),
                    status: "deleted".into(),
                    assignee_id: None,
                });
            }
            continue;
        }
        if let Some(id) = cmd.id {
            let status = match action.as_str() {
                "claim" | "start" | "active" => Some(TaskStatus::Active),
                "done" | "complete" | "close" => Some(TaskStatus::Done),
                "triage" | "reopen" | "open" => Some(TaskStatus::Triage),
                _ => cmd.status.as_deref().and_then(TaskStatus::parse),
            };
            let (assignee_id, assignee_name) = if let Some(ref raw) = cmd.owner {
                match resolve_owner(root_data_dir, raw, self_agent_id, self_agent_name, user_name) {
                    Some((aid, aname)) => (Some(Some(aid)), Some(Some(aname))),
                    None => (Some(None), Some(None)),
                }
            } else if action == "claim" {
                (Some(Some(self_agent_id.to_string())), Some(Some(self_agent_name.to_string())))
            } else {
                (None, None)
            };
            let update = UpdateTaskInput {
                title: cmd.title.clone(),
                status,
                priority: cmd.priority.as_deref().and_then(TaskPriority::parse),
                assignee_id,
                assignee_name,
                note: cmd.note.clone().map(Some),
                spec: cmd.spec.clone().map(Some),
                acceptance_criteria: cmd.acceptance_criteria.clone(),
                pr_url: cmd.pr_url.clone().map(Some),
                actor: TaskActor::Agent(self_agent_id.to_string()),
            };
            match update_task(root_data_dir, id, update) {
                Ok(task) => {
                    outcomes.push(TaskTagOutcome {
                        verb: if action.is_empty() { "updated".into() } else { action },
                        task_id: task.id,
                        title: task.title,
                        status: task.status.as_str().into(),
                        assignee_id: task.assignee_id,
                    });
                }
                Err(err) => {
                    tracing::warn!(
                        agent_id = self_agent_id,
                        task_id = id,
                        action = action.as_str(),
                        error = %err,
                        "Rejected backchannel task tag transition"
                    );
                }
            }
            continue;
        }
        if let Some(ref title) = cmd.title {
            let status = cmd.status.as_deref().and_then(TaskStatus::parse)
                .or_else(|| (action == "claim" || action == "active").then_some(TaskStatus::Active));
            let owner = cmd.owner.as_deref().and_then(|o| resolve_owner(root_data_dir, o, self_agent_id, self_agent_name, user_name));
            let (assignee_id, assignee_name) = match owner {
                Some((aid, aname)) => (Some(aid), Some(aname)),
                None if action == "claim" => (Some(self_agent_id.to_string()), Some(self_agent_name.to_string())),
                None => (None, None),
            };
            let input = CreateTaskInput {
                title: title.clone(),
                status,
                priority: cmd.priority.as_deref().and_then(TaskPriority::parse),
                assignee_id,
                assignee_name,
                note: cmd.note.clone(),
                spec: cmd.spec.clone(),
                acceptance_criteria: cmd.acceptance_criteria.clone(),
                pr_url: cmd.pr_url.clone(),
                room_id: room_id.map(str::to_string),
                created_by: self_agent_name.to_string(),
                actor: TaskActor::Agent(self_agent_id.to_string()),
            };
            match create_task(root_data_dir, input) {
                Ok(task) => {
                    outcomes.push(TaskTagOutcome {
                        verb: "added".into(),
                        task_id: task.id,
                        title: task.title,
                        status: task.status.as_str().into(),
                        assignee_id: task.assignee_id,
                    });
                }
                Err(err) => {
                    tracing::warn!(
                        agent_id = self_agent_id,
                        title = title.as_str(),
                        error = %err,
                        "Rejected backchannel task tag creation"
                    );
                }
            }
        }
    }
    outcomes
}

fn clip_chars(raw: &str, max_chars: usize) -> String {
    let clean = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() <= max_chars {
        clean
    } else if max_chars > 1 {
        format!("{}…", clean.chars().take(max_chars - 1).collect::<String>())
    } else {
        clean.chars().take(max_chars).collect()
    }
}

pub(crate) fn format_live_work_detail(
    work: &LiveStudioWork,
    redundant_title: Option<&str>,
) -> Option<String> {
    let mut parts = Vec::with_capacity(2);
    if work.step > 0 && work.max_steps > 0 {
        parts.push(format!("step {}/{}", work.step, work.max_steps));
    }
    if let Some(phase) = work.phase.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let same_as_title = redundant_title
            .map(str::trim)
            .is_some_and(|t| !t.is_empty() && t.eq_ignore_ascii_case(phase));
        if !same_as_title {
            parts.push(clip_chars(phase, 72));
        }
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// Concise single-line summary of peer Studio runs for cross-channel context (e.g., DM prompt).
pub fn format_live_peer_work_summary(
    live_studio_work: &HashMap<String, LiveStudioWork>,
    exclude_agent_id: Option<&str>,
) -> Option<String> {
    let mut works: Vec<&LiveStudioWork> = live_studio_work
        .values()
        .filter(|w| {
            exclude_agent_id
                .map(|ex| !w.agent_id.eq_ignore_ascii_case(ex))
                .unwrap_or(true)
        })
        .collect();
    if works.is_empty() {
        return None;
    }
    works.sort_by(|a, b| a.agent_id.cmp(&b.agent_id));
    let items: Vec<String> = works
        .into_iter()
        .map(|w| {
            let name = w.agent_name.as_deref().unwrap_or(&w.agent_id);
            let mut bits = Vec::new();
            if let Some(tid) = w.linked_task_id {
                bits.push(format!("#{tid}"));
            } else if let Some(title) = w.title.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                bits.push(clip_chars(title, 40));
            }
            if let Some(detail) = format_live_work_detail(w, w.title.as_deref()) {
                bits.push(detail);
            }
            if bits.is_empty() {
                format!("@{name} (Studio)")
            } else {
                format!("@{name} ({})", bits.join(" · "))
            }
        })
        .collect();
    Some(items.join(", "))
}

/// Room- and agent-aware shared task block exposing both open tasks (with pinned specs/criteria)
/// and live peer work. Prioritizes tasks in `room_id` plus tasks owned by `self_agent_id`.
pub fn format_tasks_prompt_block_for_agent(
    root_data_dir: &Path,
    room_id: &str,
    self_agent_id: &str,
) -> String {
    let live = snapshot_live_studio_work();
    let room_activity = crate::core::backchannel::snapshot_room_activity(room_id);
    format_tasks_prompt_block_with_live_work_in_room(
        root_data_dir,
        Some(room_id),
        &live,
        &room_activity,
        Some(self_agent_id),
        Utc::now(),
    )
}

pub fn format_tasks_prompt_block_with_live_work(
    root_data_dir: &Path,
    live_studio_work: &HashMap<String, LiveStudioWork>,
    room_activity: &[crate::core::backchannel::BackchannelAgentActivity],
    self_agent_id: Option<&str>,
    now: DateTime<Utc>,
) -> String {
    format_tasks_prompt_block_with_live_work_in_room(
        root_data_dir,
        None,
        live_studio_work,
        room_activity,
        self_agent_id,
        now,
    )
}

pub fn format_tasks_prompt_block_with_live_work_in_room(
    root_data_dir: &Path,
    room_id: Option<&str>,
    live_studio_work: &HashMap<String, LiveStudioWork>,
    room_activity: &[crate::core::backchannel::BackchannelAgentActivity],
    self_agent_id: Option<&str>,
    now: DateTime<Utc>,
) -> String {
    let views = list_task_views_with_work(root_data_dir, live_studio_work, now);
    let registry_names: HashMap<String, String> = read_agent_registry(root_data_dir)
        .agents
        .into_iter()
        .filter(|a| !a.name.trim().is_empty())
        .map(|a| (a.id.to_ascii_lowercase(), a.name))
        .collect();
    let mut open_all: Vec<&BackchannelTaskView> = views
        .iter()
        .filter(|v| v.task.status != TaskStatus::Done)
        .collect();
    if let Some(target_room) = room_id.map(str::trim).filter(|s| !s.is_empty()) {
        // Keep tasks in this room plus cross-room tasks actively owned by this agent, sorting
        // current-room tasks ahead of cross-room owned tasks.
        open_all.retain(|v| {
            v.task.effective_room_id() == target_room
                || self_agent_id.is_some_and(|aid| {
                    v.task
                        .assignee_id
                        .as_deref()
                        .is_some_and(|o| o.eq_ignore_ascii_case(aid))
                })
        });
        open_all.sort_by_key(|v| usize::from(v.task.effective_room_id() != target_room));
    }
    let open: Vec<&BackchannelTaskView> = open_all.into_iter().take(8).collect();

    let mut shown_studio_agents: HashSet<String> = HashSet::new();
    let mut lines = Vec::with_capacity(open.len() + 6);
    let mut stale_ids = Vec::new();

    if open.is_empty() {
        lines.push(
            "SHARED TASK TRIAGE: (no open tasks). Track or claim room work with `<task action=\"add\" title=\"...\" owner=\"Name\" priority=\"normal|high\" spec=\"...\" criteria=\"c1; c2\" />` or `<task id=\"N\" action=\"claim|done|triage\" spec=\"...\" criteria=\"c1; c2\" pr=\"https://...\" note=\"...\" />`."
                .to_string(),
        );
    } else {
        lines.push("SHARED TASK TRIAGE (live room queue):".to_string());
        for v in &open {
            let t = &v.task;
            let owner = t
                .assignee_id
                .as_deref()
                .and_then(|aid| registry_names.get(&aid.to_ascii_lowercase()).map(String::as_str))
                .or(t.assignee_name.as_deref())
                .map(|n| format!("@{n}"))
                .unwrap_or_else(|| "unassigned".to_string());
            let prio = if t.priority == TaskPriority::High {
                " · high"
            } else {
                ""
            };
            let exec_tag = match v.execution_state.as_str() {
                "running" => {
                    if let Some(ref work) = v.live_work {
                        shown_studio_agents.insert(work.agent_id.to_ascii_lowercase());
                        match format_live_work_detail(work, Some(&t.title)) {
                            Some(detail) => format!(" [studio live] ({detail})"),
                            None => " [studio live]".to_string(),
                        }
                    } else {
                        " [studio live]".to_string()
                    }
                }
                "stale_claim" => {
                    stale_ids.push(format!("#{}", t.id));
                    format!(
                        " [STALE {}m unstarted]",
                        v.stale_minutes.unwrap_or(STALE_CLAIM_THRESHOLD_MINS)
                    )
                }
                "pr_linked" => t
                    .pr_url
                    .as_deref()
                    .map(|u| format!(" [{}]", format_pr_label(u)))
                    .unwrap_or_else(|| " [PR]".to_string()),
                "checkpointed" => " [checkpointed]".to_string(),
                "halted" => " [halted]".to_string(),
                "unstarted" if t.status == TaskStatus::Active => " [unstarted]".to_string(),
                _ => String::new(),
            };
            let note = t
                .note
                .as_deref()
                .map(|n| format!(" — {n}"))
                .unwrap_or_default();
            lines.push(format!(
                "- #{} [{} · {}{}] {}{}{}",
                t.id,
                t.status.as_str(),
                owner,
                prio,
                t.title,
                exec_tag,
                note
            ));
            let is_pinned_focus = t.status == TaskStatus::Active
                || self_agent_id.is_some_and(|aid| {
                    t.assignee_id
                        .as_deref()
                        .is_some_and(|o| o.eq_ignore_ascii_case(aid))
                });
            if is_pinned_focus {
                if let Some(spec) = t.spec.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    lines.push(format!("    spec: {}", clip_chars(spec, 220)));
                }
                if !t.acceptance_criteria.is_empty() {
                    let ac = t
                        .acceptance_criteria
                        .iter()
                        .take(4)
                        .map(|c| clip_chars(c, 90))
                        .collect::<Vec<_>>()
                        .join("; ");
                    lines.push(format!("    criteria: {ac}"));
                }
                if !t.context_refs.is_empty() {
                    let refs = t
                        .context_refs
                        .iter()
                        .take(5)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ");
                    lines.push(format!("    refs: {refs}"));
                }
            }
        }
    }

    let mut live_work_lines = Vec::new();
    let mut unshown_studios: Vec<&LiveStudioWork> = live_studio_work
        .values()
        .filter(|w| !shown_studio_agents.contains(&w.agent_id.to_ascii_lowercase()))
        .collect();
    unshown_studios.sort_by(|a, b| a.agent_id.cmp(&b.agent_id));
    for work in unshown_studios {
        let who = registry_names
            .get(&work.agent_id.to_ascii_lowercase())
            .map(String::as_str)
            .or(work.agent_name.as_deref())
            .unwrap_or(&work.agent_id);
        let self_tag = if self_agent_id.is_some_and(|s| s.eq_ignore_ascii_case(&work.agent_id)) {
            " (you)"
        } else {
            ""
        };
        let task_ref = work
            .linked_task_id
            .map(|id| format!(" on #{id}"))
            .unwrap_or_default();
        let title_part = work
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(|t| format!(" \"{}\"", clip_chars(t, 48)))
            .unwrap_or_default();
        let detail_part = format_live_work_detail(work, work.title.as_deref())
            .map(|d| format!(" ({d})"))
            .unwrap_or_default();
        live_work_lines.push(format!(
            "- @{who}{self_tag}: Studio{task_ref}{title_part}{detail_part}"
        ));
    }

    for act in room_activity {
        if self_agent_id.is_some_and(|s| s.eq_ignore_ascii_case(&act.agent_id)) {
            continue;
        }
        if live_studio_work
            .keys()
            .any(|id| id.eq_ignore_ascii_case(&act.agent_id))
        {
            continue;
        }
        let label = clip_chars(&act.label, 72);
        if label.is_empty() {
            continue;
        }
        let act_name = registry_names
            .get(&act.agent_id.to_ascii_lowercase())
            .map(String::as_str)
            .filter(|n| !n.trim().is_empty())
            .unwrap_or(if act.name.trim().is_empty() {
                act.agent_id.as_str()
            } else {
                act.name.as_str()
            });
        live_work_lines.push(format!("- @{act_name}: {label}"));
    }

    if !live_work_lines.is_empty() {
        lines.push("LIVE AGENT WORK:".to_string());
        lines.extend(live_work_lines);
    }

    if !stale_ids.is_empty() {
        lines.push(format!(
            "STALE CLAIMS ({}): claimed >={}m ago with no Studio run or PR — start work, attach `pr=\"...\"`, reopen to triage, or reclaim.",
            stale_ids.join(", "),
            STALE_CLAIM_THRESHOLD_MINS
        ));
    }
    if !open.is_empty() {
        lines.push("Manage tasks with `<task action=\"add\" title=\"...\" owner=\"Name\" priority=\"normal|high\" spec=\"...\" criteria=\"c1; c2\" />` or `<task id=\"N\" action=\"claim|done|triage\" owner=\"...\" spec=\"...\" criteria=\"...\" pr=\"https://...\" note=\"...\" />`. Closing a task requires a PR link, completed Studio run, or verification note.".to_string());
    }
    lines.join("\n")
}

/// Compact pinned summary of this agent's own active tasks (title, spec, acceptance criteria,
/// and technical refs) for 1-on-1 DM prompts so cross-channel steering never drops task specs.
pub fn format_pinned_agent_tasks_block(root_data_dir: &Path, agent_id: &str) -> Option<String> {
    let tasks = list_tasks(root_data_dir);
    let owned: Vec<&BackchannelTask> = tasks
        .iter()
        .filter(|t| {
            t.status == TaskStatus::Active
                && t.assignee_id
                    .as_deref()
                    .is_some_and(|o| o.eq_ignore_ascii_case(agent_id))
        })
        .take(3)
        .collect();
    if owned.is_empty() {
        return None;
    }
    let mut lines = Vec::with_capacity(owned.len() * 4 + 1);
    lines.push("=== YOUR PINNED ACTIVE TASKS ===".to_string());
    for t in owned {
        let room = t.effective_room_id();
        let prio = if t.priority == TaskPriority::High { " · high" } else { "" };
        let pr = t
            .pr_url
            .as_deref()
            .map(|u| format!(" · PR: {u}"))
            .unwrap_or_default();
        lines.push(format!("- #{} [#{}{prio}] {}{pr}", t.id, room, t.title));
        if let Some(spec) = t.spec.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            lines.push(format!("  spec: {}", clip_chars(spec, 220)));
        }
        if !t.acceptance_criteria.is_empty() {
            let ac = t
                .acceptance_criteria
                .iter()
                .take(4)
                .map(|c| clip_chars(c, 90))
                .collect::<Vec<_>>()
                .join("; ");
            lines.push(format!("  criteria: {ac}"));
        }
        if !t.context_refs.is_empty() {
            let refs = t.context_refs.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
            lines.push(format!("  refs: {refs}"));
        }
        if let Some(note) = t.note.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            lines.push(format!("  note: {}", clip_chars(note, 140)));
        }
    }
    Some(lines.join("\n"))
}
