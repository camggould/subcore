# Subcore Roadmap — From Companion App to Low-Power Personal Nervous System

Subcore is evolving from a vibe-aware desktop companion into a **closed-loop, phone-first personal nervous system**:

- **Mac = Always-On Neural Hub** (Rust + SQLite + subcortical models + `agy` cortex + local LAN actuators)
- **iPhone = Primary Sensory & Interaction Edge** (99% of daily interaction, Apple Shortcuts telemetry, iCloud-synced Focus Modes, push notifications, Tailscale PWA)
- **LLM (`agy`) = Prefrontal Cortex** — reserved for genuine conversation, novel reasoning, and nightly consolidation, while specialized low-power subcortical circuits handle routine sensing, gating, recall, and reflexes in microseconds.

```text
┌─────────────────────────────────────┐
│   SENSES (Phone-First + Ambient)    │
│  • iPhone Shortcuts (geofence, DND, │
│    commute, CarPlay, Health, sleep) │
│  • COROS biometrics (HR, HRV, load) │
│  • macOS activity & solar elevation │
│  • Calendar horizon & read-only     │
│    finance guardrails               │
└──────────────────┬──────────────────┘
                   ▼
┌─────────────────────────────────────┐
│     SUBCORTICAL HUB (Pure Rust)     │
│  1. Thalamus       — Fusion/Salience│
│  2. Locus Coeruleus— Compute Router │
│  3. Basal Ganglia  — Go/No-Go Gate  │
│  4. Hippocampus    — Memory & Decay │
│  5. Cerebellum     — Habit Reflexes │
│  6. Sleep Distill  — Cortex→Subcore │
└──────────────────┬──────────────────┘
                   ▼
┌─────────────────────────────────────┐
│   MOTOR CORTEX (Trust-Tiered Acts)  │
│  • Tier 0: WiZ lights, audio, notes │
│  • Tier 1: iPhone Focus/DND, push,  │
│    calendar/reminders (auto + undo) │
│  • Tier 2: Budget-checked orders &  │
│    external commits (1-tap confirm) │
└─────────────────────────────────────┘
```

---

## Six-Stage Brain Architecture

Each stage builds directly on the previous stage so every milestone ships real, testable capabilities.

### Stage 1 — Thalamus + Phone-First Ingest + Motor Cortex Foundation *(Current)*
- **Thalamus (`core/thalamus.rs`)**:
  - Continuous-time 1D Kalman filters for irregular multi-rate channels (`hr_bpm`, `hrv_ms`, `stress_score`, `sleep_score`, `recovery_pct`, plus behavioral energy/friction).
  - Exact Kalman standardized innovations ($z$-scores) to extract the **top-K prediction errors (`SalienceDelta`)**, shrinking and sharpening what gets sent to the cortex.
  - Pure-math local **Solar Elevation** (circadian phase anchored to sun altitude rather than wall clock alone).
  - Full persistence in SQLite `kv_store`, respecting the Plasticity Gate.
- **iPhone Sensory Ingest (`POST /api/ingest/ios`)**:
  - Structured webhook for Apple Shortcuts automations: commute start, arriving/arrived/left home, CarPlay, Focus/DND transitions, bedtime charging, wake-up, Apple Health summaries, and manual mood tags.
  - Auto-freezes the **Plasticity Gate** when `location_context == "travel"`.
- **Motor Cortex Foundation (`actuators/`)**:
  - Unified `ActuatorRequest` + `TrustTier` (`Tier0SilentReflex`, `Tier1PersonalDevice`, `Tier2FinancialCommit`) + persistent `actuator_actions` audit log.
  - **Tier 0:** WiZ warm arrival scene reflex when approaching home on a strained/evening day.
  - **Tier 1:** macOS→iPhone Focus/DND via iCloud-synced Apple Shortcuts (`shortcuts run`) + real iPhone push notifications via `ntfy`.
  - **Tier 2:** Staged proposal pipeline (never auto-executes financial/external actions without explicit approval).

### Stage 2 — Locus Coeruleus (Arousal & Dynamic Compute Routing)
- **Leaky Integrate-and-Fire (LIF) Arousal Accumulator**: Integrates salience/strain spikes over time and decays smoothly when baselines settle.
- **Compute Tier Router**: Routes every tick and event across four power tiers:
  - **Tier 0 (Reflex, <1 ms, 0 tokens):** Cerebellum / deterministic ambient adjustments.
  - **Tier 1 (Subcortical micro-check, <20 ms):** Basal Ganglia gating and native telemetry responses.
  - **Tier 2 (Light Cortex, `agy --effort low` or local small model):** Brief check-ins and casual banter.
  - **Tier 3 (Full Prefrontal, `agy --effort medium/high` + MCP tools):** Deep analysis, multi-step planning, and nightly consolidation.
- **Adaptive Polling & Metrics**: Slows sensor ticks during deep idle/sleep; tracks *"Cortical wakeups saved"* in the UI.
- **Additional Sensors**: Calendar horizon (minutes to next meeting, meeting density) and macOS mic-active / Focus awareness.

### Stage 3 — Basal Ganglia (Go / No-Go Action & Interruption Gate)
- **Contextual Bandit (Thompson Sampling / LinUCB)** persisted in SQLite (~200–400 floats).
- Scores **Expected Value of Interruption** before waking `agy` or firing a Tier 1 actuator, using `[StateVector, hour, solar_phase, focus_streak, mins_since_last_nudge, focus_mode, location_context]`.
- **Implicit + Explicit Reward Loop**: Positive reward when you engage with a check-in or accept a suggestion; negative reward when ignored, dismissed, or manually reverted (e.g., turning WiZ lights back up within 5 minutes).

### Stage 4 — Hippocampus (Selective Recall, Decay & Thought-Pattern Engine)
- **Structured Episodic + Semantic Memory**: Replaces wholesale `scratchpad.md` dumping with indexed memory atoms scored by **ACT-R activation** (`recency × frequency × emotional_surprise`) + local vector similarity (lightweight local embeddings via `ort`/`candle` or hybrid BM25).
- **Cognitive Pattern & Well-Being Model ("Lazy vs. Too Hard on Yourself")**:
  - Cross-references **physiological ground truth** (HRV, sleep, recovery, training load, meeting load) against **behavioral patterns** (avoidance, scrolling, self-critical language, overcommitting):
    - *High physiological strain + self-criticism* → **Protect & Reframe** (lower the bar, stage recovery actions).
    - *Green physiological readiness + avoidance/coasting* → **Warm Challenge** (call it out directly like a close friend).
  - Maintains a decaying **Thought-Pattern Ledger** + preference graph (favorite healthy meals, couple movie tastes, wind-down cues).

### Stage 5 — Cerebellum (Habit Imitation & Full Home/Life Actuators)
- **Online Imitation Policy**: Tiny Rust MLP / ridge policy trained on your manual overrides (lights, audio, DND, bedtime wind-down) to run smooth, zero-token ambient routines automatically.
- **Expanded Sensors & Actuators**:
  - **Read-Only Finance Sensor** (SimpleFIN / YNAB / Monarch): `dining_out_remaining_month`, `safe_to_spend_today`, `upcoming_bills_7d`.
  - **Home Audio Actuator**: Sonos / AirPlay / HomePod relaxing arrival playlist.
  - **Evening Agenda Builder**: Couple-aware movie curation + silent next-day prep reminder.
  - **Tier 2 Budget-Guarded Food Ordering**: Checks safe-to-spend & dining budget, stages your favorite healthy meal order timed to commute ETA, and sends a **1-tap Approve / Swap / Skip** card to your iPhone (with optional earned autonomy under a hard spend cap after *N* consecutive approvals).

### Stage 6 — Sleep Distillation (Nightly Cortical → Subcortical Compilation)
- **Daytime Trace Logging**: Every time `agy` makes a judgment (nudge vs. silence, vibe/tone shift, challenge vs. protect, scene choice), record `(fused_state, salience, memory_tags → cortical_decision)`.
- **3:00 AM Offline Distillation**:
  - Trains the **Basal Ganglia**, **Cerebellum**, and **Thalamus** weights from cortical decisions (gated by `plasticity_locked`).
  - Runs **Hippocampal consolidation**: promotes high-activation episodes to semantic beliefs, decays stale trivia, and refreshes counterfactual notes in `dreams.md`.
- Over weeks, the LLM literally **compiles its own routine judgment down into sub-millisecond Rust circuits**, reserving cortical compute strictly for novel reasoning and real human conversation.

---

## Graduated Autonomy Ladder (Safety Contract)

| Tier | Name | Scope | Guardrail |
| :---: | :--- | :--- | :--- |
| **Tier 0** | **Silent Reflex** | WiZ lighting, ambient audio, internal state, silent prep notes | Reversible, $0 cost, zero external blast radius |
| **Tier 1** | **Personal Device** | iPhone Focus/DND (iCloud-synced), push notifications, reminders | Basal Ganglia gated, logged with undo metadata |
| **Tier 2** | **Financial / External** | Food delivery, purchases, outbound messages to others | Always staged for 1-tap confirmation first; hard spend caps & allowlists required before any earned autonomy |
