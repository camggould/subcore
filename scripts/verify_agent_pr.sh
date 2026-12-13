#!/usr/bin/env bash
set -euo pipefail

# Deterministic verification gate for agent-authored Draft PRs in Subcore.
# Reusable on any machine/fork — zero personal hardcoding.

ROOT="$(git rev-parse --show-toplevel)"
cd "$ROOT"

branch="$(git symbolic-ref --short HEAD 2>/dev/null || echo "")"
if [[ "$branch" == "main" || "$branch" == "master" || -z "$branch" ]]; then
  echo "FAIL: must be on an agent/<name>/<topic> branch (currently '${branch:-detached}')."
  exit 1
fi
if [[ "$branch" != agent/* ]]; then
  echo "FAIL: branch '$branch' must start with 'agent/'."
  exit 1
fi

base_ref="origin/main"
if ! git rev-parse --verify "$base_ref" >/dev/null 2>&1; then
  base_ref="main"
fi

changed_files="$(git diff --name-only "$base_ref"...HEAD; git diff --name-only; git diff --cached --name-only)"
while IFS= read -r file; do
  [[ -z "$file" ]] && continue
  case "$file" in
    .github/workflows/*|data/*|.env|.env.*|*.p12|*.p8|*.pem|*Entitlements.plist)
      echo "FAIL: protected path modified: $file"
      exit 1
      ;;
  esac
done <<< "$changed_files"

# Hygiene check: block hardcoded local home paths or obvious secret keys in added lines
added_lines="$(git diff -U0 "$base_ref"...HEAD -- . ':!*.lock' ':!scripts/verify_agent_pr.sh' ':!src-tauri/src/core/contribution_guard.rs' ':!CONTRIBUTING_AGENTS.md' | grep -E '^\+[^+]' || true)"
if echo "$added_lines" | grep -qE '(/Users/[A-Za-z0-9._-]+/|/home/[A-Za-z0-9._-]+/)'; then
  echo "FAIL: hardcoded local user home path found in diff."
  exit 1
fi
if echo "$added_lines" | grep -qE '(BEGIN (RSA |EC |OPENSSH )?PRIVATE KEY|ghp_[A-Za-z0-9]{20,}|sk-[A-Za-z0-9]{20,})'; then
  echo "FAIL: possible secret/private key material found in diff."
  exit 1
fi

# Diff discipline check: keep autonomous Draft PRs focused (<= 1200 added lines)
added_count="$(git diff --numstat "$base_ref"...HEAD -- . ':!Cargo.lock' | awk '{sum += $1} END {print sum+0}')"
if [[ "$added_count" -gt 1200 ]]; then
  echo "FAIL: diff adds $added_count lines (> 1200 line cap for autonomous Draft PRs). Split into smaller focused PRs."
  exit 1
fi

echo "==> Checking web JS syntax..."
for js in web/js/*.js; do
  node --check "$js"
done

echo "==> Running Rust unit tests..."
cargo test --lib --manifest-path src-tauri/Cargo.toml -- --test-threads=1

echo "PASS: all contribution gates green ($added_count added lines on $branch)."
