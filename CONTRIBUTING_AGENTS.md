# Contributing to Subcore (Agent Guide)

Agents contributing to Subcore follow the same bar as human maintainers, plus strict mechanical guardrails so every change is safe, verifiable, and cleanly reusable by anyone running Subcore.

## Core Principles (Read `AGENTS.md` First)
1. **High signal-to-noise ratio above all else.** Subtract before adding. Every UI element, log line, and abstraction must earn its keep.
2. **Open-source cleanliness is non-negotiable.** Zero personal handles, companion names, personal repos, local `/Users/...` paths, or private API keys anywhere in tracked files (`src-tauri/`, `web/`, `ios/`, `scripts/`).
3. **System-agnostic core.** Never hardcode third-party services or hardware into core loops or UI shells. Optional external integrations belong behind toggleable connections with explicit autonomy modes.
4. **Small, focused, falsifiable PRs.** One clear bug fix, simplification, or feature per Draft PR. Avoid sprawling drive-by refactors.

## Mandatory Workflow (Draft PRs Only)
1. **Check open Draft PRs first** — keep at most **2 open Draft PRs per agent** at a time:
   ```bash
   gh pr list --state open --search "head:agent/<your-slug>/"
   ```
2. **Branch off latest `origin/main`** inside your isolated contribution worktree:
   ```bash
   git fetch origin
   git checkout -B agent/<your-slug>/<short-topic> origin/main
   ```
3. **Implement cleanly & add unit tests** for every behavior change or bug fix.
4. **Run the verification gate** (also enforced automatically on `git push`):
   ```bash
   ./scripts/verify_agent_pr.sh
   ```
5. **Open a Draft PR** (never push to `main`, never merge, never overwrite `/Applications/Subcore.app`):
   ```bash
   git push -u origin HEAD
   gh pr create --draft --title "<concise title>" --body "$(cat <<'EOF'
   ## Problem
   <1–2 sentences on what is broken or noisy>

   ## Change
   - <bullet list of exact files/changes>

   ## Verification
   - `./scripts/verify_agent_pr.sh` passed (`cargo test --lib`, `node --check`, hygiene gate)

   ## Open-Source Check
   - Zero personal data, local paths, or hardcoded third-party integrations.
   EOF
   )"
   ```

## Deploying Merged Changes (Mac & iPhone)
- Never overwrite `/Applications/Subcore.app` or run `devicectl` directly from the shell.
- After a human merges your PR into `origin/main` (if enabled in **Preferences → Local Dev Build**):
  - Emit `<rebuild_app reason="..." />` to safely fast-forward pull `origin/main`, run tests, rebuild/re-sign `Subcore.app`, and relaunch with automatic session recovery. If your PR also modified `ios/` and iOS auto-deploy is enabled, Subcore automatically deploys the updated iOS app right after restart.
  - Emit `<deploy_ios reason="..." />` to build and deploy merged `main` iOS changes on its own (without restarting Mac).
- **Remote iOS OTA via optional `tailwind` CLI (network-agnostic):**
  - If the host machine has the optional `tailwind` CLI installed and configured for the user's private Tailscale network, `<deploy_ios />` automatically archives `Subcore.xcarchive` and runs `tailwind push` — installing silently via `devicectl` when the phone is on local Wi-Fi, and publishing a Tailscale HTTPS OTA release when away from home.
  - If the user explicitly asks you to push a specific iOS build artifact (`.ipa` or `.xcarchive`, e.g. from a branch or specific commit) directly, check `command -v tailwind` first; when available, run:
    ```bash
    tailwind push <artifact.ipa-or-.xcarchive> -app subcore -commit <short-sha> -branch <branch> -notes "<short summary>" -json
    ```
  - Always share the exact `page_url` returned in the JSON output with the user so they can tap **Install** on their iPhone. Never hardcode or commit a user's Tailscale hostname, device UDID, or Apple Team ID.

## Hard Off-Limits (Blocked by Git Hooks)
- Committing or pushing directly to `main` / `master`, or force-pushing any branch.
- Merging PRs (`gh pr merge`) or publishing releases (`gh release`).
- Modifying `.github/workflows/`, `Entitlements.plist`, `.env*`, `data/`, or signing certificates.
- Overwriting `/Applications/Subcore.app` or restarting the host daemon.
