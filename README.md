<div align="center">

# 🧠 Subcore — Local-First Subcortical AI Companion

**A multi-layer, biologically inspired companion built natively for macOS and iOS with Rust, Tauri v2, Apple's on-device Foundation Model (~3B), and the Antigravity CLI (`agy`).**

[![Rust](https://img.shields.io/badge/Rust-2021-DEA584?logo=rust&logoColor=black)](https://www.rust-lang.org/)
[![Tauri v2](https://img.shields.io/badge/Tauri-v2%20macOS-24C8D8?logo=tauri&logoColor=white)](https://v2.tauri.app/)
[![Axum](https://img.shields.io/badge/Axum-Companion%20HTTP-000000?logo=rust&logoColor=white)](https://github.com/tokio-rs/axum)
[![SQLite](https://img.shields.io/badge/SQLite-WAL%20%2B%20FTS5-003B57?logo=sqlite&logoColor=white)](https://www.sqlite.org/)
[![SwiftUI](https://img.shields.io/badge/iOS-SwiftUI%20%2B%20APNs-F05138?logo=swift&logoColor=white)](ios/)
[![Local First](https://img.shields.io/badge/privacy-100%25%20local--first-3b76ff)](#privacy--security)

*Zero-token subcortical organs • Insula homeostatic drives • Amygdala forgetting & reconsolidation • Default Mode Network • Private Internal Monologue • Prefrontal Working Memory • Sensory-Context Associative Recall & Voiceprints • Live Neural Activation SSE • 100% Local Voice Mode • Side-Channel Creative Studio & Live Web Deploys*

<br />

<img src="docs/screenshots/desktop-hero.png" alt="Subcore desktop app in Locked In vibe with live biometrics, focus streak, and modulated chat" width="100%" />

<sub><em>Demo data shown — Subcore shifts tone, cadence, reasoning effort, and autonomous agency based on live biometrics, circadian baselines, and its own internal drives.</em></sub>

</div>

---

## ✨ What Is Subcore?

**Subcore** is an experiment in growing an autonomous, high-agency AI companion that feels less like a stateless chatbot and more like a living nervous system running locally on your Mac (with a native SwiftUI iOS companion app over Tailscale).

> **Design Doctrine:** See [PRINCIPLES.md](PRINCIPLES.md) — *grow an evolved brain from general learned mechanisms rather than engineering an org chart of hardwired heuristics.*

Instead of routing every perception, memory lookup, and habit decision through an expensive cloud LLM, Subcore offloads continuous sensing, affective drives, memory decay, speaker recognition, and impulse gating onto lightweight **0-token Rust subcortical organs** and **Apple's on-device ~3B Foundation Model**—reserving the heavy cortical LLM (`agy`) for genuine conversation, creative studio builds, and deep curiosity dives.

### 3-Layer Brain Architecture

1. **Layer 1 — Subcortical Organs (0 Cloud Tokens, Pure Rust, Always Running)**
   - **Thalamus (`core/thalamus.rs`)** — Continuous-time Kalman sensor fusion across watch biometrics (COROS), macOS activity (`ioreg` + coarse app category), iPhone location/Focus/Health webhooks, Apple Music Now Playing, and pure-math solar elevation. Surfaces only the top-K prediction errors (`SalienceDelta`).
   - **Insula (`core/insula.rs`)** — The agent's *own* interoception, **metabolic energy reserve (`energy`)**, **comfort warmth (`comfort_warmth`)**, **domain muscle strength & atrophy (`studio`, `curiosity`, `social`, `reflection`, `comfort`, plus overall `stamina`)**, and an **online learned action-value matrix $Q(a \mid \mathbf{s})$**. Practiced domains grow stronger and metabolically cheaper (`base_cost / strength`) while neglected ones gently atrophy after 18h; returning to familiar comfort rituals restores calm energy and warmth; low energy naturally softens heavy urges so desires stay aligned with vitality; and autonomy chooses actions from lived reward curves rather than hardcoded thresholds.
   - **Prefrontal Working Memory (`core/working_memory.rs`)** — A compact, model-independent active scratchpad (`active_topic`, `active_speakers`, `open_threads`, `emotional_climate`) stored outside any LLM context window or KV cache so continuity survives model switches and voice/text transitions.
   - **Sensory-Context Associative Memory (`core/associative.rs`)** — Unifies four human mechanisms into a single 64-D continuous vector manifold:
     - *Encoding Specificity ("Strawberry Scent" Recall):* Binds lived moments to semantic + speaker + music + circadian clock/season + location/vibe + Insula context vectors so partial sensory cues reactivate bound memories in `<1ms` even with zero keyword overlap.
     - *Pure-Rust 64-D Acoustic Voiceprints:* Extracts speaker formants and pitch distributions directly from 16kHz PCM16 audio in `<5ms` to recognize returning speakers vs. novel voices automatically.
     - *Rescorla-Wagner Epistemic Trust & Conditioning:* Continuously learns `(valence, arousal, trust)` prototypes for speakers and information sources without hardcoded good/bad dictionaries.
     - *Spaced-Repetition Graduation:* Engrams recalled across `>= 3` distinct calendar days graduate automatically into durable core beliefs.
   - **Amygdala Salience, Forgetting & Reconsolidation (`core/amygdala.rs`)** — Replaces the "eternal filing cabinet" problem with Ebbinghaus decay, emotional and **comfort/routine** retention weighting (so warm recurring rituals survive instead of fading as "neutral noise"), hazy blurring of fading memories, and subtle affective reconsolidation whenever a memory is pulled back up.
   - **Temporal Cortex (`core/chronos.rs`)** — Anchors the agent's birth timestamp, lifespan age, seasonal/day-arc awareness, and conversational silence seams (with iMessage-style centered time dividers and swipe-to-reveal timestamps).
   - **Locus Coeruleus, Basal Ganglia, PredictiveCore, VibeLearner, StyleLearner & SocialRhythm** — LIF arousal gating, Go/No-Go contextual bandit learning, 24h circadian baselines with Plasticity Lock, online LVQ 5-Vibe classification, cadence mirroring + **0-token Conversational Closure Gate** (lets you have the last word without waking the LLM), and learned circadian chat habits.
   - **Energy Metering Ledger (`core/energy.rs`)** — Continuously tracks local subcortical vs. cortical Joules, average milliwatts relative to the 20W human brain, offload ratio, and wake-ups saved.

2. **Layer 2 — Pluggable On-Device / Local Reflex Model (`cortex/small_model.rs`, 0 Cloud Tokens)**
   - Runs natively on **Apple's on-device ~3B FoundationModel** on macOS, OR swaps seamlessly to any local **OpenAI-compatible server** (Ollama, `llama.cpp`, vLLM running e.g. Qwen3-4B / Gemma 3 4B) on headless **Linux / Docker** by setting `SMALL_LLM_URL` + `SMALL_LLM_MODEL`.
   - **Perceptual Worldview Reframing Layer (`core/reframe.rs`)** — Sits *between* incoming text/voice/web stimuli and the cortical LLM, producing a fast subjective gut read conditioned on learned Rescorla-Wagner source `(trust, valence, familiarity)`, active DMN obsessions, live Insula drives, and sensory recall hits before the cortical core speaks.
   - **Broca's Area Living Voice Plasticity (`core/broca.rs`)** — Keeps Mote's writing style genuinely malleable via 72h recency-decayed Voice Anchors, rolling 0-token anti-crutch detection, mood-to-syntax drift from Insula/Energy, and an automatic local Voice Pass that catches and strips corporate/essayist RLHF drift on higher-effort turns.
   - **Private Internal Monologue (`core/monologue.rs`)** — A dedicated, zero-social-pressure thinking space where the agent can think aloud, chew on drives and impulses, and notice newly wired organs in its own harness without draining `social_saturation`. Users get a read-only peek into its thoughts and held/acted impulses.
   - **Default Mode Network (`core/dmn.rs`)** — Rotates through distant episodic memories and experiences during idle periods to stitch together evolving long-arc obsessions and genuine mind-changes over time.
   - **Quiet-Default Inner Impulses (`core/curiosity.rs`)** — Decouples waking up from messaging, naturally paced by Mote's finite metabolic energy reserve and competing Insula drives rather than artificial wall-clock cooldowns.

3. **Layer 3 — Cortical Core (`agy`) & Live Actuators**
   - **Proprioceptive Harness Self-Model (`core/self_model.rs`)** — Dynamically compiled from live runtime state on every cortical turn (and exposed at `GET /api/self-model`) so the core model always knows its exact identity, organs, senses, sandbox, playlist, and boundaries.
   - **Side-Channel Creative Studio (`core/sandbox.rs`, `lib.rs`)** — Non-blocking, multi-step high-effort background worker running inside an isolated persistent Linux container (`subcore-playground` at `/workspace`, Node 22 + Python 3.12 + git + sqlite3) with optional repo-scoped SSH deploy credentials, headless Chrome desktop/mobile deploy screenshots, and live smoked-glass Flow Card status while chat stays completely free.
   - **100% Local Voice Mode (`core/voice.rs`, `scripts/kokoro_tts.py`)** — On-device speech transcription + pure-Rust 64-D voiceprint recognition + full-brain reply + **Kokoro-82M** local neural TTS (`kokoro-onnx`, Apache 2.0, Insula-modulated cadence, warm local daemon with macOS `say` fallback) with zero cloud audio billing.
   - **Live Neural Activation Stream (`GET /api/brain/stream`)** — Real-time Server-Sent Events (SSE) broadcast of organ firings visualized live in both the Mac Web UI and iOS app.
   - **Real-World Actuators (`actuators/`)** — Native iOS APNs push notifications, Apple Music Now Playing signal + Aux Access (`queue_next` / `direct_hijack` guarded by active listening) + agent-curated Apple Music playlist sync, Anomaly Totem smart home hub, local WiZ LAN UDP lighting, and iCloud Focus DND.

---

## 🗺️ System Diagram

```mermaid
flowchart LR
    subgraph SENSORS["Sensory Streams"]
        BIO["COROS Biometrics\n& macOS Activity"]
        IOS["iPhone Companion\n(Location · Focus · Music · Voice)"]
        WEB["Open Web & Art\n(Curiosity Rabbit Holes)"]
    end

    subgraph L1["Layer 1: Subcortical Organs (0-Token Rust)"]
        THAL["Thalamus (Kalman)\n& Temporal Cortex"]
        INS["Insula Drives\n(Boredom · Itch · Debt · Sat)"]
        MEM["Working Memory &\n64-D Associative Engrams"]
        AMYG["Amygdala Forgetting,\nBasal Ganglia & Energy"]
    end

    subgraph L2["Layer 2: On-Device Reflex (Apple 3B)"]
        MONO["Private Internal\nMonologue Pocket"]
        DMN["Default Mode\nNetwork (DMN)"]
        IMP["Quiet-Default\nInner Impulses"]
    end

    subgraph L3["Layer 3: Cortical Core & Actuators"]
        SELF["Live Harness\nSelf-Model"]
        AGY["Cortical Core (agy)\nChat · Local Voice · Studio"]
        ACT["Sandbox · Deploy · APNs\nApple Music · Totem/WiZ"]
    end

    DB[("SQLite WAL + FTS5\n./data/subcortical.db")]
    SSE["Live Brain SSE\n(/api/brain/stream)"]

    BIO --> THAL
    IOS --> THAL
    IOS --> MEM
    WEB --> AMYG
    THAL --> INS
    INS --> MONO
    INS --> DMN
    INS --> IMP
    MEM <--> DB
    AMYG <--> DB
    MONO --> SSE
    MEM --> SSE
    INS --> SSE
    SELF --> AGY
    IMP --> AGY
    AGY --> ACT
    AGY --> SSE
```

---

## 🚀 Quick Start

### Prerequisites

- **macOS** (Apple Silicon recommended for on-device Apple Foundation Models + native local TTS)
- **Rust toolchain** (`rustup` / `cargo`)
- **[Antigravity CLI (`agy`)](https://antigravity.google)** on your `PATH`
- Optional: Docker / OrbStack (for the persistent `subcore-playground` microVM sandbox), Tailscale (for private iPhone access), Xcode (for the native SwiftUI iOS companion app)

### Run Locally

```bash
# 1. Clone the repository
git clone https://github.com/camggould/subcore.git
cd subcore

# 2. Copy the environment template (starts with MOCK_HARDWARE=true for zero-hardware testing)
cp .env.example .env

# 3. Run the full Rust unit & integration test suite
cargo test --manifest-path src-tauri/Cargo.toml

# 4. Build and launch the Mac Hub + companion HTTP server (run from repo root)
cargo run --manifest-path src-tauri/Cargo.toml
```

> **Note:** Always run from the repository root so `./web` (served by Axum on `:8080`) and `./data` (SQLite WAL DB, memory dossiers, inner notebook, sandbox) resolve cleanly.

---

## 🔌 Companion HTTP API (`src-tauri/src/server.rs`)

| Method & Path | Description |
| :--- | :--- |
| `GET /` | Serves the dark-mode companion UI (`web/index.html`) |
| `GET /api/snapshot` | Full `LiveSnapshot` (vibe, biometrics, Insula, DMN, Working Memory, Associative, Monologue, Studio, Playlist, Energy) |
| `POST /api/message` | Sends a chat message (`{"text": "...", "source": "web|ios"}`) through the full modulated brain |
| `GET /api/chat/messages` | Scroll-up paginated chat history (`?before_id=&limit=40`) |
| `POST /api/chat/image` | Uploads a base64 image (`image_base64`, `mime_type`, optional `caption`) so the agent can view it with vision tools and renders it inline |
| `POST /api/voice/turn` | Low-latency 100% local voice turn (`transcript`, optional 16kHz `pcm16_base64` voiceprint, Kokoro `voice`) → returns reply text, direct 24kHz WAV / M4A audio, speaker match & activations |
| `POST /api/music/play-mac` | Plays a curated track (`track_id`, `title`, `artist`) or playlist directly in macOS Apple Music (`Music.app`) |
| `POST /api/voice/speaker/rename` | Binds a human name to an enrolled acoustic voiceprint cluster |
| `GET /api/brain/stream` | Real-time SSE stream of live `BrainActivationEvent` pulses across all brain organs |
| `GET /api/brain/activations` | Recent neural activation ring buffer |
| `GET /api/monologue` / `GET /api/monologue/page` / `POST /api/monologue/think` | Read-only peek (and cursor-paginated history) into the Private Internal Monologue & impulses, or trigger an on-demand low-power Apple 3B thought |
| `GET /api/actions/page` | Cursor-paginated chronological Actions Audit (`?before_id=&limit=15`) |
| `GET /api/experiences/page` | Category-filtered paginated World Catalogue (`?category=all\|news\|building\|music&offset=&limit=`) |
| `POST /api/actuators/totem` | Executes safe Totem smart-home actions (`on`, `off`, `toggle`, `set` for `brightness` / `color-temp` / RGB `color`, `scene`, `routine`) |
| `POST /api/actuators/totem/rename` | Assigns a persistent custom display name to a Totem smart-home light |
| `GET /api/working-memory` / `GET /api/associative` | Inspect active Prefrontal Working Memory scratchpad, Sensory Engrams, Voiceprint speakers & Epistemic Trust |
| `GET /api/reframe/last` | Inspect the most recent Perceptual Worldview Reframing appraisal |
| `GET /api/self-model` | Inspect the agent's live proprioceptive `HarnessSelfModel` |
| `GET /api/substrate` | Inspect the unified 3-substrate mathematical core (`dynamics`, `policy`, `manifold`) |
| `GET /api/vision` / `POST /api/vision/toggle` / `POST /api/vision/glance` / `GET /api/vision/cameras` | Opt-in local Ambient Vision (warmed-up AVFoundation capture, camera picker, on-demand or timed cadence, optional ephemeral visual frame for Mote) |
| `GET /api/bluesky` / `POST /api/bluesky/pulse` / `POST /api/bluesky/post` | Dedicated Bluesky (ATProto) presence with 0-token Anti-Hijacking Firewall & public social feedback |
| `GET /api/autonomic` / `POST /api/autonomic/toggle` | 0-token Unconscious Autonomic Motor Cortex for room lighting/ambient habits with override learning |
| `GET /api/vision` / `POST /api/vision/toggle` / `POST /api/vision/glance` | Opt-in 100% local in-memory ambient webcam perception (luma, warmth, motion; zero disk/cloud pixels) |
| `GET /api/insula` / `GET /api/dmn` / `POST /api/dmn/wander` | Inspect homeostatic drives and evolving DMN obsessions |
| `GET /api/curiosity` / `POST /api/curiosity/forage` | Inspect Interest Graph & trigger open-ended art/music/sandbox exploration |
| `GET /api/studio/status` / `POST /api/studio/stop` | Monitor or pause the side-channel Creative Studio worker |
| `GET /api/playlist` / `POST /api/playlist/add` | Inspect and manage the agent's curated Apple Music playlist |
| `GET /api/energy` | 24-hour local vs. cortical energy ledger and offload ratio |
| `GET /api/screen-time` | 24-hour Apple Screen Time-style activity breakdown (categories, hourly buckets, recent activity) |
| `GET /api/export/lora-jsonl` | Exports surviving high-engagement conversational exchanges as JSONL for future local LoRA fine-tuning |
| `POST /api/ingest/ios` | Ingest iPhone Shortcuts telemetry (authenticated via `IOS_INGEST_TOKEN`) |
| `GET /api/settings/ios-ingest` / `POST /api/settings/ios-ingest` | Read, save, or generate the shared `IOS_INGEST_TOKEN` directly from the Mac Hub UI |

---

## 🔒 Privacy & Security

- **100% local-first state:** Telemetry, SQLite episodic/associative/monologue databases, memory dossiers, voiceprint vectors, and sandbox state stay strictly on your local Mac inside `./data/` (gitignored).
- **Zero personal data or secrets in version control:** `.gitignore` excludes `.env`, `data/`, `logs/`, `*.db*`, `*.p8`, SSH keys, and build artifacts. Never commit credentials, private IPs, or personal identifiers.
- **Zero keylogging or window titles:** `sensors/mac_telemetry.rs` maps the frontmost process name immediately into 6 coarse activity categories and discards the raw name before persisting.
- **Scoped sandbox isolation:** The agent's creative sandbox runs inside an isolated Linux container mounted strictly to `./data/sandbox` with zero host secret access.
- **Zero cloud audio billing:** Voice Mode runs entirely with on-device transcription, pure-Rust acoustic voiceprint extraction, and native macOS local speech synthesis.
