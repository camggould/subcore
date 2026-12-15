import assert from "node:assert/strict";
import test from "node:test";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import {
  DEFAULT_PREFERENCE_SECTION,
  DEFAULT_SETTINGS_TAB,
  PREFERENCE_SECTIONS,
  SETTINGS_TABS,
  createSettingsState,
  hasBlockingOverlayOpen,
  isPreferenceSection,
  isSettingsTab,
  resolveSettingsRoute,
} from "./state.js";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const WEB_DIR = path.resolve(__dirname, "..", "..");

test("settings tabs and preference sections define the expected 3-tab structure", () => {
  assert.deepEqual(
    SETTINGS_TABS.map((t) => t.id),
    ["preferences", "appearance", "connections"],
  );
  assert.deepEqual(
    PREFERENCE_SECTIONS.map((s) => s.id),
    ["setup", "permissions", "checkins", "shortcuts", "learning"],
  );
  assert.equal(isSettingsTab("appearance"), true);
  assert.equal(isSettingsTab("setup"), false);
  assert.equal(isPreferenceSection("permissions"), true);
  assert.equal(isPreferenceSection("connections"), false);
});

test("resolveSettingsRoute maps top-level tabs and deep-linked preference sections", () => {
  assert.deepEqual(resolveSettingsRoute("preferences", "shortcuts"), {
    tab: "preferences",
    section: "shortcuts",
  });
  assert.deepEqual(resolveSettingsRoute("appearance", "checkins"), {
    tab: "appearance",
    section: "checkins",
  });
  assert.deepEqual(resolveSettingsRoute("connections", "setup"), {
    tab: "connections",
    section: "setup",
  });
  assert.deepEqual(resolveSettingsRoute("permissions", "setup"), {
    tab: "preferences",
    section: "permissions",
  });
  assert.deepEqual(resolveSettingsRoute("unknown", "invalid"), {
    tab: DEFAULT_SETTINGS_TAB,
    section: DEFAULT_PREFERENCE_SECTION,
  });
});

test("createSettingsState initializes cleanly from defaults and deep links", () => {
  assert.deepEqual(createSettingsState(), {
    open: false,
    tab: "preferences",
    section: "setup",
  });
  assert.deepEqual(createSettingsState({ open: true, tab: "connections" }), {
    open: true,
    tab: "connections",
    section: "setup",
  });
  assert.deepEqual(createSettingsState({ open: true, tab: "shortcuts" }), {
    open: true,
    tab: "preferences",
    section: "shortcuts",
  });
});

test("hasBlockingOverlayOpen detects visible child modals so Escape dismisses top-most first", () => {
  const hiddenEl = { classList: { contains: (c) => c === "hidden" } };
  const visibleEl = { classList: { contains: () => false } };

  const noneOpenDoc = { getElementById: () => hiddenEl };
  assert.equal(hasBlockingOverlayOpen(noneOpenDoc), false);

  const connModalDoc = {
    getElementById: (id) => (id === "connectionSetupModal" ? visibleEl : hiddenEl),
  };
  assert.equal(hasBlockingOverlayOpen(connModalDoc), true);
  assert.equal(hasBlockingOverlayOpen(null), false);
});

test("sidebar cleanup, full-screen settings markup, and traffic-light-clear toggle invariants hold", () => {
  const html = fs.readFileSync(path.join(WEB_DIR, "index.html"), "utf8");
  const inboxCss = fs.readFileSync(path.join(WEB_DIR, "inbox.css"), "utf8");
  const settingsCss = fs.readFileSync(path.join(WEB_DIR, "settings.css"), "utf8");

  // Theme toggle removed from sidebar chrome; lives inside Appearance tab.
  assert.equal(html.includes('id="btnThemeToggle"'), false);
  assert.match(html, /data-settings-panel="appearance"[\s\S]*data-set-theme="dark"[\s\S]*data-set-theme="light"/);

  // Sidebar simplified: Add, Search, Chats + filters, single Settings entry (no Connect/Prefs split).
  assert.equal(html.includes('id="railConnectionsBtn"'), false);
  assert.match(html, /id="btnInboxCompose"/);
  assert.match(html, /id="inboxSearchInput"/);
  assert.match(html, /id="inboxTabInbox"/);
  assert.match(html, /id="inboxTabPeers"/);
  assert.match(html, /id="railSettingsBtn"[\s\S]*?>Settings</);

  // Full-screen Settings view contains Preferences, Appearance, and Connections tabs.
  assert.match(html, /id="settingsView"/);
  assert.match(html, /data-settings-tab="preferences"/);
  assert.match(html, /data-settings-tab="appearance"/);
  assert.match(html, /data-settings-tab="connections"/);
  assert.match(html, /data-settings-panel="connections"[\s\S]*id="connectionsGroups"/);
  assert.equal(html.includes('id="settingsModal"'), false);
  assert.equal(html.includes('id="connectionsStageView"'), false);

  // Sidebar collapse button positioned at right side of rail when expanded, clear of traffic lights.
  assert.match(inboxCss, /#btnSidebarToggle\s*\{[\s\S]*?var\(--sc-rail-width\)/);
  assert.match(inboxCss, /--sc-collapsed-toggle-left:\s*(9[2-9]|1[0-4][0-9])px/);
  assert.match(settingsCss, /#settingsView\s*\{[\s\S]*?position:\s*fixed;[\s\S]*?inset:\s*0;/);
});
