<div align="center">

# 🧠 Subcore — Subcortical Companion

**A local-first, vibe-aware personal companion built natively for macOS with Rust, Tauri v2, and the Antigravity CLI (`agy`).**

[![Rust](https://img.shields.io/badge/Rust-2021-DEA584?logo=rust&logoColor=black)](https://www.rust-lang.org/)
[![Tauri v2](https://img.shields.io/badge/Tauri-v2%20macOS-24C8D8?logo=tauri&logoColor=white)](https://v2.tauri.app/)
[![Axum](https://img.shields.io/badge/Axum-Companion%20HTTP-000000?logo=rust&logoColor=white)](https://github.com/tokio-rs/axum)
[![SQLite](https://img.shields.io/badge/SQLite-WAL%20Episodic%20Buffer-003B57?logo=sqlite&logoColor=white)](https://www.sqlite.org/)
[![Local First](https://img.shields.io/badge/privacy-100%25%20local--first-3b76ff)](#privacy--security)

*COROS biometrics via `agy` MCP • Privacy-safe macOS rhythm sensing • 24h online circadian learner • 5-Vibe tone modulation • Proactive check-ins & dream consolidation • Dual-mode Desktop + iPhone/Tailscale web UI*

<br />

<img src="docs/screenshots/desktop-hero.png" alt="Subcore desktop app in Locked In vibe with live COROS biometrics, focus streak, and vibe-modulated chat" width="100%" />

<sub><em>Demo data shown — live <b>Locked In</b> vibe modulated by COROS biometrics, 42m macOS coding flow, self-updating <code>scratchpad.md</code> memory, and natural check-in scheduling.</em></sub>

</div>

---

## 🖼️ Product Tour

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-dreams.png" alt="Worn Thin vibe with HRV dip check-in and slide-over dreams.md consolidation drawer" width="100%" />
      <p align="center"><b>Vibe-Shifted Empathy & Dream Consolidation</b><br /><sub>When HRV drops below your 7-day baseline, Subcore shifts to <b>Worn Thin</b>, keeps replies warm and brief, and opens counterfactual takeaways from <code>dreams.md</code> inline.</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-checkins.png" alt="Scheduled Check-ins modal with anomaly triggers and daily check-in rules" width="100%" />
      <p align="center"><b>Proactive Triggers & Daily Check-ins</b><br /><sub>Toggle biometric and rhythm-shift wakes (HRV dips, new workouts, deep focus strain, routine shifts) or schedule daily check-ins in Settings or directly in chat.</sub></p>
    </td>
  </tr>
</table>

---

## ✨ What Is Subcore?

**Subcore** is a lightweight, local-first macOS desktop companion (with a matching mobile web interface served over HTTP for iPhone/Tailscale) that turns your live physiological and desktop rhythms into an adaptive **Subcortical StateVector** (`familiarity`, `energy`, `surprise`, `friction`, `plasticity_locked`) and a 5-state **Vibe Mix**.

Instead of behaving like a stateless chatbot or reciting biometric spreadsheets, Subcore continuously learns your 24-hour personal baseline and shifts its tone, brevity, reasoning effort, and proactive check-ins to match how you're actually doing:

- **⌚ COROS Biometrics (`sensors/coros_agy.rs`)** — Polls COROS MCP tools via `agy` (`querySleepHrv` 7-day baseline, `queryRecoveryStatus`, `queryTrainingLoadAssessment`, `querySleepOverview`, `queryRestingHeartRate`, `queryStressLevel`, and 14-day `queryDailyHealthData` workouts) every 15 minutes or on demand.
- **💻 Privacy-Safe macOS Telemetry (`sensors/mac_telemetry.rs`)** — Samples HID idle time (`ioreg -c IOHIDSystem`) and frontmost app category via `osascript`, immediately mapping the process name to one of 6 coarse categories (`coding`, `comms`, `reading`, `media`, `idle`, `other`) and discarding the raw name. Never logs window titles or keystrokes.
- **💡 Local WiZ Smart Bulbs (`sensors/wiz_udp.rs`)** — Optionally reads (`getPilot`) and sets (`setPilot`) local WiZ bulb brightness (`10..255`) and color temperature (`2200..6500K`) directly over LAN UDP port `38899`, silently degrading when bulbs are unreachable.
- **⚡ Online 24-Hour Circadian Learner (`core/predictive.rs`)** — Maintains a persisted 12-dimensional hourly profile (`0..23`) in SQLite, tracks continuous focus streaks and 10-minute context-switching fragmentation, computes EMA-smoothed circadian + physiological surprise, and protects baselines with a **Plasticity Gate** (`core/plasticity.rs`).
- **🧠 Stage 1 Thalamus & Phone-First Ingest (`core/thalamus.rs`, `POST /api/ingest/ios`)** — Fuses irregular multi-rate sensors (COROS, macOS, Apple Shortcuts commute/geofence/Focus/Health, and pure-math local solar elevation) via continuous-time Kalman filters, forwarding only the top-3 prediction errors (`SalienceDelta`) to the cortex and auto-locking plasticity on travel.
- **⚙️ Motor Cortex Actuators (`actuators/`)** — Trust-tiered real-world actions (**Tier 0** silent WiZ arrival/bedtime lighting reflexes, **Tier 1** iCloud-synced macOS→iPhone Focus/DND + `ntfy` iPhone push notifications, **Tier 2** staged proposals requiring 1-tap approval), all recorded in an immutable SQLite audit log. See [`ROADMAP.md`](ROADMAP.md) for the full 6-stage brain architecture and [`docs/IPHONE_SHORTCUTS.md`](docs/IPHONE_SHORTCUTS.md) for iPhone setup.
- **🎭 5-Vibe Modulation & `agy` Cortex (`cortex/modulation.rs`, `cortex/agy.rs`)** — Computes a real-time percentage mix across five human vibes (**Worn Thin**, **Locked In**, **Scattered**, **Off-Beat**, **Clear**) with bespoke artwork and steers `agy` (`--output-format stream-json`) with live thinking/tool progress streaming, durable self-updating `./data/scratchpad.md` memory, and chat-created recurring check-ins.
- **🔔 Proactive Check-ins & Dream Consolidation (`lib.rs`, `cortex/sleep_cycle.rs`)** — Sends calm, anti-parrot (`SILENT`-capable) check-ins on detected anomalies (`hrv_deviation`, `workout_completed`, `focus_strain`, `routine_shift`) and scheduled daily times, plus on-demand `/dream` consolidation that turns unprocessed anomalies into counterfactual notes in `./data/dreams.md`.
- **🖥️ Native Desktop + 📱 Mobile Web Bridge (`server.rs`, `web/index.html`)** — Runs natively as a dark-mode Tauri v2 macOS app while simultaneously hosting an Axum HTTP server (`:8080`) serving the exact same UI and `/api/*` endpoints for iPhone Safari over Tailscale.

---

## 🗺️ Architecture

```mermaid
flowchart LR
    subgraph SENSORS["Sensory Layer (Fault-Tolerant)"]
        COROS["COROS Biometrics\n(agy + coros MCP)"]
        MAC["macOS Activity\n(ioreg + coarse app)"]
        WIZ["WiZ Bulbs\n(LAN UDP 38899)"]
    end

    subgraph CORE["Subcortical Core (Rust)"]
        LEARNER["24h Circadian Learner\n(12-D hourly mean + EMA surprise)"]
        GATE["Plasticity Gate\n(Sidebar toggle / travel & illness /note)"]
        VIBE["5-Vibe Modulation Policy\n(Worn Thin · Locked In · Scattered · Off-Beat · Clear)"]
    end

    DB[("SQLite WAL Buffer\n./data/subcortical.db")]
    FILES[("Markdown Memory\nscratchpad.md & dreams.md")]

    subgraph CORTEX["Cortex & UI"]
        AGY["Antigravity CLI (agy)\nstream-json + coros MCP"]
        TAURI["Tauri v2 Desktop App\n(IPC + live agent-progress)"]
        AXUM["Axum HTTP Server (:8080)\n(/api/* + web/ -> Tailscale iPhone)"]
    end

    COROS --> LEARNER
    MAC --> LEARNER
    WIZ --> LEARNER
    GATE -. freezes updates .-> LEARNER
    LEARNER --> VIBE
    LEARNER --> DB
    VIBE --> AGY
    DB <--> AGY
    FILES <--> AGY
    AGY --> TAURI
    AGY --> AXUM
```

---

## 🎭 The 5 Vibes

Subcore distills live biometrics (HRV delta vs. 7-day mean, sleep, recovery, stress) and desktop behavior (focus streak, 10-minute app switches, hourly surprise) into a dominant vibe that adjusts `agy`'s tone, length, and `--effort`:

| Emblem | Vibe | Triggered By | Effort | Companion Posture |
| :---: | :--- | :--- | :---: | :--- |
| <img src="web/assets/vibes/worn-thin.jpg" width="44" alt="Worn Thin" /> | **Worn Thin** | HRV drop, short sleep, or low recovery | `low` | Genuinely caring, concise (1–3 sentences), low cognitive load |
| <img src="web/assets/vibes/locked-in.jpg" width="44" alt="Locked In" /> | **Locked In** | Sustained `coding` / `reading` focus with low switching | `medium` | Sharp, direct, energetic, zero fluff |
| <img src="web/assets/vibes/scattered.jpg" width="44" alt="Scattered" /> | **Scattered** | Frequent app switching (10m window) or elevated stress | `low` | Calm, grounding, anchors to one clear next step (1–2 sentences) |
| <img src="web/assets/vibes/off-beat.jpg" width="44" alt="Off-Beat" /> | **Off-Beat** | Current pattern diverges from your learned hourly rhythm | `medium` | Playfully observant and curious about what shifted |
| <img src="web/assets/vibes/clear.jpg" width="44" alt="Clear" /> | **Clear** | Steady biometrics and balanced rhythm | `low` | Warm, upbeat, easygoing close friend |

---

## 🚀 Quick Start

### Prerequisites

- **macOS** (for native Tauri window + `ioreg`/`osascript` telemetry)
- **Rust toolchain** (`rustup` / `cargo`)
- **[Antigravity CLI (`agy`)](https://antigravity.google)** on your `PATH` (or at `~/.local/bin/agy`, `/opt/homebrew/bin/agy`, or `/usr/local/bin/agy`) — with the `coros` MCP server configured if you want live COROS biometrics

### Run Locally (Mock Mode or Live)

```bash
# 1. Clone the repository
git clone https://github.com/camggould/subcore.git
cd subcore

# 2. Copy the environment template (starts with MOCK_HARDWARE=true for zero-hardware testing)
cp .env.example .env

# 3. Run unit tests
cargo test

# 4. Launch the native macOS desktop app + companion HTTP server (run from repo root)
cargo run
```

> **Note:** Always run `cargo run` from the repository root so `./web` (served by the Axum companion server) and `./data` (SQLite, `scratchpad.md`, `dreams.md`) resolve cleanly.

To switch to **live sensors**, set `MOCK_HARDWARE=false` in `.env`, ensure `agy` has access to your `coros` MCP server, and optionally add your local `WIZ_BULB_IPS`.

### Access from iPhone over Tailscale

While Subcore is running on your Mac, it serves the responsive companion web app on port `8080` (`API_PORT`):

```bash
tailscale serve --bg 8080
```

Open `https://<your-mac>.<tailnet>.ts.net` in iPhone Safari (and optionally **Share → Add to Home Screen**). The frontend automatically detects whether it is running inside Tauri (using native IPC) or in a browser (using `/api/*`).

### Building a macOS Bundle (Optional)

If you have the Tauri v2 CLI installed (`cargo install tauri-cli`), you can package a standalone macOS `.app`/`.dmg`:

```bash
cargo tauri build
```

---

## 💬 Using the App

### In-Chat Slash Commands

| Command | Action |
| :--- | :--- |
| `/note <text>` | Logs an episodic note to SQLite. Keywords like `travel`, `flight`, `trip`, `sick`, `ill`, `fever`, or `jetlag` automatically freeze adaptive weights to protect your learned baselines. |
| `/dream` | Runs a Sleep & Dream consolidation cycle on unprocessed episodic events and appends counterfactual takeaways to `./data/dreams.md`. |
| `/sync` | Triggers an immediate COROS MCP sync via `agy` (same as clicking the top Status Island). |
| `/scratchpad` | Opens `./data/scratchpad.md` in the built-in slide-over Markdown drawer. |

### UI Highlights

- **Status Island (top center):** Displays your current vibe and live heart rate; click anytime to sync COROS, and watch live streaming status (`Thinking…`, `Using coros:…`, `Synced`).
- **Collapsible Sidebar (`⌘B`):** Shows the current vibe emblem card, 5-vibe percentage bars, collapsible live **Signals** (HR, HRV with 7-day delta, Recovery, Stress, Sleep, Focus streak, latest workout, recent anomalies), **Adaptive learning** plasticity switch, and **Check-in settings**.
- **Check-in Settings Modal:** Toggle built-in anomaly triggers (`HRV Dip Check-in`, `Workout Completed`, `Deep Focus Strain`, `Routine Shift Wake`) and add, edit, or delete recurring daily `HH:MM` check-ins (you can also ask Subcore in chat to schedule one for you).
- **Slide-Over File Viewer:** Any referenced workspace file (e.g., `./data/scratchpad.md`, `./data/dreams.md`) renders as a clickable chip that opens inline with Markdown rendering and an **Open** button for native macOS viewing.
- **Voice Playback:** Toggle the **Voice** chip in the prompt bar to read replies and proactive check-ins aloud via the Web Speech API.

---

## 🔌 Interfaces

### Companion HTTP API (`src-tauri/src/server.rs`)

| Method & Path | Description |
| :--- | :--- |
| `GET /` | Serves the responsive dark-mode UI (`web/`) |
| `GET /api/snapshot` | Returns `LiveSnapshot` (current `StateVector`, `ModulationPolicy`, latest telemetry tick, recent events, chat history, COROS status) |
| `POST /api/message` | Sends a chat message (`{"text": "..."}`) and returns the modulated reply, state, and policy |
| `POST /api/sync` | Runs an immediate COROS + Mac + WiZ sensor tick and returns the updated snapshot |
| `POST /api/plasticity` | Toggles the Plasticity Gate (`{"locked": true\|false}`) |
| `POST /api/dream` | Runs the sleep & dream consolidation cycle and returns `SleepCycleSummary` |
| `POST /api/note` | Logs an episodic user note (`{"note": "..."}`) and auto-freezes on travel/illness keywords |
| `GET /api/file?path=...` | Reads a workspace-scoped file (up to 512 KB) for the inline file drawer |
| `GET /api/checkins` | Lists all anomaly & daily scheduled check-ins |
| `POST /api/checkins` | Creates or updates a `ScheduledCheckin` |
| `DELETE /api/checkins/{id}` | Deletes a scheduled check-in by ID |
| `POST /api/ingest/ios` | Ingests iPhone Apple Shortcuts telemetry (commute, geofence, Focus, charging, Health) into the Thalamus and runs Stage 1 reflexes |
| `GET /api/actuators` | Lists recent Motor Cortex actuator executions & staged proposals |
| `POST /api/actuators/focus` | Triggers macOS→iPhone iCloud-synced Focus / DND (`{"enabled": true\|false}`) |
| `POST /api/actuators/push` | Sends an iPhone push notification via `ntfy` |
| `POST /api/actuators/wiz` | Sets local WiZ lighting scene (`{"brightness": 10..255, "colortemp": 2200..6500}`) |

### Tauri IPC Commands (`src-tauri/src/lib.rs`)

`get_health`, `get_snapshot`, `send_message` (emits `agent-progress` streaming events), `sync_coros_now`, `toggle_plasticity`, `set_ambient_scene`, `trigger_sleep_cycle`, `log_note`, `read_workspace_file`, `open_workspace_file`, `list_checkins`, `upsert_checkin`, `delete_checkin`, `ingest_ios_signal`, `trigger_focus_mode`, `send_test_push`, and `list_actuator_actions`.

---

## ⚙️ Configuration (`.env`)

All runtime settings are loaded via `dotenvy` in [`src-tauri/src/config.rs`](src-tauri/src/config.rs) and documented in [`.env.example`](.env.example):

| Variable | Default | Purpose |
| :--- | :--- | :--- |
| `MOCK_HARDWARE` | `false` (`true` in `.env.example`) | Simulate COROS biometrics, WiZ bulbs, and macOS telemetry |
| `DB_PATH` | `./data/subcortical.db` | Local SQLite WAL database (telemetry, state, events, chat, KV, check-ins) |
| `DREAMS_PATH` | `./data/dreams.md` | Counterfactual consolidation dream journal |
| `SCRATCHPAD_PATH` | `./data/scratchpad.md` | Durable personal memory auto-appended from conversations |
| `API_PORT` | `8080` | Port for the embedded Axum companion HTTP server |
| `TICK_INTERVAL_SEC` | `30` | Sensor & circadian learner tick interval in seconds |
| `COROS_POLL_INTERVAL_MIN` | `15` | COROS MCP sync cadence in minutes |
| `EMA_ALPHA` | `0.15` | Smoothing factor (`0.01..1.0`) for EMA surprise |
| `WIZ_BULB_IPS` | *(empty)* | Comma-separated LAN IPs of WiZ bulbs (UDP `38899`) |
| `HOME_ARRIVAL_WIZ_BRIGHTNESS` / `_TEMP` | `120` / `2700` | Warm WiZ arrival scene triggered by Stage 1 home-arrival reflex |
| `LATITUDE` / `LONGITUDE` | *(empty)* | Optional coarse city coordinates for pure-math local solar elevation |
| `IOS_INGEST_TOKEN` | *(empty)* | Optional Bearer / `X-Subcore-Token` secret for `POST /api/ingest/ios` |
| `NTFY_TOPIC_URL` / `NTFY_TOKEN` | *(empty)* | `ntfy` topic URL & optional token for real-time iPhone push alerts |
| `FOCUS_SHORTCUT_ON` / `_OFF` | `Subcore Evening DND` / `Subcore Focus Off` | macOS Shortcut names synced to iPhone via iCloud Focus |
| `AGY_BIN` | `agy` | Path or binary name of the Antigravity CLI |
| `AGY_MODEL` | *(empty — CLI default)* | Optional `--model` override passed to `agy` |
| `AGY_EFFORT` | `low` | Fallback `--effort` level when not overridden by the active vibe |
| `AGY_TIMEOUT_SEC` | `60` | Per-call timeout (`>= 5` seconds) for `agy` invocations |

---

## 🗂️ Repository Layout

```text
subcore/
├── Cargo.toml                          # Rust workspace root
├── Cargo.lock                          # Locked Rust dependencies
├── .env.example                        # Environment template (no secrets)
├── ROADMAP.md                          # 6-stage low-power brain & phone-first roadmap
├── SPEC.md                             # Original design specification
├── docs/
│   ├── IPHONE_SHORTCUTS.md             # Apple Shortcuts, iCloud Focus & ntfy push setup guide
│   └── screenshots/                    # README product showcase screenshots (demo data)
├── src-tauri/
│   ├── Cargo.toml                      # Tauri v2, Tokio, Axum, Reqwest, Rusqlite dependencies
│   ├── tauri.conf.json                 # Native macOS window & bundle configuration
│   ├── Info.plist                      # macOS camera/microphone usage descriptions
│   ├── icons/                          # App icons (PNG & ICNS)
│   ├── tests/
│   │   └── stage1_integration.rs       # End-to-end Thalamus, iOS ingest, HTTP & Motor Cortex tests
│   └── src/
│       ├── main.rs                     # Desktop entrypoint
│       ├── lib.rs                      # AppState, background sensor/check-in loop, Tauri IPC
│       ├── config.rs                   # .env configuration loader
│       ├── schemas.rs                  # Shared structs (TelemetryTick, StateVector, ThalamusSnapshot, etc.)
│       ├── db.rs                       # WAL SQLite episodic buffer, iOS signals, actuator logs & check-ins
│       ├── server.rs                   # Embedded Axum HTTP companion server + static web hosting
│       ├── actuators/
│       │   ├── mod.rs                  # Motor Cortex Trust-Tier dispatcher & arrival/bedtime reflexes
│       │   ├── focus_shortcut.rs       # macOS→iPhone iCloud Focus/DND Shortcut runner
│       │   └── push_ntfy.rs            # Real-time iPhone push delivery via ntfy
│       ├── core/
│       │   ├── predictive.rs           # 24h circadian learner, focus/switch tracker, anomaly detector
│       │   ├── thalamus.rs             # Continuous-time Kalman sensor fusion, solar phase & top-K salience
│       │   └── plasticity.rs           # Atomic Plasticity Gate for freezing baseline updates
│       ├── cortex/
│       │   ├── agy.rs                  # Antigravity CLI runner & stream-json progress parser
│       │   ├── modulation.rs           # 5-Vibe scorer & modulated prompt builder
│       │   └── sleep_cycle.rs          # Counterfactual consolidation writer (dreams.md)
│       └── sensors/
│           ├── coros_agy.rs            # COROS multi-day biometric & workout poller via agy MCP
│           ├── mac_telemetry.rs        # Privacy-safe ioreg idle + coarse app category sampler
│           └── wiz_udp.rs              # Direct LAN UDP 38899 WiZ smart bulb reader & scene setter
└── web/
    ├── index.html                      # Dual-mode Tauri IPC / HTTP companion frontend
    ├── dh.css                          # Component styling (status island, prompt box, toggles)
    └── assets/
        ├── icon.png                    # App favicon / Apple touch icon
        └── vibes/                      # Bespoke artwork for Clear, Locked In, Off-Beat, Scattered, Worn Thin
```

---

## 🔒 Privacy & Security

- **Local-first storage:** Telemetry, learned circadian hourly profiles, chat history, episodic anomalies, `scratchpad.md`, and `dreams.md` stay on your Mac under `./data/`.
- **Zero keylogging or window titles:** `sensors/mac_telemetry.rs` queries only the frontmost application process name, maps it immediately into 6 coarse categories, and discards the raw process name before persisting.
- **Workspace-scoped file viewer:** Both the Tauri IPC and `/api/file` endpoints canonicalize paths and reject access outside the Subcore workspace or files over 512 KB.
- **Open-source safe:** `.gitignore` excludes `.env`, `data/`, `logs/`, `*.db*`, `target/`, and `src-tauri/gen/` so personal credentials and runtime state are never committed.
