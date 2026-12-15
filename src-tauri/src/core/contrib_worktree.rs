use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tracing::warn;

use crate::config::{sanitize_sandbox_slug, SandboxAppConfig};
use crate::core::contribution_guard::install_contribution_git_hooks;

const WORKTREES_DIR_NAME: &str = ".worktrees";
const BUILD_CACHE_DIR_NAME: &str = ".build-cache";

/// Resolved per-agent isolation paths and shared build cache root for a contribution sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContribWorktreePaths {
    /// Canonical shared repository (or multi-repo container) directory.
    pub base_dir: PathBuf,
    /// Isolated per-agent git worktree directory (falls back to `base_dir` if non-git).
    pub worktree_dir: PathBuf,
    /// Shared build cache directory reused across all agents under the same sandbox root.
    pub cache_dir: PathBuf,
    /// True when `worktree_dir` is backed by one or more real git worktrees distinct from `base_dir`.
    pub isolated: bool,
    /// Number of isolated git repositories materialized under `worktree_dir`.
    pub repo_count: usize,
}

/// Sanitize an agent identifier into a safe, lowercase directory slug.
pub fn sanitize_agent_slug(agent_id: &str) -> String {
    let clean: String = agent_id
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect::<String>()
        .to_ascii_lowercase();
    if clean.is_empty() {
        "agent".to_string()
    } else {
        clean.chars().take(48).collect()
    }
}

fn sanitize_worktree_leaf(sb: &SandboxAppConfig) -> String {
    let from_dir = sanitize_sandbox_slug(&sb.dir);
    if !from_dir.is_empty() {
        return from_dir;
    }
    let from_id = sanitize_sandbox_slug(&sb.id);
    if !from_id.is_empty() {
        return from_id;
    }
    "repo".to_string()
}

fn canonical_parent_or_self(base_dir: &Path) -> PathBuf {
    let canonical_base = fs::canonicalize(base_dir).unwrap_or_else(|_| base_dir.to_path_buf());
    canonical_base
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or(canonical_base)
}

/// Compute the shared build cache root for a sandbox base directory:
/// `<base_parent>/.build-cache`.
///
/// Sharing the cache root at `<base_parent>` ensures all agents working in sibling worktrees
/// (and across multi-repo workspaces under the same sandbox root) reuse compiled Cargo crates,
/// npm/pip wheels, and Xcode derived data without polluting any git working tree.
pub fn shared_cache_dir_for_base(base_dir: &Path) -> PathBuf {
    canonical_parent_or_self(base_dir).join(BUILD_CACHE_DIR_NAME)
}

/// Compute the deterministic per-agent isolated worktree path for a contribution sandbox:
/// `<base_parent>/.worktrees/<agent_slug>/<sb_dir>`.
///
/// Scoping by `<agent_slug>` first keeps each agent's worktrees inside an agent-private parent
/// directory (compatible with macOS Seatbelt boundaries) while preserving the expected leaf
/// directory name (`<sb_dir>`) for commands like `cd <sb_dir>`.
pub fn expected_worktree_dir(base_dir: &Path, sb: &SandboxAppConfig, agent_id: &str) -> PathBuf {
    let agent_slug = sanitize_agent_slug(agent_id);
    let leaf = sanitize_worktree_leaf(sb);
    canonical_parent_or_self(base_dir)
        .join(WORKTREES_DIR_NAME)
        .join(agent_slug)
        .join(leaf)
}

/// Standard environment variables pointing Cargo, npm, pip, XDG, and Xcode builds at `cache_dir`.
pub fn shared_build_cache_env(cache_dir: &Path) -> Vec<(String, String)> {
    let canon = fs::canonicalize(cache_dir).unwrap_or_else(|_| cache_dir.to_path_buf());
    vec![
        (
            "CARGO_TARGET_DIR".to_string(),
            canon.join("cargo-target").to_string_lossy().to_string(),
        ),
        (
            "NPM_CONFIG_CACHE".to_string(),
            canon.join("npm").to_string_lossy().to_string(),
        ),
        (
            "PIP_CACHE_DIR".to_string(),
            canon.join("pip").to_string_lossy().to_string(),
        ),
        (
            "XDG_CACHE_HOME".to_string(),
            canon.join("xdg").to_string_lossy().to_string(),
        ),
        (
            "SUBCORE_BUILD_CACHE_DIR".to_string(),
            canon.to_string_lossy().to_string(),
        ),
        (
            "SUBCORE_XCODE_DERIVED_DATA".to_string(),
            canon
                .join("xcode-derived-data")
                .to_string_lossy()
                .to_string(),
        ),
    ]
}

/// Create the shared build cache root and its tool subdirectories on disk (best-effort idempotent).
pub fn ensure_shared_cache_dirs(cache_dir: &Path) -> Result<PathBuf, String> {
    for sub in [
        "cargo-target",
        "npm",
        "pip",
        "xdg",
        "xcode-derived-data",
    ] {
        let dir = cache_dir.join(sub);
        fs::create_dir_all(&dir)
            .map_err(|e| format!("failed creating shared cache dir {}: {e}", dir.display()))?;
    }
    Ok(fs::canonicalize(cache_dir).unwrap_or_else(|_| cache_dir.to_path_buf()))
}

/// Return shared build cache env vars for the first registered contribution sandbox (if any),
/// creating the cache directories on disk so CLI backends inherit warm caches immediately.
pub fn collect_shared_cache_env_for_sandboxes(
    default_sandbox_dir: &Path,
    sandboxes: &[SandboxAppConfig],
) -> Vec<(String, String)> {
    let Some(sb) = sandboxes.iter().find(|s| s.is_contribution_mode()) else {
        return Vec::new();
    };
    let base_dir = sb.resolve_dir(default_sandbox_dir);
    let cache_dir = shared_cache_dir_for_base(&base_dir);
    let _ = ensure_shared_cache_dirs(&cache_dir);
    shared_build_cache_env(&cache_dir)
}

fn has_git_entry(dir: &Path) -> bool {
    let dot_git = dir.join(".git");
    dot_git.is_file() || dot_git.is_dir()
}

fn is_valid_materialized_worktree(wt_dir: &Path) -> bool {
    if !wt_dir.is_dir() {
        return false;
    }
    if wt_dir.join(".git").is_file() {
        return true;
    }
    // Multi-repo worktree container: valid if at least one direct child has a `.git` pointer file.
    if let Ok(entries) = fs::read_dir(wt_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() && p.join(".git").is_file() {
                return true;
            }
        }
    }
    false
}

/// Pure filesystem check (no git subprocesses) returning the agent's isolated worktree path
/// when already materialized, or `base_dir` otherwise.
pub fn resolve_agent_contrib_dir(
    sb: &SandboxAppConfig,
    default_sandbox_dir: &Path,
    agent_id: &str,
) -> PathBuf {
    let base_dir = sb.resolve_dir(default_sandbox_dir);
    if !sb.is_contribution_mode() {
        return base_dir;
    }
    let wt_dir = expected_worktree_dir(&base_dir, sb, agent_id);
    if is_valid_materialized_worktree(&wt_dir) {
        wt_dir
    } else {
        base_dir
    }
}

fn git_binary() -> PathBuf {
    for candidate in [
        "/opt/homebrew/bin/git",
        "/usr/local/bin/git",
        "/Library/Developer/CommandLineTools/usr/bin/git",
        "/usr/bin/git",
    ] {
        let p = Path::new(candidate);
        if p.is_file() {
            return p.to_path_buf();
        }
    }
    PathBuf::from("git")
}

fn clean_git_command(dir: &Path) -> Command {
    let mut cmd = Command::new(git_binary());
    cmd.current_dir(dir);
    for var in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_PREFIX",
    ] {
        cmd.env_remove(var);
    }
    cmd
}

fn resolve_worktree_start_ref(repo_dir: &Path) -> Option<String> {
    for candidate in [
        "refs/remotes/origin/main",
        "refs/remotes/origin/master",
        "refs/remotes/origin/HEAD",
        "HEAD",
    ] {
        let ok = clean_git_command(repo_dir)
            .args(["rev-parse", "--verify", "--quiet", &format!("{candidate}^{{commit}}")])
            .output()
            .ok()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if ok {
            let short = candidate
                .strip_prefix("refs/remotes/")
                .unwrap_or(candidate);
            return Some(short.to_string());
        }
    }
    None
}

fn ensure_single_repo_worktree(
    repo_dir: &Path,
    wt_dir: &Path,
    sb: &SandboxAppConfig,
) -> Result<bool, String> {
    if !has_git_entry(repo_dir) {
        return Ok(false);
    }

    // Preserve any existing agent worktree & branch without clobbering uncommitted edits.
    if wt_dir.is_dir() && has_git_entry(wt_dir) {
        let _ = install_contribution_git_hooks(wt_dir, sb);
        return Ok(true);
    }

    let Some(start_ref) = resolve_worktree_start_ref(repo_dir) else {
        // Unborn repo (no commits yet) cannot spawn a detached worktree yet.
        return Ok(false);
    };

    // If an empty leftover directory exists at `wt_dir`, remove it so `git worktree add` succeeds.
    if wt_dir.is_dir() {
        let is_empty = fs::read_dir(wt_dir)
            .map(|mut rd| rd.next().is_none())
            .unwrap_or(false);
        if is_empty {
            let _ = fs::remove_dir(wt_dir);
        } else {
            return Err(format!(
                "refusing to overwrite non-empty non-git directory at {}",
                wt_dir.display()
            ));
        }
    }

    if let Some(parent) = wt_dir.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed creating worktree parent {}: {e}", parent.display()))?;
    }

    let _ = clean_git_command(repo_dir)
        .args(["worktree", "prune"])
        .output();

    let out = clean_git_command(repo_dir)
        .args(["worktree", "add", "--detach"])
        .arg(wt_dir)
        .arg(&start_ref)
        .output()
        .map_err(|e| format!("failed spawning git worktree add: {e}"))?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        // Race-safe recheck in case a concurrent call created the worktree simultaneously.
        if wt_dir.is_dir() && has_git_entry(wt_dir) {
            let _ = install_contribution_git_hooks(wt_dir, sb);
            return Ok(true);
        }
        return Err(format!(
            "git worktree add failed for {} -> {}: {stderr}",
            repo_dir.display(),
            wt_dir.display()
        ));
    }

    install_contribution_git_hooks(wt_dir, sb)?;
    Ok(true)
}

fn copy_top_level_guidelines(base_dir: &Path, wt_root: &Path) {
    // Copy (rather than symlink) top-level guideline docs so macOS Seatbelt profiles scoped to
    // the agent's worktree can read them without granting read access to the shared base dir.
    for name in ["AGENTS.md", "CONTRIBUTING_AGENTS.md", "CONTRIBUTING.md"] {
        let src = base_dir.join(name);
        let dst = wt_root.join(name);
        if src.is_file() && !dst.exists() {
            let _ = fs::copy(&src, &dst);
        }
    }
}

/// Ensure an isolated per-agent git worktree (or multi-repo worktree container) and shared build
/// cache exist for `sb`.
///
/// - Idempotent: never resets or overwrites an existing agent worktree or its branch/edits.
/// - Works for both single-repo sandboxes (including linked worktree bases) and multi-repo
///   sandboxes (direct child git repositories).
/// - Gracefully falls back to `base_dir` (`isolated = false`) for non-contribution or non-git
///   sandboxes.
pub fn ensure_agent_contrib_worktree(
    sb: &SandboxAppConfig,
    default_sandbox_dir: &Path,
    agent_id: &str,
) -> Result<ContribWorktreePaths, String> {
    let raw_base = sb.resolve_dir(default_sandbox_dir);
    let base_dir = fs::canonicalize(&raw_base).unwrap_or(raw_base);
    let cache_dir = shared_cache_dir_for_base(&base_dir);

    if !sb.is_contribution_mode() {
        return Ok(ContribWorktreePaths {
            worktree_dir: base_dir.clone(),
            base_dir,
            cache_dir,
            isolated: false,
            repo_count: 0,
        });
    }

    let cache_dir = ensure_shared_cache_dirs(&cache_dir).unwrap_or(cache_dir);

    if !base_dir.is_dir() {
        return Ok(ContribWorktreePaths {
            worktree_dir: base_dir.clone(),
            base_dir,
            cache_dir,
            isolated: false,
            repo_count: 0,
        });
    }

    let wt_dir = expected_worktree_dir(&base_dir, sb, agent_id);

    // Case 1: Single-repo contribution sandbox (`base_dir/.git` exists).
    if has_git_entry(&base_dir) {
        let created = ensure_single_repo_worktree(&base_dir, &wt_dir, sb)?;
        if created {
            let canon_wt = fs::canonicalize(&wt_dir).unwrap_or(wt_dir);
            return Ok(ContribWorktreePaths {
                base_dir,
                worktree_dir: canon_wt,
                cache_dir,
                isolated: true,
                repo_count: 1,
            });
        }
        return Ok(ContribWorktreePaths {
            worktree_dir: base_dir.clone(),
            base_dir,
            cache_dir,
            isolated: false,
            repo_count: 0,
        });
    }

    // Case 2: Multi-repo contribution sandbox (direct child directories containing `.git`).
    let mut child_repos: Vec<(String, PathBuf)> = Vec::new();
    if let Ok(entries) = fs::read_dir(&base_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let child_path = entry.path();
            if child_path.is_dir() && has_git_entry(&child_path) {
                child_repos.push((name, child_path));
            }
        }
    }
    child_repos.sort_by(|a, b| a.0.cmp(&b.0));

    if child_repos.is_empty() {
        return Ok(ContribWorktreePaths {
            worktree_dir: base_dir.clone(),
            base_dir,
            cache_dir,
            isolated: false,
            repo_count: 0,
        });
    }

    fs::create_dir_all(&wt_dir)
        .map_err(|e| format!("failed creating multi-repo worktree dir {}: {e}", wt_dir.display()))?;

    let mut isolated_count = 0usize;
    let mut first_err: Option<String> = None;
    for (name, repo_path) in &child_repos {
        let child_wt = wt_dir.join(name);
        match ensure_single_repo_worktree(repo_path, &child_wt, sb) {
            Ok(true) => isolated_count += 1,
            Ok(false) => {}
            Err(err) => {
                warn!("Failed ensuring worktree for {}: {err}", repo_path.display());
                if first_err.is_none() {
                    first_err = Some(err);
                }
            }
        }
    }

    if isolated_count == 0 {
        if let Some(err) = first_err {
            return Err(err);
        }
        return Ok(ContribWorktreePaths {
            worktree_dir: base_dir.clone(),
            base_dir,
            cache_dir,
            isolated: false,
            repo_count: 0,
        });
    }

    copy_top_level_guidelines(&base_dir, &wt_dir);
    let canon_wt = fs::canonicalize(&wt_dir).unwrap_or(wt_dir);
    Ok(ContribWorktreePaths {
        base_dir,
        worktree_dir: canon_wt,
        cache_dir,
        isolated: true,
        repo_count: isolated_count,
    })
}

/// Resolve the effective directory an agent should work in for `sb`: provisions an isolated
/// per-agent worktree when `contribution_mode` is enabled, falling back cleanly to `base_dir`.
pub fn resolve_effective_sandbox_dir(
    sb: &SandboxAppConfig,
    default_sandbox_dir: &Path,
    agent_id: &str,
) -> PathBuf {
    if !sb.is_contribution_mode() {
        return sb.resolve_dir(default_sandbox_dir);
    }
    match ensure_agent_contrib_worktree(sb, default_sandbox_dir, agent_id) {
        Ok(paths) => paths.worktree_dir,
        Err(err) => {
            warn!(
                "Falling back to base dir for contrib sandbox '{}' (agent '{}'): {err}",
                sb.id, agent_id
            );
            sb.resolve_dir(default_sandbox_dir)
        }
    }
}

fn remove_single_repo_worktree(repo_dir: &Path, wt_dir: &Path) -> bool {
    if !wt_dir.exists() {
        return false;
    }
    if has_git_entry(repo_dir) {
        let _ = clean_git_command(repo_dir)
            .args(["worktree", "remove", "--force"])
            .arg(wt_dir)
            .output();
        let _ = clean_git_command(repo_dir)
            .args(["worktree", "prune"])
            .output();
    }
    if wt_dir.exists() {
        let _ = fs::remove_dir_all(wt_dir);
    }
    !wt_dir.exists()
}

/// Remove all isolated per-agent contribution git worktrees owned by `agent_id` across
/// `sandboxes` and prune git's worktree metadata. Never touches any shared base repo or cache.
pub fn remove_agent_contrib_worktrees(
    sandboxes: &[SandboxAppConfig],
    default_sandbox_dir: &Path,
    agent_id: &str,
) -> usize {
    let mut removed = 0usize;
    let mut agent_wt_parents: Vec<PathBuf> = Vec::new();
    for sb in sandboxes {
        if !sb.is_contribution_mode() {
            continue;
        }
        let raw_base = sb.resolve_dir(default_sandbox_dir);
        let base_dir = fs::canonicalize(&raw_base).unwrap_or(raw_base);
        let wt_dir = expected_worktree_dir(&base_dir, sb, agent_id);
        if let Some(parent) = wt_dir.parent() {
            if !agent_wt_parents.iter().any(|p| p == parent) {
                agent_wt_parents.push(parent.to_path_buf());
            }
        }
        if !wt_dir.exists() {
            continue;
        }
        if has_git_entry(&base_dir) {
            if remove_single_repo_worktree(&base_dir, &wt_dir) {
                removed += 1;
            }
            continue;
        }
        // Multi-repo worktree container: remove each child repo worktree first.
        let mut child_removed = 0usize;
        if let Ok(entries) = fs::read_dir(&wt_dir) {
            for entry in entries.flatten() {
                let child_wt = entry.path();
                if !child_wt.is_dir() {
                    continue;
                }
                let child_base = base_dir.join(entry.file_name());
                if remove_single_repo_worktree(&child_base, &child_wt) {
                    child_removed += 1;
                }
            }
        }
        if wt_dir.exists() {
            let _ = fs::remove_dir_all(&wt_dir);
        }
        if !wt_dir.exists() {
            removed += child_removed.max(1);
        }
    }
    // Remove empty `.worktrees/<agent_slug>` parent directories (never removes non-empty dirs).
    for parent in agent_wt_parents {
        let _ = fs::remove_dir(&parent);
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_root(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("subcore-contrib-wt-{tag}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        fs::canonicalize(&dir).unwrap_or(dir)
    }

    fn run_git(dir: &Path, args: &[&str]) -> String {
        let out = clean_git_command(dir)
            .args(args)
            .output()
            .expect("git command failed to spawn");
        assert!(
            out.status.success(),
            "git {:?} failed in {}: {}",
            args,
            dir.display(),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn init_repo_with_commit(dir: &Path) {
        fs::create_dir_all(dir).unwrap();
        run_git(dir, &["init", "-b", "main"]);
        run_git(dir, &["config", "user.name", "Test User"]);
        run_git(dir, &["config", "user.email", "test@example.com"]);
        fs::write(dir.join("README.md"), "# Demo\n").unwrap();
        run_git(dir, &["add", "README.md"]);
        run_git(dir, &["commit", "-m", "initial commit"]);
    }

    fn make_contrib_cfg(id: &str, dir: &str, shared_path: Option<PathBuf>) -> SandboxAppConfig {
        SandboxAppConfig {
            id: id.to_string(),
            name: id.to_string(),
            description: None,
            repo: None,
            repos: Vec::new(),
            dir: dir.to_string(),
            entry_url: String::new(),
            bench_cmd: None,
            tick_cmd: None,
            instructions: None,
            shared_path: shared_path.map(|p| p.to_string_lossy().to_string()),
            contribution_mode: Some(true),
            pr_policy: Some("draft_pr".to_string()),
            branch_prefix: Some("agent/".to_string()),
            protected_branches: vec!["main".to_string(), "master".to_string()],
            max_open_prs: Some(2),
        }
    }

    #[test]
    fn single_repo_isolates_per_agent_worktrees_and_shares_build_cache() {
        let root = make_temp_root("single");
        let sandbox_root = root.join("sandbox");
        let repo_dir = sandbox_root.join("my-contrib");
        init_repo_with_commit(&repo_dir);

        let sb = make_contrib_cfg("my-contrib", "my-contrib", Some(repo_dir.clone()));

        let wt_a = ensure_agent_contrib_worktree(&sb, &sandbox_root, "alpha").unwrap();
        let wt_b = ensure_agent_contrib_worktree(&sb, &sandbox_root, "beta").unwrap();

        assert!(wt_a.isolated);
        assert!(wt_b.isolated);
        assert_eq!(wt_a.repo_count, 1);
        assert_eq!(wt_b.repo_count, 1);
        assert_ne!(wt_a.worktree_dir, wt_b.worktree_dir);
        assert_ne!(wt_a.worktree_dir, repo_dir);
        assert_eq!(wt_a.worktree_dir.file_name().unwrap(), "my-contrib");
        assert_eq!(wt_b.worktree_dir.file_name().unwrap(), "my-contrib");

        // Both agents share the exact same build cache root & Cargo/npm/pip targets.
        assert_eq!(wt_a.cache_dir, wt_b.cache_dir);
        assert!(wt_a.cache_dir.join("cargo-target").is_dir());
        let env_map: HashMap<_, _> = shared_build_cache_env(&wt_a.cache_dir).into_iter().collect();
        assert_eq!(
            env_map.get("CARGO_TARGET_DIR").map(String::as_str),
            Some(wt_a.cache_dir.join("cargo-target").to_string_lossy().as_ref())
        );
        assert!(env_map.contains_key("NPM_CONFIG_CACHE"));
        assert!(env_map.contains_key("PIP_CACHE_DIR"));
        assert!(env_map.contains_key("XDG_CACHE_HOME"));
        assert!(env_map.contains_key("SUBCORE_XCODE_DERIVED_DATA"));

        // Edits and branches in alpha's worktree are completely isolated from beta and base.
        run_git(&wt_a.worktree_dir, &["checkout", "-b", "agent/alpha/feat-a"]);
        fs::write(wt_a.worktree_dir.join("alpha.txt"), "alpha only\n").unwrap();
        run_git(&wt_b.worktree_dir, &["checkout", "-b", "agent/beta/feat-b"]);
        fs::write(wt_b.worktree_dir.join("beta.txt"), "beta only\n").unwrap();

        assert!(wt_a.worktree_dir.join("alpha.txt").is_file());
        assert!(!wt_a.worktree_dir.join("beta.txt").is_file());
        assert!(wt_b.worktree_dir.join("beta.txt").is_file());
        assert!(!wt_b.worktree_dir.join("alpha.txt").is_file());
        assert!(!repo_dir.join("alpha.txt").exists());

        // Per-worktree git hooks are installed in each agent worktree.
        assert!(wt_a.worktree_dir.join(".subcore-hooks/pre-commit").is_file());
        assert!(wt_b.worktree_dir.join(".subcore-hooks/pre-push").is_file());
        assert_eq!(
            run_git(&wt_a.worktree_dir, &["config", "--worktree", "--get", "core.hooksPath"]),
            ".subcore-hooks"
        );

        // Re-running ensure is idempotent and preserves alpha's branch and uncommitted file.
        let wt_a_again = ensure_agent_contrib_worktree(&sb, &sandbox_root, "alpha").unwrap();
        assert_eq!(wt_a_again.worktree_dir, wt_a.worktree_dir);
        assert_eq!(
            run_git(&wt_a.worktree_dir, &["symbolic-ref", "--short", "HEAD"]),
            "agent/alpha/feat-a"
        );
        assert!(wt_a.worktree_dir.join("alpha.txt").is_file());

        // Read-only resolver finds the materialized worktree without spawning git.
        assert_eq!(
            resolve_agent_contrib_dir(&sb, &sandbox_root, "alpha"),
            wt_a.worktree_dir
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn linked_worktree_base_spawns_sibling_agent_worktrees() {
        let root = make_temp_root("linked-base");
        let main_repo = root.join("main-repo");
        init_repo_with_commit(&main_repo);

        let sandbox_root = root.join("sandbox");
        let linked_base = sandbox_root.join("subcore-contrib");
        fs::create_dir_all(&sandbox_root).unwrap();
        run_git(
            &main_repo,
            &["worktree", "add", "--detach", linked_base.to_str().unwrap(), "HEAD"],
        );
        assert!(linked_base.join(".git").is_file());

        let sb = make_contrib_cfg("subcore-contrib", "subcore-contrib", Some(linked_base.clone()));
        let wt = ensure_agent_contrib_worktree(&sb, &sandbox_root, "worker1").unwrap();
        assert!(wt.isolated);
        assert!(wt.worktree_dir.join(".git").is_file());
        assert!(wt.worktree_dir.join("README.md").is_file());
        assert!(wt.worktree_dir.join(".subcore-hooks/pre-commit").is_file());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn multi_repo_sandbox_materializes_child_worktrees_and_guidelines() {
        let root = make_temp_root("multi");
        let sandbox_root = root.join("sandbox");
        let multi_base = sandbox_root.join("org-suite");
        init_repo_with_commit(&multi_base.join("repo-one"));
        init_repo_with_commit(&multi_base.join("repo-two"));
        fs::create_dir_all(multi_base.join("notes")).unwrap();
        fs::write(multi_base.join("AGENTS.md"), "# Org guidelines\n").unwrap();

        let sb = make_contrib_cfg("org-suite", "org-suite", Some(multi_base.clone()));
        let wt = ensure_agent_contrib_worktree(&sb, &sandbox_root, "builder").unwrap();

        assert!(wt.isolated);
        assert_eq!(wt.repo_count, 2);
        assert!(wt.worktree_dir.join("repo-one/.git").is_file());
        assert!(wt.worktree_dir.join("repo-two/.git").is_file());
        assert!(wt.worktree_dir.join("repo-one/.subcore-hooks/pre-commit").is_file());
        assert!(wt.worktree_dir.join("AGENTS.md").is_file());
        assert!(!wt.worktree_dir.join("notes").exists());
        assert_eq!(
            resolve_agent_contrib_dir(&sb, &sandbox_root, "builder"),
            wt.worktree_dir
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn non_contribution_or_non_git_sandbox_falls_back_cleanly() {
        let root = make_temp_root("fallback");
        let sandbox_root = root.join("sandbox");
        let plain_dir = sandbox_root.join("plain-lab");
        fs::create_dir_all(&plain_dir).unwrap();

        let mut sb = make_contrib_cfg("plain-lab", "plain-lab", Some(plain_dir.clone()));
        let res = ensure_agent_contrib_worktree(&sb, &sandbox_root, "alpha").unwrap();
        assert!(!res.isolated);
        assert_eq!(res.worktree_dir, plain_dir);

        sb.contribution_mode = Some(false);
        let res2 = ensure_agent_contrib_worktree(&sb, &sandbox_root, "alpha").unwrap();
        assert!(!res2.isolated);
        assert_eq!(res2.worktree_dir, plain_dir);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn remove_agent_contrib_worktrees_cleans_only_deleted_agent_and_prunes_git() {
        let root = make_temp_root("remove-wt");
        let sandbox_root = root.join("sandbox");
        let repo_dir = sandbox_root.join("my-contrib");
        init_repo_with_commit(&repo_dir);

        let sb = make_contrib_cfg("my-contrib", "my-contrib", Some(repo_dir.clone()));
        let wt_alpha = ensure_agent_contrib_worktree(&sb, &sandbox_root, "alpha").unwrap();
        let wt_beta = ensure_agent_contrib_worktree(&sb, &sandbox_root, "beta").unwrap();
        assert!(wt_alpha.worktree_dir.is_dir());
        assert!(wt_beta.worktree_dir.is_dir());

        let cleaned = remove_agent_contrib_worktrees(&[sb.clone()], &sandbox_root, "alpha");
        assert_eq!(cleaned, 1);
        assert!(!wt_alpha.worktree_dir.exists());
        assert!(!wt_alpha.worktree_dir.parent().unwrap().exists());
        assert!(wt_beta.worktree_dir.is_dir());
        assert!(repo_dir.join("README.md").is_file());

        let wt_list = run_git(&repo_dir, &["worktree", "list"]);
        assert!(!wt_list.contains("alpha"));
        assert!(wt_list.contains("beta"));

        let _ = fs::remove_dir_all(&root);
    }
}
