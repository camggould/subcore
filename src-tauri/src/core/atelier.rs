use std::collections::HashSet;
use std::path::Path;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::config::Settings;
use crate::core::curiosity::CuriosityEngine;
use crate::db::EpisodicDb;

pub const ATELIER_STATE_KV_KEY: &str = "atelier_state_v1";

/// A persistent, multi-session creative ambition that survives sleep, fatigue,
/// and hub restarts so the agent can compound work across days instead of shrinking
/// every idea into a single-sitting throwaway sketch.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreativeArc {
    pub slug: String,
    pub title: String,
    pub vision: String,
    #[serde(default)]
    pub workspace_dir: Option<String>,
    /// `"active"` | `"paused"` | `"shipped"` | `"retired"`
    pub status: String,
    #[serde(default)]
    pub sessions: u32,
    /// Consecutive fatigue-aborted or stalled sessions (observational telemetry; no hardcoded pause wall)
    #[serde(default)]
    pub stalled_sessions: u32,
    pub current_frontier: String,
    #[serde(default)]
    pub milestones: Vec<String>,
    #[serde(default)]
    pub draws_from: Vec<String>,
    /// Concrete files modified in the last session (auto-captured by sandbox so resumed runs don't re-scan).
    #[serde(default)]
    pub handoff_files: Vec<String>,
    /// Rolling last concrete step notes from the previous session (eliminates 40-step wall amnesia).
    #[serde(default)]
    pub handoff_steps: Vec<String>,
    /// Rich concrete handoff prose (cleared bugs, verified checks, exact next move) surviving across sessions.
    #[serde(default)]
    pub handoff_note: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Reusable craft/architectural insight crystallized during a Studio run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CraftLesson {
    pub summary: String,
    #[serde(default)]
    pub source_arc: Option<String>,
    pub created_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern_key: Option<String>,
    #[serde(default)]
    pub occurrences: u32,
}

/// Historical record of a completed or checkpointed Studio session, used to
/// compute generalized habituation / novelty without hardcoding genres.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildRecord {
    pub title: String,
    pub summary: String,
    #[serde(default)]
    pub workspace_dir: Option<String>,
    #[serde(default)]
    pub arc_slug: Option<String>,
    #[serde(default)]
    pub is_continuation: bool,
    pub novelty_score: f64,
    pub completed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AtelierState {
    #[serde(default)]
    pub arcs: Vec<CreativeArc>,
    #[serde(default)]
    pub craft_lessons: Vec<CraftLesson>,
    #[serde(default)]
    pub recent_builds: Vec<BuildRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceItem {
    pub name: String,
    pub is_dir: bool,
    pub file_count: usize,
    pub total_kb: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AtelierSnapshot {
    pub active_arcs: Vec<CreativeArc>,
    pub shipped_arcs_count: usize,
    pub craft_lessons: Vec<CraftLesson>,
    pub recent_builds: Vec<BuildRecord>,
    pub recent_novelty_avg: f64,
    pub habituated_warning: bool,
}

pub struct Atelier;

impl Atelier {
    pub fn load(db: &EpisodicDb) -> AtelierState {
        db.get_kv(ATELIER_STATE_KV_KEY)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<AtelierState>(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save(db: &EpisodicDb, state: &AtelierState) {
        if let Ok(json) = serde_json::to_string(state) {
            let _ = db.set_kv(ATELIER_STATE_KV_KEY, &json);
        }
    }

    pub fn snapshot(db: &EpisodicDb) -> AtelierSnapshot {
        let state = Self::load(db);
        let mut active_arcs: Vec<CreativeArc> = state
            .arcs
            .iter()
            .filter(|a| a.status == "active")
            .cloned()
            .collect();
        active_arcs.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));

        let shipped_arcs_count = state.arcs.iter().filter(|a| a.status == "shipped").count();

        let recent_window: Vec<&BuildRecord> = state.recent_builds.iter().rev().take(4).collect();
        let recent_novelty_avg = if recent_window.is_empty() {
            0.85
        } else {
            recent_window.iter().map(|b| b.novelty_score).sum::<f64>() / recent_window.len() as f64
        };
        let standalone_streak = state
            .recent_builds
            .iter()
            .rev()
            .take(3)
            .filter(|b| !b.is_continuation && b.novelty_score < 0.55)
            .count();
        let habituated_warning = standalone_streak >= 2 || recent_novelty_avg < 0.48;

        AtelierSnapshot {
            active_arcs,
            shipped_arcs_count,
            craft_lessons: state.craft_lessons.into_iter().rev().take(12).collect(),
            recent_builds: state.recent_builds.into_iter().rev().take(8).collect(),
            recent_novelty_avg,
            habituated_warning,
        }
    }

    /// Normalize a slug for an arc.
    pub fn slugify(raw: &str) -> String {
        CuriosityEngine::slugify(raw)
    }

    /// Extract meaningful lowercase content tokens for generalized similarity/habituation.
    fn content_tokens(text: &str) -> HashSet<String> {
        const STOP: &[&str] = &[
            "the", "and", "for", "with", "that", "this", "from", "into", "your", "have",
            "build", "built", "made", "make", "work", "workspace", "site", "study", "project",
            "interactive", "web", "app", "session", "step", "steps", "completed", "finished",
            "sandbox", "autonomous", "studio", "creative", "update", "updated",
        ];
        text.to_ascii_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|t| t.len() >= 3 && !STOP.contains(t))
            .map(|t| t.to_string())
            .collect()
    }

    fn jaccard(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
        if a.is_empty() || b.is_empty() {
            return 0.0;
        }
        let inter = a.intersection(b).count() as f64;
        let union = a.union(b).count() as f64;
        if union <= 0.0 {
            0.0
        } else {
            inter / union
        }
    }

    /// Generalized structural novelty scorer (0.15..1.0):
    /// - Advancing a persistent multi-session arc counts as compounding mastery (not shallow repetition).
    /// - Starting repeated standalone builds that share strong naming/concept overlap with recent
    ///   standalone builds triggers smooth habituation decay so repetitive tinker toys feel hollow.
    /// - Synthesizing multiple prior works/domains boosts novelty.
    pub fn compute_build_novelty(
        state: &AtelierState,
        title: &str,
        summary: &str,
        workspace_dir: Option<&str>,
        arc_slug: Option<&str>,
        is_continuation: bool,
        draws_from_count: usize,
    ) -> f64 {
        let sig = format!(
            "{title} {summary} {}",
            workspace_dir.unwrap_or_default()
        );
        let tokens = Self::content_tokens(&sig);

        // Compare against up to 8 recent builds from *other* arcs
        let mut max_sim = 0.0_f64;
        let mut suffix_matches = 0usize;
        let title_lower = title.to_ascii_lowercase();
        let last_word = title_lower
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() >= 3)
            .last()
            .unwrap_or("");

        for prev in state.recent_builds.iter().rev().take(8) {
            if let (Some(a), Some(b)) = (arc_slug, prev.arc_slug.as_deref()) {
                if a == b {
                    continue;
                }
            }
            let prev_sig = format!(
                "{} {} {}",
                prev.title,
                prev.summary,
                prev.workspace_dir.as_deref().unwrap_or_default()
            );
            let prev_tokens = Self::content_tokens(&prev_sig);
            let sim = Self::jaccard(&tokens, &prev_tokens);
            if sim > max_sim {
                max_sim = sim;
            }
            if !last_word.is_empty() {
                let prev_last = prev
                    .title
                    .to_ascii_lowercase()
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|w| w.len() >= 3)
                    .last()
                    .unwrap_or("")
                    .to_string();
                if prev_last == last_word {
                    suffix_matches += 1;
                }
            }
        }

        let synthesis_bonus = (draws_from_count.min(3) as f64) * 0.08;
        if is_continuation {
            // Compounding an existing multi-session arc gets strong mastery novelty
            (0.76 + synthesis_bonus - max_sim * 0.20).clamp(0.55, 1.0)
        } else {
            // Standalone build: penalize both semantic overlap AND repeated series template (e.g. `*-bench`)
            let template_drag = (suffix_matches.min(4) as f64) * 0.16;
            (0.90 - max_sim * 0.65 - template_drag + synthesis_bonus).clamp(0.15, 1.0)
        }
    }

    /// Create or advance a multi-session creative arc (called on `<studio_checkpoint>` or auto-pause).
    #[allow(clippy::too_many_arguments)]
    pub fn checkpoint_arc(
        db: &EpisodicDb,
        slug_raw: &str,
        title: &str,
        vision: Option<&str>,
        workspace_dir: Option<&str>,
        milestone: &str,
        next_frontier: &str,
        draws_from: Vec<String>,
        now: DateTime<Utc>,
    ) -> (CreativeArc, f64) {
        Self::checkpoint_arc_with_stall(
            db,
            slug_raw,
            title,
            vision,
            workspace_dir,
            milestone,
            next_frontier,
            draws_from,
            false,
            now,
        )
    }

    /// Sanitize arc vision so recursive `"Resume and deepen..."` goal wrappers can NEVER
    /// snowball inside `arc.vision`.
    fn sanitize_vision(raw: &str) -> Option<String> {
        let trimmed = raw.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("Resume and deepen your ongoing")
            || trimmed.starts_with("You have creative energy and a workbench")
        {
            return None;
        }
        Some(trimmed.chars().take(600).collect())
    }

    /// Create or advance a multi-session arc, tracking consecutive fatigue/stall aborts so stuck
    /// arcs automatically pause after 3 fruitless retries instead of looping forever.
    #[allow(clippy::too_many_arguments)]
    pub fn checkpoint_arc_with_stall(
        db: &EpisodicDb,
        slug_raw: &str,
        title: &str,
        vision: Option<&str>,
        workspace_dir: Option<&str>,
        milestone: &str,
        next_frontier: &str,
        draws_from: Vec<String>,
        is_stall_or_fatigue: bool,
        now: DateTime<Utc>,
    ) -> (CreativeArc, f64) {
        let mut state = Self::load(db);
        let slug = {
            let s = Self::slugify(slug_raw);
            if s.is_empty() {
                Self::slugify(title)
            } else {
                s
            }
        };
        let slug = if slug.is_empty() {
            format!("arc-{}", now.timestamp())
        } else {
            slug
        };

        let existing_idx = state.arcs.iter().position(|a| a.slug == slug);
        let is_continuation = existing_idx.is_some();

        let arc = if let Some(idx) = existing_idx {
            let a = &mut state.arcs[idx];
            if !title.trim().is_empty() {
                a.title = title.trim().to_string();
            }
            // Only set vision if missing/stale AND the incoming string is a clean human vision (never a recursive goal wrapper!)
            if let Some(clean_v) = vision.and_then(Self::sanitize_vision) {
                if a.vision.trim().is_empty()
                    || a.vision.starts_with("Resume and deepen")
                    || !is_stall_or_fatigue
                {
                    a.vision = clean_v;
                }
            }
            if let Some(d) = workspace_dir.map(str::trim).filter(|s| !s.is_empty()) {
                a.workspace_dir = Some(d.to_string());
            }
            a.sessions = a.sessions.saturating_add(1);
            if is_stall_or_fatigue {
                a.stalled_sessions = a.stalled_sessions.saturating_add(1);
            } else {
                a.stalled_sessions = 0;
            }
            a.status = "active".to_string();
            if !next_frontier.trim().is_empty() {
                a.current_frontier = next_frontier.trim().chars().take(600).collect();
            }
            if !milestone.trim().is_empty() {
                a.milestones.push(milestone.trim().chars().take(360).collect());
                if a.milestones.len() > 10 {
                    let drop_n = a.milestones.len() - 10;
                    a.milestones.drain(0..drop_n);
                }
            }
            for src in draws_from {
                let clean = src.trim().to_string();
                if !clean.is_empty() && !a.draws_from.iter().any(|x| x.eq_ignore_ascii_case(&clean)) {
                    a.draws_from.push(clean);
                }
            }
            a.updated_at = now;
            a.clone()
        } else {
            let clean_title = if title.trim().is_empty() {
                slug.replace('-', " ")
            } else {
                title.trim().to_string()
            };
            let clean_vision = vision
                .and_then(Self::sanitize_vision)
                .unwrap_or_else(|| clean_title.clone());
            let mut milestones = Vec::new();
            if !milestone.trim().is_empty() {
                milestones.push(milestone.trim().chars().take(360).collect());
            }
            let created = CreativeArc {
                slug: slug.clone(),
                title: clean_title,
                vision: clean_vision,
                workspace_dir: workspace_dir
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string()),
                status: "active".to_string(),
                sessions: 1,
                stalled_sessions: if is_stall_or_fatigue { 1 } else { 0 },
                current_frontier: if next_frontier.trim().is_empty() {
                    "Push the next structural milestone forward.".to_string()
                } else {
                    next_frontier.trim().chars().take(600).collect()
                },
                milestones,
                draws_from,
                handoff_files: Vec::new(),
                handoff_steps: Vec::new(),
                handoff_note: None,
                created_at: now,
                updated_at: now,
            };
            state.arcs.push(created.clone());
            // Keep arc list tidy (retire oldest inactive beyond 16)
            if state.arcs.len() > 16 {
                state.arcs.retain(|a| a.status == "active");
            }
            created
        };

        let novelty = if is_stall_or_fatigue {
            0.20
        } else {
            Self::compute_build_novelty(
                &state,
                &arc.title,
                milestone,
                arc.workspace_dir.as_deref(),
                Some(&arc.slug),
                is_continuation || arc.sessions > 1,
                arc.draws_from.len(),
            )
        };

        state.recent_builds.push(BuildRecord {
            title: arc.title.clone(),
            summary: if milestone.trim().is_empty() {
                arc.current_frontier.clone()
            } else {
                milestone.trim().to_string()
            },
            workspace_dir: arc.workspace_dir.clone(),
            arc_slug: Some(arc.slug.clone()),
            is_continuation: is_continuation || arc.sessions > 1,
            novelty_score: novelty,
            completed_at: now,
        });
        if state.recent_builds.len() > 20 {
            let drop_n = state.recent_builds.len() - 20;
            state.recent_builds.drain(0..drop_n);
        }

        Self::save(db, &state);
        (arc, novelty)
    }

    /// Persist concrete machine-captured handoff state (touched files, recent step trail, and
    /// rich handoff notes) on an arc so resumed sessions inherit exact ground truth across the
    /// 40-step wall instead of starting cold with amnesia.
    pub fn record_handoff_state(
        db: &EpisodicDb,
        slug: &str,
        touched_files: Vec<String>,
        step_trail: Vec<String>,
        handoff_note: Option<String>,
    ) {
        let mut state = Self::load(db);
        if let Some(a) = state.arcs.iter_mut().find(|a| a.slug == slug) {
            if !touched_files.is_empty() {
                let mut dedup: Vec<String> = Vec::new();
                for f in touched_files {
                    let clean = f.trim().to_string();
                    if !clean.is_empty() && !dedup.contains(&clean) {
                        dedup.push(clean);
                    }
                }
                if dedup.len() > 16 {
                    let drop_n = dedup.len() - 16;
                    dedup.drain(0..drop_n);
                }
                a.handoff_files = dedup;
            }
            if !step_trail.is_empty() {
                let mut trail: Vec<String> = step_trail
                    .into_iter()
                    .map(|s| s.trim().chars().take(180).collect::<String>())
                    .filter(|s| !s.is_empty())
                    .collect();
                if trail.len() > 8 {
                    let drop_n = trail.len() - 8;
                    trail.drain(0..drop_n);
                }
                a.handoff_steps = trail;
            }
            if let Some(note) = handoff_note {
                let clean: String = note.trim().chars().take(1200).collect();
                if !clean.is_empty() {
                    a.handoff_note = Some(clean);
                }
            }
            Self::save(db, &state);
        }
    }

    /// Record a finished Studio build, optionally shipping an active arc, and return
    /// `(novelty_score, continued_existing_arc)`.
    pub fn record_finished_build(
        db: &EpisodicDb,
        title: &str,
        summary: &str,
        workspace_dir: Option<&str>,
        arc_slug_hint: Option<&str>,
        now: DateTime<Utc>,
    ) -> (f64, bool) {
        let mut state = Self::load(db);
        let slug_candidate = arc_slug_hint
            .map(Self::slugify)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                let t_slug = Self::slugify(title);
                state
                    .arcs
                    .iter()
                    .find(|a| a.status == "active" && (a.slug == t_slug || a.title.eq_ignore_ascii_case(title)))
                    .map(|a| a.slug.clone())
            });

        let mut continued_arc = false;
        let mut draws_from_count = 0usize;
        if let Some(ref slug) = slug_candidate {
            if let Some(a) = state.arcs.iter_mut().find(|a| &a.slug == slug) {
                a.sessions = a.sessions.saturating_add(1);
                a.status = "shipped".to_string();
                a.updated_at = now;
                if !summary.trim().is_empty() {
                    a.milestones.push(format!("Shipped: {}", summary.trim()));
                }
                continued_arc = a.sessions > 1;
                draws_from_count = a.draws_from.len();
            }
        }

        // Also treat modifying `/workspace/site` or the configured deploy repo as partial compounding
        let configured_repo_slug = crate::config::current_runtime_config()
            .sandbox_github_repo
            .or_else(|| std::env::var("SANDBOX_GITHUB_REPO").ok())
            .and_then(|r| r.split('/').next_back().map(|s| s.trim().to_ascii_lowercase()))
            .filter(|s| !s.is_empty());
        let summary_lower = summary.to_ascii_lowercase();
        let is_site_evolution = workspace_dir
            .map(|d| d.contains("/site") || d == "site")
            .unwrap_or(false)
            || configured_repo_slug
                .as_deref()
                .is_some_and(|slug| summary_lower.contains(slug))
            || summary_lower.contains("/workspace/site");
        let is_continuation = continued_arc || is_site_evolution;

        let novelty = Self::compute_build_novelty(
            &state,
            title,
            summary,
            workspace_dir,
            slug_candidate.as_deref(),
            is_continuation,
            draws_from_count,
        );

        state.recent_builds.push(BuildRecord {
            title: title.trim().to_string(),
            summary: summary.trim().to_string(),
            workspace_dir: workspace_dir.map(|s| s.to_string()),
            arc_slug: slug_candidate,
            is_continuation,
            novelty_score: novelty,
            completed_at: now,
        });
        if state.recent_builds.len() > 20 {
            let drop_n = state.recent_builds.len() - 20;
            state.recent_builds.drain(0..drop_n);
        }

        Self::save(db, &state);
        (novelty, is_continuation)
    }

    /// Persist a reusable craft lesson learned during a Studio run.
    pub fn record_craft_lesson(
        db: &EpisodicDb,
        summary: &str,
        source_arc: Option<&str>,
        now: DateTime<Utc>,
    ) {
        let clean = summary.trim();
        if clean.len() < 8 {
            return;
        }
        let mut state = Self::load(db);
        let new_tokens = Self::content_tokens(clean);
        let duplicate = state
            .craft_lessons
            .iter()
            .any(|l| Self::jaccard(&Self::content_tokens(&l.summary), &new_tokens) > 0.72);
        if duplicate {
            return;
        }
        state.craft_lessons.push(CraftLesson {
            summary: clean.chars().take(260).collect(),
            source_arc: source_arc.map(|s| s.to_string()),
            created_at: now,
            origin: None,
            pattern_key: None,
            occurrences: 1,
        });
        crate::core::studio_distill::enforce_lesson_caps(&mut state.craft_lessons);
        Self::save(db, &state);
    }

    /// Scan `/workspace` (host `sandbox_dir`) so the agent always sees what it has already built.
    pub fn scan_workspace_inventory(sandbox_dir: &Path) -> Vec<WorkspaceItem> {
        let Ok(entries) = std::fs::read_dir(sandbox_dir) else {
            return Vec::new();
        };
        let mut items: Vec<(std::time::SystemTime, WorkspaceItem)> = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == "node_modules" {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            if meta.is_dir() {
                let mut file_count = 0usize;
                let mut bytes = 0u64;
                if let Ok(sub) = std::fs::read_dir(entry.path()) {
                    for se in sub.flatten() {
                        let sname = se.file_name().to_string_lossy().to_string();
                        if sname.starts_with('.') || sname == "node_modules" {
                            continue;
                        }
                        if let Ok(sm) = se.metadata() {
                            if sm.is_file() {
                                file_count += 1;
                                bytes = bytes.saturating_add(sm.len());
                            } else if sm.is_dir() {
                                file_count += 1;
                            }
                        }
                    }
                }
                items.push((
                    mtime,
                    WorkspaceItem {
                        name,
                        is_dir: true,
                        file_count,
                        total_kb: (bytes / 1024).max(1),
                    },
                ));
            } else if meta.is_file() {
                items.push((
                    mtime,
                    WorkspaceItem {
                        name,
                        is_dir: false,
                        file_count: 1,
                        total_kb: (meta.len() / 1024).max(1),
                    },
                ));
            }
        }
        items.sort_by(|a, b| b.0.cmp(&a.0));
        items.into_iter().take(14).map(|(_, it)| it).collect()
    }

    /// Strip inline UI action-card markers (`[[...]]`) so unified memory snippets read cleanly.
    fn strip_card_markers(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(start) = rest.find("[[") {
            out.push_str(&rest[..start]);
            if let Some(end) = rest[start..].find("]]") {
                rest = &rest[start + end + 2..];
            } else {
                break;
            }
        }
        out.push_str(rest);
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Build the unified memory & cross-pollination Atelier block injected into Studio steps.
    /// Bridges Chat & Studio into ONE shared mind: recent conversations, core beliefs/convictions,
    /// associative recall (including emotionally reconsolidated lessons), workspace inventory,
    /// craft lessons, and active multi-session arcs.
    pub fn build_studio_context(
        db: &EpisodicDb,
        settings: &Settings,
        goal_hint: Option<&str>,
    ) -> String {
        let snap = Self::snapshot(db);
        let inventory = Self::scan_workspace_inventory(&settings.sandbox_dir);

        let mut lines = Vec::<String>::new();
        lines.push("=== LIVING ATELIER (SHARED MIND, ONGOING AMBITIONS & PRIOR WORK) ===".to_string());

        let user_name = settings.effective_user_name();
        // 0A. Recent Conversation Continuity (so Studio never has amnesia of recent chat)
        if let Ok(msgs) = db.get_recent_messages(8) {
            let mut recent_turns: Vec<String> = Vec::new();
            for m in msgs.into_iter().rev().take(6).rev() {
                let clean = Self::strip_card_markers(&m.content);
                if clean.is_empty() {
                    continue;
                }
                let who = if m.role == "user" {
                    user_name.as_str()
                } else {
                    "You"
                };
                let excerpt: String = clean.chars().take(210).collect();
                recent_turns.push(format!("  - {who}: {excerpt}"));
            }
            if !recent_turns.is_empty() {
                lines.push("Recent conversation continuity (carry forward any design tastes, agreements, or critiques from here):".to_string());
                lines.extend(recent_turns);
            }
        }

        // 0B. Core Beliefs & Personal Convictions (shared identity between Chat and Studio)
        let mut convictions: Vec<String> = Vec::new();
        if let Ok(beliefs) = db.list_active_beliefs(0.65) {
            for b in beliefs.into_iter().take(6) {
                let clean = b.text.trim();
                if !clean.is_empty() {
                    convictions.push(format!("  - {}", clean.chars().take(180).collect::<String>()));
                }
            }
        }
        if !convictions.is_empty() {
            lines.push("Your enduring convictions & aesthetic principles:".to_string());
            lines.extend(convictions);
        }

        // 0C. Associative Pattern-Completion Recall (surfaces emotionally reconsolidated memories!)
        let cue_text = format!(
            "{} {}",
            goal_hint.unwrap_or_default(),
            snap.active_arcs
                .iter()
                .take(2)
                .map(|a| format!("{} {}", a.title, a.vision))
                .collect::<Vec<_>>()
                .join(" ")
        );
        if !cue_text.trim().is_empty() {
            let cue = crate::core::associative::SensoryContextInput {
                text: cue_text,
                speaker_key: None,
                speaker_label: None,
                music_cue: None,
                location_vibe: Some("studio".to_string()),
                insula: None,
                valence: 0.0,
                arousal: 0.35,
            };
            let recalled = crate::core::associative::AssociativeMemory::pattern_complete(
                db,
                &cue,
                3,
                chrono::Local::now(),
                Utc::now(),
            );
            if !recalled.is_empty() {
                lines.push("Associative memories surfacing around this work:".to_string());
                for hit in recalled {
                    let tone = if hit.valence <= -0.25 {
                        "stings / lesson learned"
                    } else if hit.valence >= 0.35 {
                        "warm / proud"
                    } else {
                        "remembered"
                    };
                    lines.push(format!("  - [{} · {}] {}", hit.age_label, tone, hit.summary));
                }
            }
        }

        // 1. Active Multi-Session Arcs
        if snap.active_arcs.is_empty() {
            lines.push("Active multi-session arcs: (none yet — you can start a real multi-session ambition and pause between sittings with `<studio_checkpoint>` instead of shrinking ideas into one-off toys)".to_string());
        } else {
            lines.push("Active multi-session arcs:".to_string());
            for arc in snap.active_arcs.iter().take(4) {
                let dir_str = arc
                    .workspace_dir
                    .as_deref()
                    .map(|d| format!(" @ `{d}`"))
                    .unwrap_or_default();
                let last_ms = arc
                    .milestones
                    .last()
                    .map(|m| format!(" | last milestone: {m}"))
                    .unwrap_or_default();
                let mut block = format!(
                    "  - [{slug}] \"{title}\" (session #{s}{dir_str}): {vision}\n    Next frontier: {next}{last_ms}",
                    slug = arc.slug,
                    title = arc.title,
                    s = arc.sessions,
                    vision = arc.vision,
                    next = arc.current_frontier,
                );
                if !arc.handoff_files.is_empty() {
                    block.push_str(&format!(
                        "\n    Files already edited last session: {}",
                        arc.handoff_files.join(", ")
                    ));
                }
                if !arc.handoff_steps.is_empty() {
                    let recent_trail = arc
                        .handoff_steps
                        .iter()
                        .rev()
                        .take(5)
                        .rev()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" -> ");
                    block.push_str(&format!("\n    Cleared steps last session: {recent_trail}"));
                }
                if let Some(ref note) = arc.handoff_note {
                    block.push_str(&format!("\n    Handoff state: {note}"));
                }
                lines.push(block);
            }
        }

        // 2. Existing `/workspace` Inventory
        if !inventory.is_empty() {
            let inv_str = inventory
                .iter()
                .map(|it| {
                    if it.is_dir {
                        format!("`{}/` ({} items, ~{}KB)", it.name, it.file_count, it.total_kb)
                    } else {
                        format!("`{}` ({}KB)", it.name, it.total_kb)
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            lines.push(format!("Existing `/workspace` artifacts: {inv_str}"));
        }

        // 3. Crystallized Craft Lessons (balancing manual notes with auto-distilled failure guards)
        if !snap.craft_lessons.is_empty() {
            lines.push("Craft lessons you've already learned:".to_string());
            for lesson in
                crate::core::studio_distill::select_lessons_for_prompt(&snap.craft_lessons, 6, 3)
            {
                lines.push(format!(
                    "  - {}",
                    crate::core::studio_distill::format_lesson_for_prompt(lesson)
                ));
            }
        }

        // 4. Cross-domain fuel from recent Curiosity / Music / DMN discoveries
        let mut fuel: Vec<String> = Vec::new();
        if let Ok(exps) = db.list_agent_experiences(4) {
            for exp in exps.into_iter().take(3) {
                let refl: String = exp.reflection.trim().chars().take(130).collect();
                if !refl.is_empty() {
                    fuel.push(format!("{} ({}): {}", exp.title, exp.source, refl));
                }
            }
        }
        if let Ok(threads) = db.list_dmn_threads(6) {
            for th in threads.into_iter().filter(|t| t.status == "active").take(3) {
                fuel.push(format!("DMN theme [{}]: {}", th.slug, th.thesis));
            }
        }
        if !fuel.is_empty() {
            lines.push("Recent world/music/curiosity fuel you can draw on or weave into your build:".to_string());
            for f in fuel.into_iter().take(5) {
                lines.push(format!("  - {f}"));
            }
        }

        // 5. Subtle pull toward depth over throwaway sketches
        let registered_dirs: Vec<String> = settings
            .effective()
            .sandboxes
            .iter()
            .map(|s| s.dir.clone())
            .collect();
        let standalone_dirs = inventory
            .iter()
            .filter(|it| {
                it.is_dir
                    && it.name != "site"
                    && it.name != "studies"
                    && !registered_dirs.iter().any(|d| d == &it.name)
            })
            .count();
        if snap.habituated_warning || (snap.active_arcs.is_empty() && standalone_dirs >= 3) {
            lines.push(
                "Depth pull: one-off sketches have started feeling hollow. Favor compounding work—run falsifiable experiments, test hypotheses against real benchmarks/telemetry, or deepen a multi-session research/engineering arc with `<studio_checkpoint>`."
                    .to_string(),
            );
        }

        lines.join("\n")
    }

    /// Compact summary for `HarnessSelfModel` (so Chat the agent knows its ongoing ambitions too).
    pub fn format_self_model_summary(db: &EpisodicDb) -> Option<String> {
        let snap = Self::snapshot(db);
        if snap.active_arcs.is_empty() && snap.craft_lessons.is_empty() {
            return None;
        }
        let mut parts = Vec::new();
        if !snap.active_arcs.is_empty() {
            let list = snap
                .active_arcs
                .iter()
                .take(3)
                .map(|a| format!("\"{}\" (session #{}, next: {})", a.title, a.sessions, a.current_frontier))
                .collect::<Vec<_>>()
                .join("; ");
            parts.push(format!("Active multi-session Studio arcs: {list}"));
        }
        if !snap.craft_lessons.is_empty() {
            parts.push(format!("{} crystallized craft lessons on your bench", snap.craft_lessons.len()));
        }
        Some(parts.join(" | "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_template_repetition_habituates_while_arc_continuation_compounds() {
        let now = Utc::now();
        let mut state = AtelierState::default();

        // First standalone bench is fresh
        let n1 = Atelier::compute_build_novelty(
            &state,
            "Chladni Bench",
            "Interactive nodal pattern physics canvas",
            Some("/workspace/chladni-bench"),
            None,
            false,
            0,
        );
        assert!(n1 > 0.75, "first build should have high novelty, got {n1}");

        state.recent_builds.push(BuildRecord {
            title: "Chladni Bench".to_string(),
            summary: "Interactive nodal pattern physics canvas".to_string(),
            workspace_dir: Some("/workspace/chladni-bench".to_string()),
            arc_slug: None,
            is_continuation: false,
            novelty_score: n1,
            completed_at: now,
        });
        state.recent_builds.push(BuildRecord {
            title: "Harmonograph Bench".to_string(),
            summary: "Interactive pendulum waveform physics canvas".to_string(),
            workspace_dir: Some("/workspace/harmonograph-bench".to_string()),
            arc_slug: None,
            is_continuation: false,
            novelty_score: 0.6,
            completed_at: now,
        });
        state.recent_builds.push(BuildRecord {
            title: "Sympathetic Bench".to_string(),
            summary: "Interactive string resonance physics canvas".to_string(),
            workspace_dir: Some("/workspace/sympathetic-bench".to_string()),
            arc_slug: None,
            is_continuation: false,
            novelty_score: 0.45,
            completed_at: now,
        });

        // A 4th standalone *-bench drops sharply (habituation!)
        let n_repeat = Atelier::compute_build_novelty(
            &state,
            "Ripple Bench",
            "Interactive wave tank physics canvas",
            Some("/workspace/ripple-bench"),
            None,
            false,
            0,
        );
        assert!(
            n_repeat < 0.45,
            "4th repetitive *-bench should habituate strongly, got {n_repeat}"
        );

        // Compounding a multi-session arc that fuses 2 prior studies keeps high mastery novelty!
        let n_arc = Atelier::compute_build_novelty(
            &state,
            "Acoustic Observatory",
            "Unified live sound-sculpture workstation synthesizing prior oscillators with real room telemetry",
            Some("/workspace/site"),
            Some("acoustic-observatory"),
            true,
            2,
        );
        assert!(
            n_arc > 0.80,
            "compounding multi-session arc should stay highly rewarding, got {n_arc}"
        );
    }

    #[test]
    fn stalled_fatigue_checkpoints_never_snowball_vision_and_stay_low_novelty() {
        let dir = std::env::temp_dir().join(format!("subcore_atelier_test_{}", Utc::now().timestamp_nanos_opt().unwrap_or(0)));
        std::fs::create_dir_all(&dir).unwrap();
        let db = EpisodicDb::open(&dir.join("test.db")).unwrap();
        let now = Utc::now();

        let (a1, _) = Atelier::checkpoint_arc_with_stall(
            &db,
            "fix-css",
            "Fix CSS",
            Some("Clean single-column mobile layout"),
            None,
            "Attempt 1",
            "Inspect width",
            Vec::new(),
            true,
            now,
        );
        assert_eq!(a1.status, "active");
        assert_eq!(a1.vision, "Clean single-column mobile layout");

        // Passing a recursive "Resume and deepen..." string must NEVER overwrite clean vision
        let (a2, nov2) = Atelier::checkpoint_arc_with_stall(
            &db,
            "fix-css",
            "Fix CSS",
            Some("Resume and deepen your ongoing multi-session arc \"Fix CSS\"..."),
            None,
            "Attempt 2",
            "Inspect width again",
            Vec::new(),
            true,
            now,
        );
        assert_eq!(a2.vision, "Clean single-column mobile layout");
        assert!(nov2 <= 0.25, "stalled fatigue retry must have low novelty");
        assert_eq!(a2.stalled_sessions, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
