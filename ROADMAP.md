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

### Stage 2 — Locus Coeruleus (Arousal & Dynamic Compute Routing) *(Implemented)*
- **Leaky Integrate-and-Fire (LIF) Arousal Accumulator (`core/locus_coeruleus.rs`)**: Integrates Thalamus salience/strain spikes over time and decays exponentially when baselines settle.
- **Compute Tier Router**: Routes every tick and event across four power tiers:
  - **Tier 0 (Reflex, <1 ms, 0 tokens):** Deterministic / Cerebellum ambient adjustments & graduated skills.
  - **Tier 1 (Subcortical micro-check, <20 ms, 0 tokens):** Basal Ganglia gating, FTS5 recall, and native telemetry responses.
  - **Tier 2 (Light Cortex, `agy --effort low`):** Brief check-ins and casual banter.
  - **Tier 3 (Full Prefrontal, `agy --effort medium/high` + MCP tools):** Deep analysis, multi-step planning, and nightly consolidation.
- **Energy Metering Ledger (`core/energy.rs`, `GET /api/energy`)**: Tracks measured local CPU Joules/mW, estimated cortical inference Joules, live MacBook pack wattage (`AppleSmartBattery`), offload %, and cortical wakeups saved vs. the ~20W human brain baseline.

### Stage 3 — Basal Ganglia (Go / No-Go Action & Interruption Gate) *(Implemented)*
- **Contextual LinUCB Bandit (`core/basal_ganglia.rs`)** persisted in SQLite (`basal_ganglia_v1`).
- Scores **Expected Value of Interruption** before waking `agy` on any proactive anomaly/check-in, using `[bias, energy, friction, surprise, is_evening, focus_streak, mins_since_nudge, dnd_active]`.
- **Implicit + Explicit Reward Loop (`POST /api/feedback`)**: Positive reward when you engage quickly or tap helpful; negative reward when ignored or dismissed (respects `plasticity_locked`). Blocked wakeups are logged directly into the Energy Ledger as Joules saved.

### Stage 4 — Non-Note Memory & 3-Output Sleep Compiler *(Foundation Implemented)*
- **Zero Daytime Note-Jotting**: Replaces append-only `scratchpad.md` note logs with **SQLite FTS5** instant search over raw past experience (`chat_messages`, `episodic_events`, `ios_signals`, `actuator_actions`).
- **3-Output Nightly Sleep Compiler (`core/memory.rs`, `cortex/sleep_cycle.rs`)**:
  1. **In-Context Behavioral Core (`./data/persona_memory.md`)** — Fixed-budget (~1,400 chars), rewritten & pruned nightly (never blind-appended).
  2. **External Topic Dossiers (`memory_topics` table)** — Sleep-time synthesis caches (`thought_patterns`, `training_recovery`, `home_and_evening`, etc.) retrieved selectively in pure Rust before waking the LLM.
  3. **Graduating Skills (`skills` table)** — Reusable playbooks that graduate into 0-token Tier 0/1 Rust reflexes once proven reliable.
- **Future Stage 4B**: Local vector embeddings (`ort`/`candle`) + ACT-R activation decay + full Cognitive Pattern ("lazy vs. too hard on yourself") tracker.

### Stage 5 — Companion Core & Extensible Motor Cortex *(Core Implemented)*
- **Turn-Level Speech & Register Adaptivity (`core/style_learner.rs`, `cortex/modulation.rs`)**:
  - Dynamically shifts gears per turn between **group-chat banter** (1 tight text-message line), **peer riffing**, **low-pressure venting**, and **deep work** (lifts brevity caps on real analytical/architectural asks).
  - Tracks live lexical & rhythm fingerprints (lowercase ratio, loose punctuation, humor/slang cadence, rolling user phrasing samples) plus high-engagement **Voice Anchors** and the 0-token **Conversational Closure Gate**.
- **Learned Circadian Social Rhythm (`core/social_rhythm.rs`)**:
  - Zero-token 24-hour weekday/weekend interaction-expectation curve with gentle spillover and exponential decay.
  - Triggers organic expectation-driven reach-outs when a learned social window opens and you haven't chatted yet — gated by the Basal Ganglia Go/No-Go bandit (no cron jobs required).
- **Curiosity Drive & Bounded Idle Web Foraging (`core/curiosity.rs`, `interests` + `agent_experiences`)**:
  - Maintains an agent-owned **Interest Graph** seeded from real conversations and an internal **Curiosity Pressure** accumulator (strictly separated from user biometrics).
  - Runs bounded idle-only web exploration (max 2 autonomous dives/day; Hacker News essays/projects, Art Institute of Chicago artworks, Wikipedia summaries) digested on-device via **Apple 3B FoundationModels** (0 cloud tokens).
  - Pockets finds quietly (`shared_at = NULL`) and brings them up organically during a social rhythm window or related chat — never spamming.
- **Extensible Smart-Home Motor Cortex (`actuators/`)**:
  - Trust-tiered actuator architecture ready to wrap external smart-home CLIs (e.g., Anomaly CLI) alongside WiZ lighting, iCloud Focus/DND, and `ntfy` push notifications.

### Stage 6 — Sleep Distillation & Personal Post-Training *(Planned)*
- **Daytime Trace Logging**: Every time `agy` makes a judgment (nudge vs. silence, vibe/tone shift, challenge vs. protect, scene choice), record `(fused_state, salience, memory_tags → cortical_decision)` alongside `engagement_score`.
- **3:00 AM Offline Distillation**:
  - Trains the **Basal Ganglia**, **VibeLearner**, **SocialRhythm**, and **Thalamus** weights from real outcomes (gated by `plasticity_locked`).
  - Runs **Hippocampal consolidation**: promotes high-activation episodes to semantic beliefs, decays stale trivia, and refreshes counterfactual notes in `dreams.md`.
- **Optional Local MLX LoRA / DPO Post-Training**: Once real scored interaction data accumulates in SQLite, optionally train a lightweight local Apple Silicon adapter to close the remaining RLHF-voice gap beyond external modulation.

---

## Graduated Autonomy Ladder (Safety Contract)

| Tier | Name | Scope | Guardrail |
| :---: | :--- | :--- | :--- |
| **Tier 0** | **Silent Reflex** | WiZ lighting, ambient audio, internal state, silent prep notes | Reversible, $0 cost, zero external blast radius |
| **Tier 1** | **Personal Device** | iPhone Focus/DND (iCloud-synced), push notifications, reminders | Basal Ganglia gated, logged with undo metadata |
| **Tier 2** | **Financial / External** | Food delivery, purchases, outbound messages to others | Always staged for 1-tap confirmation first; hard spend caps & allowlists required before any earned autonomy |
