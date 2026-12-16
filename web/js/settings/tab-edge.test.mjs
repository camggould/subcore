import assert from "node:assert/strict";
import test from "node:test";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import {
  DEFAULT_FRICTION_SPAN_PX,
  EDGE_EPSILON_PX,
  MAX_EDGE_BLUR_PX,
  MAX_EDGE_SHIFT_PX,
  applyTabEdgeState,
  bindTabBarEdgeFriction,
  computeFrictionCurve,
  computeTabEdgeState,
} from "./tab-edge.js";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const WEB_DIR = path.resolve(__dirname, "..", "..");

test("computeFrictionCurve stays 0 at rest within epsilon and ramps monotonically to 1", () => {
  assert.equal(computeFrictionCurve(0), 0);
  assert.equal(computeFrictionCurve(-10), 0);
  assert.equal(computeFrictionCurve(EDGE_EPSILON_PX), 0);

  const quarter = computeFrictionCurve(8);
  const half = computeFrictionCurve(14.5);
  const threeQuarter = computeFrictionCurve(21);
  const full = computeFrictionCurve(DEFAULT_FRICTION_SPAN_PX);
  const beyond = computeFrictionCurve(120);

  assert.ok(quarter > 0 && quarter < half, `expected 0 < ${quarter} < ${half}`);
  assert.ok(half < threeQuarter && threeQuarter < full, `expected ${half} < ${threeQuarter} < ${full}`);
  assert.equal(full, 1);
  assert.equal(beyond, 1);

  // Ease-out cubic yields > 0.5 at midpoint (t = 0.5 -> 0.875), mimicking tactile pull-off resistance.
  assert.equal(half, 0.875);
});

test("computeTabEdgeState returns inert zeroed veils when all tabs fit without horizontal overflow", () => {
  const fit = computeTabEdgeState({ scrollLeft: 0, scrollWidth: 360, clientWidth: 640 });
  assert.deepEqual(fit, {
    overflow: false,
    leftDistance: 0,
    rightDistance: 0,
    leftOpacity: 0,
    rightOpacity: 0,
    leftBlurPx: 0,
    rightBlurPx: 0,
    leftShiftPx: -MAX_EDGE_SHIFT_PX,
    rightShiftPx: MAX_EDGE_SHIFT_PX,
    hasLeft: false,
    hasRight: false,
  });

  // Sub-pixel rounding overflow (<= EDGE_EPSILON_PX) stays cleanly inactive.
  const subpixel = computeTabEdgeState({ scrollLeft: 0, scrollWidth: 320.8, clientWidth: 320 });
  assert.equal(subpixel.overflow, false);
  assert.equal(subpixel.leftOpacity, 0);
  assert.equal(subpixel.rightOpacity, 0);
});

test("computeTabEdgeState tracks start, mid-scroll, friction zone, and end boundaries symmetrically", () => {
  const atStart = computeTabEdgeState({ scrollLeft: 0, scrollWidth: 440, clientWidth: 300 });
  assert.equal(atStart.overflow, true);
  assert.equal(atStart.leftOpacity, 0);
  assert.equal(atStart.rightOpacity, 1);
  assert.equal(atStart.leftBlurPx, 0);
  assert.equal(atStart.rightBlurPx, MAX_EDGE_BLUR_PX);
  assert.equal(atStart.leftShiftPx, -MAX_EDGE_SHIFT_PX);
  assert.equal(atStart.rightShiftPx, 0);
  assert.equal(atStart.hasLeft, false);
  assert.equal(atStart.hasRight, true);

  const mid = computeTabEdgeState({ scrollLeft: 70, scrollWidth: 440, clientWidth: 300 });
  assert.equal(mid.leftOpacity, 1);
  assert.equal(mid.rightOpacity, 1);
  assert.equal(mid.leftShiftPx, 0);
  assert.equal(mid.rightShiftPx, 0);
  assert.equal(mid.hasLeft, true);
  assert.equal(mid.hasRight, true);

  const nearEnd = computeTabEdgeState({ scrollLeft: 130, scrollWidth: 440, clientWidth: 300 });
  assert.equal(nearEnd.leftOpacity, 1);
  assert.ok(nearEnd.rightOpacity > 0 && nearEnd.rightOpacity < 1);
  assert.ok(nearEnd.rightBlurPx > 0 && nearEnd.rightBlurPx < MAX_EDGE_BLUR_PX);
  assert.ok(nearEnd.rightShiftPx > 0 && nearEnd.rightShiftPx < MAX_EDGE_SHIFT_PX);

  const atEnd = computeTabEdgeState({ scrollLeft: 140, scrollWidth: 440, clientWidth: 300 });
  assert.equal(atEnd.leftOpacity, 1);
  assert.equal(atEnd.rightOpacity, 0);
  assert.equal(atEnd.hasLeft, true);
  assert.equal(atEnd.hasRight, false);
});

test("applyTabEdgeState writes CSS custom properties and semantic data attributes", () => {
  const props = new Map();
  const attrs = new Map();
  const wrapEl = {
    style: { setProperty: (k, v) => props.set(k, v) },
    setAttribute: (k, v) => attrs.set(k, v),
  };

  const state = computeTabEdgeState({ scrollLeft: 14.5, scrollWidth: 420, clientWidth: 300 });
  applyTabEdgeState(wrapEl, state);

  assert.equal(props.get("--subnav-edge-left"), "0.875");
  assert.equal(props.get("--subnav-edge-right"), "1");
  assert.equal(props.get("--subnav-edge-blur-left"), "5.25px");
  assert.equal(props.get("--subnav-edge-blur-right"), "6px");
  assert.equal(props.get("--subnav-edge-shift-left"), "-0.75px");
  assert.equal(props.get("--subnav-edge-shift-right"), "0px");
  assert.equal(attrs.get("data-edge-left"), "true");
  assert.equal(attrs.get("data-edge-right"), "true");
  assert.equal(attrs.get("data-edge-overflow"), "true");
});

test("bindTabBarEdgeFriction reacts to scroll, resize, revealTab, and cleans up on destroy", () => {
  const listeners = new Map();
  const winListeners = new Map();
  const props = new Map();
  const attrs = new Map();
  let roCallback = null;
  let roDisconnected = false;

  const wrapEl = {
    style: { setProperty: (k, v) => props.set(k, v) },
    setAttribute: (k, v) => attrs.set(k, v),
  };
  const scrollerEl = {
    scrollLeft: 0,
    scrollWidth: 460,
    clientWidth: 300,
    addEventListener: (ev, fn) => listeners.set(ev, fn),
    removeEventListener: (ev, fn) => {
      if (listeners.get(ev) === fn) listeners.delete(ev);
    },
  };
  const fakeWin = {
    addEventListener: (ev, fn) => winListeners.set(ev, fn),
    removeEventListener: (ev, fn) => {
      if (winListeners.get(ev) === fn) winListeners.delete(ev);
    },
    matchMedia: () => ({ matches: false }),
  };
  class FakeResizeObserver {
    constructor(cb) {
      roCallback = cb;
    }
    observe() {}
    disconnect() {
      roDisconnected = true;
    }
  }

  const controller = bindTabBarEdgeFriction(wrapEl, scrollerEl, {
    window: fakeWin,
    ResizeObserver: FakeResizeObserver,
    requestAnimationFrame: (cb) => {
      cb();
      return 1;
    },
    cancelAnimationFrame: () => {},
  });

  // Initial sync at scrollLeft = 0 -> right edge active, left inactive.
  assert.equal(attrs.get("data-edge-left"), "false");
  assert.equal(attrs.get("data-edge-right"), "true");

  // Simulate scroll to mid-track.
  scrollerEl.scrollLeft = 80;
  listeners.get("scroll")();
  assert.equal(attrs.get("data-edge-left"), "true");
  assert.equal(attrs.get("data-edge-right"), "true");

  // revealTab invokes scrollIntoView with smooth inline nearest when overflowing.
  let scrollIntoViewArg = null;
  controller.revealTab({ scrollIntoView: (arg) => { scrollIntoViewArg = arg; } });
  assert.deepEqual(scrollIntoViewArg, { behavior: "smooth", block: "nearest", inline: "nearest" });

  // Resize wider so all tabs fit -> both edges clear.
  scrollerEl.clientWidth = 500;
  scrollerEl.scrollLeft = 0;
  roCallback();
  assert.equal(attrs.get("data-edge-overflow"), "false");
  assert.equal(props.get("--subnav-edge-left"), "0");
  assert.equal(props.get("--subnav-edge-right"), "0");

  controller.destroy();
  assert.equal(listeners.size, 0);
  assert.equal(winListeners.size, 0);
  assert.equal(roDisconnected, true);
});

test("Settings subnav markup and CSS re-layer shared .edge-blur-fade veils cleanly", () => {
  const html = fs.readFileSync(path.join(WEB_DIR, "index.html"), "utf8");
  const settingsCss = fs.readFileSync(path.join(WEB_DIR, "settings.css"), "utf8");

  assert.match(
    html,
    /class="settings-subnav-wrap"[\s\S]*?class="edge-blur-fade edge-blur-fade-left settings-subnav-edge settings-subnav-edge-left" aria-hidden="true"[\s\S]*?class="settings-subnav" role="tablist"[\s\S]*?class="edge-blur-fade edge-blur-fade-right settings-subnav-edge settings-subnav-edge-right" aria-hidden="true"/,
  );
  assert.match(settingsCss, /\.settings-subnav-wrap\s*\{[\s\S]*?overflow-x:\s*clip;/);
  assert.match(settingsCss, /\.settings-subnav\s*\{[\s\S]*?z-index:\s*1;[\s\S]*?overflow-x:\s*auto;/);
  assert.match(settingsCss, /\.settings-subnav-edge\s*\{[\s\S]*?z-index:\s*2;[\s\S]*?--edge-fade-color:\s*var\(--sc-bg\);/);
  assert.match(settingsCss, /\.settings-subnav-edge-left\s*\{[\s\S]*?opacity:\s*var\(--subnav-edge-left,\s*0\);/);
  assert.match(settingsCss, /\.settings-subnav-edge-right\s*\{[\s\S]*?opacity:\s*var\(--subnav-edge-right,\s*0\);/);
  // Continuous rAF-driven curve tracks scroll frame-for-frame without CSS transition lag.
  const edgeRule = settingsCss.match(/\.settings-subnav-edge\s*\{[^}]*\}/s)?.[0] || "";
  assert.doesNotMatch(edgeRule, /\btransition\s*:/);
});
