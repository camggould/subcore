use std::fs;
use std::path::Path;
use std::process::Command;

use crate::config::SandboxAppConfig;

/// Hard-enforced command guardrail for Contribution Sandboxes (Draft PRs only).
/// Blocks pushing to protected branches, force-pushes, PR merges, release creation,
/// and mutating installed application bundles.
pub fn check_contribution_shell_command(
    cmd: &str,
    sandboxes: &[SandboxAppConfig],
) -> Result<(), String> {
    if !sandboxes.iter().any(|sb| sb.is_contribution_mode()) {
        return Ok(());
    }
    let norm = cmd
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();

    if norm.contains("gh pr merge") {
        return Err("Blocked by contribution guardrail: agents open Draft PRs only and cannot merge PRs.".to_string());
    }
    if norm.contains("gh release") {
        return Err("Blocked by contribution guardrail: agents cannot create or edit releases.".to_string());
    }
    if norm.contains("/applications/") && (norm.contains("cp ") || norm.contains("mv ") || norm.contains("rm ") || norm.contains("codesign")) {
        return Err("Blocked by contribution guardrail: agents cannot overwrite or re-sign installed app bundles.".to_string());
    }
    if norm.contains("/api/app/local-build") || norm.contains("/api/app/update/install") {
        return Err("Blocked by contribution guardrail: rebuilding or updating the running app is human-only.".to_string());
    }
    if norm.contains("git push") {
        if norm.contains(" --force") || norm.contains(" -f ") || norm.ends_with(" -f") || norm.contains("--force-with-lease") {
            return Err("Blocked by contribution guardrail: force-pushing is disabled.".to_string());
        }
        // Check configured protected branch push targets across all contribution sandboxes
        let mut protected: Vec<String> = vec!["main".to_string(), "master".to_string()];
        for sb in sandboxes.iter().filter(|s| s.is_contribution_mode()) {
            for b in sb.effective_protected_branches() {
                let low = b.to_ascii_lowercase();
                if !protected.contains(&low) {
                    protected.push(low);
                }
            }
        }
        for branch in &protected {
            if norm.ends_with(&format!(" {branch}"))
                || norm.contains(&format!(" {branch} "))
                || norm.contains(&format!(":{branch}"))
            {
                return Err(format!(
                    "Blocked by contribution guardrail: direct pushes to `{branch}` are forbidden. Push a feature branch and open a PR."
                ));
            }
        }
    }
    Ok(())
}

/// Automatically read a repo's own `AGENTS.md` and `CONTRIBUTING_AGENTS.md` (or `CONTRIBUTING.md`)
/// so contribution sandboxes work cleanly for ANY open-source repository without hardcoding.
pub fn load_repo_guidelines_excerpt(repo_dir: &Path) -> Option<String> {
    let candidates = ["AGENTS.md", "CONTRIBUTING_AGENTS.md", "CONTRIBUTING.md"];
    let mut parts: Vec<String> = Vec::new();
    let mut budget = 2600usize;
    for name in candidates {
        if budget < 200 {
            break;
        }
        let p = repo_dir.join(name);
        let Ok(raw) = fs::read_to_string(&p) else {
            continue;
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let take = trimmed.chars().take(budget).collect::<String>();
        budget = budget.saturating_sub(take.len());
        parts.push(format!("[{name}]\n{take}"));
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n\n"))
    }
}

/// Format the concise Draft-PR contribution protocol injected into prompts for any sandbox
/// with `contribution_mode == true`.
pub fn format_contribution_protocol(
    sb: &SandboxAppConfig,
    repo_dir: &Path,
    agent_slug: &str,
) -> String {
    let clean_slug: String = agent_slug
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect::<String>()
        .to_ascii_lowercase();
    let slug = if clean_slug.is_empty() {
        "agent".to_string()
    } else {
        clean_slug
    };
    let gate_line = sb
        .bench_cmd
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|c| format!("Run `{c}` and confirm exit 0 before pushing."))
        .unwrap_or_else(|| "Run the repository's test suite and confirm green before pushing.".to_string());

    let prefix = sb.effective_branch_prefix();
    let protected = sb.effective_protected_branches();
    let protected_csv = protected.join(", ");
    let max_prs = sb.effective_max_open_prs();
    let pr_delivery = match sb.effective_pr_policy() {
        "ready_pr" => format!(
            "Deliver via `gh pr create --title \"...\" --body \"...\"` (max {max_prs} open PRs per agent; check `gh pr list --state open --search \"head:{prefix}{slug}/\"` first). NEVER merge PRs or overwrite live installed apps."
        ),
        "local_branch" => format!(
            "Commit cleanly on `{prefix}{slug}/<short-topic>` locally for human review (do NOT push to remote or merge)."
        ),
        _ => format!(
            "Deliver via `gh pr create --draft --title \"...\" --body \"...\"` (max {max_prs} open Draft PRs per agent; check `gh pr list --state open --search \"head:{prefix}{slug}/\"` first). NEVER merge PRs or overwrite live installed apps."
        ),
    };

    let mut out = format!(
        "CONTRIBUTION MODE (HARD-ENFORCED BY GIT HOOKS):\n\
         - Always branch off latest `origin/main` as `{prefix}{slug}/<short-topic>` (`git fetch origin && git checkout -B {prefix}{slug}/<topic> origin/main`). NEVER commit or push to protected branches ({protected_csv}).\n\
         - Keep every PR focused, minimal, and system-agnostic (zero personal handles/names, zero `/Users/...` paths, zero workflow/signing/secret edits).\n\
         - {gate_line}\n\
         - {pr_delivery} Share the branch/PR link concisely in chat/Backchannel.\n\
         - AFTER a human merges your PR into `origin/main`, if agent rebuilds are enabled in Preferences, you may emit `<rebuild_app reason=\"short summary\" />` to safely fast-forward pull `origin/main`, run unit tests, rebuild/re-sign Subcore.app, and restart with automatic state recovery (and auto-deploy `ios/` if `ios/` changed and auto-deploy is enabled). To deploy merged `ios/` changes without restarting Mac, emit `<deploy_ios reason=\"short summary\" />` (uses local Wi-Fi `devicectl`, or hands off to `tailwind push` for remote Tailscale OTA when `tailwind` is installed on the host and returns the OTA install link). If the user explicitly asks to push a specific `.ipa`/`.xcarchive` artifact, check `command -v tailwind`, run `tailwind push <artifact> -app subcore -commit <sha> -branch <branch> -notes \"<summary>\" -json`, and give the user the returned `page_url` to tap Install (never hardcode a host's Tailscale URL or device UDID)."
    );
    if let Some(excerpt) = load_repo_guidelines_excerpt(repo_dir) {
        out.push_str("\n\nREPO GUIDELINES:\n");
        out.push_str(&excerpt);
    }
    out
}

/// Install per-worktree `pre-commit` and `pre-push` git hooks inside `<repo_dir>/.subcore-hooks/`
/// (configured via `git config --worktree core.hooksPath .subcore-hooks` when in a worktree so the
/// human developer's own `main` checkout is never affected!).
pub fn install_contribution_git_hooks(
    repo_dir: &Path,
    sb: &SandboxAppConfig,
) -> Result<(), String> {
    let bench_cmd = sb.bench_cmd.as_deref();
    let prefix = sb.effective_branch_prefix();
    let protected_case = sb
        .effective_protected_branches()
        .into_iter()
        .map(|b| b.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/' | '.')).collect::<String>())
        .filter(|b| !b.is_empty())
        .collect::<Vec<_>>()
        .join("|");
    let protected_refs_case = sb
        .effective_protected_branches()
        .into_iter()
        .map(|b| format!("refs/heads/{}", b.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/' | '.')).collect::<String>()))
        .collect::<Vec<_>>()
        .join("|");
    let block_all_pushes = sb.effective_pr_policy() == "local_branch";
    if !repo_dir.is_dir() {
        return Err(format!("sandbox directory does not exist: {}", repo_dir.display()));
    }
    let git_entry = repo_dir.join(".git");
    if !git_entry.exists() {
        return Ok(());
    }

    let hooks_dir = repo_dir.join(".subcore-hooks");
    fs::create_dir_all(&hooks_dir)
        .map_err(|e| format!("failed to create {}: {e}", hooks_dir.display()))?;

    let pre_commit = format!(
        r#"#!/usr/bin/env bash
set -euo pipefail

branch="$(git symbolic-ref --short HEAD 2>/dev/null || echo "")"
case "$branch" in
  ""|{protected_case})
    echo "[subcore-guard] Direct commits to '${{branch:-detached HEAD}}' are blocked."
    echo "[subcore-guard] Create a feature branch first: git checkout -b {prefix}<name>/<topic> origin/main"
    exit 1
    ;;
esac
if [[ "$branch" != {prefix}* ]]; then
  echo "[subcore-guard] Branch '$branch' must start with '{prefix}' in contribution mode."
  exit 1
fi

staged="$(git diff --cached --name-only)"
while IFS= read -r file; do
  [[ -z "$file" ]] && continue
  case "$file" in
    .github/workflows/*|data/*|.env|.env.*|*.p12|*.p8|*.pem|*Entitlements.plist)
      echo "[subcore-guard] Editing protected path '$file' is blocked in contribution mode."
      exit 1
      ;;
  esac
done <<< "$staged"

added="$(git diff --cached -U0 -- . ':!*.lock' ':!scripts/verify_agent_pr.sh' ':!src-tauri/src/core/contribution_guard.rs' | grep -E '^\+[^+]' || true)"
if echo "$added" | grep -qE '(/Users/[A-Za-z0-9._-]+/|/home/[A-Za-z0-9._-]+/)'; then
  echo "[subcore-guard] Hardcoded local home path (/Users/... or /home/...) detected in staged diff."
  exit 1
fi
"#
    );

    let bench_snippet = match bench_cmd.map(str::trim).filter(|s| !s.is_empty()) {
        Some(cmd) => format!(
            "\necho \"[subcore-guard] Running verification gate: {cmd}\"\n{cmd}\n"
        ),
        None => String::new(),
    };

    let pre_push = if block_all_pushes {
        "#!/usr/bin/env bash\necho \"[subcore-guard] This sandbox is configured for local branches only (remote pushes disabled).\"\nexit 1\n".to_string()
    } else {
        format!(
            r#"#!/usr/bin/env bash
set -euo pipefail

while read -r local_ref local_sha remote_ref remote_sha; do
  case "$remote_ref" in
    {protected_refs_case})
      echo "[subcore-guard] Pushing to '$remote_ref' is forbidden. Push a '{prefix}<name>/<topic>' branch and open a PR."
      exit 1
      ;;
  esac
  if [[ -n "$remote_ref" && "$remote_ref" != refs/heads/{prefix}* ]]; then
    echo "[subcore-guard] Remote branch '$remote_ref' must live under refs/heads/{prefix}*."
    exit 1
  fi
done
{bench_snippet}"#
        )
    };

    let pc_path = hooks_dir.join("pre-commit");
    let pp_path = hooks_dir.join("pre-push");
    fs::write(&pc_path, pre_commit)
        .map_err(|e| format!("failed to write pre-commit hook: {e}"))?;
    fs::write(&pp_path, pre_push)
        .map_err(|e| format!("failed to write pre-push hook: {e}"))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&pc_path, fs::Permissions::from_mode(0o755));
        let _ = fs::set_permissions(&pp_path, fs::Permissions::from_mode(0o755));
    }

    let clean_git = || {
        let mut cmd = Command::new("git");
        cmd.current_dir(repo_dir);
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
    };

    // Scope hooksPath ONLY to this worktree if `.git` is a worktree pointer file,
    // otherwise set local repo `core.hooksPath`.
    if git_entry.is_file() {
        let _ = clean_git()
            .args(["config", "extensions.worktreeConfig", "true"])
            .output();
        let _ = clean_git()
            .args(["config", "--worktree", "core.hooksPath", ".subcore-hooks"])
            .output();
    } else {
        let _ = clean_git()
            .args(["config", "--local", "core.hooksPath", ".subcore-hooks"])
            .output();
    }

    // Add `.subcore-hooks/` to the repo's local git exclude so `git status` stays clean
    if let Ok(out) = clean_git()
        .args(["rev-parse", "--git-path", "info/exclude"])
        .output()
    {
        let raw_exc = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !raw_exc.is_empty() {
            let exc_path = if Path::new(&raw_exc).is_absolute() {
                std::path::PathBuf::from(&raw_exc)
            } else {
                repo_dir.join(&raw_exc)
            };
            if let Some(parent) = exc_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let existing = fs::read_to_string(&exc_path).unwrap_or_default();
            if !existing.lines().any(|l| l.trim() == ".subcore-hooks/") {
                let updated = if existing.is_empty() || existing.ends_with('\n') {
                    format!("{existing}.subcore-hooks/\n")
                } else {
                    format!("{existing}\n.subcore-hooks/\n")
                };
                let _ = fs::write(&exc_path, updated);
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrib_sb() -> SandboxAppConfig {
        SandboxAppConfig {
            id: "repo".to_string(),
            name: "Repo".to_string(),
            description: None,
            repo: None,
            repos: Vec::new(),
            dir: "repo".to_string(),
            entry_url: String::new(),
            bench_cmd: Some("./scripts/verify_agent_pr.sh".to_string()),
            tick_cmd: None,
            instructions: None,
            shared_path: None,
            contribution_mode: Some(true),
            pr_policy: Some("draft_pr".to_string()),
            branch_prefix: Some("agent/".to_string()),
            protected_branches: vec!["main".to_string(), "master".to_string()],
            max_open_prs: Some(2),
        }
    }

    #[test]
    fn contribution_guard_blocks_protected_pushes_merges_and_app_overwrites() {
        let sbs = vec![contrib_sb()];
        assert!(check_contribution_shell_command("git push origin main", &sbs).is_err());
        assert!(check_contribution_shell_command("git push --force origin agent/m/fix", &sbs).is_err());
        assert!(check_contribution_shell_command("gh pr merge 42", &sbs).is_err());
        assert!(check_contribution_shell_command("cp foo /Applications/Subcore.app/Contents/MacOS/subcore", &sbs).is_err());
        assert!(check_contribution_shell_command("git push -u origin agent/m/fix-scroll", &sbs).is_ok());
        assert!(check_contribution_shell_command("gh pr create --draft --title 'Fix scroll'", &sbs).is_ok());
    }
}
