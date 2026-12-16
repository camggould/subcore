import assert from "node:assert/strict";
import test from "node:test";

import {
  buildPeerDmPreview,
  formatPeerPairTitle,
  groupPeerMessages,
  resolvePeerSide,
} from "./peer-dms-meta.js";

test("formatPeerPairTitle joins participant names cleanly with fallback", () => {
  assert.equal(
    formatPeerPairTitle([{ id: "a", name: "Alpha" }, { id: "b", name: "Beta" }]),
    "Alpha · Beta",
  );
  assert.equal(formatPeerPairTitle([], "alpha__beta"), "alpha · beta");
});

test("resolvePeerSide maps first participant left and second participant right", () => {
  const parts = [{ id: "alpha", name: "Alpha" }, { id: "beta", name: "Beta" }];
  assert.equal(resolvePeerSide({ from_id: "alpha" }, parts), "left");
  assert.equal(resolvePeerSide({ from_id: "beta" }, parts), "right");
});

test("groupPeerMessages collapses consecutive sender headers and inserts time dividers on >=10m gaps", () => {
  const parts = [{ id: "alpha", name: "Alpha" }, { id: "beta", name: "Beta" }];
  const grouped = groupPeerMessages([
    { id: 1, from_id: "alpha", content: "first", timestamp: "2026-04-01T10:00:00Z" },
    { id: 2, from_id: "alpha", content: "follow-up", timestamp: "2026-04-01T10:01:00Z" },
    { id: 3, from_id: "beta", content: "reply", timestamp: "2026-04-01T10:02:00Z" },
    { id: 4, from_id: "beta", content: "later", timestamp: "2026-04-01T10:20:00Z" },
  ], parts);

  assert.equal(grouped[0].side, "left");
  assert.equal(grouped[0].showHeader, true);
  assert.ok(grouped[0].timeDivider.length > 0);

  assert.equal(grouped[1].side, "left");
  assert.equal(grouped[1].showHeader, false);
  assert.equal(grouped[1].timeDivider, "");

  assert.equal(grouped[2].side, "right");
  assert.equal(grouped[2].showHeader, true);
  assert.equal(grouped[2].timeDivider, "");

  assert.equal(grouped[3].side, "right");
  assert.equal(grouped[3].showHeader, true);
  assert.ok(grouped[3].timeDivider.length > 0);
});

test("buildPeerDmPreview prioritizes live replying state over static snippet", () => {
  assert.deepEqual(
    buildPeerDmPreview({
      active_agents: [{ agent_id: "beta", name: "Beta" }],
      last_sender_name: "Alpha",
      last_snippet: "old snippet",
    }),
    { text: "Beta replying…", live: true },
  );
  assert.deepEqual(
    buildPeerDmPreview({
      active_agents: [],
      last_sender_name: "Alpha",
      last_snippet: "checked the audio flag",
    }),
    { text: "Alpha: checked the audio flag", live: false },
  );
  assert.deepEqual(buildPeerDmPreview({ active_agents: [] }), {
    text: "No messages yet",
    live: false,
  });
});

test("buildPeerDmPreview prefers live participant display name over stale activity name or id", () => {
  assert.deepEqual(
    buildPeerDmPreview({
      participants: [
        { id: "primary", name: "Alpha" },
        { id: "legacy_slug", name: "Nova" },
      ],
      active_agents: [{ agent_id: "legacy_slug", name: "OldName" }],
    }),
    { text: "Nova replying…", live: true },
  );
});
