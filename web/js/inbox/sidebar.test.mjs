import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import {
  DESKTOP_BREAKPOINT_PX,
  SIDEBAR_STORAGE_KEY,
  applySidebarLayout,
  computeSidebarLayoutState,
  isDesktopViewport,
  loadSidebarCollapsed,
  saveSidebarCollapsed,
} from "./sidebar.js";

function makeMemoryStorage(initial = {}) {
  const map = new Map(Object.entries(initial));
  return {
    getItem: (k) => (map.has(k) ? map.get(k) : null),
    setItem: (k, v) => { map.set(k, String(v)); },
  };
}

function makeFakeElement() {
  const attrs = new Map();
  const classes = new Set();
  return {
    attrs,
    classes,
    inert: false,
    title: "",
    setAttribute(k, v) { attrs.set(k, String(v)); },
    getAttribute(k) { return attrs.has(k) ? attrs.get(k) : null; },
    removeAttribute(k) { attrs.delete(k); },
    classList: {
      add: (c) => classes.add(c),
      remove: (c) => classes.delete(c),
      contains: (c) => classes.has(c),
      toggle: (c, force) => {
        if (force === undefined) {
          if (classes.has(c)) classes.delete(c);
          else classes.add(c);
        } else if (force) {
          classes.add(c);
        } else {
          classes.delete(c);
        }
      },
    },
  };
}

test("loadSidebarCollapsed and saveSidebarCollapsed persist safely", () => {
  const store = makeMemoryStorage();
  assert.equal(loadSidebarCollapsed(store), false);

  saveSidebarCollapsed(true, store);
  assert.equal(store.getItem(SIDEBAR_STORAGE_KEY), "1");
  assert.equal(loadSidebarCollapsed(store), true);

  saveSidebarCollapsed(false, store);
  assert.equal(store.getItem(SIDEBAR_STORAGE_KEY), "0");
  assert.equal(loadSidebarCollapsed(store), false);

  assert.equal(
    loadSidebarCollapsed(makeMemoryStorage({ [SIDEBAR_STORAGE_KEY]: "true" })),
    true,
  );
  assert.equal(
    loadSidebarCollapsed(makeMemoryStorage({ [SIDEBAR_STORAGE_KEY]: "garbage" })),
    false,
  );

  const throwingStore = {
    getItem() { throw new Error("blocked"); },
    setItem() { throw new Error("blocked"); },
  };
  assert.equal(loadSidebarCollapsed(throwingStore), false);
  assert.doesNotThrow(() => saveSidebarCollapsed(true, throwingStore));
});

test("computeSidebarLayoutState respects desktop breakpoint and mobile safety", () => {
  assert.equal(isDesktopViewport(DESKTOP_BREAKPOINT_PX), true);
  assert.equal(isDesktopViewport(DESKTOP_BREAKPOINT_PX - 1), false);

  const desktopExpanded = computeSidebarLayoutState({ collapsed: false, viewportWidth: 1240 });
  assert.equal(desktopExpanded.effectivelyCollapsed, false);
  assert.equal(desktopExpanded.railHidden, false);
  assert.equal(desktopExpanded.toggleAriaExpanded, "true");
  assert.equal(desktopExpanded.toggleLabel, "Hide sidebar");

  const desktopCollapsed = computeSidebarLayoutState({ collapsed: true, viewportWidth: 1240 });
  assert.equal(desktopCollapsed.effectivelyCollapsed, true);
  assert.equal(desktopCollapsed.railHidden, true);
  assert.equal(desktopCollapsed.toggleAriaExpanded, "false");
  assert.equal(desktopCollapsed.toggleLabel, "Show sidebar");

  // Mobile must never inherit desktop rail-hidden/inert state even if collapsed was persisted.
  const mobileWithPersistedCollapse = computeSidebarLayoutState({ collapsed: true, viewportWidth: 390 });
  assert.equal(mobileWithPersistedCollapse.isDesktop, false);
  assert.equal(mobileWithPersistedCollapse.effectivelyCollapsed, false);
  assert.equal(mobileWithPersistedCollapse.railHidden, false);
});

test("applySidebarLayout syncs DOM attributes, inert state, and closes compose menu on collapse", () => {
  const shell = makeFakeElement();
  const body = makeFakeElement();
  const rail = makeFakeElement();
  const toggleBtn = makeFakeElement();
  const composeMenu = makeFakeElement();
  const composeBtn = makeFakeElement();
  composeBtn.setAttribute("aria-expanded", "true");

  applySidebarLayout(
    { shell, body, rail, toggleBtn, composeMenu, composeBtn },
    { collapsed: true, viewportWidth: 1024 },
  );

  assert.equal(shell.getAttribute("data-sidebar-collapsed"), "true");
  assert.equal(body.getAttribute("data-sidebar-collapsed"), "true");
  assert.equal(rail.inert, true);
  assert.equal(rail.getAttribute("aria-hidden"), "true");
  assert.equal(toggleBtn.getAttribute("aria-expanded"), "false");
  assert.equal(toggleBtn.getAttribute("aria-label"), "Show sidebar");
  assert.equal(toggleBtn.classList.contains("is-collapsed"), true);
  assert.equal(composeMenu.classList.contains("hidden"), true);
  assert.equal(composeBtn.getAttribute("aria-expanded"), "false");

  // Resizing down to mobile clears rail inert / aria-hidden while preserving persisted attribute.
  applySidebarLayout(
    { shell, body, rail, toggleBtn, composeMenu, composeBtn },
    { collapsed: true, viewportWidth: 390 },
  );
  assert.equal(rail.inert, false);
  assert.equal(rail.getAttribute("aria-hidden"), null);

  // Expanding on desktop clears collapsed state cleanly.
  applySidebarLayout(
    { shell, body, rail, toggleBtn, composeMenu, composeBtn },
    { collapsed: false, viewportWidth: 1240 },
  );
  assert.equal(shell.getAttribute("data-sidebar-collapsed"), "false");
  assert.equal(rail.inert, false);
  assert.equal(rail.getAttribute("aria-hidden"), null);
  assert.equal(toggleBtn.getAttribute("aria-expanded"), "true");
  assert.equal(toggleBtn.classList.contains("is-collapsed"), false);

  // Collapsing while focus is inside the rail shifts focus safely to the toggle button.
  const searchInput = {};
  let focusedToggle = false;
  rail.contains = (node) => node === searchInput;
  toggleBtn.focus = () => { focusedToggle = true; };
  applySidebarLayout(
    { shell, body, rail, toggleBtn, composeMenu, composeBtn },
    { collapsed: true, viewportWidth: 1240, activeElement: searchInput },
  );
  assert.equal(focusedToggle, true);
});

test("sidebar segmented selector uses padded wrapper aligned with search bar", () => {
  const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
  const html = fs.readFileSync(path.join(webRoot, "index.html"), "utf8");
  const css = fs.readFileSync(path.join(webRoot, "inbox.css"), "utf8");

  assert.match(
    html,
    /<div class="inbox-tabs-wrap">\s*<div class="inbox-rail-tabs"/,
    "expected .inbox-rail-tabs to be wrapped in .inbox-tabs-wrap so #inboxRail > * min-width cannot clip it",
  );
  assert.match(css, /\.inbox-tabs-wrap\s*\{\s*padding:\s*0\s+12px\s+8px;\s*\}/);
  assert.match(css, /#inboxRail\s*>\s*\*\s*\{\s*min-width:\s*calc\(var\(--sc-rail-width\)\s*-\s*1px\);\s*\}/);
  const tabsRule = css.match(/\.inbox-rail-tabs\s*\{[^}]*\}/);
  assert.ok(tabsRule, "expected .inbox-rail-tabs rule in inbox.css");
  assert.doesNotMatch(tabsRule[0], /\bmargin\b/, ".inbox-rail-tabs should not apply horizontal margin directly");
});
