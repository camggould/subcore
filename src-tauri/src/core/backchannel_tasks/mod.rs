use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::config::load_agent_registry;

const MAX_BACKCHANNEL_TASKS: usize = 100;
const MAX_TITLE_CHARS: usize = 160;
const MAX_NOTE_CHARS: usize = 240;

static TASK_IO_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn task_io_lock() -> &'static Mutex<()> {
    TASK_IO_LOCK.get_or_init(|| Mutex::new(()))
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
    #[serde(default)]
    pub room_id: Option<String>,
    pub created_by: String,
    pub created_at: String,
    pub updated_at: String,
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
    pub room_id: Option<String>,
    pub created_by: String,
}

#[derive(Debug, Clone, Default)]
pub struct UpdateTaskInput {
    pub title: Option<String>,
    pub status: Option<TaskStatus>,
    pub priority: Option<TaskPriority>,
    pub assignee_id: Option<Option<String>>,
    pub assignee_name: Option<Option<String>>,
    pub note: Option<Option<String>>,
}

mod store;
mod tags;
pub use store::*;
pub use tags::*;

#[cfg(test)]
mod tests;
