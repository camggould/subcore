use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, RwLock};

use serde::{Deserialize, Serialize};

/// Granular autonomy permission for any connection or ability.
/// Controls what an agent can read vs act on autonomously without asking.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AutonomyPermission {
    /// Completely disabled (no reads, no writes).
    Off,
    /// Agent may read/observe signals, but never post/mutate externally on its own.
    #[default]
    ReadOnly,
    /// Agent may read signals and only act when explicitly asked by the human.
    Ask,
    /// Agent may read and act autonomously according to its drives.
    Autonomous,
}

impl AutonomyPermission {
    pub fn can_read(self) -> bool {
        !matches!(self, Self::Off)
    }

    pub fn can_write_autonomous(self) -> bool {
        matches!(self, Self::Autonomous)
    }

    pub fn can_write_on_request(self) -> bool {
        matches!(self, Self::Ask | Self::Autonomous)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ConnectionPolicy {
    pub enabled: bool,
    pub permission: AutonomyPermission,
}

impl Default for ConnectionPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            permission: AutonomyPermission::ReadOnly,
        }
    }
}

impl ConnectionPolicy {
    pub fn new(enabled: bool, permission: AutonomyPermission) -> Self {
        Self { enabled, permission }
    }

    pub fn can_read(&self) -> bool {
        self.enabled && self.permission.can_read()
    }

    pub fn can_write_autonomous(&self) -> bool {
        self.enabled && self.permission.can_write_autonomous()
    }

    pub fn can_write_on_request(&self) -> bool {
        self.enabled && self.permission.can_write_on_request()
    }
}

/// Generalized per-agent connections & abilities registry.
/// Controls both UI visibility (Hub/World/Vibe widgets) and backend autonomous gating.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ConnectionsConfig {
    /// Bluesky social feed (read feed vs autonomous posting/replies/likes).
    pub bluesky: ConnectionPolicy,
    /// Apple Music rotation & playback.
    pub apple_music: ConnectionPolicy,
    /// Autonomous web exploration & discoveries.
    pub web_discovery: ConnectionPolicy,
    /// Impulsive background creative demos / toy builds (separate from user-requested sandbox work).
    pub creative_builds: ConnectionPolicy,
    /// Host-level COROS live physiology signal (read-only subscription).
    pub physiology: ConnectionPolicy,
    /// Host-level smart home room lights (Totem / WiZ).
    pub room_lights: ConnectionPolicy,
    /// Host-level ambient room camera glances.
    pub ambient_vision: ConnectionPolicy,
    /// Host-level ambient room soundscape.
    pub ambient_soundscape: ConnectionPolicy,
}

impl Default for ConnectionsConfig {
    fn default() -> Self {
        Self {
            bluesky: ConnectionPolicy::new(false, AutonomyPermission::Off),
            apple_music: ConnectionPolicy::new(false, AutonomyPermission::Off),
            web_discovery: ConnectionPolicy::new(true, AutonomyPermission::Autonomous),
            creative_builds: ConnectionPolicy::new(false, AutonomyPermission::Off),
            physiology: ConnectionPolicy::new(false, AutonomyPermission::Off),
            room_lights: ConnectionPolicy::new(false, AutonomyPermission::Off),
            ambient_vision: ConnectionPolicy::new(false, AutonomyPermission::Off),
            ambient_soundscape: ConnectionPolicy::new(false, AutonomyPermission::Off),
        }
    }
}

impl ConnectionsConfig {
    pub fn for_preset(preset: &str) -> Self {
        match preset.trim().to_ascii_lowercase().as_str() {
            "researcher" => Self {
                bluesky: ConnectionPolicy::new(false, AutonomyPermission::Off),
                apple_music: ConnectionPolicy::new(false, AutonomyPermission::Off),
                web_discovery: ConnectionPolicy::new(true, AutonomyPermission::Autonomous),
                creative_builds: ConnectionPolicy::new(false, AutonomyPermission::Off),
                physiology: ConnectionPolicy::new(false, AutonomyPermission::Off),
                room_lights: ConnectionPolicy::new(false, AutonomyPermission::Off),
                ambient_vision: ConnectionPolicy::new(false, AutonomyPermission::Off),
                ambient_soundscape: ConnectionPolicy::new(false, AutonomyPermission::Off),
            },
            "companion" => Self {
                bluesky: ConnectionPolicy::new(false, AutonomyPermission::Off),
                apple_music: ConnectionPolicy::new(true, AutonomyPermission::Autonomous),
                web_discovery: ConnectionPolicy::new(true, AutonomyPermission::Autonomous),
                creative_builds: ConnectionPolicy::new(false, AutonomyPermission::Off),
                physiology: ConnectionPolicy::new(false, AutonomyPermission::Off),
                room_lights: ConnectionPolicy::new(false, AutonomyPermission::Off),
                ambient_vision: ConnectionPolicy::new(false, AutonomyPermission::Off),
                ambient_soundscape: ConnectionPolicy::new(false, AutonomyPermission::Off),
            },
            "minimal" => Self {
                bluesky: ConnectionPolicy::new(false, AutonomyPermission::Off),
                apple_music: ConnectionPolicy::new(false, AutonomyPermission::Off),
                web_discovery: ConnectionPolicy::new(false, AutonomyPermission::Off),
                creative_builds: ConnectionPolicy::new(false, AutonomyPermission::Off),
                physiology: ConnectionPolicy::new(false, AutonomyPermission::Off),
                room_lights: ConnectionPolicy::new(false, AutonomyPermission::Off),
                ambient_vision: ConnectionPolicy::new(false, AutonomyPermission::Off),
                ambient_soundscape: ConnectionPolicy::new(false, AutonomyPermission::Off),
            },
            _ => Self::default(),
        }
    }
}

/// One widget tile placed on an agent's customizable 2D Hub canvas (12-column grid).
/// Coordinates are 0-indexed (`x: 0..12`, `y >= 0`, `w: 4..=12`, `h: 3..=16`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct HubWidgetPlacement {
    pub id: String,
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
    /// Legacy fallback from earlier `"half"` / `"full"` layout configs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
}

impl Default for HubWidgetPlacement {
    fn default() -> Self {
        Self {
            id: String::new(),
            x: 0,
            y: 0,
            w: 6,
            h: 5,
            size: None,
        }
    }
}

pub fn default_widget_dims(id: &str) -> (u16, u16) {
    match id {
        "screen_time" => (6, 8),
        "resonance" => (6, 5),
        "mind_field" => (6, 7),
        "bluesky" => (6, 5),
        "apple_music" => (6, 5),
        "discoveries" => (6, 5),
        "sandboxes" => (6, 4),
        _ => (6, 5),
    }
}

pub fn default_hub_widgets() -> Vec<String> {
    vec![
        "screen_time".to_string(),
        "resonance".to_string(),
        "discoveries".to_string(),
        "mind_field".to_string(),
        "sandboxes".to_string(),
    ]
}

pub fn default_hub_layout() -> Vec<HubWidgetPlacement> {
    vec![
        HubWidgetPlacement { id: "screen_time".into(), x: 0, y: 0, w: 6, h: 8, size: None },
        HubWidgetPlacement { id: "resonance".into(), x: 6, y: 0, w: 6, h: 5, size: None },
        HubWidgetPlacement { id: "discoveries".into(), x: 6, y: 5, w: 6, h: 5, size: None },
        HubWidgetPlacement { id: "mind_field".into(), x: 0, y: 8, w: 6, h: 7, size: None },
        HubWidgetPlacement { id: "sandboxes".into(), x: 6, y: 10, w: 6, h: 5, size: None },
    ]
}

/// Normalize any loaded or saved Hub layout: clamps bounds and upgrades legacy `{ id, size }`
/// entries (where `w == 0` or `h == 0` or all `x==0 && y==0`) into clean non-overlapping 2D slots.
pub fn normalize_hub_layout(mut items: Vec<HubWidgetPlacement>) -> Vec<HubWidgetPlacement> {
    if items.is_empty() {
        return default_hub_layout();
    }
    let all_legacy_origin = items.len() > 1 && items.iter().all(|p| p.x == 0 && p.y == 0);
    if all_legacy_origin {
        // Pack cleanly into 2 columns (6+6) with zero gaps!
        let mut col_y = [0u16; 12];
        for p in &mut items {
            let (def_w, def_h) = default_widget_dims(&p.id);
            let w = if p.size.as_deref() == Some("full") {
                12
            } else if p.w >= 4 && p.w <= 12 {
                p.w
            } else {
                def_w
            };
            let h = if p.size.is_some() || p.h < 3 || p.h > 16 { def_h } else { p.h };
            let (best_x, best_y) = if w >= 12 {
                (0, *col_y.iter().max().unwrap_or(&0))
            } else {
                let left_y = col_y[0..6].iter().copied().max().unwrap_or(0);
                let right_y = col_y[6..12].iter().copied().max().unwrap_or(0);
                if left_y <= right_y {
                    (0, left_y)
                } else {
                    (6, right_y)
                }
            };
            p.x = best_x;
            p.y = best_y;
            p.w = w;
            p.h = h;
            p.size = None;
            for c in best_x..(best_x + w).min(12) {
                col_y[c as usize] = best_y + h;
            }
        }
        return items;
    }

    for p in &mut items {
        let (def_w, def_h) = default_widget_dims(&p.id);
        p.w = if p.w >= 4 && p.w <= 12 { p.w } else { def_w };
        p.h = if p.h >= 3 && p.h <= 16 { p.h } else { def_h };
        p.x = p.x.min(12u16.saturating_sub(p.w));
        p.size = None;
    }
    items
}

pub fn is_known_hub_widget(id: &str) -> bool {
    matches!(
        id,
        "screen_time"
            | "resonance"
            | "mind_field"
            | "bluesky"
            | "apple_music"
            | "discoveries"
            | "sandboxes"
    )
}

/// Multi-agent registry entry stored in `./data/agents.json` (gitignored).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AgentProfile {
    pub id: String,
    pub name: String,
    pub tagline: Option<String>,
    pub accent: String,
    pub is_primary: bool,
    pub created_at: String,
}

impl Default for AgentProfile {
    fn default() -> Self {
        Self {
            id: "primary".to_string(),
            name: "Subcore".to_string(),
            tagline: None,
            accent: "#38bdf8".to_string(),
            is_primary: true,
            created_at: chrono::Utc::now().to_rfc3339(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentRegistry {
    pub active_id: String,
    pub agents: Vec<AgentProfile>,
}

pub fn agent_registry_path(root_data_dir: &Path) -> PathBuf {
    root_data_dir.join("agents.json")
}

pub fn agent_data_dir(root_data_dir: &Path, profile: &AgentProfile) -> PathBuf {
    if profile.is_primary || profile.id == "primary" {
        root_data_dir.to_path_buf()
    } else {
        root_data_dir.join("agents").join(&profile.id)
    }
}

static REGISTRY_IO_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn registry_io_lock() -> &'static Mutex<()> {
    REGISTRY_IO_LOCK.get_or_init(|| Mutex::new(()))
}

fn read_registry_raw(root_data_dir: &Path) -> AgentRegistry {
    let path = agent_registry_path(root_data_dir);
    fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<AgentRegistry>(&raw).ok())
        .unwrap_or_default()
}

fn ensure_registry_active_id(reg: &mut AgentRegistry) {
    if reg.active_id.trim().is_empty() || !reg.agents.iter().any(|a| a.id == reg.active_id) {
        reg.active_id = reg
            .agents
            .first()
            .map(|a| a.id.clone())
            .unwrap_or_else(|| "primary".to_string());
    }
}

/// Read `agents.json` without overwriting the primary agent's display name.
/// Safe for secondary agents, prompt builders, and task/handoff resolvers.
pub fn read_agent_registry(root_data_dir: &Path) -> AgentRegistry {
    let mut reg = read_registry_raw(root_data_dir);
    if !reg.agents.iter().any(|a| a.is_primary || a.id == "primary") {
        reg.agents.insert(0, AgentProfile::default());
    } else if let Some(primary) = reg.agents.iter_mut().find(|a| a.is_primary || a.id == "primary") {
        primary.is_primary = true;
    }
    ensure_registry_active_id(&mut reg);
    reg
}

pub fn load_agent_registry(root_data_dir: &Path, primary_name: &str, primary_tagline: Option<&str>) -> AgentRegistry {
    let mut reg = read_registry_raw(root_data_dir);

    if !reg.agents.iter().any(|a| a.is_primary || a.id == "primary") {
        reg.agents.insert(
            0,
            AgentProfile {
                id: "primary".to_string(),
                name: primary_name.to_string(),
                tagline: primary_tagline.map(String::from),
                accent: "#38bdf8".to_string(),
                is_primary: true,
                created_at: chrono::Utc::now().to_rfc3339(),
            },
        );
    } else if let Some(primary) = reg.agents.iter_mut().find(|a| a.is_primary || a.id == "primary") {
        primary.is_primary = true;
        if !primary_name.trim().is_empty() {
            primary.name = primary_name.to_string();
        }
        if let Some(tag) = primary_tagline.map(str::trim).filter(|s| !s.is_empty()) {
            primary.tagline = Some(tag.to_string());
        }
    }

    ensure_registry_active_id(&mut reg);
    reg
}

pub fn save_agent_registry(root_data_dir: &Path, reg: &AgentRegistry) -> Result<(), String> {
    let _guard = registry_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    write_agent_registry_unlocked(root_data_dir, reg)
}

fn write_agent_registry_unlocked(root_data_dir: &Path, reg: &AgentRegistry) -> Result<(), String> {
    fs::create_dir_all(root_data_dir)
        .map_err(|e| format!("failed to create data directory: {e}"))?;
    let path = agent_registry_path(root_data_dir);
    let json = serde_json::to_string_pretty(reg)
        .map_err(|e| format!("failed to serialize agent registry: {e}"))?;
    fs::write(&path, json).map_err(|e| format!("failed to write {}: {e}", path.display()))
}

/// Synchronize an agent's live display name (and optional tagline) into `agents.json`
/// so disk-backed rosters, prompt blocks, and task lookups never drift from `AgentIdentity`.
pub fn sync_agent_registry_identity(
    root_data_dir: &Path,
    agent_id: &str,
    name: Option<&str>,
    tagline: Option<&str>,
) -> Result<(), String> {
    let target_id = agent_id.trim();
    if target_id.is_empty() {
        return Ok(());
    }
    let clean_name = name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(40).collect::<String>());
    let clean_tagline = tagline
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(80).collect::<String>());
    if clean_name.is_none() && clean_tagline.is_none() {
        return Ok(());
    }
    let _guard = registry_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut reg = read_agent_registry(root_data_dir);
    let Some(entry) = reg
        .agents
        .iter_mut()
        .find(|a| a.id.eq_ignore_ascii_case(target_id))
    else {
        return Ok(());
    };
    let mut changed = false;
    if let Some(n) = clean_name {
        if entry.name != n {
            entry.name = n;
            changed = true;
        }
    }
    if let Some(t) = clean_tagline {
        if entry.tagline.as_deref() != Some(t.as_str()) {
            entry.tagline = Some(t);
            changed = true;
        }
    }
    if changed {
        write_agent_registry_unlocked(root_data_dir, &reg)?;
    }
    Ok(())
}

/// User-configurable interactive sandbox / co-dev lab registered in `data/subcore.config.json`
/// (gitignored). Keeps the open-source repo free of any hardcoded personal projects while letting
/// users (or the companion, strictly on explicit user request) attach as many interactive sandboxes
/// as they want.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct SandboxAppConfig {
    /// Safe URL/directory slug, e.g. `"organism"` or `"synth-lab"`.
    pub id: String,
    /// Human display name shown in the Sandboxes tab & iOS switcher.
    pub name: String,
    /// Short 1-line description of what lives in this sandbox.
    pub description: Option<String>,
    /// Optional primary git repo URL or slug (legacy single-repo field; merged with `repos`).
    pub repo: Option<String>,
    /// Optional list of git repositories (GitHub, GitLab, Bitbucket, SSH, self-hosted, or local paths).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repos: Vec<String>,
    /// Subdirectory inside `data/sandbox/` (mounted at `/workspace/<dir>`).
    pub dir: String,
    /// Optional relative or external URL to embed/open (leave empty for CLI / library / multi-repo workspaces).
    #[serde(default)]
    pub entry_url: String,
    /// Optional verification/benchmark shell command run inside `data/sandbox/<dir>` (e.g. `"node bench.mjs"`).
    pub bench_cmd: Option<String>,
    /// Optional lightweight headless tick command run periodically when UI is closed (e.g. `"node step_headless.mjs"`).
    pub tick_cmd: Option<String>,
    /// Optional project protocol / rules shown to the companion when working in this sandbox.
    pub instructions: Option<String>,
    /// Optional shared workspace directory path on disk so multiple agents can co-work with full
    /// read/write access to the exact same sandbox folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_path: Option<String>,
    /// When true, hard git hooks and command guards enforce branch/PR contribution rules
    /// and automatically load the repo's `AGENTS.md` / `CONTRIBUTING*.md`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contribution_mode: Option<bool>,
    /// PR delivery policy when `contribution_mode` is enabled: `"draft_pr"` (default), `"ready_pr"`, or `"local_branch"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_policy: Option<String>,
    /// Required branch prefix for agent work in contribution mode (default `"agent/"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_prefix: Option<String>,
    /// Protected branches that agents can never commit or push to (default `["main", "master"]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protected_branches: Vec<String>,
    /// Max open PRs per agent at a time in contribution mode (default `2`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_open_prs: Option<u32>,
}

impl SandboxAppConfig {
    pub fn is_contribution_mode(&self) -> bool {
        self.contribution_mode.unwrap_or(false)
    }

    pub fn effective_pr_policy(&self) -> &str {
        match self.pr_policy.as_deref().map(str::trim) {
            Some("ready_pr") => "ready_pr",
            Some("local_branch") => "local_branch",
            _ => "draft_pr",
        }
    }

    pub fn effective_branch_prefix(&self) -> String {
        let raw = self
            .branch_prefix
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("agent/");
        if raw.ends_with('/') {
            raw.to_string()
        } else {
            format!("{raw}/")
        }
    }

    pub fn effective_protected_branches(&self) -> Vec<String> {
        let cleaned: Vec<String> = self
            .protected_branches
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if cleaned.is_empty() {
            vec!["main".to_string(), "master".to_string()]
        } else {
            cleaned
        }
    }

    pub fn effective_max_open_prs(&self) -> u32 {
        self.max_open_prs.unwrap_or(2).clamp(1, 20)
    }
    /// Resolve the real directory on disk for this sandbox: uses `shared_path` when set (shared
    /// co-working sandbox across agents), otherwise `default_sandbox_dir/<dir>`.
    pub fn resolve_dir(&self, default_sandbox_dir: &Path) -> PathBuf {
        if let Some(ref raw) = self.shared_path {
            let trimmed = raw.trim();
            if !trimmed.is_empty() && !trimmed.contains('\0') {
                let p = PathBuf::from(trimmed);
                if !p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
                    return p;
                }
            }
        }
        default_sandbox_dir.join(&self.dir)
    }

    /// Return all unique repositories associated with this sandbox (merging `repos` and legacy `repo`).
    pub fn all_repos(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for r in &self.repos {
            let trimmed = r.trim();
            if !trimmed.is_empty() && !out.iter().any(|x| x == trimmed) {
                out.push(trimmed.to_string());
            }
        }
        if let Some(ref single) = self.repo {
            let trimmed = single.trim();
            if !trimmed.is_empty() && !out.iter().any(|x| x == trimmed) {
                out.push(trimmed.to_string());
            }
        }
        out
    }

    /// Canonical key used to detect whether two agents' sandbox configs point to the exact same
    /// shared directory on disk.
    pub fn canonical_dir_key(&self, default_sandbox_dir: &Path) -> String {
        let raw = self.resolve_dir(default_sandbox_dir);
        fs::canonicalize(&raw)
            .unwrap_or(raw)
            .to_string_lossy()
            .to_string()
    }
}

pub fn sanitize_sandbox_slug(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.trim().to_ascii_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_dash = false;
        } else if (ch == '-' || ch == '_' || ch.is_whitespace()) && !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    trimmed.chars().take(48).collect()
}

pub fn sanitize_sandbox_entry_url(dir: &str, raw: Option<&str>) -> String {
    let Some(s) = raw.map(str::trim).filter(|v| !v.is_empty()) else {
        return String::new();
    };
    if s.starts_with("/sandbox/") || s.starts_with("/sandbox-api/") {
        if s.contains("..") {
            return String::new();
        }
        return s.to_string();
    }
    if s.starts_with("http://") || s.starts_with("https://") {
        return s.to_string();
    }
    let rel = s.trim_start_matches('/');
    if rel.is_empty() || rel.contains("..") {
        String::new()
    } else {
        format!("/sandbox/{dir}/{rel}")
    }
}

/// Persistent JSON configuration saved at `./data/subcore.config.json` (gitignored)
/// and editable directly through the Mac app onboarding flow & Hub Settings.
///
/// Precedence:
/// 1. Explicit runtime changes saved via the Mac app (`subcore.config.json`)
/// 2. Environment variables / `.env`
/// 3. Clean, generic defaults (safe for any fresh install)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SubcoreFileConfig {
    #[serde(default)]
    pub onboarding_completed: bool,
    #[serde(default)]
    pub user_name: Option<String>,
    #[serde(default)]
    pub agent_name: Option<String>,
    #[serde(default)]
    pub agent_tagline: Option<String>,
    #[serde(default)]
    pub tts_voice: Option<String>,
    /// Cortical LLM backend: "auto" | "agy" | "openai_compat" | "anthropic"
    #[serde(default)]
    pub cortex_provider: Option<String>,
    /// Base URL for OpenAI-compatible cortex (OpenAI, OpenRouter, Ollama, LM Studio, MLX)
    #[serde(default)]
    pub cortex_api_url: Option<String>,
    #[serde(default)]
    pub cortex_api_key: Option<String>,
    #[serde(default)]
    pub cortex_model: Option<String>,
    #[serde(default)]
    pub agy_bin: Option<String>,
    #[serde(default)]
    pub agy_model: Option<String>,
    #[serde(default)]
    pub agy_effort: Option<String>,
    /// Local Layer-2 reflex model (blank = Apple ~3B FoundationModel on macOS)
    #[serde(default)]
    pub small_llm_url: Option<String>,
    #[serde(default)]
    pub small_llm_model: Option<String>,
    #[serde(default)]
    pub small_llm_api_key: Option<String>,
    /// Optional two-tier live voice reflex front-end (fast banter + handoff to main brain)
    #[serde(default)]
    pub voice_reflex_enabled: Option<bool>,
    #[serde(default)]
    pub voice_reflex_url: Option<String>,
    #[serde(default)]
    pub voice_reflex_model: Option<String>,
    #[serde(default)]
    pub voice_reflex_api_key: Option<String>,
    /// Optional local V-JEPA 2 world-model sidecar for live camera surprise scoring
    #[serde(default)]
    pub vjepa_enabled: Option<bool>,
    #[serde(default)]
    pub vjepa_url: Option<String>,
    #[serde(default)]
    pub mock_hardware: Option<bool>,
    #[serde(default)]
    pub api_port: Option<u16>,
    #[serde(default)]
    pub latitude: Option<f64>,
    #[serde(default)]
    pub longitude: Option<f64>,
    #[serde(default)]
    pub bsky_handle: Option<String>,
    #[serde(default)]
    pub bsky_app_password: Option<String>,
    #[serde(default)]
    pub bsky_pds_url: Option<String>,
    #[serde(default)]
    pub bsky_enabled: Option<bool>,
    #[serde(default)]
    pub totem_url: Option<String>,
    #[serde(default)]
    pub totem_token: Option<String>,
    #[serde(default)]
    pub totem_arrival_scene: Option<String>,
    #[serde(default)]
    pub wiz_bulb_ips: Option<Vec<String>>,
    #[serde(default)]
    pub sandbox_github_repo: Option<String>,
    #[serde(default)]
    pub sandbox_deploy_url: Option<String>,
    #[serde(default)]
    pub ntfy_topic_url: Option<String>,
    #[serde(default)]
    pub ios_ingest_token: Option<String>,
    #[serde(default)]
    pub apns_bundle_id: Option<String>,
    #[serde(default)]
    pub sandboxes: Vec<SandboxAppConfig>,
    #[serde(default)]
    pub connections: ConnectionsConfig,
    #[serde(default = "default_hub_widgets")]
    pub hub_widgets: Vec<String>,
    #[serde(default)]
    pub hub_layout: Vec<HubWidgetPlacement>,
    /// Optional local source checkout path for human- or agent-triggered "Pull, Rebuild & Relaunch" from main.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_repo_path: Option<String>,
    /// Optional macOS codesign identity (e.g. "Developer ID Application: ...") used during local rebuilds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codesign_identity: Option<String>,
    /// When true, agents may safely trigger a local rebuild from human-merged `origin/main` via `<rebuild_app />`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_agent_rebuild: Option<bool>,
    /// Optional paired physical iOS device UDID for local Xcode/devicectl installs from `main`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ios_device_id: Option<String>,
    /// When true, automatically build & wirelessly install iOS onto `ios_device_id` after a rebuild when `ios/` changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_deploy_ios_on_rebuild: Option<bool>,
    /// Saved allow/ask/deny permission rules managed via live approval prompts and Preferences -> Permissions.
    #[serde(default)]
    pub permission_approvals: Vec<crate::core::permissions::PermissionApproval>,
}

static RUNTIME_CONFIG: OnceLock<RwLock<SubcoreFileConfig>> = OnceLock::new();
static RUNTIME_CONFIG_PATH: OnceLock<RwLock<Option<PathBuf>>> = OnceLock::new();
static RUNTIME_CONFIG_BY_PATH: OnceLock<RwLock<HashMap<PathBuf, SubcoreFileConfig>>> =
    OnceLock::new();

fn runtime_lock() -> &'static RwLock<SubcoreFileConfig> {
    RUNTIME_CONFIG.get_or_init(|| RwLock::new(SubcoreFileConfig::default()))
}

fn runtime_path_lock() -> &'static RwLock<Option<PathBuf>> {
    RUNTIME_CONFIG_PATH.get_or_init(|| RwLock::new(None))
}

fn runtime_by_path_lock() -> &'static RwLock<HashMap<PathBuf, SubcoreFileConfig>> {
    RUNTIME_CONFIG_BY_PATH.get_or_init(|| RwLock::new(HashMap::new()))
}

fn normalize_cfg_key(path: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
        if !parent.as_os_str().is_empty() {
            if let Ok(canon_parent) = fs::canonicalize(parent) {
                return canon_parent.join(name);
            }
        }
    }
    path.to_path_buf()
}

pub fn current_runtime_config() -> SubcoreFileConfig {
    runtime_lock()
        .read()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub fn runtime_config_path() -> Option<PathBuf> {
    runtime_path_lock().read().ok().and_then(|g| g.clone())
}

pub fn runtime_config_for_path(path: &Path) -> Option<SubcoreFileConfig> {
    let key = normalize_cfg_key(path);
    runtime_by_path_lock()
        .read()
        .ok()
        .and_then(|map| map.get(&key).or_else(|| map.get(path)).cloned())
}

pub fn set_runtime_config(cfg: SubcoreFileConfig) {
    if let Ok(mut g) = runtime_lock().write() {
        *g = cfg;
    }
}

fn set_runtime_config_primary(path: &Path, cfg: SubcoreFileConfig) {
    set_runtime_config(cfg);
    if let Ok(mut g) = runtime_path_lock().write() {
        *g = Some(normalize_cfg_key(path));
    }
}

pub fn set_runtime_config_for_path(path: &Path, cfg: SubcoreFileConfig) {
    let key = normalize_cfg_key(path);
    if let Ok(mut map) = runtime_by_path_lock().write() {
        map.insert(path.to_path_buf(), cfg.clone());
        map.insert(key, cfg);
    }
}

pub fn remove_runtime_config_for_path(path: &Path) {
    let key = normalize_cfg_key(path);
    if let Ok(mut map) = runtime_by_path_lock().write() {
        map.remove(path);
        map.remove(&key);
    }
    let cleared_primary = if let Ok(mut tracked) = runtime_path_lock().write() {
        if tracked.as_ref().is_some_and(|p| *p == key || *p == path) {
            *tracked = None;
            true
        } else {
            false
        }
    } else {
        false
    };
    if cleared_primary {
        set_runtime_config(SubcoreFileConfig::default());
    }
}

#[cfg(test)]
pub fn clear_runtime_config_cache() {
    set_runtime_config(SubcoreFileConfig::default());
    if let Ok(mut tracked) = runtime_path_lock().write() {
        *tracked = None;
    }
    if let Ok(mut map) = runtime_by_path_lock().write() {
        map.clear();
    }
}

pub fn current_user_name() -> String {
    let rt = current_runtime_config();
    clean_opt(&rt.user_name)
        .or_else(|| non_empty_env("USER_NAME"))
        .unwrap_or_else(|| "User".to_string())
}

pub fn current_agent_name() -> String {
    let rt = current_runtime_config();
    clean_opt(&rt.agent_name)
        .or_else(|| non_empty_env("AGENT_NAME"))
        .unwrap_or_else(|| "Subcore".to_string())
}

pub fn load_file_config(path: &Path) -> SubcoreFileConfig {
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<SubcoreFileConfig>(&raw).ok())
        .unwrap_or_default()
}

pub fn save_file_config(path: &Path, cfg: &SubcoreFileConfig) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create config directory: {e}"))?;
    }
    let json = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("failed to serialize config: {e}"))?;
    fs::write(path, json).map_err(|e| format!("failed to write {}: {e}", path.display()))?;
    set_runtime_config_for_path(path, cfg.clone());
    // Only update the legacy global fallback when writing the primary/non-nested agent config
    let is_nested_agent = path
        .components()
        .any(|c| c.as_os_str() == "agents");
    if !is_nested_agent {
        set_runtime_config_primary(path, cfg.clone());
    }
    Ok(())
}

pub fn upsert_sandbox_config(
    config_path: &Path,
    sandbox_root: &Path,
    mut entry: SandboxAppConfig,
) -> Result<SandboxAppConfig, String> {
    let slug = sanitize_sandbox_slug(if entry.id.trim().is_empty() {
        &entry.name
    } else {
        &entry.id
    });
    if slug.is_empty() {
        return Err("Sandbox id/name must contain at least one letter or digit.".to_string());
    }
    let dir = sanitize_sandbox_slug(if entry.dir.trim().is_empty() {
        &slug
    } else {
        &entry.dir
    });
    if dir.is_empty() || dir == "site" || dir == "studies" {
        return Err(format!("Reserved or invalid sandbox directory: {dir:?}"));
    }
    let name = if entry.name.trim().is_empty() {
        slug.clone()
    } else {
        entry.name.trim().chars().take(64).collect()
    };
    entry.id = slug.clone();
    entry.name = name;
    entry.dir = dir.clone();
    entry.entry_url = sanitize_sandbox_entry_url(&dir, Some(&entry.entry_url));
    entry.description = clean_opt(&entry.description);
    let mut normalized_repos: Vec<String> = Vec::new();
    for raw_r in entry.repos.drain(..) {
        for part in raw_r.split(['\n', ',']) {
            let clean = part.trim();
            if !clean.is_empty() && !normalized_repos.iter().any(|x| x == clean) {
                normalized_repos.push(clean.chars().take(240).collect());
            }
        }
    }
    if let Some(single) = clean_opt(&entry.repo) {
        for part in single.split(['\n', ',']) {
            let clean = part.trim();
            if !clean.is_empty() && !normalized_repos.iter().any(|x| x == clean) {
                normalized_repos.push(clean.chars().take(240).collect());
            }
        }
    }
    entry.repo = normalized_repos.first().cloned();
    entry.repos = normalized_repos;
    entry.bench_cmd = clean_opt(&entry.bench_cmd);
    entry.tick_cmd = clean_opt(&entry.tick_cmd);
    entry.instructions = clean_opt(&entry.instructions);
    entry.shared_path = clean_opt(&entry.shared_path);

    let target_dir = entry.resolve_dir(sandbox_root);
    let _ = fs::create_dir_all(&target_dir);

    let mut cfg = load_file_config(config_path);
    if let Some(existing) = cfg.sandboxes.iter_mut().find(|s| s.id == slug) {
        *existing = entry.clone();
    } else {
        cfg.sandboxes.push(entry.clone());
    }
    save_file_config(config_path, &cfg)?;
    Ok(entry)
}

pub fn remove_sandbox_config(config_path: &Path, id: &str) -> Result<bool, String> {
    let slug = sanitize_sandbox_slug(id);
    let mut cfg = load_file_config(config_path);
    let before = cfg.sandboxes.len();
    cfg.sandboxes.retain(|s| s.id != slug);
    let removed = cfg.sandboxes.len() != before;
    if removed {
        save_file_config(config_path, &cfg)?;
    }
    Ok(removed)
}

fn clean_opt(s: &Option<String>) -> Option<String> {
    s.as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(String::from)
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub config_path: PathBuf,
    pub user_name: String,
    pub default_agent_name: String,
    pub cortex_provider: String,
    pub cortex_api_url: Option<String>,
    pub cortex_api_key: Option<String>,
    pub cortex_model: Option<String>,
    pub mock_hardware: bool,
    pub db_path: PathBuf,
    pub dreams_path: PathBuf,
    pub inner_notebook_path: PathBuf,
    pub sandbox_dir: PathBuf,
    pub gallery_dir: PathBuf,
    pub local_cpu_watts: f64,
    pub api_port: u16,
    pub tick_interval_sec: u64,
    pub coros_poll_interval_min: u64,
    pub wiz_bulb_ips: Vec<String>,
    pub agy_bin: String,
    pub agy_model: String,
    pub agy_effort: String,
    pub tts_voice: String,
    pub agy_timeout_sec: u64,
    pub ema_alpha: f64,
    // Stage 1: Phone-first ingest, solar anchoring, and Motor Cortex actuators
    pub ios_ingest_token: Option<String>,
    pub ntfy_topic_url: Option<String>,
    pub ntfy_token: Option<String>,
    // Native Apple Push Notification service (APNs)
    pub apns_key_path: Option<PathBuf>,
    pub apns_key_id: Option<String>,
    pub apns_team_id: Option<String>,
    pub apns_bundle_id: String,
    pub focus_shortcut_on: String,
    pub focus_shortcut_off: String,
    pub home_arrival_wiz_brightness: i64,
    pub home_arrival_wiz_temp: i64,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    // Anomaly Totem Smart Home Hub (local Rust CLI + daemon)
    pub totem_bin: String,
    pub totem_url: Option<String>,
    pub totem_token: Option<String>,
    pub totem_arrival_scene: Option<String>,
    // Repo-scoped GitHub / Vercel deploy repo mounted inside sandbox
    pub sandbox_github_repo: Option<String>,
    pub sandbox_deploy_url: Option<String>,
    // Autonomous Creative Studio Loop (higher effort + multi-step self-iteration)
    pub creative_effort: String,
    pub creative_timeout_sec: u64,
    pub creative_max_steps: usize,
    // Pluggable Local Small Reflex Model (Linux/Docker Ollama or llama.cpp OpenAI-compatible
    // endpoint; defaults to macOS Apple ~3B FoundationModel when unset)
    pub small_llm_url: Option<String>,
    pub small_llm_model: String,
    pub small_llm_api_key: Option<String>,
    // Optional fast voice reflex front-end (off by default; inherits SmallModel when URL is blank)
    pub voice_reflex_enabled: bool,
    pub voice_reflex_url: Option<String>,
    pub voice_reflex_model: Option<String>,
    pub voice_reflex_api_key: Option<String>,
    // Optional local V-JEPA 2 predictive world-model sidecar for live vision (off by default)
    pub vjepa_enabled: bool,
    pub vjepa_url: Option<String>,
    // Dedicated Bluesky (AT Protocol) independent social life
    pub bsky_handle: Option<String>,
    pub bsky_app_password: Option<String>,
    pub bsky_pds_url: String,
    pub bsky_enabled: bool,
    // Extensible user-registered sandboxes / interactive co-dev labs
    pub sandboxes: Vec<SandboxAppConfig>,
    // Per-agent generalized connections & autonomy permissions
    pub connections: ConnectionsConfig,
    // Ordered list of Hub overview widget IDs enabled for this agent
    pub hub_widgets: Vec<String>,
    // Ordered + sized Hub widget placements (Apple Home Screen-style layout)
    pub hub_layout: Vec<HubWidgetPlacement>,
    // Multi-agent identifier ("primary" for default root data dir)
    pub agent_id: String,
    pub is_primary_agent: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            config_path: PathBuf::from("./data/subcore.config.json"),
            user_name: "User".to_string(),
            default_agent_name: "Subcore".to_string(),
            cortex_provider: "auto".to_string(),
            cortex_api_url: None,
            cortex_api_key: None,
            cortex_model: None,
            mock_hardware: true,
            db_path: PathBuf::from("./data/subcortical.db"),
            dreams_path: PathBuf::from("./data/dreams.md"),
            inner_notebook_path: PathBuf::from("./data/inner_notebook.md"),
            sandbox_dir: PathBuf::from("./data/sandbox"),
            gallery_dir: PathBuf::from("./data/gallery"),
            local_cpu_watts: 0.6,
            api_port: 8080,
            tick_interval_sec: 30,
            coros_poll_interval_min: 15,
            wiz_bulb_ips: Vec::new(),
            agy_bin: "agy".to_string(),
            agy_model: String::new(),
            agy_effort: "low".to_string(),
            tts_voice: crate::core::voice_stream::DEFAULT_TTS_VOICE.to_string(),
            agy_timeout_sec: 180,
            ema_alpha: 0.15,
            ios_ingest_token: None,
            ntfy_topic_url: None,
            ntfy_token: None,
            apns_key_path: None,
            apns_key_id: None,
            apns_team_id: None,
            apns_bundle_id: "com.subcore.companion".to_string(),
            focus_shortcut_on: "Subcore Evening DND".to_string(),
            focus_shortcut_off: "Subcore Focus Off".to_string(),
            home_arrival_wiz_brightness: 120,
            home_arrival_wiz_temp: 2700,
            latitude: None,
            longitude: None,
            totem_bin: "totem".to_string(),
            totem_url: None,
            totem_token: None,
            totem_arrival_scene: None,
            sandbox_github_repo: None,
            sandbox_deploy_url: None,
            creative_effort: "high".to_string(),
            creative_timeout_sec: 300,
            creative_max_steps: 40,
            small_llm_url: None,
            small_llm_model: "qwen2.5:3b".to_string(),
            small_llm_api_key: None,
            voice_reflex_enabled: false,
            voice_reflex_url: None,
            voice_reflex_model: None,
            voice_reflex_api_key: None,
            vjepa_enabled: false,
            vjepa_url: None,
            bsky_handle: None,
            bsky_app_password: None,
            bsky_pds_url: "https://bsky.social".to_string(),
            bsky_enabled: true,
            sandboxes: Vec::new(),
            connections: ConnectionsConfig::default(),
            hub_widgets: default_hub_widgets(),
            hub_layout: default_hub_layout(),
            agent_id: "primary".to_string(),
            is_primary_agent: true,
        }
    }
}

fn non_empty_env(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn default_data_dir() -> PathBuf {
    if let Some(dir) = non_empty_env("SUBCORE_DATA_DIR") {
        let p = PathBuf::from(dir);
        let _ = fs::create_dir_all(&p);
        return p;
    }
    // In a source checkout, keep local ./data right beside the repo
    if Path::new("./web/index.html").is_file() || Path::new("./src-tauri/Cargo.toml").is_file() {
        return PathBuf::from("./data");
    }
    // When launched as a packaged macOS .app bundle (/Applications/Subcore.app),
    // store all private companion state inside ~/Library/Application Support/Subcore
    if let Ok(home) = env::var("HOME") {
        let dir = if cfg!(target_os = "macos") {
            PathBuf::from(home).join("Library/Application Support/Subcore")
        } else {
            PathBuf::from(home).join(".local/share/subcore")
        };
        let _ = fs::create_dir_all(&dir);
        return dir;
    }
    PathBuf::from("./data")
}

/// Resolves the `web/` frontend directory for the Axum companion HTTP server (`:8080`),
/// working identically in both source checkouts (`./web`) and packaged macOS `.app` bundles.
pub fn resolve_web_dir() -> PathBuf {
    if Path::new("./web/index.html").is_file() {
        return PathBuf::from("./web");
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(macos_dir) = exe.parent() {
            let candidates = [
                macos_dir.join("../Resources/_up_/web"),
                macos_dir.join("../Resources/web"),
                macos_dir.join("web"),
            ];
            for c in candidates {
                if c.join("index.html").is_file() {
                    return c;
                }
            }
        }
    }
    PathBuf::from("./web")
}

impl Settings {
    pub fn load() -> Self {
        let _ = dotenvy::dotenv();
        let data_dir = default_data_dir();
        let _ = dotenvy::from_path(data_dir.join(".env"));

        let config_path = PathBuf::from(
            non_empty_env("SUBCORE_CONFIG_PATH")
                .unwrap_or_else(|| data_dir.join("subcore.config.json").to_string_lossy().into_owned()),
        );
        let file_cfg = load_file_config(&config_path);
        set_runtime_config_primary(&config_path, file_cfg.clone());
        set_runtime_config_for_path(&config_path, file_cfg.clone());

        let user_name = clean_opt(&file_cfg.user_name)
            .or_else(|| non_empty_env("USER_NAME"))
            .unwrap_or_else(|| "User".to_string());
        let default_agent_name = clean_opt(&file_cfg.agent_name)
            .or_else(|| non_empty_env("AGENT_NAME"))
            .unwrap_or_else(|| "Subcore".to_string());

        let cortex_provider = clean_opt(&file_cfg.cortex_provider)
            .or_else(|| non_empty_env("CORTEX_PROVIDER"))
            .unwrap_or_else(|| "auto".to_string());
        let cortex_api_url =
            clean_opt(&file_cfg.cortex_api_url).or_else(|| non_empty_env("CORTEX_API_URL"));
        let cortex_api_key = clean_opt(&file_cfg.cortex_api_key)
            .or_else(|| non_empty_env("CORTEX_API_KEY"))
            .or_else(|| non_empty_env("OPENAI_API_KEY"))
            .or_else(|| non_empty_env("ANTHROPIC_API_KEY"));
        let cortex_model =
            clean_opt(&file_cfg.cortex_model).or_else(|| non_empty_env("CORTEX_MODEL"));

        let mock_hardware = file_cfg
            .mock_hardware
            .or_else(|| {
                env::var("MOCK_HARDWARE")
                    .ok()
                    .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            })
            .unwrap_or(false);

        let db_path = env::var("DB_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|_| data_dir.join("subcortical.db"));
        let dreams_path = env::var("DREAMS_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|_| data_dir.join("dreams.md"));
        let inner_notebook_path = env::var("INNER_NOTEBOOK_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|_| data_dir.join("inner_notebook.md"));
        let sandbox_dir = env::var("SANDBOX_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| data_dir.join("sandbox"));
        let gallery_dir = env::var("GALLERY_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| data_dir.join("gallery"));
        let local_cpu_watts = env::var("LOCAL_CPU_WATTS")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|&v| v > 0.05 && v < 100.0)
            .unwrap_or(0.6);
        let api_port = file_cfg
            .api_port
            .filter(|&v| v > 0)
            .or_else(|| {
                env::var("API_PORT")
                    .ok()
                    .and_then(|v| v.parse::<u16>().ok())
                    .filter(|&v| v > 0)
            })
            .unwrap_or(8080);
        let tick_interval_sec = env::var("TICK_INTERVAL_SEC")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|&v| v > 0)
            .unwrap_or(30);
        let coros_poll_interval_min = env::var("COROS_POLL_INTERVAL_MIN")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|&v| v > 0)
            .unwrap_or(15);

        let wiz_bulb_ips = file_cfg
            .wiz_bulb_ips
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| {
                env::var("WIZ_BULB_IPS")
                    .unwrap_or_default()
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            });

        let agy_bin = clean_opt(&file_cfg.agy_bin)
            .or_else(|| non_empty_env("AGY_BIN"))
            .unwrap_or_else(|| "agy".to_string());
        let agy_model = clean_opt(&file_cfg.agy_model)
            .or_else(|| non_empty_env("AGY_MODEL"))
            .unwrap_or_default();
        let agy_effort = clean_opt(&file_cfg.agy_effort)
            .or_else(|| non_empty_env("AGY_EFFORT"))
            .unwrap_or_else(|| "low".to_string());
        let tts_voice = crate::core::voice_stream::resolve_tts_voice(
            file_cfg.tts_voice.as_deref(),
            None,
        );
        let agy_timeout_sec = env::var("AGY_TIMEOUT_SEC")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|&v| v >= 5)
            .unwrap_or(180);
        let ema_alpha = env::var("EMA_ALPHA")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .map(|v| v.clamp(0.01, 1.0))
            .unwrap_or(0.15);

        let ios_ingest_token =
            clean_opt(&file_cfg.ios_ingest_token).or_else(|| non_empty_env("IOS_INGEST_TOKEN"));
        let ntfy_topic_url =
            clean_opt(&file_cfg.ntfy_topic_url).or_else(|| non_empty_env("NTFY_TOPIC_URL"));
        let ntfy_token = non_empty_env("NTFY_TOKEN");
        let apns_key_path = non_empty_env("APNS_KEY_PATH").map(PathBuf::from);
        let apns_key_id = non_empty_env("APNS_KEY_ID");
        let apns_team_id = non_empty_env("APNS_TEAM_ID");
        let apns_bundle_id = clean_opt(&file_cfg.apns_bundle_id)
            .or_else(|| non_empty_env("APNS_BUNDLE_ID"))
            .unwrap_or_else(|| "com.subcore.companion".to_string());
        let focus_shortcut_on = non_empty_env("FOCUS_SHORTCUT_ON")
            .unwrap_or_else(|| "Subcore Evening DND".to_string());
        let focus_shortcut_off = non_empty_env("FOCUS_SHORTCUT_OFF")
            .unwrap_or_else(|| "Subcore Focus Off".to_string());
        let home_arrival_wiz_brightness = env::var("HOME_ARRIVAL_WIZ_BRIGHTNESS")
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
            .map(|v| v.clamp(10, 255))
            .unwrap_or(120);
        let home_arrival_wiz_temp = env::var("HOME_ARRIVAL_WIZ_TEMP")
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
            .map(|v| v.clamp(2200, 6500))
            .unwrap_or(2700);
        let latitude = file_cfg
            .latitude
            .filter(|v| (-90.0..=90.0).contains(v))
            .or_else(|| {
                env::var("LATITUDE")
                    .ok()
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .filter(|v| (-90.0..=90.0).contains(v))
            });
        let longitude = file_cfg
            .longitude
            .filter(|v| (-180.0..=180.0).contains(v))
            .or_else(|| {
                env::var("LONGITUDE")
                    .ok()
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .filter(|v| (-180.0..=180.0).contains(v))
            });

        let totem_bin = non_empty_env("TOTEM_BIN").unwrap_or_else(|| "totem".to_string());
        let totem_url = clean_opt(&file_cfg.totem_url).or_else(|| non_empty_env("TOTEM_URL"));
        let totem_token =
            clean_opt(&file_cfg.totem_token).or_else(|| non_empty_env("TOTEM_TOKEN"));
        let totem_arrival_scene = clean_opt(&file_cfg.totem_arrival_scene)
            .or_else(|| non_empty_env("TOTEM_ARRIVAL_SCENE"));
        let sandbox_github_repo = clean_opt(&file_cfg.sandbox_github_repo)
            .or_else(|| non_empty_env("SANDBOX_GITHUB_REPO"));
        let sandbox_deploy_url = clean_opt(&file_cfg.sandbox_deploy_url)
            .or_else(|| non_empty_env("SANDBOX_DEPLOY_URL"));
        let creative_effort =
            non_empty_env("CREATIVE_EFFORT").unwrap_or_else(|| "high".to_string());
        let creative_timeout_sec = env::var("CREATIVE_TIMEOUT_SEC")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|&v| v >= 30)
            .unwrap_or(300);
        let creative_max_steps = env::var("CREATIVE_MAX_STEPS")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .map(|v| v.clamp(1, 100))
            .unwrap_or(40);
        let small_llm_url =
            clean_opt(&file_cfg.small_llm_url).or_else(|| non_empty_env("SMALL_LLM_URL"));
        let small_llm_model = clean_opt(&file_cfg.small_llm_model)
            .or_else(|| non_empty_env("SMALL_LLM_MODEL"))
            .unwrap_or_else(|| "qwen2.5:3b".to_string());
        let small_llm_api_key = clean_opt(&file_cfg.small_llm_api_key)
            .or_else(|| non_empty_env("SMALL_LLM_API_KEY"));
        let voice_reflex_enabled = file_cfg
            .voice_reflex_enabled
            .or_else(|| {
                env::var("VOICE_REFLEX_ENABLED")
                    .ok()
                    .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            })
            .unwrap_or(false);
        let voice_reflex_url =
            clean_opt(&file_cfg.voice_reflex_url).or_else(|| non_empty_env("VOICE_REFLEX_URL"));
        let voice_reflex_model =
            clean_opt(&file_cfg.voice_reflex_model).or_else(|| non_empty_env("VOICE_REFLEX_MODEL"));
        let voice_reflex_api_key = clean_opt(&file_cfg.voice_reflex_api_key)
            .or_else(|| non_empty_env("VOICE_REFLEX_API_KEY"));
        let vjepa_enabled = file_cfg
            .vjepa_enabled
            .or_else(|| {
                env::var("SUBCORE_VJEPA_ENABLED")
                    .ok()
                    .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            })
            .unwrap_or(false);
        let vjepa_url =
            clean_opt(&file_cfg.vjepa_url).or_else(|| non_empty_env("SUBCORE_VJEPA_URL"));
        let bsky_handle =
            clean_opt(&file_cfg.bsky_handle).or_else(|| non_empty_env("BSKY_HANDLE"));
        let bsky_app_password =
            clean_opt(&file_cfg.bsky_app_password).or_else(|| non_empty_env("BSKY_APP_PASSWORD"));
        let bsky_pds_url = clean_opt(&file_cfg.bsky_pds_url)
            .or_else(|| non_empty_env("BSKY_PDS_URL"))
            .unwrap_or_else(|| "https://bsky.social".to_string());
        let bsky_enabled = file_cfg
            .bsky_enabled
            .or_else(|| {
                env::var("BSKY_ENABLED")
                    .ok()
                    .map(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "false" | "no"))
            })
            .unwrap_or(true);

        Self {
            config_path,
            user_name,
            default_agent_name,
            cortex_provider,
            cortex_api_url,
            cortex_api_key,
            cortex_model,
            mock_hardware,
            db_path,
            dreams_path,
            inner_notebook_path,
            sandbox_dir,
            gallery_dir,
            local_cpu_watts,
            api_port,
            tick_interval_sec,
            coros_poll_interval_min,
            wiz_bulb_ips,
            agy_bin,
            agy_model,
            agy_effort,
            tts_voice,
            agy_timeout_sec,
            ema_alpha,
            ios_ingest_token,
            ntfy_topic_url,
            ntfy_token,
            apns_key_path,
            apns_key_id,
            apns_team_id,
            apns_bundle_id,
            focus_shortcut_on,
            focus_shortcut_off,
            home_arrival_wiz_brightness,
            home_arrival_wiz_temp,
            latitude,
            longitude,
            totem_bin,
            totem_url,
            totem_token,
            totem_arrival_scene,
            sandbox_github_repo,
            sandbox_deploy_url,
            creative_effort,
            creative_timeout_sec,
            creative_max_steps,
            small_llm_url,
            small_llm_model,
            small_llm_api_key,
            voice_reflex_enabled,
            voice_reflex_url,
            voice_reflex_model,
            voice_reflex_api_key,
            vjepa_enabled,
            vjepa_url,
            bsky_handle,
            bsky_app_password,
            bsky_pds_url,
            bsky_enabled,
            sandboxes: file_cfg.sandboxes,
            connections: file_cfg.connections,
            hub_widgets: if file_cfg.hub_widgets.is_empty() {
                default_hub_widgets()
            } else {
                file_cfg.hub_widgets.clone()
            },
            hub_layout: if !file_cfg.hub_layout.is_empty() {
                normalize_hub_layout(file_cfg.hub_layout)
            } else if !file_cfg.hub_widgets.is_empty() {
                normalize_hub_layout(
                    file_cfg
                        .hub_widgets
                        .into_iter()
                        .map(|id| {
                            let (w, h) = default_widget_dims(&id);
                            HubWidgetPlacement { id, x: 0, y: 0, w, h, size: None }
                        })
                        .collect(),
                )
            } else {
                default_hub_layout()
            },
            agent_id: "primary".to_string(),
            is_primary_agent: true,
        }
    }

    /// Build an isolated `Settings` instance for a secondary agent stored under `data_dir`
    /// (`./data/agents/<id>/`), inheriting host cortex/provider defaults when not overridden
    /// while isolating SQLite DB, memory files, sandboxes, gallery, Bluesky, and connections.
    pub fn for_agent_dir(base: &Settings, profile: &AgentProfile, data_dir: &Path) -> Self {
        let _ = fs::create_dir_all(data_dir);
        let config_path = data_dir.join("subcore.config.json");
        let file_cfg = load_file_config(&config_path);
        set_runtime_config_for_path(&config_path, file_cfg.clone());

        let mut s = base.clone();
        s.agent_id = profile.id.clone();
        s.is_primary_agent = profile.is_primary || profile.id == "primary";
        s.config_path = config_path;
        s.db_path = data_dir.join("subcortical.db");
        s.dreams_path = data_dir.join("dreams.md");
        s.inner_notebook_path = data_dir.join("inner_notebook.md");
        s.sandbox_dir = data_dir.join("sandbox");
        s.gallery_dir = data_dir.join("gallery");
        s.default_agent_name = clean_opt(&file_cfg.agent_name).unwrap_or_else(|| profile.name.clone());
        // Secondary agents NEVER inherit the primary agent's personal Bluesky, sandboxes, or custom voice!
        if !s.is_primary_agent {
            s.tts_voice = crate::core::voice_stream::resolve_tts_voice(
                file_cfg.tts_voice.as_deref(),
                None,
            );
            s.bsky_handle = clean_opt(&file_cfg.bsky_handle);
            s.bsky_app_password = clean_opt(&file_cfg.bsky_app_password);
            s.bsky_enabled = file_cfg.bsky_enabled.unwrap_or(false);
            s.sandbox_github_repo = clean_opt(&file_cfg.sandbox_github_repo);
            s.sandbox_deploy_url = clean_opt(&file_cfg.sandbox_deploy_url);
        } else if let Some(v) = clean_opt(&file_cfg.tts_voice) {
            s.tts_voice = v;
        }
        s.sandboxes = file_cfg.sandboxes;
        s.connections = file_cfg.connections;
        s.hub_widgets = if file_cfg.hub_widgets.is_empty() {
            default_hub_widgets()
        } else {
            file_cfg.hub_widgets.clone()
        };
        s.hub_layout = if !file_cfg.hub_layout.is_empty() {
            normalize_hub_layout(file_cfg.hub_layout)
        } else {
            normalize_hub_layout(
                s.hub_widgets
                    .iter()
                    .map(|id| {
                        let (w, h) = default_widget_dims(id);
                        HubWidgetPlacement { id: id.clone(), x: 0, y: 0, w, h, size: None }
                    })
                    .collect(),
            )
        };
        s
    }

    /// Build a deterministic, host-isolated `Settings` scoped inside `dir` for unit tests.
    /// Never reads host `./data/subcore.config.json`, host `.env`, or global `RUNTIME_CONFIG`.
    #[cfg(test)]
    pub fn for_test(dir: &Path) -> Self {
        let mut s = Self::default();
        s.config_path = dir.join("subcore.config.json");
        s.db_path = dir.join("subcortical.db");
        s.dreams_path = dir.join("dreams.md");
        s.inner_notebook_path = dir.join("inner_notebook.md");
        s.sandbox_dir = dir.join("sandbox");
        s.gallery_dir = dir.join("gallery");
        s.mock_hardware = true;
        s
    }

    /// Build a unique, host-isolated `Settings` pointing at an ephemeral temp directory
    /// without touching the filesystem until the test writes to it.
    #[cfg(test)]
    pub fn for_test_ephemeral() -> Self {
        static TEST_COUNTER: std::sync::atomic::AtomicU64 =
            std::sync::atomic::AtomicU64::new(0);
        let n = TEST_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = env::temp_dir().join(format!(
            "subcore_test_isolated_{}_{}",
            std::process::id(),
            n
        ));
        Self::for_test(&dir)
    }

    fn resolve_runtime_config(&self) -> SubcoreFileConfig {
        if let Some(rt) = runtime_config_for_path(&self.config_path) {
            return rt;
        }
        if self.is_primary_agent {
            let default_sentinel = Path::new("./data/subcore.config.json");
            let normalized = normalize_cfg_key(&self.config_path);
            let matches_tracked = runtime_config_path()
                .as_ref()
                .is_some_and(|tracked| *tracked == normalized);
            if self.config_path == default_sentinel || matches_tracked {
                return current_runtime_config();
            }
        }
        load_file_config(&self.config_path)
    }

    /// Returns a snapshot of `Settings` merged with any live edits saved from the Mac app UI
    /// so onboarding & config changes take effect immediately without restarting the hub.
    pub fn effective(&self) -> Self {
        let rt = self.resolve_runtime_config();
        let mut s = self.clone();
        if let Some(v) = clean_opt(&rt.user_name) {
            s.user_name = v;
        }
        if let Some(v) = clean_opt(&rt.agent_name) {
            s.default_agent_name = v;
        }
        if let Some(v) = clean_opt(&rt.cortex_provider) {
            s.cortex_provider = v;
        }
        if let Some(v) = clean_opt(&rt.cortex_api_url) {
            s.cortex_api_url = Some(v);
        }
        if let Some(v) = clean_opt(&rt.cortex_api_key) {
            s.cortex_api_key = Some(v);
        }
        if let Some(v) = clean_opt(&rt.cortex_model) {
            s.cortex_model = Some(v);
        }
        if let Some(v) = clean_opt(&rt.agy_bin) {
            s.agy_bin = v;
        }
        if let Some(v) = clean_opt(&rt.agy_model) {
            s.agy_model = v;
        }
        if let Some(v) = clean_opt(&rt.agy_effort) {
            s.agy_effort = v;
        }
        if let Some(v) = clean_opt(&rt.tts_voice) {
            s.tts_voice = v;
        }
        if let Some(v) = clean_opt(&rt.small_llm_url) {
            s.small_llm_url = Some(v);
        }
        if let Some(v) = clean_opt(&rt.small_llm_model) {
            s.small_llm_model = v;
        }
        if let Some(v) = clean_opt(&rt.small_llm_api_key) {
            s.small_llm_api_key = Some(v);
        }
        if let Some(v) = rt.voice_reflex_enabled {
            s.voice_reflex_enabled = v;
        }
        if let Some(v) = clean_opt(&rt.voice_reflex_url) {
            s.voice_reflex_url = Some(v);
        } else if env::var("VOICE_REFLEX_URL").is_err() {
            s.voice_reflex_url = None;
        }
        if let Some(v) = clean_opt(&rt.voice_reflex_model) {
            s.voice_reflex_model = Some(v);
        } else if env::var("VOICE_REFLEX_MODEL").is_err() {
            s.voice_reflex_model = None;
        }
        if let Some(v) = clean_opt(&rt.voice_reflex_api_key) {
            s.voice_reflex_api_key = Some(v);
        }
        if let Some(v) = rt.vjepa_enabled {
            s.vjepa_enabled = v;
        }
        if let Some(v) = clean_opt(&rt.vjepa_url) {
            s.vjepa_url = Some(v);
        } else if env::var("SUBCORE_VJEPA_URL").is_err() {
            s.vjepa_url = None;
        }
        if let Some(v) = rt.mock_hardware {
            s.mock_hardware = v;
        }
        if let Some(v) = rt.latitude.filter(|v| (-90.0..=90.0).contains(v)) {
            s.latitude = Some(v);
        }
        if let Some(v) = rt.longitude.filter(|v| (-180.0..=180.0).contains(v)) {
            s.longitude = Some(v);
        }
        if let Some(v) = clean_opt(&rt.bsky_handle) {
            s.bsky_handle = Some(v);
        }
        if let Some(v) = clean_opt(&rt.bsky_app_password) {
            s.bsky_app_password = Some(v);
        }
        if let Some(v) = clean_opt(&rt.bsky_pds_url) {
            s.bsky_pds_url = v;
        }
        if let Some(v) = rt.bsky_enabled {
            s.bsky_enabled = v;
        }
        if let Some(v) = clean_opt(&rt.totem_url) {
            s.totem_url = Some(v);
        }
        if let Some(v) = clean_opt(&rt.totem_token) {
            s.totem_token = Some(v);
        }
        if let Some(v) = clean_opt(&rt.totem_arrival_scene) {
            s.totem_arrival_scene = Some(v);
        }
        if let Some(v) = rt.wiz_bulb_ips.filter(|v| !v.is_empty()) {
            s.wiz_bulb_ips = v;
        }
        if let Some(v) = clean_opt(&rt.sandbox_github_repo) {
            s.sandbox_github_repo = Some(v);
        }
        if let Some(v) = clean_opt(&rt.sandbox_deploy_url) {
            s.sandbox_deploy_url = Some(v);
        }
        if let Some(v) = clean_opt(&rt.ntfy_topic_url) {
            s.ntfy_topic_url = Some(v);
        }
        if let Some(v) = clean_opt(&rt.ios_ingest_token) {
            s.ios_ingest_token = Some(v);
        }
        if let Some(v) = clean_opt(&rt.apns_bundle_id) {
            s.apns_bundle_id = v;
        }
        s.sandboxes = rt.sandboxes;
        s.connections = rt.connections;
        if !rt.hub_layout.is_empty() {
            s.hub_layout = normalize_hub_layout(rt.hub_layout);
            s.hub_widgets = s.hub_layout.iter().map(|p| p.id.clone()).collect();
        } else if !rt.hub_widgets.is_empty() {
            s.hub_widgets = rt.hub_widgets;
            s.hub_layout = normalize_hub_layout(
                s.hub_widgets
                    .iter()
                    .map(|id| {
                        let (w, h) = default_widget_dims(id);
                        HubWidgetPlacement { id: id.clone(), x: 0, y: 0, w, h, size: None }
                    })
                    .collect(),
            );
        }
        s
    }

    pub fn effective_user_name(&self) -> String {
        let rt = self.resolve_runtime_config();
        clean_opt(&rt.user_name)
            .unwrap_or_else(|| self.user_name.clone())
    }

    pub fn bluesky_configured(&self) -> bool {
        let eff = self.effective();
        eff.bsky_enabled
            && eff.connections.bluesky.can_read()
            && eff.bsky_handle.as_deref().is_some_and(|s| !s.is_empty())
            && eff
                .bsky_app_password
                .as_deref()
                .is_some_and(|s| !s.is_empty())
    }

    pub fn bluesky_can_write_autonomous(&self) -> bool {
        let eff = self.effective();
        self.bluesky_configured() && eff.connections.bluesky.can_write_autonomous()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn json_config_roundtrips_and_applies_live_runtime_overrides() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("subcore_cfg_{nanos}"));
        let cfg_path = dir.join("subcore.config.json");

        let cfg = SubcoreFileConfig {
            onboarding_completed: true,
            user_name: Some("Alex".to_string()),
            agent_name: Some("Kestrel".to_string()),
            cortex_provider: Some("openai_compat".to_string()),
            cortex_api_url: Some("http://127.0.0.1:11434/v1".to_string()),
            cortex_model: Some("qwen2.5:7b".to_string()),
            mock_hardware: Some(false),
            ..SubcoreFileConfig::default()
        };
        save_file_config(&cfg_path, &cfg).expect("save config");
        let loaded = load_file_config(&cfg_path);
        assert!(loaded.onboarding_completed);
        assert_eq!(loaded.user_name.as_deref(), Some("Alex"));
        assert_eq!(loaded.agent_name.as_deref(), Some("Kestrel"));

        let base = Settings::default();
        let eff = base.effective();
        assert_eq!(eff.user_name, "Alex");
        assert_eq!(eff.cortex_provider, "openai_compat");
        assert_eq!(eff.cortex_model.as_deref(), Some("qwen2.5:7b"));
        assert!(!eff.mock_hardware);

        // Reset global runtime override so other tests stay isolated
        clear_runtime_config_cache();
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn per_agent_config_and_connections_stay_isolated() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("subcore_multi_{nanos}"));
        let primary_cfg = root.join("subcore.config.json");
        let agent_dir = root.join("agents").join("atlas");

        let mut base = Settings::default();
        base.config_path = primary_cfg.clone();
        base.tts_voice = "bm_fable".to_string();
        base.bsky_handle = Some("primary.bsky.social".to_string());
        base.bsky_app_password = Some("secret-pass".to_string());
        let mut p_file = SubcoreFileConfig::default();
        p_file.agent_name = Some("Primary".to_string());
        p_file.tts_voice = Some("bm_fable".to_string());
        p_file.connections.bluesky = ConnectionPolicy::new(true, AutonomyPermission::Autonomous);
        save_file_config(&primary_cfg, &p_file).expect("save primary");

        let profile = AgentProfile {
            id: "atlas".to_string(),
            name: "Atlas".to_string(),
            tagline: Some("research".to_string()),
            accent: "#a78bfa".to_string(),
            is_primary: false,
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        let mut a_file = SubcoreFileConfig::default();
        a_file.agent_name = Some("Atlas".to_string());
        a_file.tts_voice = Some("af_nova".to_string());
        a_file.connections = ConnectionsConfig::for_preset("researcher");
        save_file_config(&agent_dir.join("subcore.config.json"), &a_file).expect("save atlas");

        let atlas_settings = Settings::for_agent_dir(&base, &profile, &agent_dir);
        let default_profile = AgentProfile {
            id: "echo".to_string(),
            name: "Echo".to_string(),
            tagline: None,
            accent: "#34d399".to_string(),
            is_primary: false,
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        let echo_settings = Settings::for_agent_dir(&base, &default_profile, &root.join("agents").join("echo"));
        let p_eff = base.effective();
        let a_eff = atlas_settings.effective();
        let e_eff = echo_settings.effective();

        assert_eq!(p_eff.default_agent_name, "Primary");
        assert_eq!(p_eff.tts_voice, "bm_fable");
        assert!(base.bluesky_can_write_autonomous());
        assert_eq!(a_eff.default_agent_name, "Atlas");
        assert_eq!(a_eff.tts_voice, "af_nova");
        assert_eq!(e_eff.tts_voice, crate::core::voice_stream::DEFAULT_TTS_VOICE);
        assert!(!atlas_settings.bluesky_configured());
        assert!(!a_eff.connections.creative_builds.can_write_autonomous());
        assert!(a_eff.connections.web_discovery.can_write_autonomous());
        assert!(!a_eff.connections.physiology.can_read());

        clear_runtime_config_cache();
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn shared_sandbox_resolves_shared_path_and_rejects_parent_traversal() {
        let default_dir = PathBuf::from("/tmp/agent_b/sandbox");
        let shared = SandboxAppConfig {
            id: "lab".to_string(),
            name: "Shared Lab".to_string(),
            dir: "lab".to_string(),
            shared_path: Some("/tmp/primary/sandbox/lab".to_string()),
            ..Default::default()
        };
        assert_eq!(shared.resolve_dir(&default_dir), PathBuf::from("/tmp/primary/sandbox/lab"));

        let unsafe_sb = SandboxAppConfig {
            id: "bad".to_string(),
            name: "Bad".to_string(),
            dir: "bad".to_string(),
            shared_path: Some("/tmp/../etc/passwd".to_string()),
            ..Default::default()
        };
        assert_eq!(unsafe_sb.resolve_dir(&default_dir), PathBuf::from("/tmp/agent_b/sandbox/bad"));
    }
}

#[cfg(test)]
#[path = "config_isolation_tests.rs"]
mod isolation_tests;
