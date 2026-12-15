import assert from "node:assert/strict";
import test from "node:test";
import {
  describeConnection,
  escapeConnHtml,
  getActivePermission,
  getPermissionOptions,
  groupConnections,
  hasSetupFields,
  summarizeActiveCount,
} from "./meta.js";

test("groupConnections orders agent before host and appends custom categories", () => {
  const items = [
    { id: "room_lights", category: "host", enabled: true, status: "connected" },
    { id: "custom_tool", category: "plugins", enabled: false, status: "off" },
    { id: "bluesky", category: "agent", enabled: true, status: "unconfigured" },
    { id: "web_discovery", category: "agent", enabled: false, status: "off" },
  ];

  const groups = groupConnections(items, { agentName: "Companion" });
  assert.deepEqual(
    groups.map((g) => g.key),
    ["agent", "host", "plugins"],
  );
  assert.equal(groups[0].title, "Agent");
  assert.equal(groups[0].scope, "Companion");
  assert.equal(groups[0].activeCount, 1);
  assert.equal(groups[0].totalCount, 2);
  assert.equal(groups[1].title, "Host & Room");
  assert.equal(groups[1].activeCount, 1);
  assert.equal(groups[2].title, "Plugins");
  assert.equal(groups[2].activeCount, 0);
});

test("getPermissionOptions reflects supports_autonomous capability", () => {
  const full = getPermissionOptions({ supports_autonomous: true });
  assert.deepEqual(
    full.map((o) => o.value),
    ["off", "read_only", "ask", "autonomous"],
  );

  const readOnly = getPermissionOptions({ supports_autonomous: false });
  assert.deepEqual(
    readOnly.map((o) => o.value),
    ["off", "read_only"],
  );
});

test("getActivePermission normalizes disabled and missing permissions", () => {
  assert.equal(getActivePermission({ enabled: false, permission: "autonomous" }), "off");
  assert.equal(getActivePermission({ enabled: true, permission: "" }), "read_only");
  assert.equal(getActivePermission({ enabled: true, permission: "ask" }), "ask");
});

test("describeConnection distinguishes off, unconfigured, offline, and connected", () => {
  assert.deepEqual(
    describeConnection({
      enabled: false,
      status: "off",
      summary: "Social feed",
      status_detail: "Disabled",
    }),
    { detail: "Social feed", stateNote: "", stateTone: "" },
  );

  assert.deepEqual(
    describeConnection({
      enabled: true,
      status: "unconfigured",
      summary: "Social feed",
      status_detail: "Missing handle",
    }),
    { detail: "Missing handle", stateNote: "Needs setup", stateTone: "is-warn" },
  );

  assert.deepEqual(
    describeConnection({
      enabled: true,
      status: "offline",
      summary: "Camera",
      status_detail: "Camera paused",
    }),
    { detail: "Camera paused", stateNote: "Offline", stateTone: "is-muted" },
  );

  assert.deepEqual(
    describeConnection({
      enabled: true,
      status: "connected",
      summary: "Web",
      status_detail: "Active web foraging",
    }),
    { detail: "Active web foraging", stateNote: "", stateTone: "" },
  );
});

test("hasSetupFields detects known configurable IDs and dynamic field objects", () => {
  assert.equal(hasSetupFields({ id: "bluesky", fields: {} }), true);
  assert.equal(hasSetupFields({ id: "custom", fields: { api_url: "https://example.com" } }), true);
  assert.equal(hasSetupFields({ id: "web_discovery", fields: {} }), false);
});

test("summarizeActiveCount and escapeConnHtml handle edge cases", () => {
  assert.equal(summarizeActiveCount([]), "");
  assert.equal(
    summarizeActiveCount([
      { enabled: true, status: "connected" },
      { enabled: false, status: "off" },
      { enabled: true, status: "unconfigured" },
    ]),
    "2 of 3 active",
  );
  assert.equal(
    escapeConnHtml(`<script>"a"&'b'</script>`),
    "&lt;script&gt;&quot;a&quot;&amp;&#39;b&#39;&lt;/script&gt;",
  );
});
