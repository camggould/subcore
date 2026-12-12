# Subcore — Agent & Design Guidelines

## 1. User Experience & Visual Design (Non-Negotiable)
- **High signal-to-noise ratio above all else.** Relentlessly subtract before adding. Every element on screen must earn its pixels by conveying immediate, obvious meaning at a glance.
- **Fewer words.** Avoid long subtitles, redundant explanations, verbose button labels (prefer crisp icons/short verbs like `←` instead of `← Sandboxes`), and walls of tiny metadata.
- **Minimize monospace & status-dot clutter.** Do not scatter glowing status dots (`Ready`, `Live`) or raw monospace file paths, URLs, and port dumps across primary cards unless the user explicitly asked for technical diagnostics.
- **Keep settings off dashboards.** Dashboards display state and primary actions; configuration controls (cadence, camera toggles, soundscape toggles, thresholds, permissions) belong behind a clean settings button/modal, never sprawled across dashboard cards.
- **Generalize extensible surfaces — never hardcode project-specific UI.** Extensible systems (such as Sandboxes, Plugins, or Hub Widgets) must work cleanly for *any* user-added project. Do not hardcode domain-specific widgets (like a benchmark check runner) into a generic sandbox shell; if a sandbox wants custom telemetry or benchmarks, that belongs inside the sandbox's own app UI.
- **Default to calm density.** Lists and feeds (e.g., Private Thoughts, Actions Audit) should default to a tight recent slice (top 5) with clean progressive disclosure ("Load more"), and exclude noisy infrastructure events (like push delivery pings).

## 2. Open-Source Cleanliness & Plugin Boundary
- **Zero personal hardcoding in tracked code.** Never commit personal GitHub repos, personal handles, personal companion names (e.g., `"Mote"`), or private project rules into `src-tauri/`, `web/`, or `ios/`.
- **System-agnostic core — external integrations are optional plugins/connections.** Design every feature assuming other users run different tools, services, smart homes, wearables, music players, or social platforms. Never couple core loops, schemas, or UI shells to a specific third-party system (COROS, Bluesky, Apple Music, Totem/WiZ, etc.). Anything tethered to a specific external system belongs behind an optional, toggleable Connection/Plugin with explicit autonomy permissions (`Off` / `Read only` / `Ask` / `Autonomous`).
- User-specific instances (companion identities, registered sandboxes, enabled connections, API keys) live exclusively in gitignored local state (`data/agents.json`, `data/subcore.config.json`, `data/subcortical.db`, `data/agents/`, `.env`).
- **Agent setup requires user intent.** The companion may help configure or register new sandboxes/connections when explicitly asked by the user, never autonomously from background ticks or impulses.

## 3. Engineering Discipline
- **No sycophancy, no hype-naming, no fake victory laps.** Call heuristics "heuristics", not "neural perception". Push back when an idea adds complexity without clear value.
- **Low-energy, local-first mindset.** Keep background ticks lightweight in pure Rust (~0W idle), avoid pinned heavy local LLMs, and prefer simple, reliable storage/retrieval over baroque plumbing.
- **Verify end-to-end.** Run `cargo test --lib -- --test-threads=1` before deploying; sign `/Applications/Subcore.app` with Developer ID (`--options runtime`) so macOS TCC permissions stay intact; verify live endpoints after restarting.
