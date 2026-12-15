use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, RwLock};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::config::load_agent_registry;

const MAX_BACKCHANNEL_TASKS: usize = 100;
const MAX_TITLE_CHARS: usize = 160;
const MAX_NOTE_CHARS: usize = 240;
const MAX_PR_URL_CHARS: usize = 240;
pub const STALE_CLAIM_THRESHOLD_MINS: i64 = 15;

static TASK_IO_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static TASK_WAKE_BUS: OnceLock<tokio::sync::broadcast::Sender<String>> = OnceLock::new();

fn task_io_lock() -> &'static Mutex<()> {
    TASK_IO_LOCK.get_or_init(|| Mutex::new(()))
}

/// Broadcast bus notifying an agent (by `agent_id`) when an external actor (human or peer)
/// assigns or activates an unstarted `Active` task for it.
pub fn task_wake_bus() -> &'static tokio::sync::broadcast::Sender<String> {
    TASK_WAKE_BUS.get_or_init(|| {
        let (tx, _) = tokio::sync::broadcast::channel(64);
        tx
    })
}

pub(super) fn maybe_notify_external_assignee(task: &BackchannelTask, actor: &TaskActor) {
    if task.status != TaskStatus::Active || task.execution.is_some() || task.pr_url.is_some() {
        return;
    }
    let Some(assignee_id) = task.assignee_id.as_deref().map(str::trim).filter(|s| !s.is_empty())
    else {
        return;
    };
    if assignee_id.eq_ignore_ascii_case("user") {
        return;
    }
    if let TaskActor::Agent(actor_id) = actor {
        if actor_id.eq_ignore_ascii_case(assignee_id) {
            return;
        }
    }
    let _ = task_wake_bus().send(assignee_id.to_string());
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Triage,
    Active,
    Done,
}

impl Default for TaskStatus {
    fn default() -> Self {
        Self::Triage
    }
}

impl TaskStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Triage => "triage",
            Self::Active => "active",
            Self::Done => "done",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "triage" | "open" | "todo" | "inbox" | "backlog" => Some(Self::Triage),
            "active" | "in_progress" | "in-progress" | "doing" | "claimed" | "wip" => {
                Some(Self::Active)
            }
            "done" | "closed" | "complete" | "completed" => Some(Self::Done),
            _ => None,
        }
    }

    fn sort_rank(self) -> u8 {
        match self {
            Self::Active => 0,
            Self::Triage => 1,
            Self::Done => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TaskPriority {
    Low,
    Normal,
    High,
}

impl Default for TaskPriority {
    fn default() -> Self {
        Self::Normal
    }
}

impl TaskPriority {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Normal => "normal",
            Self::High => "high",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "high" | "p0" | "p1" | "urgent" => Some(Self::High),
            "normal" | "med" | "medium" | "p2" => Some(Self::Normal),
            "low" | "p3" => Some(Self::Low),
            _ => None,
        }
    }

    fn sort_rank(self) -> u8 {
        match self {
            Self::High => 0,
            Self::Normal => 1,
            Self::Low => 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskActor {
    Human,
    Agent(String),
    System,
}

impl Default for TaskActor {
    fn default() -> Self {
        Self::Human
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TaskExecutionLink {
    pub agent_id: String,
    #[serde(default)]
    pub studio_title: Option<String>,
    pub started_at: String,
    #[serde(default)]
    pub ended_at: Option<String>,
    /// "running" | "completed" | "checkpointed" | "halted" | "failed"
    pub state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BackchannelTask {
    pub id: u64,
    pub title: String,
    #[serde(default)]
    pub status: TaskStatus,
    #[serde(default)]
    pub priority: TaskPriority,
    #[serde(default)]
    pub assignee_id: Option<String>,
    #[serde(default)]
    pub assignee_name: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub acceptance_criteria: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub context_refs: Vec<String>,
    #[serde(default)]
    pub room_id: Option<String>,
    #[serde(default)]
    pub claimed_at: Option<String>,
    #[serde(default)]
    pub completed_at: Option<String>,
    #[serde(default)]
    pub pr_url: Option<String>,
    #[serde(default)]
    pub execution: Option<TaskExecutionLink>,
    pub created_by: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LiveStudioWork {
    pub agent_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    #[serde(default)]
    pub step: usize,
    #[serde(default)]
    pub max_steps: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked_task_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct BackchannelTaskView {
    #[serde(flatten)]
    pub task: BackchannelTask,
    pub execution_state: String,
    pub is_stale_claim: bool,
    pub stale_minutes: Option<i64>,
    pub studio_live: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_work: Option<LiveStudioWork>,
}

impl BackchannelTask {
    pub fn effective_room_id(&self) -> &str {
        self.room_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(crate::core::rooms::DEFAULT_ROOM_ID)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BackchannelTaskStore {
    pub next_id: u64,
    pub tasks: Vec<BackchannelTask>,
}

impl Default for BackchannelTaskStore {
    fn default() -> Self {
        Self {
            next_id: 1,
            tasks: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct CreateTaskInput {
    pub title: String,
    pub status: Option<TaskStatus>,
    pub priority: Option<TaskPriority>,
    pub assignee_id: Option<String>,
    pub assignee_name: Option<String>,
    pub note: Option<String>,
    pub spec: Option<String>,
    pub acceptance_criteria: Option<Vec<String>>,
    pub pr_url: Option<String>,
    pub room_id: Option<String>,
    pub created_by: String,
    pub actor: TaskActor,
}

#[derive(Debug, Clone, Default)]
pub struct UpdateTaskInput {
    pub title: Option<String>,
    pub status: Option<TaskStatus>,
    pub priority: Option<TaskPriority>,
    pub assignee_id: Option<Option<String>>,
    pub assignee_name: Option<Option<String>>,
    pub note: Option<Option<String>>,
    pub spec: Option<Option<String>>,
    pub acceptance_criteria: Option<Vec<String>>,
    pub pr_url: Option<Option<String>>,
    pub actor: TaskActor,
}

mod lifecycle;
mod store;
mod tags;
pub use lifecycle::*;
pub use store::*;
pub use tags::*;

#[cfg(test)]
mod tests;
