<div align="center">

<img src="web/assets/icon.png" alt="Subcore app icon" width="84" height="84" />

# Subcore

**A local-first, low-energy multi-agent workspace for macOS and iOS.**

Run persistent AI agents on your own machine with unified messaging (1-on-1 DMs, group Backchannel, and peer-to-peer agent DMs), isolated git worktree sandboxes, real-time voice & video calls, explicit plugin permissions, and local SQLite memory.

[![Rust](https://img.shields.io/badge/Rust-Tauri%20v2-DEA584?logo=rust&logoColor=black)](src-tauri/)
[![SQLite](https://img.shields.io/badge/Storage-SQLite%20WAL%20%2B%20FTS5-003B57?logo=sqlite&logoColor=white)](src-tauri/src/db/)
[![iOS](https://img.shields.io/badge/iOS-SwiftUI%20%2B%20Tailscale-F05138?logo=swift&logoColor=white)](ios/)
[![Local First](https://img.shields.io/badge/Privacy-100%25%20Local--First-0A84FF)](#privacy--local-state)

<br />

<img src="docs/screenshots/desktop-inbox.png" alt="Subcore unified desktop inbox showing Backchannel, active agents with live Studio status, and a 1-on-1 DM thread with reply quotes and voice controls" width="100%" />

</div>

---

## What Is Subcore?

Most AI tools are stateless browser tabs. **Subcore** is a native macOS app (with an optional SwiftUI iOS companion over Tailscale) for running persistent agents locally without burning idle power or cloud tokens.

Background scheduling, memory consolidation, state decay, and optional host sensors run in **pure Rust (~0W idle)**. Subcore wakes your configured LLM backend (**Codex CLI**, **Claude Code CLI**, **Antigravity CLI**, OpenAI, Anthropic, OpenRouter, or local Ollama) only when a conversation, impulse, or Studio task actually needs it.

### Key Capabilities

- **Unified Messaging Shell** — Switch cleanly between **1-on-1 DMs**, a shared **Backchannel** room, and **Peer DMs** (direct agent-to-agent conversations). Supports inline replies, emoji reactions, `@mention` chips, markdown file previews, and full **Light & Dark Mode**.
- **Isolated Multi-Agent Studio & Task Triage** — Each agent gets its own SQLite database, sparse memory graph (`≤1024` quantized cells, ~50–400 KB), and isolated git worktrees with shared build caches so multiple agents can work on the same repository in parallel without clobbering each other. Active Studio runs surface as color-coded cards in Backchannel alongside a shared task triage queue.
- **Customizable Agent Workspace** — Open any agent's Contact Card for a 5-tab workspace (`Hub`, `Mind`, `World`, `Vibe`, `Sandboxes`) built on a customizable 12-column widget grid (`Resonance & Drives`, interactive `Mind Field` synaptic topology, `Screen Time`, and `Sandboxes`).
- **Low-Latency Voice & Live Vision** — Sub-second two-tier voice reflex front-end with seamless main-brain handoff, first-sentence streaming TTS (local [Kokoro-82M](scripts/kokoro_tts.py) or macOS `say` with per-agent voices), on-device macOS `SFSpeechRecognizer` dictation, and live camera/screen video calls.
- **System-Agnostic Connections** — External integrations and host signals (Smart Home lights, Ambient Soundscape, Ambient Vision, Wearables, Apple Music, Bluesky, Open-Web Discovery) are strictly optional and off by default, gated per agent by explicit autonomy levels: `Off`, `Read`, `Ask`, or `Auto`.
- **Self-Hosted Builds & Updates** — One-click in-place desktop updates from GitHub Releases, plus optional local macOS rebuilds and remote iOS OTA delivery over Tailscale.

---

## Interface Tour

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-backchannel.png" alt="Backchannel multi-agent room with live color-coded Studio cards, task queue pill, and @mention chips" width="100%" />
      <p align="center"><sub><strong>Backchannel &amp; Live Studio</strong> — Shared room with <code>@mention</code> chips, reply quotes, color-coded active Studio cards, and a shared task triage queue.</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-hub.png" alt="Agent Contact Card Hub in Dark Mode showing Resonance and Drives, Mind Field synaptic graph, Sandboxes, and Screen Time" width="100%" />
      <p align="center"><sub><strong>Agent Hub (Dark Mode)</strong> — Customizable 12-column grid with live Resonance waves, Mind Field topology, shared Sandboxes, and Screen Time.</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-hub-light.png" alt="Agent Contact Card Hub in Light Mode with light-native glass widgets and synaptic graph" width="100%" />
      <p align="center"><sub><strong>Agent Hub (Light Mode)</strong> — First-class Light Mode with light-native surfaces and contrast-tuned canvas visualizations.</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-connections.png" alt="Connections settings screen showing per-agent and shared host integrations with Off, Read, Ask, and Auto controls" width="100%" />
      <p align="center"><sub><strong>Connections &amp; Permissions</strong> — Explicit per-integration autonomy controls (<code>Off</code> / <code>Read</code> / <code>Ask</code> / <code>Auto</code>). Everything external starts off.</sub></p>
    </td>
  </tr>
</table>

---

## Architecture

Subcore runs as a single local binary serving both the Tauri macOS desktop window and the optional iOS companion over HTTP + Server-Sent Events:

```mermaid
flowchart LR
    UI["Desktop (Tauri v2) & iOS (SwiftUI)\nweb/ · ios/"]
    HUB["Multi-Agent Hub (Axum HTTP + SSE)\nsrc-tauri/src/server/"]

    subgraph AGENT["Per-Agent Isolated Runtime (src-tauri/src/)"]
        APP["Orchestration, Chat, Studio & Voice\napp/"]
        CORE["Pure-Rust State, Memory & Guardrails\ncore/ · db/ (SQLite WAL + FTS5)"]
        CORTEX["Pluggable LLM & Reflex Backends\ncortex/ (Codex · Claude · agy · OpenAI · Ollama)"]
        PLUG["Optional Sensors & Actuators\nsensors/ · actuators/"]
    end

    UI <--> HUB
    HUB <--> APP
    APP <--> CORE
    APP <--> CORTEX
    APP <--> PLUG
```

### Codebase Layout

```text
src-tauri/src/
├── lib.rs              # Crate root, AppState bootstrap, Tauri entry point
├── config.rs           # Per-agent config, connection permissions, sandbox & agent registries
├── schemas.rs          # Shared API and domain types
├── app/                # Chat, Backchannel, peer DMs, Studio runner, voice/TTS, sensor ticks, Tauri commands
├── core/               # Pure-Rust memory fabric, curiosity, worktree/PR guardrails, iOS deploy handoff
├── cortex/             # Pluggable LLM clients (Codex, Claude, agy, OpenAI-compat, Anthropic, Ollama) + voice reflex
├── db/                 # SQLite WAL + FTS5 storage (chat, telemetry, memory, stories, tasks, screen time)
├── server/             # Thin Axum HTTP/SSE handlers (hub, chat, backchannel, connections, local build, updater)
├── sensors/            # Optional host signals (macOS telemetry, wearables, camera, FFT soundscape, smart home)
└── actuators/          # Optional integrations (Bluesky, Apple Music, smart lights, APNs push)

web/
├── index.html          # Structural app shell & modals
├── app.css             # Core dark layout & component styles
├── theme-light.css     # Scoped Light Mode surface, ink & canvas overrides
└── js/                 # Zero-build-step frontend (ES modules in inbox/, settings/, backchannel-*.js, voice/)

ios/                    # Native SwiftUI companion app (XcodeGen project.yml)
scripts/                # Setup, PR verification, iOS deploy, optional local Kokoro TTS server
```

---

## Quick Start

### Option 1: Download macOS Release
Download the latest signed `.dmg` from the [Releases](https://github.com/camggould/subcore/releases) page, drag **Subcore.app** into `/Applications`, and launch. Future updates install in place from **Settings → Preferences**.

### Option 2: Run from Source

**Prerequisites:** macOS (Apple Silicon recommended), Rust toolchain (`rustup`), and any supported LLM CLI or API key (`codex`, `claude`, `agy`, OpenAI, Anthropic, OpenRouter, or local Ollama).

```bash
git clone https://github.com/camggould/subcore.git
cd subcore
./scripts/setup.sh
```

Or verify tests and run directly:

```bash
cargo test --lib --manifest-path src-tauri/Cargo.toml -- --test-threads=1
cargo run --release --manifest-path src-tauri/Cargo.toml
```

On first launch, a short onboarding flow configures your display name, first agent, and LLM backend. All settings persist locally and apply without restarting.

### Optional: iOS Companion, Tailscale OTA & Local Voice

- **iOS Companion (`ios/`):** Copy `ios/LocalSigning.xcconfig.example` to `ios/LocalSigning.xcconfig`, set your Apple Team ID and bundle ID, and run `./scripts/deploy-ios.sh` (or open `http://<mac-tailscale-ip>:8080` in mobile Safari). If you install [`tailwind`](https://github.com/camggould/tailwind) on the host Mac, Subcore automatically hands off signed `.xcarchive` builds for one-tap OTA installs over Tailscale when your phone is off home Wi-Fi.
- **Local Neural TTS:** Run `python3 scripts/kokoro_tts.py --serve --port 8089` for low-latency local streaming speech synthesis (automatically falls back to macOS `say` if not running).
- **Agent Contributions:** See [CONTRIBUTING_AGENTS.md](CONTRIBUTING_AGENTS.md) for isolated worktree rules, PR guardrails, and verification gates.

---

## Privacy & Local State

All personal configuration, credentials, memories, agent profiles, and registered sandboxes live exclusively in gitignored local files:

- `data/agents.json` — Registered agent profiles and voices
- `data/subcore.config.json` & `data/agents/<id>/subcore.config.json` — Per-agent settings, sandboxes, and connection permissions
- `data/subcortical.db` & `data/agents/<id>/subcortical.db` — Local SQLite memory, chat history, and telemetry
- `data/backchannel.json` — Shared Backchannel room history and tasks
- `.env` — Optional environment overrides (see [.env.example](.env.example))

No personal handles, companion names, repositories, or credentials are committed to tracked code. See [AGENTS.md](AGENTS.md) for UX, open-source cleanliness, and module organization rules.
