import test from "node:test";
import assert from "node:assert/strict";
import { buildRoomPreview, resolveActivityDisplayName } from "./room-preview.js";
import { buildMultiAgentTypingModel } from "../backchannel-typing.js";

test("buildRoomPreview uses activity display name instead of internal agent_id", () => {
  const preview = buildRoomPreview({
    members: [
      { id: "primary", name: "Alpha" },
      { id: "legacy_slug", name: "Nova" },
    ],
    active_agents: [{ agent_id: "primary", name: "Alpha", label: "Thinking…" }],
    last_sender_name: "Nova",
    last_snippet: "old message",
  });
  assert.deepEqual(preview, { text: "Alpha replying…", live: true });
});

test("buildRoomPreview prefers live member display name over stale activity snapshot", () => {
  const preview = buildRoomPreview({
    members: [
      { id: "primary", name: "Alpha" },
      { id: "legacy_slug", name: "Nova" },
    ],
    active_agents: [
      { agent_id: "legacy_slug", name: "OldSlugName" },
      { agent_id: "primary", name: "" },
    ],
  });
  assert.deepEqual(preview, { text: "Nova, Alpha replying…", live: true });
});

test("resolveActivityDisplayName falls back cleanly when member list is absent", () => {
  assert.equal(resolveActivityDisplayName({ agent_id: "primary", name: "Alpha" }, []), "Alpha");
  assert.equal(resolveActivityDisplayName({ agent_id: "primary" }, []), "primary");
});

test("buildRoomPreview handles idle rooms with snippet or member count", () => {
  assert.deepEqual(
    buildRoomPreview({
      members: [{ id: "primary", name: "Alpha" }],
      active_agents: [],
      last_sender_name: "Alpha",
      last_snippet: "all green",
    }),
    { text: "Alpha: all green", live: false },
  );
  assert.deepEqual(
    buildRoomPreview({ members: [{ id: "primary", name: "Alpha" }], active_agents: [] }),
    { text: "1 agent", live: false },
  );
  assert.deepEqual(buildRoomPreview({ members: [], active_agents: [] }), {
    text: "Empty room",
    live: false,
  });
});

test("buildMultiAgentTypingModel prefers live participant display name over stale activity name", () => {
  const model = buildMultiAgentTypingModel(
    [{ agent_id: "legacy_slug", name: "OldSlugName", label: "Thinking…" }],
    [{ id: "legacy_slug", name: "Nova", accent: "#34d399" }],
  );
  assert.ok(model);
  assert.equal(model.agents[0].name, "Nova");
  assert.equal(model.nameParts[0].text, "Nova");
});
