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

echo "==> Checking codebase organization guardrails..."
# 1. Block newly added numbered load-order JS scripts (e.g. web/js/03d-*.js, web/js/07-*.js)
new_files="$(git diff --name-only --diff-filter=A "$base_ref"...HEAD; git ls-files --others --exclude-standard)"
while IFS= read -r nf; do
  [[ -z "$nf" ]] && continue
  if [[ "$nf" =~ ^web/js/[0-9] ]]; then
    echo "FAIL: new numbered JS script '$nf' is forbidden. Add a native ES module under web/js/<domain>.js instead."
    exit 1
  fi
  if [[ "$nf" == *.rs || "$nf" == *.js ]] && [[ -f "$nf" ]]; then
    lc="$(wc -l < "$nf" | tr -d ' ')"
    if [[ "$lc" -gt 800 ]]; then
      echo "FAIL: new file '$nf' has $lc lines (> 800 line cap). Split into focused submodules."
      exit 1
    fi
  fi
done <<< "$new_files"

# 2. Prevent existing >1000-line Rust/JS god-files from growing by >100 net lines
while IFS=$'\t' read -r add del path; do
  [[ -z "${path:-}" || "$add" == "-" || "$del" == "-" ]] && continue
  if [[ "$path" == *.rs || "$path" == *.js ]] && [[ -f "$path" ]]; then
    lc="$(wc -l < "$path" | tr -d ' ')"
    net=$((add - del))
    if [[ "$lc" -gt 1000 && "$net" -gt 100 ]]; then
      echo "FAIL: oversized file '$path' ($lc lines) grew by +$net net lines (> 100 cap). Extract a submodule first."
      exit 1
    fi
  fi
done < <(git diff --numstat "$base_ref"...HEAD -- . ':!Cargo.lock')

echo "==> Checking web JS syntax..."
while IFS= read -r -d '' js; do
  node --check "$js"
done < <(find web/js -name '*.js' -print0)

echo "==> Running Rust unit tests..."
cargo test --lib --manifest-path src-tauri/Cargo.toml -- --test-threads=1

echo "PASS: all contribution gates green ($added_count added lines on $branch)."
