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

test("Preferences > Setup uses a 1D row layout, strips single-agent name & global voice, and tucks advanced fields into a collapsed disclosure", () => {
  const html = fs.readFileSync(path.join(WEB_DIR, "index.html"), "utf8");
  const settingsCss = fs.readFileSync(path.join(WEB_DIR, "settings.css"), "utf8");

  const setupMatch = html.match(/<div data-pref-panel="setup"[\s\S]*?<div data-pref-panel="permissions"/);
  assert.ok(setupMatch, "setup panel markup should exist");
  const setupHtml = setupMatch[0];

  // Raw monospace config path, legacy single-agent name, and global voice picker removed.
  assert.equal(setupHtml.includes('id="cfgPathLabel"'), false);
  assert.equal(setupHtml.includes('id="cfgAgentName"'), false);
  assert.equal(setupHtml.includes('id="cfgVoiceSelect"'), false);
  assert.equal(setupHtml.includes('id="btnPreviewVoice"'), false);
  assert.equal(html.includes('id="obAgentName"'), false);

  // No 2D form matrix classes remain in Preferences > Setup or settings.css.
  assert.equal(setupHtml.includes("setup-grid-2"), false);
  assert.equal(setupHtml.includes("grid-cols-2"), false);
  assert.equal(settingsCss.includes(".setup-grid-2"), false);

  // All remaining primary and advanced Setup form controls remain mounted in the DOM.
  for (const id of [
    "btnOpenOnboardingFromSettings",
    "btnSaveFullConfig",
    "cfgSaveFeedback",
    "cfgUserName",
    "btnCfgTestCortex",
    "cfgCortexTestResult",
    "cfgCortexProvider",
    "cfgCortexModel",
    "cfgCortexKey",
    "cfgUpdateStatus",
    "btnCheckUpdates",
    "btnDownloadUpdate",
    "cfgLocalBuildBar",
    "cfgIosDeployBar",
    "cfgAdvancedDetails",
  ]) {
    assert.ok(setupHtml.includes(`id="${id}"`), `expected Setup panel to keep #${id}`);
  }

  // Advanced/developer controls (including Fast Voice Reflex) live inside collapsed <details id="cfgAdvancedDetails">.
  const advMatch = setupHtml.match(/<details id="cfgAdvancedDetails"[^>]*>([\s\S]*?)<\/details>\s*<\/div>\s*<div data-pref-panel="permissions"/);
  assert.ok(advMatch, "Advanced disclosure should wrap developer controls");
  assert.equal(/<details id="cfgAdvancedDetails"[^>]*\bopen\b/.test(setupHtml), false, "Advanced disclosure must default collapsed");
  const advHtml = advMatch[1];
  for (const advId of [
    "cfgCortexUrl",
    "cfgVoiceReflexToggle",
    "cfgVoiceReflexFields",
    "cfgVoiceReflexUrl",
    "cfgVoiceReflexModel",
    "cfgVjepaLabel",
    "cfgVjepaToggle",
    "cfgVjepaFields",
    "cfgVjepaUrl",
    "cfgSmallBackendLabel",
    "cfgSmallUrl",
    "cfgSmallModel",
    "cfgMockHardwareToggle",
    "cfgLat",
    "cfgLon",
    "cfgLocalBuildDetails",
    "cfgDiagnosticsList",
  ]) {
    assert.ok(advHtml.includes(`id="${advId}"`), `expected #${advId} inside Advanced disclosure`);
  }

  // 1D row layout, unified form control height, and native select reset for WebKit/Safari parity.
  assert.match(settingsCss, /\.setup-form-row\s*\{[\s\S]*?grid-template-columns:/);
  assert.match(settingsCss, /\.setup-input,\s*\.setup-select\s*\{[\s\S]*?height:\s*38px;/);
  assert.match(settingsCss, /\.setup-select\s*\{[\s\S]*?appearance:\s*none;[\s\S]*?-webkit-appearance:\s*none;/);
});
