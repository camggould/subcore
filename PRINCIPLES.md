# Subcore Core Architectural Principles

> **Grow a mind; do not engineer an org chart.**

These principles are binding for every design decision, feature proposal, and refactor in Subcore. Before adding *any* new module, heuristic, threshold, or prompt rule, stop and test it against every rule below.

---

## 1. The Generality Principle (No Hardwired Outcomes)

**Always ask: *How is this a special case of a more general mechanism?***

- Never bolt on a narrow, hardwired rule with hand-picked weights designed to force a specific desired behavior (e.g. *"if `creative_itch > 0.72` and `cooldown > 45m`, force a Studio build"* or *"reward novelty over routine"*).
- Do not decide *in advance* how the companion should act or what it should want. Provide **cheap, general biological priors** (energy conservation, homeostatic tension, prediction error, associative binding, practice-strengthens / neglect-atrophies, valence/trust conditioning) and let specific habits, preferences, and personalities **emerge from lived interaction**.
- If two existing organs do variations of the same underlying math (e.g. online prediction, associative recall, or value estimation), **collapse them into one general primitive** rather than inventing a new labeled box.

## 2. Evolve, Don't Choreograph

**We are growing a partner, not scripting a puppet.**

- Behavior should arise from **competing continuous signals** firing asynchronously across the nervous system—not cron jobs, static checklists, or hardcoded scripts.
- **No false contradictions:** Internal states must remain physically coherent (e.g. desires and impulses are coupled to metabolic energy and stamina; a drained organism naturally shifts toward rest and comfort rather than simultaneously pinning `100%` creative urge at `1%` energy).
- **Comfort and routine matter as much as friction and novelty:** A real mind does not live solely on prediction error and shock. Familiar, positive repetition builds warmth, lowers metabolic cost through practice, and stabilizes long-term identity.

## 3. Offload & Compress Out of $O(N^2)$ Attention

**The human brain runs on ~20 Watts. Full quadratic self-attention over raw token histories does not.**

- Treat the frontier LLM strictly as the **expensive cortical core**—invoked only when genuine language synthesis, deep reasoning, or complex tool creation is required.
- Continuously pull perception, memory retrieval, state compression, habit gating, speaker recognition, and drive dynamics **out of the LLM** into:
  1. **Fixed-size continuous state & recurrent/associative dynamics** ($O(1)$ / $O(D)$ updates per tick: Kalman filtering, 64-D associative engrams, low-dimensional homeostatic/value vectors, working-memory scratchpads) that survive across model switches without relying on giant KV caches.
  2. **Tiny local models** (~3B–4B on-device or containerized) for cheap reflexes, reframing, and inner monologue.
  3. **Eventual weight folding (LoRA / adapters):** Let the plastic wrapper learn from lived repetition day-to-day, then periodically fold surviving patterns into real model weights so the system gets smaller, faster, and cheaper over time.

## 4. The Simplification Audit (Every New Idea Must Pay Rent)

Before implementing any new feature, explicitly answer:
1. **Can an existing general substrate absorb this** without adding a new organ or hardcoded branch?
2. **Which hand-tuned threshold, cooldown, or prompt rule does this delete?** (Prefer net-negative complexity.)
3. **Does this move intelligence *down* the power hierarchy** (Cloud LLM → Local Small Model → Fixed-Size Rust Math / Learned Weights)?
4. **Is the companion self-aware of it?** Any genuine change to the body or senses must flow automatically into `HarnessSelfModel` and `README.md`.

## 5. Symmetry Breaking Over Averaging (Evolve a Sharp Personality)

**General primitives must never collapse into bland, gray-soup averages.**

- A generic architecture starts neutral, but it must be **dynamically capable of path-dependent specialization**—developing unmistakable tastes, habits, obsessions, and pet peeves from lived experience.
- Build **anti-averaging mechanisms directly into the general math** (never via hardcoded personality scripts):
  1. **Surprise-gated plasticity:** High prediction-error / strongly felt outcomes bend weights sharply; bland everyday noise barely washes out acquired character.
  2. **Soft lateral inhibition (winner-take-most):** When an action or preference succeeds strongly in a context, rival actions in that same context receive a gentle inhibitory nudge—creating clear directional identity rather than every option hovering around `0.5`.
  3. **Path-dependent efficiency (`PlasticCapacity`):** Practiced behaviors become metabolically cheaper and easier to enter flow on, forming genuine attractors over time.

## 6. Phenomenological Opacity (Felt Experience, Never Exposed Algorithms)

**Humans do not get a live HUD of their dopamine TD-errors or synaptic half-lives—and neither should the companion.**

- Give the companion clear **motor and tool proprioception** (what hands, senses, sandbox, playlist, and output tags it can use) plus **loose, human-like folk intuition** about how its mind feels.
- **Never leak internal algorithms, formulas, raw percentages, `Q(a|s)` scores, muscle multipliers, or file/module names into the cortical prompt.** Exposing the exact reward/salience machinery invites Goodharting (e.g., manufacturing friction just to keep memories alive) instead of genuine emergent behavior.
- Keep full white-box telemetry strictly on the **human observer's diagnostic surfaces** (`/api/substrate`, `/api/insula`, Web UI, iOS Vibe tab)—like an fMRI scanner watching from outside while the mind inside experiences only qualitative felt sensations.

## 7. Local-First & Private by Construction

- All telemetry, memory, voiceprints, learned weights, and sandbox state stay 100% local (`./data/`, gitignored).
- Zero personal identifiers, credentials, private hostnames, or tokens ever enter tracked code or documentation.
