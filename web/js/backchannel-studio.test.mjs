import test from "node:test";
import assert from "node:assert/strict";
import {
  buildPresenceLayout,
  prioritizeParticipants,
  resolveStudioTaskTitle,
} from "./backchannel-studio.js";
import {
  BC_TOP_CLEARANCE_GAP_PX,
  buildStudioStripItems,
  syncBackchannelTopChrome,
} from "./backchannel-studio-strip.js";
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
});

test("buildPresenceLayout keeps header avatar strip free of expanded studio pills", () => {
  const participants = [
    { id: "agent-idle", name: "Idle", studio: { active: false } },
    { id: "agent-live", name: "Live", studio: { active: false } },
    {
      id: "agent-studio",
      name: "Builder",
      studio: { active: true, title: "Slim Cards", step: 2, max_steps: 8 },
    },
  ];
  const activeMap = new Map([["agent-live", { agent_id: "agent-live", label: "Thinking…" }]]);

  const ordered = prioritizeParticipants(participants, activeMap);
  assert.deepEqual(
    ordered.map((p) => p.id),
    ["agent-studio", "agent-live", "agent-idle"]
  );

  const layout = buildPresenceLayout(participants, activeMap);
  assert.equal(layout.studioCount, 1);
  assert.equal(layout.liveCount, 1);
  assert.equal(layout.showExpandedStudioDesktop, false);
  assert.equal(layout.showExpandedStudioMobile, false);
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
