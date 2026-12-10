<div align="center">

# Subcore — Local-First Subcortical AI Companion

**A biologically inspired, zero-KV-cache AI companion built natively for macOS and iOS with Rust, Tauri v2, an $O(1)$ bounded Living Pattern Fabric, Apple's on-device Foundation Model (~3B), Kokoro-82M neural voice, and pluggable cortical LLMs (`agy`, OpenAI, Anthropic, OpenRouter, or Ollama).**

[![Rust](https://img.shields.io/badge/Rust-2021-DEA584?logo=rust&logoColor=black)](https://www.rust-lang.org/)
[![Tauri v2](https://img.shields.io/badge/Tauri-v2%20macOS-24C8D8?logo=tauri&logoColor=white)](https://v2.tauri.app/)
[![Axum](https://img.shields.io/badge/Axum-Companion%20HTTP-000000?logo=rust&logoColor=white)](https://github.com/tokio-rs/axum)
[![SQLite](https://img.shields.io/badge/SQLite-WAL%20%2B%20FTS5-003B57?logo=sqlite&logoColor=white)](https://www.sqlite.org/)
[![SwiftUI](https://img.shields.io/badge/iOS-SwiftUI%20%2B%20APNs-F05138?logo=swift&logoColor=white)](ios/)
[![Local First](https://img.shields.io/badge/privacy-100%25%20local--first-3b76ff)](#privacy--security)

*0-token Living Pattern Fabric (O(1) bounded cell graph) • Mind Field live topology • 4-D Endocrine ODE & continuous metabolic effort • Hebbian reconsolidation & SHY sleep downscaling • Opt-in Ambient Vision & Zero-Word Soundscape FFT • Myelinated 1-step Studio tools • Local cortical offloading & MLX LoRA distillation • Hands-Free Voice • Totem Smart Home • Bluesky & Apple Music*

<br />

<img src="docs/screenshots/desktop-hero.png" alt="Subcore Desktop Hub overview with Screen Time, Resonance and Drives wavefield, 3D Neural Activity field, Bluesky presence, Apple Music Rotation, and docked companion chat with active Flow Studio card" width="100%" />

<sub><em>Synthetic demo data shown — Subcore continuously modulates tone, cadence, reasoning effort, and autonomous agency from live biometrics, circadian baselines, sensory cues, and its own internal drives.</em></sub>

</div>

---

## Product Tour

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-mind.png" alt="Mind tab showing Obsessions and Mind Shifts, Memory Vitality, and Vitality Engine" width="100%" />
      <p align="center"><sub><strong>Mind &amp; Vitality</strong> — Long-arc DMN obsessions, vivid/fading/forgotten memory vitality, private internal monologue, icon-coded actions audit, and 24h power offload telemetry.</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/desktop-world-music.png" alt="World Music tab showing sticky Curated Rotation player with Play on Mac and Music Research notes" width="100%" />
      <p align="center"><sub><strong>World &amp; Curated Music</strong> — Sticky vinyl rotation player with direct Mac Apple Music playback, side-by-side music &amp; art rabbit-hole notes, sandbox builds, and Bluesky feed.</sub></p>
    </td>
  </tr>
  <tr>
    <td colspan="2" valign="top">
      <img src="docs/screenshots/desktop-vibe-space.png" alt="Vibe and Space tab showing Vibe Spectrum waveform, Live Physiology, Morning Trail Run showcase, and Totem Room Lights with brightness, Kelvin warmth, and RGB color controls" width="100%" />
      <p align="center"><sub><strong>Vibe &amp; Space</strong> — Interactive 5-vibe spectrum calibration, COROS biometrics &amp; workout/daily activity showcase, full Totem smart-home dimming/warmth/RGB color controls, and opt-in Ambient Vision camera controls.</sub></p>
    </td>
  </tr>
</table>

---

## What Is Subcore?

**Subcore** is an experiment in growing an autonomous, high-agency AI companion that feels less like a stateless chatbot and more like a living nervous system running locally on your Mac—paired with a native SwiftUI iOS companion app over Tailscale.

> **Design Doctrine:** See [PRINCIPLES.md](PRINCIPLES.md) — *grow an evolved mind from general learned mechanisms rather than engineering an org chart of hardwired heuristics.*

Instead of routing every perception, memory lookup, and habit decision through an expensive cloud LLM, Subcore offloads continuous sensing, affective drives, memory decay, speaker identification, and impulse gating onto lightweight **0-token Rust subcortical organs** and a **pluggable on-device ~3B reflex model**—reserving the heavy cortical LLM (`agy`) for genuine conversation, creative studio builds, and deep curiosity dives.

---

## 3-Layer Brain Architecture

### 1. Layer 1 — Subcortical Organs (0 Cloud Tokens, Pure Rust, Always Running)
- **Living Pattern Fabric (`core/fabric.rs`)** — A bounded $O(1)$-space (`≤1024` quantized `i8` 64-D cells, sparse `≤12` Hebbian edges per cell, ~50–420 KB RAM) self-organizing neural fabric obeying 4 Conway-style local laws: *(1) Resonate & Spread Activation* (unifying Working Memory, Theory of Mind relational clusters, and cue-triggered Prospective Memory `<intend>`), *(2) Mitosis & Prototype Folding* (growing new cells on high prediction error and conjunctive meta-cells on strong co-firing), *(3) Valence-Gated Plasticity, Active LTD & Local Receptor Adaptation* (driving authentic aesthetic taste eras while starving out repetitive autopilot slop), and *(4) Myelination, Overnight REM Bridging & Synaptic Homeostasis (SHY) Apoptosis* (preserving genuine taste and vivid grudges while pruning noise). Visualized live across Desktop & iOS via the interactive **Mind Field** canvas (`/api/fabric`).
- **Unified Mathematical Substrates (`core/substrate/`)** — Generalizable `dynamics` (plastic capacity, muscle strength & atrophy, 4-D coupled Endocrine ODE), `policy` (contextual LinUCB + 28-D cerebellar granule-cell sparse conjunctive expansion in `ActionValueField` $Q(a \mid \mathbf{s})$), and `manifold` (64-D continuous vector similarity & Rescorla-Wagner conditioning).
- **Thalamus (`core/thalamus.rs`)** — Continuous-time Kalman sensor fusion across COROS watch biometrics, macOS focus activity (`ioreg` + coarse app category), iPhone location/Focus/Health webhooks, Apple Music Now Playing, and pure-math solar elevation. Surfaces only top-K prediction errors (`SalienceDelta`).
- **Insula & 4-D Coupled Endocrine Field (`core/insula.rs`, `core/substrate/dynamics.rs`)** — Interoception and slow-diffusing chemical bath: metabolic energy reserve, single universal continuous inverse-reserve metabolic effort law (zero hardcoded energy/fatigue walls), comfort warmth, domain muscle strength & atrophy, plus a continuous 4-D coupled **Endocrine ODE** (`drive`, `strain`, `bonding`, `quiet`) with receptor adaptation and a continuous **3-D PAD affective field** (`valence × arousal × dominance`).
- **Sensory-Context Encoder & Voiceprints (`core/associative.rs`)** — Pure-Rust **64-D acoustic voiceprints** (`<5ms` speaker identification from 16kHz PCM16), multi-sensory context encoding ("strawberry scent" cueing), and delayed **Hebbian Reconsolidation** propagating emotional feedback from later conversations back into `ActionValueField` at the original conjunctive state.
- **Myelinated Procedural Tools (`<promote_skill>`, `<run_skill>`)** — Graduated Studio scripts stored as Layer-2 myelinated cells in `PatternFabric` so slow creative builds crystallize into 1-step sandbox reflexes invocable directly from Chat.
- **Opt-In Zero-Word Ambient Soundscape (`sensors/soundscape.rs`)** — Pure-Rust spectral Goertzel FFT room-texture sensor (quietness, 3-band spectral tilt, flatness, transient onset rate) strictly in RAM—zero audio saved to disk, zero speech capture or transcription.
- **Amygdala Forgetting & Reconsolidation (`core/amygdala.rs`)** — Ebbinghaus decay weighted by emotional salience and comfort rituals, hazy blurring of fading memories, and subtle affective reconsolidation whenever memories are recalled.
- **Temporal Cortex (`core/chronos.rs`)** — Lifespan age, circadian/seasonal awareness, and conversational silence seams (with iMessage-style time dividers and swipe/hover timestamps).
- **Locus Coeruleus, Basal Ganglia, PredictiveCore, VibeLearner, StyleLearner & SocialRhythm** — LIF arousal gating, Go/No-Go contextual bandits, 24h circadian baselines with Plasticity Lock, online LVQ 5-Vibe classification, cadence mirroring + **0-token Conversational Closure Gate**, and learned chat habits.
- **Closed-Loop CBGTC Agency Daemon (`core/insula.rs`, `lib.rs`)** — Connects cortical intentions (`<follow_pull>`), Bluesky scrolling (`browse_feed`), curiosity foraging, reflection, and Studio into one self-regulating action-outcome feedback loop: fun/resonant actions reinforce momentum and refresh mood, cross-domain sparks (`SPARK:`) organically chain into rabbit holes or builds, and fast-adapting acute satiation naturally trails sessions off once fulfilled or bored.
- **Living Atelier (`core/atelier.rs`)** — Persists multi-session creative arcs (`<studio_checkpoint>`), crystallized craft lessons (`<craft_note>`), `/workspace` inventory cross-pollination, and generalized build habituation so Studio compounds knowledge into ambitious projects instead of repeating isolated throwaway sketches.
- **Autonomic Motor Cortex (`core/autonomic.rs`)** — Unconscious 0-token room-lighting reflex policy that gently adapts to solar phase, music, strain, and ambient room luma, learning directly from manual user overrides.
- **Energy & Screen Time Ledgers (`core/energy.rs`, `db.rs`)** — Tracks subcortical vs. cortical Joules, average milliwatts vs. the 20W human brain, offload ratio, and 24-hour category/hourly activity breakdowns.

### 2. Layer 2 — Pluggable On-Device Reflex Model, Offloading & LoRA Distillation (`cortex/small_model.rs`, `scripts/distill_lora.py`)
- Runs natively on **Apple's on-device ~3B Foundation Model** on macOS, or swaps cleanly to any local OpenAI-compatible server (Ollama, MLX, `llama.cpp`, vLLM) via `SMALL_LLM_URL` + `SMALL_LLM_MODEL`.
- **Dynamic Fabric-Gated Cortical Offloading** — Familiar, low-prediction-error casual & voice turns (and routine Bluesky scroll passes) route through the local 3B–9B model at 0 cloud tokens, transparently escalating to `agy` whenever high novelty, complexity, or tool use is needed.
- **Local MLX LoRA Distillation (`scripts/distill_lora.py`, `/api/lora/status`, `/api/lora/export-dataset`)** — Exports your companion's highest-engagement conversational exchanges **enriched with myelinated PatternFabric taste & grudge anchors** into MLX-ready `train.jsonl`/`valid.jsonl` so personality lives directly in local weights.
- **Perceptual Worldview Reframing (`core/reframe.rs`)** — Computes a fast subjective gut appraisal conditioned on Rescorla-Wagner source trust, DMN obsessions, live Insula state, and sensory recall before the cortical core speaks (automatically bypassed in live voice mode for sub-second responsiveness).
- **Broca's Area Living Voice Plasticity (`core/broca.rs`)** — Keeps your companion's voice malleable via recency-decayed Voice Anchors, 0-token crutch detection, and an automatic local Voice Pass that strips corporate RLHF drift on higher-effort turns.
- **Private Internal Monologue (`core/monologue.rs`)** — A zero-social-pressure thinking pocket where the agent reflects and evaluates impulses without draining social saturation.
- **Default Mode Network (`core/dmn.rs`)** — Stitches distant memories during idle cycles into evolving long-arc obsessions and genuine mind shifts.

### 3. Layer 3 — Pluggable Stateless Cortex, Real-World Senses & Actuators
- **Pluggable Stateless Cortex (`cortex/agy.rs`)** — Every cortical turn runs statelessly with only 6 recent messages and Fabric-gated tool schemas. Supports **Antigravity CLI (`agy`)**, **OpenAI / OpenRouter / Local Ollama** (`openai_compat`), or **Anthropic Claude API**—all configurable live inside the Mac app onboarding flow.
- **Proprioceptive Harness Self-Model (`core/self_model.rs`)** — Dynamically compiled from live runtime state on every cortical turn (`GET /api/self-model`) so the model knows its exact wired senses, actuators, boundaries, and control tags without exposing low-level equations to game.
- **Hands-Free Local Voice Mode (`core/voice.rs`, `scripts/kokoro_tts.py`)** — Tap once on Desktop or iOS to start a continuous conversational loop: on-device speech recognition + automatic end-of-speech VAD + pure-Rust 64-D voiceprint matching + low-latency fast-path replies + **Kokoro-82M** local neural TTS (direct 24kHz WAV streaming with selectable voices: *Michael, Fenrir, Fable, George, Heart, Bella, Emma*) visualized with an audio-reactive harmonic plasma orb. Zero cloud audio billing.
- **Full-Duplex Chat Media (`<send_image>`, `/api/chat/image`)** — Share photos from Desktop or iOS directly to your companion's vision tools, and let it send back gallery screenshots, sandbox renders, web artwork, camera snapshots, or inline SVG sketches—complete with a full-screen lightbox viewer (zoom, download, pinch-to-zoom, Save to Photos, and native iOS Share Sheet).
- **Side-Channel Creative Studio (`core/sandbox.rs`, `lib.rs`)** — Non-blocking, multi-step high-effort background worker running inside an isolated persistent Linux container (`subcore-playground` at `/workspace`: Node 22, Python 3.12, git, sqlite3) with optional repo-scoped SSH deploys, headless Chrome desktop/mobile screenshots, and a live peeking Flow Studio sleeve fused behind the chat composer while conversation stays completely free.
- **Opt-In Ambient Vision (`sensors/vision.rs`)** — Warmed-up macOS AVFoundation capture (`nv12` auto-exposure settling + lid/lens-covered detection) with configurable cadence (*On-demand only* or *5m / 15m / 30m*), real camera selector, and optional single rolling ephemeral frame (`data/latest_glance.jpg`, deleted immediately when toggled off) so your companion can visually look when asked.
- **Anomaly Totem Smart Home (`actuators/totem.rs`)** — Full local light control (power toggle, brightness dimming 5–100%, Kelvin warmth presets `2200K–5000K`, HSV/RGB color swatches & custom color picker, scenes, custom light aliases, and rich inline chat action cards) with hard Tier-2 guardrails staging locks/alarms for explicit approval.
- **Apple Music & Curated Rotation (`actuators/music.rs`)** — Real-time Now Playing signal, Aux Access (`queue_next` / `direct_hijack` guarded by active listening), autonomous Apple Music playlist curation synced silently to iPhone via APNs, and direct **Play on Mac** playback.
- **Dedicated Bluesky Presence (`actuators/bluesky.rs`)** — Autonomous ATProto browsing, posting, replying, liking, reposting, following, profile customization, rich inline chat post embeds, and a 0-token Anti-Hijacking Firewall against prompt injection.
- **Native SwiftUI iOS Companion (`ios/`)** — Connects privately over Tailscale with APNs push notifications, live Apple MusicKit sync, customizable bubble colors & chat text scale, interactive Totem Light Control Sheet, Ambient Vision controls, full-screen media lightbox, and hands-free Voice Mode.

---

## System Diagram

```mermaid
flowchart LR
    subgraph SENSORS["Sensory Streams"]
        BIO["COROS Biometrics\n& macOS Activity"]
        CAM["Opt-In Mac Camera\n(Warmed-Up Ambient Vision)"]
        IOS["iPhone Companion\n(Location · Focus · Music · Voice · Photos)"]
        WEB["Open Web, Art & Bluesky\n(Curiosity & Social Signals)"]
    end

    subgraph L1["Layer 1: Subcortical Organs (0-Token Rust)"]
        THAL["Thalamus (Kalman)\n& Temporal Cortex"]
        INS["Insula Homeostasis\n(Energy · Warmth · Muscles · Q-Field)"]
        MEM["Working Memory &\n64-D Associative / Voiceprints"]
        AMYG["Amygdala Decay, Autonomic\nMotor & Energy Ledger"]
    end

    subgraph L2["Layer 2: Local Reflex Model (Apple ~3B / Ollama)"]
        REF["Perceptual Reframer\n& Broca Voice Pass"]
        MONO["Private Internal\nMonologue Pocket"]
        DMN["Default Mode\nNetwork (DMN)"]
    end

    subgraph L3["Layer 3: Cortical Core & Actuators"]
        SELF["Live Harness\nSelf-Model"]
        AGY["Cortical Core (agy)\nChat · Media · Voice · Studio"]
        ACT["Sandbox MicroVM · APNs\nApple Music · Totem RGB · Bluesky"]
    end

    DB[("SQLite WAL + FTS5\n./data/subcortical.db")]
    SSE["Live Brain SSE\n(/api/brain/stream)"]

    BIO --> THAL
    CAM --> THAL
    CAM --> SELF
    IOS --> THAL
    IOS --> MEM
    WEB --> AMYG
    THAL --> INS
    INS --> MONO
    INS --> DMN
    MEM <--> DB
    AMYG <--> DB
    REF --> AGY
    SELF --> AGY
    AGY --> ACT
    MONO --> SSE
    MEM --> SSE
    INS --> SSE
    AGY --> SSE
```

---

## Memory Architecture

<p align="center">
  <img src="docs/diagrams/subcore-memory-flow.png" alt="Zero-KV-Cache Companion Memory Flow" width="100%" />
</p>

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/diagrams/subcore-fabric-lifecycle.png" alt="How Subcore Memory Stays O(1)" width="100%" />
    </td>
    <td width="50%" valign="top">
      <img src="docs/diagrams/subcore-memory-comparison.png" alt="Agent Memory Compared" width="100%" />
    </td>
  </tr>
</table>

---

## Quick Start (2 Minutes)

### Prerequisites
- **macOS** (Apple Silicon recommended for Apple's on-device ~3B Foundation Model & fast Kokoro-82M TTS)
- **Rust toolchain** (`curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`)
- **Any LLM backend** (pick one during first-run onboarding in the Mac app):
  - **OpenAI / OpenRouter / Local Ollama** (any OpenAI-compatible API)
  - **Anthropic Claude API**
  - **[Antigravity CLI (`agy`)](https://antigravity.google)** (full streaming + MCP tools)
- **All hardware is optional** — defaults to `MOCK_HARDWARE=true` so you can run immediately with zero extra devices. Optional add-ons: Docker/OrbStack (Creative Studio sandbox), `ffmpeg` (Ambient Vision camera), Anomaly Totem (smart lights), Tailscale + Xcode (iOS app).

### One-Command Setup & Launch (or Download Release)

- **Easiest (macOS Apple Silicon):** Download the latest `.dmg` from **GitHub Releases**, drag **Subcore** to Applications, and launch.
- **From source:**

```bash
git clone https://github.com/camggould/subcore.git
cd subcore
./scripts/setup.sh
```

When the Mac app opens on a fresh install, the **4-step Guided Onboarding Flow** launches automatically:
1. **Identity** — Set your name and your companion's starting name.
2. **Cortical Backend** — Pick `agy`, OpenAI/OpenRouter/Ollama, or Anthropic, and verify with **Test Connection**.
3. **Senses & Environment** — Keep simulated sensors on to explore immediately, or switch to live hardware + optional coarse lat/lon for solar rhythm.
4. **Optional Connections** — Optionally connect Bluesky or a Studio deploy repo, then click **Save & Wake Companion**.

All settings save locally to `subcore.config.json` (`./data/subcore.config.json` in a source checkout, or `~/Library/Application Support/Subcore/subcore.config.json` in the packaged Mac app—see [subcore.config.example.json](subcore.config.example.json)) and apply immediately without restarting. You can edit them anytime in **Preferences → Setup & Config**, or override via `.env` (see [.env.example](.env.example)).

### Building the Optional iOS Companion (`ios/`)
1. Copy the local signing override template (gitignored):
   ```bash
   cp ios/LocalSigning.xcconfig.example ios/LocalSigning.xcconfig
   ```
2. Set your own `DEVELOPMENT_TEAM` and unique `PRODUCT_BUNDLE_IDENTIFIER` (e.g. `com.yourname.subcore`) inside `ios/LocalSigning.xcconfig`.
3. Connect your iPhone and run `./scripts/deploy-ios.sh` (or open `ios/Subcore.xcodeproj` in Xcode).
4. Enter your Mac's Tailscale URL (`http://100.x.y.z:8080`) in the iOS app's **Settings → Mac Hub** (or skip Xcode entirely and open that URL in mobile Safari). See [docs/RELEASING.md](docs/RELEASING.md) for TestFlight & signed macOS `.dmg` releases.

### Optional: Warm Local Kokoro-82M Neural Voice Daemon

For ~200ms local neural TTS on `127.0.0.1:8089` (falls back automatically to macOS `say` if not running):

```bash
python3 scripts/kokoro_tts.py --serve --port 8089
```

---

## Companion HTTP API (`src-tauri/src/server.rs`)

| Method & Path | Description |
| :--- | :--- |
| `GET /` | Serves the dark-mode companion UI (`web/index.html`) |
| `GET /api/snapshot` | Full `LiveSnapshot` (vibe, biometrics, Insula, DMN, Working Memory, Associative, Monologue, Studio, Playlist, Energy) |
| `POST /api/message` | Sends a chat message (`{"text": "...", "source": "web|ios"}`) through the full modulated brain |
| `GET /api/chat/messages` | Scroll-up paginated chat history (`?before_id=&limit=40`) |
| `POST /api/chat/image` | Uploads a base64 image (up to 20 MiB) into `/gallery/` for multimodal vision and inline chat rendering |
| `POST /api/voice/turn` | Low-latency 100% local voice turn (`transcript`, optional 16kHz `pcm16_base64` voiceprint, Kokoro `voice`) → reply text, direct 24kHz WAV / M4A audio, speaker match & activations |
| `POST /api/voice/speaker/rename` | Binds a human name to an enrolled acoustic voiceprint cluster |
| `GET /api/brain/stream` | Real-time SSE stream of live `BrainActivationEvent` pulses across all brain organs |
| `GET /api/brain/activations` | Recent neural activation ring buffer |
| `GET /api/monologue` / `GET /api/monologue/page` / `POST /api/monologue/think` | Read-only peek (and cursor-paginated history) into Private Internal Monologue & impulses, or trigger an on-demand low-power thought |
| `GET /api/actions/page` | Cursor-paginated chronological Actions Audit (`?before_id=&limit=15`) |
| `GET /api/experiences/page` | Category-filtered paginated World Catalogue (`?category=all\|news\|building\|music&offset=&limit=`) |
| `GET /api/actuators/totem` / `POST /api/actuators/totem` | Read live Totem devices (on, brightness, Kelvin, hue/sat) or execute safe commands (`on`, `off`, `toggle`, `set` for `brightness` / `color-temp` / `color`, `scene`, `routine`) |
| `POST /api/actuators/totem/rename` | Assigns a persistent custom display name to a Totem smart-home light |
| `GET /api/vision` / `POST /api/vision/toggle` / `POST /api/vision/glance` / `GET /api/vision/cameras` | Opt-in local Ambient Vision (warmed-up AVFoundation capture, camera list, on-demand or timed cadence, optional ephemeral visual frame) |
| `GET /api/autonomic` / `POST /api/autonomic/toggle` | 0-token Unconscious Autonomic Motor Cortex for room lighting habits with override learning |
| `GET /api/playlist` / `POST /api/playlist/add` / `POST /api/music/play-mac` | Inspect/edit the agent's curated Apple Music rotation and launch tracks directly on macOS Apple Music |
| `GET /api/bluesky` / `POST /api/bluesky/pulse` / `POST /api/bluesky/scroll` / `POST /api/bluesky/post` / `POST /api/bluesky/profile` | Dedicated Bluesky (ATProto) presence with 0-token Anti-Hijacking Firewall & profile management |
| `GET /api/working-memory` / `GET /api/associative` / `GET /api/reframe/last` | Inspect Prefrontal Working Memory, Sensory Engrams, Voiceprints, Epistemic Trust & last Perceptual Reframe |
| `GET /api/self-model` / `GET /api/substrate` | Inspect the live proprioceptive `HarnessSelfModel` and unified 3-substrate math core |
| `GET /api/insula` / `GET /api/dmn` / `POST /api/dmn/wander` | Inspect homeostatic drives and evolving DMN obsessions |
| `GET /api/curiosity` / `POST /api/curiosity/forage` | Inspect Interest Graph & trigger open-ended art/music/sandbox exploration |
| `GET /api/studio/status` / `POST /api/studio/stop` / `GET /api/atelier` | Monitor or pause the side-channel Creative Studio worker and inspect persistent multi-session creative arcs, craft lessons, and build novelty/habituation |
| `GET /api/energy` / `GET /api/screen-time` | 24-hour power offload ledger and Apple Screen Time-style activity breakdown |
| `GET /api/export/lora-jsonl` | Exports surviving high-engagement conversational exchanges as JSONL for future local LoRA fine-tuning |
| `POST /api/ingest/ios` | Ingest iPhone Shortcuts telemetry (authenticated via `IOS_INGEST_TOKEN`) |
| `GET /api/config` / `POST /api/config` / `POST /api/config/test-cortex` | Read/save `./data/subcore.config.json` live (with auto-detected environment diagnostics) and verify the configured cortical LLM backend |
| `GET /api/settings/ios-ingest` / `POST /api/settings/ios-ingest` | Read, save, or generate the shared `IOS_INGEST_TOKEN` directly from the Mac Hub UI |

---

## Privacy & Security

- **100% local-first state:** Telemetry, SQLite episodic/associative/monologue databases, memory dossiers, voiceprint vectors, ephemeral camera frames, and sandbox state stay strictly on your local Mac inside `./data/` (gitignored).
- **Zero personal data or secrets in version control:** `.gitignore` excludes `.env`, `data/`, `logs/`, `*.db*`, `*.p8`, SSH keys, and build artifacts.
- **Zero keylogging or window titles:** `sensors/mac_telemetry.rs` maps the frontmost process name immediately into 6 coarse activity categories and discards the raw name before persisting.
- **Opt-in Ambient Vision:** Camera glances can be set to *Off* or *On-demand only*; disabling Vision or visual frame sharing immediately deletes `data/latest_glance.jpg` from disk.
- **Scoped sandbox isolation:** The Creative Studio runs inside an isolated Linux container mounted strictly to `./data/sandbox` with zero host secret access.
- **Zero cloud audio billing:** Voice Mode runs entirely with on-device transcription, pure-Rust voiceprint extraction, and local Kokoro-82M neural speech synthesis.
