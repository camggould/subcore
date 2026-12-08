<div align="center">

# 🧠 Subcore — Subcortical Agent

**A local-first, continual-learning personal companion built natively for Apple Silicon macOS.**

[![Python 3.11+](https://img.shields.io/badge/python-3.11%2B-3776AB?logo=python&logoColor=white)](https://www.python.org/)
[![Apple Silicon](https://img.shields.io/badge/Apple%20Silicon-MLX%20%2B%20MPS-000000?logo=apple&logoColor=white)](https://github.com/ml-explore/mlx)
[![FastAPI](https://img.shields.io/badge/FastAPI-Edge%20%2B%20WS-009688?logo=fastapi&logoColor=white)](https://fastapi.tiangolo.com/)
[![PyTorch](https://img.shields.io/badge/PyTorch-Subcortical%20GRU-EE4C2C?logo=pytorch&logoColor=white)](https://pytorch.org/)
[![Local First](https://img.shields.io/badge/privacy-100%25%20local--first-5eead4)](#privacy--security)

*Biometric sensing • Predictive GRU surprise gating • Nightly MLX dream & LoRA consolidation • iPhone FaceTime PWA over Tailscale*

</div>

---

## ✨ What Is Subcore?

**Subcore** runs as a lightweight, always-on companion on a single Apple Silicon MacBook Pro (no Raspberry Pi or cloud database required). Rather than acting like a stateless chatbot, it maintains a continuous internal **Subcortical StateVector** (`familiarity`, `energy`, `surprise`, `friction`, `plasticity_locked`) derived from real-world rhythms:

- **⌚ Biometrics (`sensors/coros_mcp_poller.py`)** — Polls COROS Pace 3 metrics (HR, HRV, stress, sleep, workouts) over OAuth 2.0 MCP with automatic refresh token rotation, detecting completed workouts and >15% drops below your 7-day rolling HRV mean.
- **💡 Ambient Environment (`sensors/wiz_local.py`)** — Reads and sets local WiZ smart bulb scenes directly over UDP port `38899` (`pywizlight`), degrading silently when you leave home Wi-Fi.
- **💻 Privacy-Safe Desktop Context (`sensors/mac_telemetry.py`)** — Samples macOS HID idle duration (`ioreg`) and coarse frontmost app category (`coding`, `comms`, `reading`, `media`, `idle`, `other`). Never logs raw window titles or keystrokes.
- **⚡ Subcortical Predictive Core (`core/`)** — A ~3k-parameter PyTorch GRU predicts the next 12-dimensional sensory vector, computes an EMA-smoothed **Surprise Score**, and automatically freezes plasticity during travel, illness, timezone changes, or manual `/freeze`.
- **🌙 3:00 AM Sleep & Dream Cycle (`cortex/sleep_cycle.py`)** — Replays daily episodic anomalies with a local `mlx-lm` Teacher model to write counterfactual scenarios to `data/dreams.md`, compiles `<state>`-conditioned chat JSONL (`train.jsonl` / `valid.jsonl`), updates a 3B Companion LoRA adapter, and runs 70/30 GRU experience replay with weight decay.
- **📱 Proactive Telegram & iPhone FaceTime Edge (`cortex/`, `web/index.html`)** — Sends calm check-ins via Telegram and serves a dark-mode mobile Safari PWA over Tailscale HTTPS streaming 1 FPS JPEG frames + voice/text into a local MLX VLM/LLM enriched with your live `StateVector`.

---

## 🗺️ Architecture

```mermaid
flowchart LR
    subgraph S["Sensory Layer (Fault-Tolerant)"]
        COROS["COROS MCP\n(OAuth 2.0)"]
        WIZ["WiZ Bulbs\n(UDP 38899)"]
        MAC["macOS Activity\n(ioreg + coarse app)"]
    end

    subgraph CORE["Subcortical Core"]
        GRU["PyTorch GRU\n(~3k params + EMA Surprise)"]
        GATE["Plasticity Gate\n(Travel / TZ / /freeze)"]
    end

    DB[("SQLite Episodic Buffer\ndata/subcortical.db")]

    subgraph CORTEX["Proactive Cortex & Edge"]
        TG["Telegram Bot\n(/status /note /freeze /dream)"]
        SLEEP["3:00 AM Sleep Cycle\ndreams.md + mlx-lm LoRA"]
        EDGE["FastAPI + WS PWA\nTailscale HTTPS -> iPhone"]
    end

    COROS --> GRU
    WIZ --> GRU
    MAC --> GRU
    GATE -. locks weights .-> GRU
    GATE -. locks LoRA .-> SLEEP
    GRU --> DB
    DB --> TG
    DB --> SLEEP
    DB --> EDGE
    EDGE -. scene control .-> WIZ
```

---

## 🚀 Quick Start (Mock Mode — Zero Hardware Required)

Subcore ships with full hardware and MLX simulation (`MOCK_HARDWARE=true`, `MOCK_MLX=true`) so you can run, inspect, and test the entire loop immediately without credentials or multi-GB model downloads.

```bash
# 1. Clone and create a Python 3.11+ virtual environment
git clone https://github.com/camggould/subcore.git
cd subcore
python3 -m venv .venv
source .venv/bin/activate

# 2. Install dependencies (add `[mlx]` on Apple Silicon for live local models)
pip install -e ".[dev]"

# 3. Copy the environment template (defaults to mock mode)
cp .env.example .env

# 4. Run the test suite
pytest -v

# 5. Start the unified runner (sensors + GRU + Telegram + FastAPI on :8080)
python main.py
```

Once running, visit `http://localhost:8080` in your browser to open the dark-mode FaceTime PWA, or trigger a manual sleep & dream consolidation cycle anytime:

```bash
python -m cortex.sleep_cycle
```

---

## 🍎 Going Live on Apple Silicon (M5 MacBook Pro)

1. Install Apple MLX extras for local Teacher / Companion / VLM inference and LoRA fine-tuning:
   ```bash
   pip install -e ".[mlx]"
   ```
2. Edit your local `.env` (never committed) with `MOCK_HARDWARE=false`, `MOCK_MLX=false`, your COROS OAuth client credentials, local `WIZ_BULB_IPS`, and Telegram bot credentials.
3. Run the three go-live commands:
   ```bash
   # 1. Authorize COROS MCP once via local OAuth 2.0 PKCE callback -> SQLite
   .venv/bin/python scripts/coros_auth.py

   # 2. Expose the local FastAPI FaceTime PWA over Tailscale HTTPS for iPhone Safari
   tailscale serve --bg 8080

   # 3. Install & load the caffeinated macOS launchd background daemon
   ./scripts/install_launchd.sh
   ```

> **Tip:** After enabling HTTPS certificates in your Tailscale admin console, open `https://<your-mac>.<tailnet>.ts.net` on your iPhone in Safari and tap **Share → Add to Home Screen** for a native full-screen FaceTime companion experience.

---

## 🔌 Interfaces

### REST & WebSocket Endpoints (`cortex/facetime_server.py`)

| Method & Path | Description |
| :--- | :--- |
| `GET /` | Serves the mobile-first dark-mode Safari PWA (`web/index.html`) |
| `GET /health` | Health check with active mock flags and UTC timestamp |
| `GET /state` | Returns the latest subcortical `StateVector` JSON |
| `GET /dreams` | Returns the latest `data/dreams.md` counterfactual log |
| `POST /wiz/scene` | Adjusts local WiZ bulbs (`{"brightness": 10..255, "colortemp": 2200..6500}`) |
| `WS /ws/facetime` | Receives 1 FPS base64 JPEG frames + voice/text and streams `StateVector`-conditioned replies |

### Telegram Commands (`cortex/notifier_bot.py`)

| Command | Action |
| :--- | :--- |
| `/status` | Reports latest `StateVector` metrics and plasticity lock state |
| `/note <text>` | Logs context to episodic memory (auto-freezes plasticity on travel/illness keywords) |
| `/freeze` | Manually pauses GRU & LoRA weight updates |
| `/unfreeze` | Resumes weight updates and accepts current timezone as baseline |
| `/dream` | Manually runs the nightly Sleep & Dream consolidation cycle |

---

## ⚙️ Configuration (`.env`)

All runtime behavior and credentials are controlled through environment variables defined in [`.env.example`](.env.example):

| Variable | Default | Purpose |
| :--- | :--- | :--- |
| `MOCK_HARDWARE` | `true` | Simulate COROS MCP, WiZ UDP, and macOS sensors |
| `MOCK_MLX` | `true` | Deterministic mock Teacher/Companion/VLM without downloading weights |
| `DB_PATH` | `./data/subcortical.db` | Local SQLite Episodic Buffer & OAuth token store |
| `DREAMS_PATH` | `./data/dreams.md` | Nightly counterfactual dream journal |
| `API_HOST` / `API_PORT` | `0.0.0.0` / `8080` | FastAPI & FaceTime WebSocket bind address |
| `COROS_MCP_URL` | `https://mcp.coros.com/mcp` | COROS MCP endpoint |
| `COROS_CLIENT_ID` / `COROS_CLIENT_SECRET` | *(empty)* | OAuth 2.0 client credentials for COROS MCP |
| `COROS_POLL_INTERVAL_MIN` | `15` | Biometric poll cadence in minutes |
| `WIZ_BULB_IPS` | `192.168.1.50,192.168.1.51` | Comma-separated LAN IPs of WiZ bulbs (UDP `38899`) |
| `TELEGRAM_BOT_TOKEN` / `TELEGRAM_CHAT_ID` | *(empty)* | Proactive check-in & slash-command Telegram bot |
| `COMPANION_MODEL_ID` | `mlx-community/Qwen2.5-3B-Instruct-4bit` | Base MLX model adapted via nightly LoRA |
| `TEACHER_MODEL_ID` | `mlx-community/Qwen2.5-14B-Instruct-4bit` | Nightly dream counterfactual teacher model |
| `VLM_MODEL_ID` | `mlx-community/Qwen2.5-VL-7B-Instruct-4bit` | Vision-language model for iPhone FaceTime frames |
| `LORA_ADAPTER_DIR` | `./data/adapters` | Output directory for fine-tuned MLX LoRA adapters |
| `SLEEP_CYCLE_HOUR` | `3` | Local hour (`0–23`) for automatic nightly consolidation |

---

## 🗂️ Repository Layout

```text
subcore/
├── SPEC.md                       # Full technical specification
├── .env.example                  # Environment variable template (no secrets)
├── pyproject.toml                # Dependencies & pytest configuration
├── config.py                     # pydantic-settings configuration loader
├── schemas.py                    # Pydantic v2 contracts (TelemetryTick, StateVector, EpisodicEvent)
├── db.py                         # Async SQLite Episodic Buffer & OAuth store
├── main.py                       # Unified asyncio runner
├── sensors/
│   ├── coros_mcp_poller.py       # COROS MCP OAuth 2.0 poller & biometric anomaly detector
│   ├── wiz_local.py              # Fault-tolerant pywizlight UDP 38899 controller
│   └── mac_telemetry.py          # Privacy-safe macOS idle + coarse app category sampler
├── core/
│   ├── predictive_model.py       # PyTorch GRU (~3k params), EMA surprise, 70/30 nightly replay
│   └── plasticity_gate.py        # Travel / illness / timezone / manual weight-freeze gate
├── cortex/
│   ├── notifier_bot.py           # Async Telegram bot (alerts + commands)
│   ├── sleep_cycle.py            # 3:00 AM dreams.md + JSONL dataset + mlx-lm LoRA updater
│   └── facetime_server.py        # FastAPI REST + WebSocket FaceTime inference server
├── web/
│   └── index.html                # Mobile-first dark-mode Safari PWA
├── scripts/
│   ├── coros_auth.py             # One-time CLI OAuth 2.0 PKCE flow for COROS MCP
│   └── install_launchd.sh        # macOS launchd plist generator (/usr/bin/caffeinate -i)
└── tests/                        # Unit & integration test suite (pytest + pytest-asyncio)
```

---

## 🔒 Privacy & Security

- **Open-source safe:** No API keys, OAuth tokens, personal IP addresses, or runtime databases are committed. `.gitignore` blocks `.env`, `data/`, `logs/`, `*.db`, and `*.pt`.
- **Zero keylogging or window titles:** `sensors/mac_telemetry.py` queries only the frontmost application process name, maps it immediately to one of 6 coarse categories, and discards the raw name before persisting.
- **Local-first storage:** Telemetry, episodic memories, dream journals, and fine-tuned LoRA adapters live strictly on your machine under `./data/`.

See [`SPEC.md`](SPEC.md) for the complete technical specification.
