import test from "node:test";
import assert from "node:assert/strict";
import { resolveStudioTaskTitle } from "./backchannel-studio.js";
import {
  BC_TOP_CLEARANCE_GAP_PX,
  buildStudioStripItems,
  distinctPaletteMap,
  paletteStops,
  phaseOffset,
  sampleHue,
  syncBackchannelTopChrome,
} from "./backchannel-studio-strip.js";
import { AGENT_PALETTE_BANDS, accentHueDegrees, stableHash } from "./studio-palette.js";
import { formatTasksTriggerSummary } from "./backchannel-tasks.js";

test("resolveStudioTaskTitle prefers non-generic title and falls back cleanly", () => {
  assert.equal(
    resolveStudioTaskTitle({
      title: "  Compact Studio Strip  ",
      goal: "Shrink cards",
      phase: "Editing CSS",
    }),
    "Compact Studio Strip"
  );

  assert.equal(
    resolveStudioTaskTitle({
      title: "Creative Studio",
      goal: "Unify   top-of-chat\nstudio cards",
      phase: "Step 1",
    }),
    "Unify top-of-chat studio cards"
  );

  assert.equal(
    resolveStudioTaskTitle({
      title: "",
      goal: "",
      phase: "Inspecting layout",
      last_note: "Old note",
    }),
    "Inspecting layout"
  );

  assert.equal(
    resolveStudioTaskTitle({
      title: "",
      goal: "",
      phase: "",
      last_note: "Wrapped up build",
    }),
    "Wrapped up build"
  );

  assert.equal(resolveStudioTaskTitle({}), "Creative Studio");
});

test("buildStudioStripItems includes only active studio sessions with task-first titles", () => {
  const participants = [
    {
      id: "agent-a",
      name: "Agent A",
      accent: "#38bdf8",
      avatar_url: "/avatars/a.png",
      studio: {
        active: true,
        title: "Refactor Inbox Rail",
        phase: "Writing unit tests",
        step: 3,
        max_steps: 10,
      },
    },
    {
      id: "agent-b",
      name: "Agent B",
      accent: "#a78bfa",
      studio: { active: false, title: "Old Task" },
    },
    {
      id: "agent-c",
      name: "Agent C",
      accent: "#f472b6",
      studio: {
        active: true,
        title: "Creative Studio",
        goal: "Audit WebSocket reconnect loop",
        phase: "Tracing backoff timer",
      },
    },
  ];

  const items = buildStudioStripItems(participants);
  assert.equal(items.length, 2);
  assert.equal(items[0].id, "agent-a");
  assert.equal(items[0].taskTitle, "Refactor Inbox Rail");
  assert.equal(items[0].detail, "Writing unit tests");
  assert.equal(items[1].id, "agent-c");
  assert.equal(items[1].taskTitle, "Audit WebSocket reconnect loop");
  assert.ok(Array.isArray(items[0].hueStops) && items[0].hueStops.length >= 2);
  assert.ok(Array.isArray(items[1].hueStops) && items[1].hueStops.length >= 2);
  assert.notDeepEqual(items[0].hueStops, items[1].hueStops);
  assert.notEqual(items[0].phaseOffset, items[1].phaseOffset);
});

test("distinctPaletteMap assigns collision-free bands and desynced phases even when agents share identical accents", () => {
  const sharedAccentRoster = [
    { id: "agent-a", name: "Alpha", accent: "#38bdf8", studio: { active: true, title: "Task A" } },
    { id: "agent-b", name: "Beta", accent: "#38bdf8", studio: { active: true, title: "Task B" } },
    { id: "agent-c", name: "Gamma", accent: "#38bdf8", studio: { active: true, title: "Task C" } },
    { id: "agent-d", name: "Delta", accent: "#38bdf8", studio: { active: true, title: "Task D" } },
  ];

  const palettes = distinctPaletteMap(sharedAccentRoster);
  const centers = new Set(sharedAccentRoster.map((p) => palettes.get(p.id)?.[0]));
  assert.equal(centers.size, 4, "all 4 agents with identical default accent must get distinct palette bands");

  // Order-independence: reversed roster yields the exact same band per agent ID
  const reversed = distinctPaletteMap([...sharedAccentRoster].reverse());
  for (const p of sharedAccentRoster) {
    assert.deepEqual(palettes.get(p.id), reversed.get(p.id));
  }

  // Active strip items carry distinct bands and distinct phase offsets
  const items = buildStudioStripItems(sharedAccentRoster);
  const itemBandCenters = new Set(items.map((item) => item.hueStops[0]));
  const itemOffsets = new Set(items.map((item) => item.phaseOffset));
  assert.equal(itemBandCenters.size, 4);
  assert.equal(itemOffsets.size, 4);
  for (const item of items) {
    assert.ok(item.phaseOffset >= 0 && item.phaseOffset < 23);
  }
});

test("accentHueDegrees, stableHash, paletteStops, and sampleHue wrap cleanly around 0/360°", () => {
  assert.equal(accentHueDegrees("#808080"), null);
  assert.equal(accentHueDegrees("#18181b"), null);
  assert.equal(accentHueDegrees("#e5e7eb"), null);
  assert.equal(accentHueDegrees("bad"), null);
  const cyanHue = accentHueDegrees("#38bdf8");
  assert.ok(cyanHue !== null && Math.abs(cyanHue - 199) < 2);

  assert.notEqual(stableHash("agent-a"), stableHash("agent-b"));
  assert.equal(phaseOffset(""), 0);
  assert.equal(phaseOffset(null), 0);

  // Coral band [12, 354, 30, 12] must interpolate across 0°/360° (never through green 180°)
  const coralBand = AGENT_PALETTE_BANDS[2];
  for (let t = 0; t <= 28; t += 0.5) {
    const h = sampleHue(t, coralBand);
    assert.ok(h >= 353.5 || h <= 30.5, `expected coral hue near 0°, got ${h} at t=${t}`);
  }

  // Single-agent fallback respects saturated accent and falls back to hash for neutral accents
  assert.deepEqual(paletteStops("neutral-1", "#38bdf8"), AGENT_PALETTE_BANDS[0]);
  assert.ok(AGENT_PALETTE_BANDS.includes(paletteStops("neutral-1", "#808080")));
});

test("syncBackchannelTopChrome tracks active studio strip state, inset clearance, and bottom scroll pin", () => {
  const attrs = new Map();
  const styles = new Map();
  const stage = {
    setAttribute: (k, v) => attrs.set(k, String(v)),
    getAttribute: (k) => attrs.get(k) ?? null,
    style: {
      setProperty: (k, v) => styles.set(k, String(v)),
      removeProperty: (k) => styles.delete(k),
    },
  };

  // Active strip with measured top chrome height pins user at bottom and sets exact inset
  const scrollAtBottom = { scrollHeight: 800, scrollTop: 390, clientHeight: 400 };
  const activeRes = syncBackchannelTopChrome(true, {
    stage,
    topChrome: { getBoundingClientRect: () => ({ height: 94.4 }) },
    scroll: scrollAtBottom,
  });
  assert.equal(attrs.get("data-studio-strip-active"), "true");
  assert.equal(styles.get("--bc-top-inset"), `${94 + BC_TOP_CLEARANCE_GAP_PX}px`);
  assert.equal(activeRes.appliedInset, `${94 + BC_TOP_CLEARANCE_GAP_PX}px`);
  assert.equal(scrollAtBottom.scrollTop, 800);

  // Scrolled up mid-thread must not yank scrollTop to bottom when strip collapses
  const scrollMid = { scrollHeight: 1200, scrollTop: 220, clientHeight: 400 };
  syncBackchannelTopChrome(false, {
    stage,
    topChrome: { offsetHeight: 48 },
    scroll: scrollMid,
  });
  assert.equal(attrs.get("data-studio-strip-active"), "false");
  assert.equal(styles.get("--bc-top-inset"), `${48 + BC_TOP_CLEARANCE_GAP_PX}px`);
  assert.equal(scrollMid.scrollTop, 220);

  // Hidden/unlaid-out stage clears inline override so pure CSS fallback applies
  syncBackchannelTopChrome(true, {
    stage,
    topChrome: { getBoundingClientRect: () => ({ height: 0 }) },
    scroll: scrollMid,
  });
  assert.equal(styles.has("--bc-top-inset"), false);
});

test("formatTasksTriggerSummary computes compact count, tone precedence, and tooltip summary", () => {
  assert.deepEqual(formatTasksTriggerSummary([]), {
    count: 0,
    tone: "idle",
    title: "Room tasks",
  });

  assert.deepEqual(
    formatTasksTriggerSummary([
      { id: 1, status: "done" },
      { id: 2, status: "triage" },
      { id: 3, status: "active", studio_live: true },
    ]),
    {
      count: 2,
      tone: "live",
      title: "Tasks · 2 open · 1 live",
    }
  );

  assert.deepEqual(
    formatTasksTriggerSummary([
      { id: 1, status: "active", studio_live: true },
      { id: 2, status: "active", is_stale_claim: true },
    ]),
    {
      count: 2,
      tone: "stale",
      title: "Tasks · 2 open · 1 live · 1 stale",
    }
  );
});
