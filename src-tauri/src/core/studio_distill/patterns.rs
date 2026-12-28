use super::DistilledCandidate;

fn push(
    out: &mut Vec<DistilledCandidate>,
    key: impl Into<String>,
    priority: u8,
    summary: impl Into<String>,
    durable: bool,
) {
    out.push(DistilledCandidate {
        pattern_key: key.into(),
        priority,
        summary: summary.into(),
        durable,
    });
}

/// Durable single-substring failure rules: (lowercase needle, canonical pattern_key, priority, summary).
const DURABLE_RULES: &[(&str, &str, u8, &str)] = &[
    (
        "fail: hardcoded local user home path",
        "repo:verify_pr:home_path",
        94,
        "verify_agent_pr.sh rejects local home paths in diffs and tests; use std::env::temp_dir() or relative paths instead.",
    ),
    (
        "fail: possible secret/private key",
        "repo:verify_pr:secret_material",
        94,
        "verify_agent_pr.sh rejects private keys or token-like literals in diffs; use synthetic non-token test fixtures.",
    ),
    (
        "fail: protected path modified:",
        "repo:verify_pr:protected_path",
        93,
        "verify_agent_pr.sh blocks changes to protected paths (.github/workflows, data/, .env, keys/entitlements); revert them before pushing.",
    ),
    (
        "fail: new numbered js script",
        "repo:verify_pr:numbered_js",
        92,
        "verify_agent_pr.sh forbids adding numbered web/js/0N-*.js scripts; add native ES modules under web/js/<domain>.js instead.",
    ),
    (
        "index.lock",
        "repo:git:index_lock",
        88,
        "Git hit an index.lock collision; avoid overlapping git writes in the same worktree and check for stale locks before retrying.",
    ),
    (
        "not a git repository",
        "repo:git:not_a_repo",
        84,
        "Git ran outside a repository root; cd into the target worktree directory before invoking git or PR verification scripts.",
    ),
    (
        "hit response limit before closing tag",
        "sandbox:write_tag_truncation",
        87,
        "Inline <sandbox_write> exceeded response length before closing; keep inline writes <= 7 KB or write larger files via a script in <sandbox_exec>.",
    ),
    (
        "blocking waiting for file lock on",
        "toolchain:cargo:file_lock",
        85,
        "Cargo waited on a shared build/package cache lock; avoid launching overlapping cargo commands in the same run.",
    ),
];

pub(super) fn extract_candidates_from_block(block: &str) -> Vec<DistilledCandidate> {
    let mut out = Vec::new();
    let lower = block.to_ascii_lowercase();

    for &(needle, key, prio, summary) in DURABLE_RULES {
        if lower.contains(needle) {
            push(&mut out, key, prio, summary, true);
        }
    }
    extract_repo_and_pr_patterns(block, &lower, &mut out);
    extract_sandbox_and_env_patterns(block, &lower, &mut out);
    extract_test_patterns(block, &lower, &mut out);
    extract_toolchain_patterns(block, &mut out);
    out
}

pub(super) fn extract_candidate_from_step_error(
    err: &str,
    timed_out: bool,
) -> Option<DistilledCandidate> {
    if timed_out || looks_like_timeout(err) {
        return Some(DistilledCandidate {
            pattern_key: "studio:step_timeout".to_string(),
            priority: 84,
            summary: "Studio steps timed out under heavy turns; split large edits and verification commands into smaller single-purpose steps.".to_string(),
            durable: false,
        });
    }
    None
}

pub(super) fn looks_like_timeout(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    ["deadline_exceeded", "print_timeout", "print timeout", "timed out", "went idle for"]
        .iter()
        .any(|m| lower.contains(m))
}

fn extract_repo_and_pr_patterns(block: &str, lower: &str, out: &mut Vec<DistilledCandidate>) {
    if block.contains("EXEC BLOCKED")
        || block.contains("BG DAEMON BLOCKED")
        || lower.contains("blocked by contribution guardrail")
    {
        let (key, summary) = if lower.contains("force-push") {
            ("repo:guardrail:force_push", "Contribution guardrail blocks force-pushing; push normal commits on an agent/<name>/<topic> branch instead.")
        } else if lower.contains("merge pr") || lower.contains("cannot merge") {
            ("repo:guardrail:merge_pr", "Contribution guardrail allows Draft PRs only and forbids merging PRs; stop after opening the Draft PR.")
        } else if lower.contains("protected branch") || lower.contains("pushing to") {
            ("repo:guardrail:protected_branch", "Contribution guardrail blocks pushing to protected branches; create and push an agent/<name>/<topic> branch for a Draft PR.")
        } else if lower.contains("app bundle") || lower.contains("rebuilding") {
            ("repo:guardrail:app_rebuild", "Contribution guardrail forbids overwriting/re-signing app bundles or rebuilding the host app from autonomous runs.")
        } else {
            ("repo:guardrail:policy", "Contribution guardrail blocked a restricted repo/release command; keep autonomous work on agent/* branches with Draft PRs only.")
        };
        push(out, key, 95, summary, true);
    }

    if let Some(path) = extract_quoted_after(block, "FAIL: oversized file ") {
        let base = basename(&path);
        push(out, format!("repo:verify_pr:oversized_file:{base}"), 93, format!("verify_agent_pr.sh caps net growth on >1000-line files at +100 lines (hit on `{base}`); extract a focused submodule instead."), true);
    }
    if let Some(path) = extract_quoted_after(block, "FAIL: new file ") {
        let base = basename(&path);
        push(out, "repo:verify_pr:new_file_cap", 92, format!("verify_agent_pr.sh rejects newly created files over 800 lines (hit on `{base}`); split new features into submodules <= 600 lines."), true);
    }
    if lower.contains("fail: must be on an agent/") || lower.contains("must start with 'agent/'") {
        push(out, "repo:verify_pr:branch_prefix", 92, "PR verification requires an `agent/<name>/<topic>` branch; checkout a new agent/* branch off origin/main before committing.", true);
    }
    if lower.contains("fail: diff adds ") && lower.contains("1200 line cap") {
        push(out, "repo:verify_pr:diff_cap", 91, "Autonomous Draft PRs are capped at 1200 added lines by verify_agent_pr.sh; split larger changes into smaller focused PRs.", true);
    }
    if lower.contains("non-fast-forward") || lower.contains("failed to push some refs") {
        push(out, "repo:git:push_rejected", 86, "Git push was rejected because remote refs diverged; fetch origin/main and rebase or push a fresh topic branch.", true);
    }
    if lower.contains("conflict (") || lower.contains("merge conflict") {
        push(out, "repo:git:merge_conflict", 85, "Git merge/rebase hit conflicts; fetch origin/main early and resolve conflict markers before running tests.", true);
    }
}

fn extract_sandbox_and_env_patterns(block: &str, lower: &str, out: &mut Vec<DistilledCandidate>) {
    if lower.contains("operation not permitted")
        || lower.contains("read-only file system")
        || lower.contains("sandbox-exec:")
    {
        push(out, "sandbox:permission_denied", 89, "Sandbox/seatbelt blocked a write or command outside allowed paths; keep file writes and temp files inside the assigned worktree or /tmp.", true);
    }
    if lower.contains("timed_out=true") {
        let cmd_hint = extract_exec_cmd_prefix(block).unwrap_or_else(|| "sandbox command".to_string());
        let key_tool = cmd_hint.split_whitespace().next().unwrap_or("cmd").to_ascii_lowercase();
        push(out, format!("sandbox:cmd_timeout:{key_tool}"), 83, format!("Command `{cmd_hint}` hit the sandbox execution timeout; narrow scope (e.g. targeted test filter or smaller batch) to avoid stalls."), true);
    }
    const OFFLINE_NEEDLES: &[&str] = &[
        "enotfound", "eai_again", "could not resolve host", "temporary failure in name resolution",
        "failed to download from", "network is unreachable", "npm err! network",
    ];
    if OFFLINE_NEEDLES.iter().any(|n| lower.contains(n)) {
        push(out, "toolchain:offline_network", 88, "Build/sandbox environment blocked outbound network fetches; prefer offline/cached dependencies and standard library tools.", true);
    }
}

fn extract_test_patterns(block: &str, lower: &str, out: &mut Vec<DistilledCandidate>) {
    if (lower.contains("cargo test") || lower.contains("test result: failed"))
        && (lower.contains("database is locked") || lower.contains("sqlite_busy"))
    {
        push(out, "test:cargo:serial_threads", 90, "Rust unit tests hit SQLite lock contention; always run `cargo test --lib -- --test-threads=1`.", true);
    }

    let mut failing_rust_tests = Vec::new();
    for line in block.lines() {
        if let Some(name) = line.trim().strip_prefix("test ").and_then(|r| r.strip_suffix(" ... FAILED")) {
            let clean = name.trim();
            if !clean.is_empty() && !failing_rust_tests.contains(&clean.to_string()) {
                failing_rust_tests.push(clean.to_string());
            }
        }
    }
    if !failing_rust_tests.is_empty() {
        let first = &failing_rust_tests[0];
        let scope = first.rsplit_once("::").map(|(m, _)| m).unwrap_or(first.as_str());
        let listed = failing_rust_tests.iter().take(2).cloned().collect::<Vec<_>>().join(", ");
        push(out, format!("test:cargo:{}", slug_token(scope)), 82, format!("Cargo test failed in `{listed}`; isolate state and re-verify with `cargo test --lib -- --test-threads=1` before finishing."), false);
    }

    if lower.contains("syntaxerror:") && (lower.contains(".js") || lower.contains("node ")) {
        let file_hint = extract_js_basename(block).unwrap_or_else(|| "JS module".to_string());
        push(out, format!("test:js:syntax:{}", slug_token(&file_hint)), 86, format!("JavaScript syntax check failed in `{file_hint}`; run `node --check` on modified web/js modules before committing."), true);
    }

    if let Some(mod_name) = extract_quoted_after(block, "ModuleNotFoundError: No module named ") {
        let clean_mod = slug_token(&mod_name);
        if !clean_mod.is_empty() {
            push(out, format!("toolchain:python:missing_module:{clean_mod}"), 84, format!("Python module `{mod_name}` is missing in this sandbox; use an installed venv dependency or Python stdlib instead."), true);
        }
    } else if let Some(target) = extract_pytest_failed_target(block) {
        push(out, format!("test:pytest:{}", slug_token(&target)), 80, format!("Pytest failed on `{target}`; inspect the assertion diff and re-run pytest after fixing."), false);
    }
}

fn extract_toolchain_patterns(block: &str, out: &mut Vec<DistilledCandidate>) {
    if let Some(tool) = extract_missing_command(block) {
        push(out, format!("toolchain:missing_cmd:{}", slug_token(&tool)), 86, format!("Command `{tool}` is not installed in this sandbox PATH; use an available standard tool or check available binaries first."), true);
    }
    if let Some((code, msg, file_hint)) = extract_rustc_error(block) {
        let loc = file_hint.map(|f| format!(" in `{f}`")).unwrap_or_default();
        push(out, format!("toolchain:rustc:{code}"), 78, format!("Rust compile error `{code}`{loc} ({msg}); run `cargo check --tests` early after structural edits."), false);
    }
}

fn extract_quoted_after(text: &str, marker: &str) -> Option<String> {
    let idx = text.find(marker)?;
    let rest = text[idx + marker.len()..].trim_start();
    let quote = rest.chars().next()?;
    if !matches!(quote, '\'' | '"' | '`') {
        return None;
    }
    let after = &rest[quote.len_utf8()..];
    let val = after[..after.find(quote)?].trim();
    if val.is_empty() { None } else { Some(val.to_string()) }
}

fn extract_exec_cmd_prefix(block: &str) -> Option<String> {
    let after = block.strip_prefix("EXEC `")?;
    let cmd = after[..after.find('`')?].trim();
    let short: String = cmd.split_whitespace().take(4).collect::<Vec<_>>().join(" ").chars().take(48).collect();
    if short.is_empty() { None } else { Some(short) }
}

fn is_valid_tool_token(tool: &str) -> bool {
    !tool.is_empty()
        && tool.len() <= 32
        && !tool.chars().all(|c| c.is_ascii_digit())
        && tool.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn extract_missing_command(block: &str) -> Option<String> {
    const MARKER: &str = "command not found";
    for line in block.lines() {
        let lower = line.to_ascii_lowercase();
        let Some(pos) = lower.find(MARKER) else { continue };
        // zsh format: `zsh:1: command not found: foo`
        let suffix = line[pos + MARKER.len()..].trim_start_matches(|c: char| c == ':' || c.is_whitespace());
        if let Some(tok) = suffix.split_whitespace().next() {
            let clean = tok.trim_matches(|c: char| matches!(c, '\'' | '"' | '`'));
            if is_valid_tool_token(clean) {
                return Some(clean.to_string());
            }
        }
        // sh/bash format: `sh: foo: command not found`
        let prefix = line[..pos].trim_end_matches(|c: char| c == ':' || c.is_whitespace());
        let candidate = prefix
            .rsplit(':')
            .next()
            .unwrap_or(prefix)
            .trim()
            .trim_matches(|c: char| matches!(c, '\'' | '"' | '`'));
        let tool = candidate.split_whitespace().last().unwrap_or("");
        if is_valid_tool_token(tool) {
            return Some(tool.to_string());
        }
    }
    None
}

fn extract_rustc_error(block: &str) -> Option<(String, String, Option<String>)> {
    let mut lines = block.lines().peekable();
    while let Some(line) = lines.next() {
        let Some(after) = line.trim().strip_prefix("error[E") else { continue };
        let Some(close_bracket) = after.find("]:") else { continue };
        let digits = &after[..close_bracket];
        if digits.len() != 4 || !digits.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let code = format!("E{digits}");
        let msg: String = after[close_bracket + 2..].trim().chars().take(80).collect();
        let mut file_hint = None;
        for next_line in lines.by_ref().take(3) {
            if let Some(arrow) = next_line.trim().strip_prefix("-->") {
                let loc = arrow.trim().split(':').next().unwrap_or("").trim();
                if !loc.is_empty() {
                    file_hint = Some(basename(loc));
                }
                break;
            }
        }
        return Some((code, msg, file_hint));
    }
    None
}

fn extract_js_basename(block: &str) -> Option<String> {
    for tok in block.split_whitespace() {
        let clean = tok.trim_matches(|c: char| matches!(c, '\'' | '"' | '`' | '(' | ')' | ':' | ','));
        let path_part = clean.split(':').next().unwrap_or(clean);
        if path_part.ends_with(".js") || path_part.ends_with(".mjs") {
            return Some(basename(path_part));
        }
    }
    None
}

fn extract_pytest_failed_target(block: &str) -> Option<String> {
    for line in block.lines() {
        if let Some(rest) = line.trim().strip_prefix("FAILED ") {
            let target = rest.split_whitespace().next().unwrap_or("");
            if target.contains("::") {
                return Some(basename(target));
            }
        }
    }
    None
}

fn basename(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).trim().chars().take(64).collect()
}

fn slug_token(raw: &str) -> String {
    raw.to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect::<String>()
        .trim_matches('_')
        .chars()
        .take(40)
        .collect()
}
