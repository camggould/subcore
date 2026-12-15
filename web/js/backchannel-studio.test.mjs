import test from "node:test";
import assert from "node:assert/strict";
import {
  buildPresenceLayout,
  prioritizeParticipants,
  resolveStudioTaskTitle,
} from "./backchannel-studio.js";
import { buildStudioStripItems } from "./backchannel-studio-strip.js";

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
