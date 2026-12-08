# Subcortical Agent — Unified macOS Specification

## 1. Overview
A local-first, continual-learning personal companion running natively on an Apple Silicon (M5) MacBook Pro. It combines:
1. **Sensory Layer:** Polls COROS Pace 3 biometrics via COROS MCP (OAuth 2.0), reads/controls local WiZ smart lights over UDP 38899, and samples privacy-safe macOS desktop activity (idle time + coarse app category).
2. **Subcortical Predictive Core:** A lightweight software-simulated GRU (PyTorch) that predicts the next telemetry vector, computes an EMA-smoothed **Surprise Score**, and gates plasticity during travel/OOD periods.
3. **Episodic Buffer:** Single local SQLite database (`aiosqlite`) storing telemetry, OAuth tokens, and high-surprise anomalies.
4. **Proactive Cortex:** Telegram bot for proactive check-ins (e.g., completed workouts, HRV drops) and user intent commands (`/note`, `/freeze`, `/status`).
5. **Nightly Sleep & Dream Cycle (3:00 AM):** Uses Apple `mlx-lm` to replay daily anomalies, generate counterfactual scenarios in `data/dreams.md`, and run a lightweight LoRA/QLoRA update on a local 3B companion model with experience replay and weight decay.
6. **iPhone "FaceTime" Edge:** A FastAPI + WebSocket/WebRTC PWA served over Tailscale HTTPS, streaming iPhone audio + 1–2 FPS video frames into a local MLX VLM/voice pipeline enriched with the live `StateVector`.

---

## 2. Repository Structure

```text
subcortical-agent/
├── SPEC.md
├── .env.example
├── pyproject.toml
├── config.py                     # pydantic-settings loader
├── schemas.py                    # Pydantic v2 models
├── db.py                         # Async SQLite Episodic Buffer & token store
├── main.py                       # Unified asyncio runner (sensors + core + bot + FastAPI)
├── sensors/
│   ├── coros_mcp_poller.py       # COROS MCP OAuth2 poller (HRV, sleep, workouts)
│   ├── wiz_local.py              # pywizlight UDP 38899 reader & actuator
│   └── mac_telemetry.py          # macOS idle time (ioreg) + active app category (osascript)
├── core/
│   ├── predictive_model.py       # PyTorch GRU predictor + EMA surprise gate
│   └── plasticity_gate.py        # Travel/OOD weight-freeze controller
├── cortex/
│   ├── notifier_bot.py           # Async Telegram bot (proactive alerts + commands)
│   ├── sleep_cycle.py            # 3:00 AM dreams.md generator + mlx-lm LoRA updater
│   └── facetime_server.py        # FastAPI routes + WebSocket/WebRTC PWA for iPhone
├── web/
│   └── index.html                # Minimal mobile-first Safari PWA (camera + mic -> WS)
├── scripts/
│   ├── coros_auth.py             # One-time CLI OAuth2 flow to seed COROS tokens
│   └── install_launchd.sh        # Generates & loads ~/Library/LaunchAgents plist
└── tests/
    ├── test_db.py
    ├── test_sensors.py
    ├── test_predictive_core.py
    ├── test_sleep_cycle.py
    └── test_api.py
```

---

## 3. Data Contracts (`schemas.py`)

* **`TelemetryTick`**: `timestamp` (UTC ISO-8601), `source` (`"coros" | "wiz" | "mac" | "composite"`), `hr_bpm`, `hrv_ms`, `stress_score`, `sleep_score`, `last_workout_id`, `last_workout_summary`, `wiz_power_on`, `wiz_brightness`, `wiz_color_temp`, `mac_idle_sec`, `mac_app_category` (`"coding" | "comms" | "reading" | "media" | "idle" | "other"`).
* **`StateVector`**: `timestamp`, `familiarity` (0–1), `energy` (0–1), `surprise` (0–1, EMA-smoothed), `friction` (0–1), `plasticity_locked` (`bool`).
* **`EpisodicEvent`**: `id`, `timestamp`, `event_type` (`"workout_completed" | "hrv_deviation" | "high_surprise" | "user_note"`), `payload_json`, `processed_in_sleep` (`bool`).

---

## 4. SQLite Schema (`db.py`)

* `telemetry_ticks(id INTEGER PRIMARY KEY, timestamp TEXT, payload_json TEXT)`
* `episodic_events(id INTEGER PRIMARY KEY, timestamp TEXT, event_type TEXT, payload_json TEXT, processed_in_sleep INTEGER DEFAULT 0)`
* `state_snapshots(id INTEGER PRIMARY KEY, timestamp TEXT, payload_json TEXT)`
* `oauth_tokens(provider TEXT PRIMARY KEY, access_token TEXT, refresh_token TEXT, expires_at TEXT, updated_at TEXT)`

---

## 5. Module Requirements

### A. Sensors (`sensors/`)

* **`coros_mcp_poller.py`**: Connects to `https://mcp.coros.com/mcp` using OAuth 2.0 (persisting rotated refresh tokens in `oauth_tokens`). Polls every `COROS_POLL_INTERVAL_MIN` minutes. Emits `workout_completed` when `last_workout_id` changes and `hrv_deviation` when HRV drops >15% below its 7-day rolling mean. In `MOCK_HARDWARE=true`, emits realistic synthetic ticks.
* **`wiz_local.py`**: Uses `pywizlight` over local UDP port `38899`. Reads bulb state and supports `set_ambient_scene(brightness, colortemp)`. Must catch timeouts/network errors silently when the MacBook is away from home Wi-Fi.
* **`mac_telemetry.py`**: Reads macOS HID idle time (`ioreg -c IOHIDSystem`) and frontmost app bundle name (`osascript`), mapping apps into coarse categories (`coding`, `comms`, `reading`, `media`, `idle`, `other`). Never logs raw window titles or keystrokes.

### B. Subcortical Core (`core/`)

* **`predictive_model.py`**: Lightweight PyTorch GRU (~2–4k params) taking a normalized 12-dim feature vector (cyclical time-of-day, biometrics, WiZ state, Mac idle/category). Predicts `x_{t+1}` and computes MSE surprise smoothed via EMA (`alpha=0.15`). Persists weights to `data/subcortical_gru.pt`. Supports `nightly_replay_step()` mixing 70% today's ticks + 30% sampled historical ticks with weight decay (`1e-4`).
* **`plasticity_gate.py`**: Freezes weight updates if manually locked (`/freeze`), if a recent `user_note` contains travel/sick keywords, or if timezone offset changes.

### C. Cortex & Sleep Cycle (`cortex/`)

* **`notifier_bot.py`**: Async Telegram bot (`httpx` long-polling or `python-telegram-bot`). Sends proactive messages on `workout_completed`, `hrv_deviation`, and sustained `high_surprise`. Supports `/status`, `/note <text>`, `/freeze`, `/unfreeze`, and `/dream` (manual trigger).
* **`sleep_cycle.py`**: Scheduled daily at `03:00` (and callable via `/dream`).
  1. Fetches unprocessed `EpisodicEvent` rows.
  2. Uses the Teacher model (`mlx-lm` or mock in `MOCK_MLX=true`) to generate counterfactual dream scenarios and append them to `data/dreams.md`.
  3. Compiles `data/lora_train/train.jsonl` and `valid.jsonl` (chat format with `<state>...</state>` prefix).
  4. Runs `mlx_lm.lora` (or Python API) against `COMPANION_MODEL_ID` saving to `data/adapters/`, plus `predictive_model.nightly_replay_step()`.
  5. Marks events `processed_in_sleep = 1`.
* **`facetime_server.py` + `web/index.html`**: FastAPI server exposing:
  * `GET /health`, `GET /state`, `GET /dreams` (returns latest `dreams.md`)
  * `POST /wiz/scene`
  * `GET /` (serves mobile Safari PWA `web/index.html`)
  * `WS /ws/facetime` (receives base64 JPEG frames at 1–2 FPS + audio/text chunks from iPhone, injects live `StateVector` from `db.py`, calls local MLX VLM/LLM or mock responder, and streams back text/TTS response).

### D. macOS Daemon (`scripts/install_launchd.sh`)

* Generates `~/Library/LaunchAgents/com.subcortical.agent.plist` wrapping `python main.py` with `/usr/bin/caffeinate -i` so idle sleep does not pause the background loop while plugged in.
