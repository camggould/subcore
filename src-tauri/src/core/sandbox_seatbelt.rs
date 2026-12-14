use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Policy controlling macOS Seatbelt (`sandbox-exec`) permissions for a single command.
/// Defaults to strict isolation (`contribution_mode = false`): no network access,
/// no parent worktree `.git` access, and no host Git/GitHub credentials.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SeatbeltPolicy {
    /// True ONLY when executing inside or targeting a registered contribution-mode sandbox
    /// (protected by `contribution_guard` hooks and command checks).
    pub contribution_mode: bool,
    /// Explicit contribution sandbox directories whose `.git` worktree pointers should be
    /// inspected when `contribution_mode` is true.
    pub contribution_dirs: Vec<PathBuf>,
}

/// Host-resolved runtime and VCS metadata used to assemble a Seatbelt profile and clean env.
#[derive(Debug, Clone, Default)]
pub struct SeatbeltHostContext {
    pub extra_bin_dirs: Vec<String>,
    pub extra_read_prefixes: Vec<String>,
    /// Validated canonicalized `.git` metadata directories (`gitdir` / `commondir`) outside
    /// `abs_dir` that worktree repos need read/write access to.
    pub worktree_rw_dirs: Vec<PathBuf>,
    /// Dedicated repo-scoped deploy key (`<data_dir>/sandbox-ssh/id_ed25519`), if present.
    pub deploy_key_path: Option<PathBuf>,
    /// GitHub token resolved strictly on the host for contribution mode (`GH_TOKEN` / `gh auth token`).
    pub gh_token: Option<String>,
    /// Resolved `gh` CLI binary path on the host.
    pub gh_bin: Option<String>,
    /// Optional host global git author identity (never exposes host `.gitconfig`).
    pub git_user_name: Option<String>,
    pub git_user_email: Option<String>,
    /// Hook directories for existing protected contribution repos (`.subcore-hooks`,
    /// `.git/hooks`, and worktree/common `hooks`) kept write-locked without blocking
    /// `git clone` into fresh directories.
    pub protected_hook_dirs: Vec<PathBuf>,
    /// When true (from an explicit user Network=Deny rule), block outbound network even in contribution mode.
    pub deny_network_override: bool,
}

/// Concrete Seatbelt profile string and sanitized environment variables for `/usr/bin/sandbox-exec`.
#[derive(Debug, Clone)]
pub struct SeatbeltSpec {
    pub profile: String,
    pub env_vars: Vec<(String, String)>,
}

fn escape_sbpl(raw: &str) -> String {
    raw.replace('\\', "\\\\").replace('"', "\\\"")
}

fn find_in_path(bin: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(bin);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Locate a real `git` binary directory to place ahead of `/usr/bin` in `PATH`.
/// Apple's `/usr/bin/git` shim invokes `xcrun`, which attempts to write `xcrun_db-*`
/// inside the Darwin user temp directory (ignoring `TMPDIR`) and fails with EPERM under Seatbelt.
fn find_real_git_bin_dir() -> Option<PathBuf> {
    let candidates = [
        "/opt/homebrew/bin/git",
        "/usr/local/bin/git",
        "/Library/Developer/CommandLineTools/usr/bin/git",
        "/Applications/Xcode.app/Contents/Developer/usr/bin/git",
    ];
    for c in candidates {
        let p = Path::new(c);
        if p.is_file() {
            if let Some(parent) = p.parent() {
                return Some(parent.to_path_buf());
            }
        }
    }
    None
}

fn find_gh_binary() -> Option<PathBuf> {
    if let Some(found) = find_in_path("gh") {
        return Some(fs::canonicalize(&found).unwrap_or(found));
    }
    for c in ["/opt/homebrew/bin/gh", "/usr/local/bin/gh"] {
        let p = Path::new(c);
        if p.is_file() {
            return Some(fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()));
        }
    }
    None
}

fn is_safe_git_metadata_dir(dir: &Path, require_common_git: bool) -> bool {
    if !dir.is_dir() {
        return false;
    }
    // Never grant broad root or top-level user directories.
    if dir.components().count() < 4 {
        return false;
    }
    if require_common_git {
        dir.join("HEAD").is_file() && dir.join("objects").is_dir() && dir.join("refs").is_dir()
    } else {
        dir.join("HEAD").is_file() || dir.join("commondir").is_file()
    }
}

fn inspect_worktree_git_file(repo_dir: &Path, abs_sandbox_dir: &Path, out: &mut Vec<PathBuf>) {
    let dot_git = repo_dir.join(".git");
    if !dot_git.is_file() {
        return;
    }
    let Ok(raw) = fs::read_to_string(&dot_git) else {
        return;
    };
    let Some(target) = raw
        .lines()
        .find_map(|line| line.trim().strip_prefix("gitdir:"))
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return;
    };
    let target_path = Path::new(target);
    let joined = if target_path.is_absolute() {
        target_path.to_path_buf()
    } else {
        repo_dir.join(target_path)
    };
    let Ok(gitdir_abs) = fs::canonicalize(&joined) else {
        return;
    };
    if !is_safe_git_metadata_dir(&gitdir_abs, false) {
        return;
    }

    // Check `commondir` (typically `../..` -> `<parent>/.git`) so git can read/write shared
    // objects, refs, packed-refs, and remote tracking refs without accessing the parent worktree.
    let commondir_file = gitdir_abs.join("commondir");
    let commondir_abs = if commondir_file.is_file() {
        fs::read_to_string(&commondir_file)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .and_then(|rel| {
                let rel_p = Path::new(&rel);
                let combined = if rel_p.is_absolute() {
                    rel_p.to_path_buf()
                } else {
                    gitdir_abs.join(rel_p)
                };
                fs::canonicalize(combined).ok()
            })
            .filter(|p| is_safe_git_metadata_dir(p, true))
    } else {
        None
    };

    if let Some(common) = commondir_abs {
        if !common.starts_with(abs_sandbox_dir) {
            out.push(common.clone());
        }
        if !gitdir_abs.starts_with(abs_sandbox_dir) && !gitdir_abs.starts_with(&common) {
            out.push(gitdir_abs);
        }
    } else if !gitdir_abs.starts_with(abs_sandbox_dir) {
        out.push(gitdir_abs);
    }
}

/// Inspect `roots` (and their direct child directories for multi-repo sandboxes) for git worktree
/// `.git` pointer files, returning deduplicated, validated git metadata directories outside `abs_dir`.
pub fn resolve_worktree_git_dirs(abs_dir: &Path, roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut raw_dirs: Vec<PathBuf> = Vec::new();
    for root in roots {
        if !root.is_dir() {
            continue;
        }
        inspect_worktree_git_file(root, abs_dir, &mut raw_dirs);
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    inspect_worktree_git_file(&path, abs_dir, &mut raw_dirs);
                }
            }
        }
    }
    raw_dirs.sort();
    raw_dirs.dedup();
    // Collapse any path already covered by an earlier ancestor in `raw_dirs`.
    let mut collapsed: Vec<PathBuf> = Vec::new();
    for dir in raw_dirs {
        if !collapsed.iter().any(|parent| dir.starts_with(parent)) {
            collapsed.push(dir);
        }
    }
    collapsed
}

fn canonicalize_or_parent(path: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
        if let Ok(parent_canon) = fs::canonicalize(parent) {
            return parent_canon.join(name);
        }
    }
    path.to_path_buf()
}

/// Collect hook directories for existing protected contribution repos so Seatbelt can
/// write-lock them without a blanket `.git` deny rule (allowing `git clone` into fresh dirs).
pub fn resolve_protected_hook_dirs(roots: &[PathBuf], worktree_rw_dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut push_repo_hooks = |repo_dir: &Path| {
        dirs.push(canonicalize_or_parent(&repo_dir.join(".subcore-hooks")));
        let dot_git = repo_dir.join(".git");
        if dot_git.is_dir() {
            dirs.push(canonicalize_or_parent(&dot_git.join("hooks")));
        }
    };

    for root in roots {
        if !root.is_dir() {
            continue;
        }
        push_repo_hooks(root);
        // Multi-repo contribution sandboxes: lock hooks for existing child git repos only,
        // leaving fresh subdirectories free for `git clone`.
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten() {
                let child = entry.path();
                if child.is_dir()
                    && (child.join(".git").exists() || child.join(".subcore-hooks").exists())
                {
                    push_repo_hooks(&child);
                }
            }
        }
    }

    for wt in worktree_rw_dirs {
        dirs.push(canonicalize_or_parent(&wt.join("hooks")));
    }

    dirs.sort();
    dirs.dedup();
    dirs
}

fn resolve_host_gh_token(gh_bin: Option<&str>) -> Option<String> {
    for key in ["GH_TOKEN", "GITHUB_TOKEN"] {
        if let Ok(val) = std::env::var(key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    let bin = gh_bin?;
    let out = Command::new(bin).args(["auth", "token"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let token = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if token.is_empty() {
        None
    } else {
        Some(token)
    }
}

fn resolve_host_git_config(key: &str) -> Option<String> {
    let git_bin = find_real_git_bin_dir()
        .map(|d| d.join("git"))
        .unwrap_or_else(|| PathBuf::from("/usr/bin/git"));
    let out = Command::new(git_bin)
        .args(["config", "--global", "--get", key])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let val = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if val.is_empty() {
        None
    } else {
        Some(val)
    }
}

/// Prepare sandbox-local temp/home directories (and optional git identity fallback) inside `abs_dir`.
pub fn prepare_seatbelt_dirs(abs_dir: &Path, policy: &SeatbeltPolicy, ctx: &SeatbeltHostContext) {
    let tmp_dir = abs_dir.join(".tmp");
    let home_dir = tmp_dir.join("home");
    let _ = fs::create_dir_all(&home_dir);
    if policy.contribution_mode {
        let _ = fs::create_dir_all(home_dir.join(".config").join("gh"));
        if ctx.git_user_name.is_some() || ctx.git_user_email.is_some() {
            let mut cfg = String::from("[user]\n");
            if let Some(ref name) = ctx.git_user_name {
                let clean = name.replace(['\r', '\n'], "");
                if !clean.is_empty() {
                    cfg.push_str(&format!("\tname = {clean}\n"));
                }
            }
            if let Some(ref email) = ctx.git_user_email {
                let clean = email.replace(['\r', '\n'], "");
                if !clean.is_empty() {
                    cfg.push_str(&format!("\temail = {clean}\n"));
                }
            }
            let _ = fs::write(home_dir.join(".gitconfig"), cfg);
        }
    }
}

fn push_runtime_prefix(resolved_bin: &Path, ctx: &mut SeatbeltHostContext) {
    if let Some(bin_dir) = resolved_bin.parent() {
        let bin_s = bin_dir.to_string_lossy().to_string();
        if !ctx.extra_bin_dirs.contains(&bin_s) {
            ctx.extra_bin_dirs.push(bin_s);
        }
        let prefix = bin_dir.parent().unwrap_or(bin_dir);
        let p_s = prefix.to_string_lossy().to_string();
        // Never allow reading root or directly granting a top-level user home directory.
        if prefix.components().count() >= 4 && !ctx.extra_read_prefixes.contains(&p_s) {
            ctx.extra_read_prefixes.push(p_s);
        }
    }
}

/// Collect runtime prefixes and (strictly when `policy.contribution_mode` is true) minimal
/// worktree `.git` paths and VCS credentials from the host environment.
pub fn collect_host_context(abs_dir: &Path, policy: &SeatbeltPolicy) -> SeatbeltHostContext {
    let mut ctx = SeatbeltHostContext::default();

    for bin in ["node", "python3"] {
        if let Some(found) = find_in_path(bin) {
            let resolved = fs::canonicalize(&found).unwrap_or(found);
            push_runtime_prefix(&resolved, &mut ctx);
        }
    }

    if !policy.contribution_mode {
        return ctx;
    }

    if let Some(git_bin_dir) = find_real_git_bin_dir() {
        let s = git_bin_dir.to_string_lossy().to_string();
        if !ctx.extra_bin_dirs.contains(&s) {
            ctx.extra_bin_dirs.push(s);
        }
    }

    if let Some(gh_path) = find_gh_binary() {
        push_runtime_prefix(&gh_path, &mut ctx);
        ctx.gh_bin = Some(gh_path.to_string_lossy().to_string());
    }

    let roots: Vec<PathBuf> = if policy.contribution_dirs.is_empty() {
        vec![abs_dir.to_path_buf()]
    } else {
        policy.contribution_dirs.clone()
    };
    ctx.worktree_rw_dirs = resolve_worktree_git_dirs(abs_dir, &roots);
    ctx.protected_hook_dirs = resolve_protected_hook_dirs(&roots, &ctx.worktree_rw_dirs);

    // Repo-scoped deploy key (`<data_dir>/sandbox-ssh/id_ed25519`), matching Docker mode.
    if let Some(data_dir) = abs_dir.parent() {
        let key_path = data_dir.join("sandbox-ssh").join("id_ed25519");
        if key_path.is_file() {
            ctx.deploy_key_path = Some(fs::canonicalize(&key_path).unwrap_or(key_path));
        }
    }

    ctx.gh_token = resolve_host_gh_token(ctx.gh_bin.as_deref());
    ctx.git_user_name = resolve_host_git_config("user.name");
    ctx.git_user_email = resolve_host_git_config("user.email");
    if let Some(data_dir) = abs_dir.parent() {
        let cfg_path = data_dir.join("subcore.config.json");
        if cfg_path.is_file() {
            let file_cfg = crate::config::load_file_config(&cfg_path);
            apply_permission_approvals(&mut ctx, policy, &file_cfg.permission_approvals);
        }
    }
    ctx
}

/// Apply user-managed permission approval rules from `subcore.config.json` to Seatbelt context.
pub fn apply_permission_approvals(
    ctx: &mut SeatbeltHostContext,
    policy: &SeatbeltPolicy,
    approvals: &[crate::core::permissions::PermissionApproval],
) {
    for path in crate::core::permissions::approved_seatbelt_read_paths(approvals) {
        let s = path.to_string_lossy().to_string();
        if !ctx.extra_read_prefixes.contains(&s) {
            ctx.extra_read_prefixes.push(s);
        }
    }
    let dir_names: Vec<String> = policy
        .contribution_dirs
        .iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .collect();
    let refs: Vec<&str> = dir_names.iter().map(String::as_str).collect();
    if crate::core::permissions::is_sandbox_network_denied(approvals, &refs) {
        ctx.deny_network_override = true;
    }
}

/// Build the macOS Seatbelt SBPL profile and clean environment variable set.
pub fn build_seatbelt_spec(
    abs_dir: &Path,
    policy: &SeatbeltPolicy,
    ctx: &SeatbeltHostContext,
) -> SeatbeltSpec {
    let abs_s = escape_sbpl(&abs_dir.to_string_lossy());
    let tmp_dir = abs_dir.join(".tmp");
    let home_dir = tmp_dir.join("home");

    let mut path_parts: Vec<String> = Vec::new();
    let mut seen_paths: HashSet<String> = HashSet::new();
    for part in ctx
        .extra_bin_dirs
        .iter()
        .map(String::as_str)
        .chain(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"])
    {
        if !part.is_empty() && seen_paths.insert(part.to_string()) {
            path_parts.push(part.to_string());
        }
    }
    let path_env = path_parts.join(":");

    let extra_read_rules = ctx
        .extra_read_prefixes
        .iter()
        .map(|p| format!(" (subpath \"{}\")", escape_sbpl(p)))
        .collect::<String>();

    let mut worktree_rules = String::new();
    let mut deploy_key_read_rule = String::new();
    let network_rule = if policy.contribution_mode && !ctx.deny_network_override {
        for wt in &ctx.worktree_rw_dirs {
            worktree_rules.push_str(&format!(
                " (subpath \"{}\")",
                escape_sbpl(&wt.to_string_lossy())
            ));
        }
        if let Some(ref key_path) = ctx.deploy_key_path {
            if let Some(key_dir) = key_path.parent() {
                deploy_key_read_rule = format!(
                    " (subpath \"{}\")",
                    escape_sbpl(&key_dir.to_string_lossy())
                );
            }
        }
        // Contribution sandboxes need outbound HTTPS/SSH/DNS for `git push` and `gh pr create`,
        // while still denying inbound connections and socket binds.
        "(deny network*)\n(allow network-outbound)"
    } else {
        "(deny network*)"
    };

    let mut protected_hook_deny_rule = String::new();
    if !ctx.protected_hook_dirs.is_empty() {
        protected_hook_deny_rule.push_str("(deny file-write*");
        for hook_dir in &ctx.protected_hook_dirs {
            protected_hook_deny_rule.push_str(&format!(
                " (subpath \"{}\")",
                escape_sbpl(&hook_dir.to_string_lossy())
            ));
        }
        protected_hook_deny_rule.push_str(")\n");
    }

    let profile = format!(
        "(version 1)\n\
         (allow default)\n\
         {network_rule}\n\
         (deny file-write* (subpath \"/\"))\n\
         (allow file-write* (subpath \"{abs_s}\") (literal \"/dev/null\"){worktree_rules})\n\
         {protected_hook_deny_rule}\
         (deny file-read-data (subpath \"/Users\"))\n\
         (allow file-read-data (subpath \"{abs_s}\"){extra_read_rules}{worktree_rules}{deploy_key_read_rule})\n"
    );

    let tmp_s = tmp_dir.to_string_lossy().to_string();
    let home_s = home_dir.to_string_lossy().to_string();
    let mut env_vars = vec![
        ("PATH".to_string(), path_env),
        ("PYTHONDONTWRITEBYTECODE".to_string(), "1".to_string()),
        ("TMPDIR".to_string(), tmp_s.clone()),
        ("TEMP".to_string(), tmp_s.clone()),
        ("TMP".to_string(), tmp_s.clone()),
        ("HOME".to_string(), home_s.clone()),
    ];

    if policy.contribution_mode {
        env_vars.push(("GIT_TERMINAL_PROMPT".to_string(), "0".to_string()));
        env_vars.push(("GH_NO_UPDATE_NOTIFIER".to_string(), "1".to_string()));
        env_vars.push(("GH_PROMPT_DISABLED".to_string(), "1".to_string()));
        env_vars.push((
            "GH_CONFIG_DIR".to_string(),
            home_dir.join(".config").join("gh").to_string_lossy().to_string(),
        ));

        if let Some(ref key_path) = ctx.deploy_key_path {
            let known_hosts = tmp_dir.join("known_hosts");
            env_vars.push((
                "GIT_SSH_COMMAND".to_string(),
                format!(
                    "ssh -i \"{}\" -o IdentitiesOnly=yes -o StrictHostKeyChecking=accept-new -o UserKnownHostsFile=\"{}\"",
                    key_path.display(),
                    known_hosts.display()
                ),
            ));
        }

        if let Some(ref token) = ctx.gh_token {
            env_vars.push(("GH_TOKEN".to_string(), token.clone()));

            // Route HTTPS GitHub git credentials through `gh auth git-credential` (which consumes
            // `GH_TOKEN`) and clear host credential helpers (like osxkeychain) that fail under Seatbelt.
            let gh_cmd = ctx.gh_bin.as_deref().unwrap_or("gh");
            let helper = format!("!\"{gh_cmd}\" auth git-credential");
            let mut git_cfg: Vec<(&str, String)> = vec![
                ("credential.https://github.com.helper", String::new()),
                ("credential.https://github.com.helper", helper.clone()),
                ("credential.https://gist.github.com.helper", String::new()),
                ("credential.https://gist.github.com.helper", helper),
            ];
            // When no dedicated repo deploy key exists, rewrite GitHub SSH remotes to HTTPS so
            // `git push` authenticates via `GH_TOKEN` without exposing host SSH keys or agent.
            if ctx.deploy_key_path.is_none() {
                git_cfg.push((
                    "url.https://github.com/.insteadOf",
                    "git@github.com:".to_string(),
                ));
                git_cfg.push((
                    "url.https://github.com/.insteadOf",
                    "ssh://git@github.com/".to_string(),
                ));
            }
            env_vars.push(("GIT_CONFIG_COUNT".to_string(), git_cfg.len().to_string()));
            for (idx, (k, v)) in git_cfg.into_iter().enumerate() {
                env_vars.push((format!("GIT_CONFIG_KEY_{idx}"), k.to_string()));
                env_vars.push((format!("GIT_CONFIG_VALUE_{idx}"), v));
            }
        }
    }

    SeatbeltSpec { profile, env_vars }
}
/// Lightweight reference to a registered contribution-mode sandbox for policy routing.
#[derive(Debug, Clone)]
pub struct ContributionSandboxRef<'a> {
    pub id: &'a str,
    pub dir: &'a str,
    pub shared_path: Option<&'a str>,
    pub repos: Vec<&'a str>,
}

/// Determine whether a shell command should receive contribution-mode Seatbelt permissions.
/// Returns strict default isolation unless the command targets a registered contribution sandbox
/// (or invokes `gh` while contribution sandboxes are configured).
pub fn resolve_seatbelt_policy(
    sandbox_dir: &Path,
    exec_root: &Path,
    contrib_sandboxes: &[ContributionSandboxRef<'_>],
    cmd: &str,
) -> SeatbeltPolicy {
    if contrib_sandboxes.is_empty() {
        return SeatbeltPolicy::default();
    }
    let low = cmd.to_ascii_lowercase();
    let mut matched_dirs: Vec<PathBuf> = Vec::new();
    let mut all_contrib_dirs: Vec<PathBuf> = Vec::new();

    for sb in contrib_sandboxes {
        let sb_dir = if let Some(sp) = sb.shared_path {
            PathBuf::from(sp)
        } else {
            sandbox_dir.join(sb.dir)
        };
        all_contrib_dirs.push(sb_dir.clone());

        let dir_low = sb.dir.to_ascii_lowercase();
        let id_low = sb.id.to_ascii_lowercase();
        let sp_low = sb.shared_path.unwrap_or("").to_ascii_lowercase();
        let repo_match = sb.repos.iter().any(|r| {
            let rl = r.trim().to_ascii_lowercase();
            if rl.is_empty() {
                return false;
            }
            let slug = rl.rsplit('/').next().unwrap_or(&rl).trim_end_matches(".git");
            low.contains(&rl) || (!slug.is_empty() && low.contains(slug))
        });
        let root_match = exec_root == sb_dir
            || exec_root.starts_with(&sb_dir)
            || (sb_dir.starts_with(exec_root) && exec_root != sandbox_dir);

        if (!dir_low.is_empty() && low.contains(&dir_low))
            || (!id_low.is_empty() && low.contains(&id_low))
            || (!sp_low.is_empty() && low.contains(&sp_low))
            || repo_match
            || root_match
        {
            matched_dirs.push(sb_dir);
        }
    }

    if !matched_dirs.is_empty() {
        return SeatbeltPolicy {
            contribution_mode: true,
            contribution_dirs: matched_dirs,
        };
    }

    if low.starts_with("gh ")
        || low.contains(" gh ")
        || low.contains("\ngh ")
        || low.contains("&& gh ")
        || low.contains("; gh ")
    {
        return SeatbeltPolicy {
            contribution_mode: true,
            contribution_dirs: all_contrib_dirs,
        };
    }

    SeatbeltPolicy::default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_root(tag: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("subcore-seatbelt-{tag}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        fs::canonicalize(&dir).unwrap_or(dir)
    }

    #[test]
    fn non_contribution_profile_keeps_strict_isolation() {
        let root = make_temp_root("strict");
        let ctx = SeatbeltHostContext {
            extra_bin_dirs: vec!["/opt/homebrew/Cellar/node/22/bin".to_string()],
            extra_read_prefixes: vec!["/opt/homebrew/Cellar/node/22".to_string()],
            worktree_rw_dirs: vec![root.join("should-be-ignored")],
            deploy_key_path: Some(root.join("sandbox-ssh/id_ed25519")),
            gh_token: Some("test-token-value".to_string()),
            gh_bin: Some("/opt/homebrew/bin/gh".to_string()),
            git_user_name: Some("Tester".to_string()),
            git_user_email: Some("test@example.com".to_string()),
            ..Default::default()
        };

        let spec = build_seatbelt_spec(&root, &SeatbeltPolicy::default(), &ctx);
        assert!(spec.profile.contains("(deny network*)"));
        assert!(!spec.profile.contains("(allow network-outbound)"));
        assert!(!spec.profile.contains("should-be-ignored"));
        assert!(!spec.profile.contains("sandbox-ssh"));
        assert!(!spec.env_vars.iter().any(|(k, _)| k == "GH_TOKEN"));
        assert!(!spec.env_vars.iter().any(|(k, _)| k == "GIT_CONFIG_COUNT"));
        assert!(!spec.env_vars.iter().any(|(k, _)| k == "GIT_SSH_COMMAND"));
        assert!(spec.env_vars.iter().any(|(k, _)| k == "TMPDIR"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn contribution_profile_allows_outbound_worktree_and_gh_auth() {
        let root = make_temp_root("contrib");
        let fake_git_dir = root.join("parent-repo/.git");
        let policy = SeatbeltPolicy {
            contribution_mode: true,
            contribution_dirs: vec![root.join("subcore-contrib")],
        };
        let ctx = SeatbeltHostContext {
            extra_bin_dirs: vec!["/Library/Developer/CommandLineTools/usr/bin".to_string()],
            worktree_rw_dirs: vec![fake_git_dir.clone()],
            gh_token: Some("test-token-value".to_string()),
            gh_bin: Some("/opt/homebrew/bin/gh".to_string()),
            ..Default::default()
        };

        let spec = build_seatbelt_spec(&root, &policy, &ctx);
        assert!(spec.profile.contains("(deny network*)\n(allow network-outbound)"));
        assert!(!spec.profile.contains("network-inbound"));
        let git_rule = format!("(subpath \"{}\")", fake_git_dir.display());
        assert_eq!(spec.profile.matches(&git_rule).count(), 2);

        let env_map: HashMap<_, _> = spec.env_vars.into_iter().collect();
        assert_eq!(env_map.get("GH_TOKEN").map(String::as_str), Some("test-token-value"));
        assert_eq!(env_map.get("GIT_TERMINAL_PROMPT").map(String::as_str), Some("0"));
        assert_eq!(env_map.get("GIT_CONFIG_COUNT").map(String::as_str), Some("6"));
        assert!(env_map.values().any(|v| v.contains("auth git-credential")));
        assert!(env_map.values().any(|v| v == "git@github.com:"));
        assert!(!env_map.contains_key("GIT_SSH_COMMAND"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn contribution_profile_uses_deploy_key_without_ssh_rewrite() {
        let root = make_temp_root("deploykey");
        let key_path = root.join("sandbox-ssh/id_ed25519");
        let policy = SeatbeltPolicy { contribution_mode: true, contribution_dirs: vec![] };
        let ctx = SeatbeltHostContext {
            deploy_key_path: Some(key_path.clone()),
            gh_token: Some("test-token-value".to_string()),
            gh_bin: Some("/opt/homebrew/bin/gh".to_string()),
            ..Default::default()
        };

        let spec = build_seatbelt_spec(&root, &policy, &ctx);
        let key_dir = key_path.parent().unwrap();
        assert!(spec.profile.contains(&format!("(subpath \"{}\")", key_dir.display())));
        let env_map: HashMap<_, _> = spec.env_vars.into_iter().collect();
        assert!(env_map
            .get("GIT_SSH_COMMAND")
            .map(|v| v.contains("IdentitiesOnly=yes") && v.contains("UserKnownHostsFile="))
            .unwrap_or(false));
        assert_eq!(env_map.get("GIT_CONFIG_COUNT").map(String::as_str), Some("4"));
        assert!(!env_map.values().any(|v| v == "git@github.com:"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_worktree_git_dirs_validates_metadata_and_rejects_arbitrary_dirs() {
        let base = make_temp_root("worktree-scan");
        let sandbox_dir = base.join("sandbox");
        let contrib_repo = sandbox_dir.join("my-contrib");
        let parent_git = base.join("parent-repo/.git");
        let wt_meta = parent_git.join("worktrees/my-contrib");
        let non_git_secret = base.join("unrelated-secret-dir");

        fs::create_dir_all(&contrib_repo).unwrap();
        fs::create_dir_all(parent_git.join("objects")).unwrap();
        fs::create_dir_all(parent_git.join("refs")).unwrap();
        fs::write(parent_git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::create_dir_all(&wt_meta).unwrap();
        fs::write(wt_meta.join("HEAD"), "ref: refs/heads/agent/primary/fix\n").unwrap();
        fs::write(wt_meta.join("commondir"), "../..\n").unwrap();
        fs::write(contrib_repo.join(".git"), format!("gitdir: {}\n", wt_meta.display())).unwrap();

        let evil_repo = sandbox_dir.join("evil-contrib");
        fs::create_dir_all(&evil_repo).unwrap();
        fs::create_dir_all(&non_git_secret).unwrap();
        fs::write(evil_repo.join(".git"), format!("gitdir: {}\n", non_git_secret.display())).unwrap();

        let resolved = resolve_worktree_git_dirs(&sandbox_dir, &[sandbox_dir.clone()]);
        assert_eq!(resolved, vec![parent_git.clone()]);
        assert!(!resolved.contains(&non_git_secret));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn prepare_seatbelt_dirs_writes_isolated_gitconfig_only_in_contribution_mode() {
        let base = make_temp_root("prep");
        let ctx = SeatbeltHostContext {
            git_user_name: Some("Agent Author".to_string()),
            git_user_email: Some("agent@example.com".to_string()),
            ..Default::default()
        };

        prepare_seatbelt_dirs(&base, &SeatbeltPolicy::default(), &ctx);
        assert!(!base.join(".tmp/home/.gitconfig").exists());

        let policy = SeatbeltPolicy { contribution_mode: true, contribution_dirs: vec![] };
        prepare_seatbelt_dirs(&base, &policy, &ctx);
        let cfg = fs::read_to_string(base.join(".tmp/home/.gitconfig")).unwrap();
        assert!(cfg.contains("name = Agent Author"));
        assert!(cfg.contains("email = agent@example.com"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_seatbelt_policy_stays_strict_for_unrelated_sandbox_commands() {
        let sandbox_dir = Path::new("/tmp/workspace");
        let contrib = vec![ContributionSandboxRef {
            id: "subcore-contrib",
            dir: "subcore-contrib",
            shared_path: None,
            repos: vec!["org/subcore"],
        }];

        let p = resolve_seatbelt_policy(sandbox_dir, sandbox_dir, &contrib, "cd organism && node bench.mjs");
        assert!(!p.contribution_mode);
        assert!(p.contribution_dirs.is_empty());

        let p_none = resolve_seatbelt_policy(sandbox_dir, sandbox_dir, &[], "gh pr list");
        assert!(!p_none.contribution_mode);
    }

    #[test]
    fn resolve_seatbelt_policy_scopes_to_matched_contribution_sandbox() {
        let sandbox_dir = Path::new("/tmp/workspace");
        let contrib = vec![
            ContributionSandboxRef {
                id: "subcore-contrib",
                dir: "subcore-contrib",
                shared_path: None,
                repos: vec!["org/subcore"],
            },
            ContributionSandboxRef {
                id: "other-contrib",
                dir: "other-contrib",
                shared_path: None,
                repos: vec!["org/other"],
            },
        ];

        let p = resolve_seatbelt_policy(sandbox_dir, sandbox_dir, &contrib, "cd subcore-contrib && git status");
        assert!(p.contribution_mode);
        assert_eq!(p.contribution_dirs, vec![sandbox_dir.join("subcore-contrib")]);
    }

    #[test]
    fn resolve_seatbelt_policy_enables_for_standalone_gh_command() {
        let sandbox_dir = Path::new("/tmp/workspace");
        let contrib = vec![ContributionSandboxRef {
            id: "subcore-contrib",
            dir: "subcore-contrib",
            shared_path: None,
            repos: vec!["org/subcore"],
        }];

        let p = resolve_seatbelt_policy(sandbox_dir, sandbox_dir, &contrib, "gh pr list --state open");
        assert!(p.contribution_mode);
        assert_eq!(p.contribution_dirs, vec![sandbox_dir.join("subcore-contrib")]);
    }

    #[test]
    fn protected_hooks_are_locked_without_blocking_fresh_git_clones() {
        let tmp = std::env::temp_dir().join(format!("subcore-sb-hooks-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let contrib_root = tmp.join("multi-contrib");
        let existing_repo = contrib_root.join("existing-repo");
        let existing_git_hooks = existing_repo.join(".git").join("hooks");
        let existing_subcore_hooks = existing_repo.join(".subcore-hooks");
        let worktree_common = tmp.join("external-common-git");
        fs::create_dir_all(&existing_git_hooks).unwrap();
        fs::create_dir_all(&existing_subcore_hooks).unwrap();
        fs::create_dir_all(worktree_common.join("hooks")).unwrap();

        let hook_dirs = resolve_protected_hook_dirs(
            std::slice::from_ref(&contrib_root),
            std::slice::from_ref(&worktree_common),
        );
        let canon_existing_git_hooks = fs::canonicalize(&existing_git_hooks).unwrap();
        let canon_existing_subcore_hooks = fs::canonicalize(&existing_subcore_hooks).unwrap();
        let canon_worktree_hooks = fs::canonicalize(worktree_common.join("hooks")).unwrap();

        assert!(hook_dirs.contains(&canon_existing_git_hooks));
        assert!(hook_dirs.contains(&canon_existing_subcore_hooks));
        assert!(hook_dirs.contains(&canon_worktree_hooks));

        let ctx = SeatbeltHostContext {
            worktree_rw_dirs: vec![worktree_common.clone()],
            protected_hook_dirs: hook_dirs,
            ..Default::default()
        };
        let policy = SeatbeltPolicy {
            contribution_mode: true,
            contribution_dirs: vec![contrib_root.clone()],
        };
        let spec = build_seatbelt_spec(&tmp, &policy, &ctx);

        // Must emit protected hook deny rule AFTER allow file-write* (last-match-wins in SBPL)
        let allow_idx = spec.profile.find("(allow file-write*").unwrap();
        let hook_deny_needle = format!("(subpath \"{}\")", canon_existing_subcore_hooks.display());
        let deny_idx = spec.profile.find(&hook_deny_needle).unwrap();
        assert!(deny_idx > allow_idx, "hook deny must come after allow file-write*");
        assert!(spec.profile.contains(&format!("(subpath \"{}\")", canon_existing_git_hooks.display())));
        assert!(spec.profile.contains(&format!("(subpath \"{}\")", canon_worktree_hooks.display())));

        // Must NOT contain a blanket .git regex deny rule that would break `git clone` into fresh dirs
        assert!(!spec.profile.contains("/\\.git"));
        assert!(!spec.profile.contains("fresh-clone"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn apply_permission_approvals_honors_network_deny_and_safe_paths() {
        use crate::core::permissions::{PermissionApproval, PermissionDecision, PermissionScope};

        let tmp = std::env::temp_dir().join(format!("subcore-sb-approvals-{}", std::process::id()));
        let extra_dir = tmp.join("approved-sdk");
        fs::create_dir_all(&extra_dir).unwrap();

        let policy = SeatbeltPolicy {
            contribution_mode: true,
            contribution_dirs: vec![tmp.join("demo-contrib")],
        };
        let mut ctx = SeatbeltHostContext::default();
        let approvals = vec![
            PermissionApproval {
                id: "path-sdk".to_string(),
                scope: PermissionScope::Path,
                target: extra_dir.to_string_lossy().to_string(),
                decision: PermissionDecision::Allow,
                ..Default::default()
            },
            PermissionApproval {
                id: "net-deny".to_string(),
                scope: PermissionScope::Network,
                target: "demo-contrib".to_string(),
                decision: PermissionDecision::Deny,
                ..Default::default()
            },
        ];

        apply_permission_approvals(&mut ctx, &policy, &approvals);
        let spec = build_seatbelt_spec(&tmp, &policy, &ctx);

        assert!(ctx.deny_network_override);
        assert!(spec.profile.contains("(deny network*)"));
        assert!(!spec.profile.contains("(allow network-outbound)"));
        let canon_extra = fs::canonicalize(&extra_dir).unwrap();
        assert!(spec.profile.contains(&format!("(subpath \"{}\")", canon_extra.display())));

        let _ = fs::remove_dir_all(&tmp);
    }
}
