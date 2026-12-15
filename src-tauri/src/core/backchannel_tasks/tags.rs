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
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct TaskTagOutcome {
    pub verb: String,
    pub task_id: u64,
    pub title: String,
    pub status: String,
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
        if id.is_some() || title.is_some() {
            commands.push(TaskTagCommand {
                id,
                action: non_empty("action"),
                title,
                status: non_empty("status"),
                priority: non_empty("priority"),
                owner: extract_tag_attr(&open_tag, "owner").or_else(|| extract_tag_attr(&open_tag, "assignee")),
                note: non_empty("note").or(body),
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
    let reg = load_agent_registry(root_data_dir, self_agent_name, None);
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
    let mut outcomes = Vec::new();
    for cmd in commands {
        let action = cmd.action.as_deref().unwrap_or("").trim().to_ascii_lowercase();
        if action == "delete" || action == "remove" {
            if let Some(id) = cmd.id.filter(|&id| delete_task(root_data_dir, id).is_ok()) {
                outcomes.push(TaskTagOutcome { verb: "deleted".into(), task_id: id, title: String::new(), status: "deleted".into() });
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
            };
            if let Ok(task) = update_task(root_data_dir, id, update) {
                outcomes.push(TaskTagOutcome {
                    verb: if action.is_empty() { "updated".into() } else { action },
                    task_id: task.id, title: task.title, status: task.status.as_str().into(),
                });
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
                room_id: None,
                created_by: self_agent_name.to_string(),
            };
            if let Ok(task) = create_task(root_data_dir, input) {
                outcomes.push(TaskTagOutcome { verb: "added".into(), task_id: task.id, title: task.title, status: task.status.as_str().into() });
            }
        }
    }
    outcomes
}

/// Concise shared task block for Backchannel prompts (up to 8 open/active tasks).
pub fn format_tasks_prompt_block(root_data_dir: &Path) -> String {
    let tasks = list_tasks(root_data_dir);
    let open: Vec<&BackchannelTask> = tasks.iter().filter(|t| t.status != TaskStatus::Done).take(8).collect();
    if open.is_empty() {
        return "SHARED TASK TRIAGE: (no open tasks). Track or claim room work with `<task action=\"add\" title=\"...\" owner=\"Name\" priority=\"normal|high\" />` or `<task id=\"N\" action=\"claim|done|triage\" note=\"...\" />`.".to_string();
    }
    let mut lines = Vec::with_capacity(open.len() + 2);
    lines.push("SHARED TASK TRIAGE (live room queue):".to_string());
    for t in open {
        let owner = t.assignee_name.as_deref().map(|n| format!("@{n}")).unwrap_or_else(|| "unassigned".to_string());
        let prio = if t.priority == TaskPriority::High { " · high" } else { "" };
        let note = t.note.as_deref().map(|n| format!(" — {n}")).unwrap_or_default();
        lines.push(format!("- #{} [{} · {}{}] {}{}", t.id, t.status.as_str(), owner, prio, t.title, note));
    }
    lines.push("Manage tasks with `<task action=\"add\" title=\"...\" owner=\"Name\" priority=\"normal|high\" />` or `<task id=\"N\" action=\"claim|done|triage\" owner=\"...\" note=\"...\" />`.".to_string());
    lines.join("\n")
}
