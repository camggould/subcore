// Dynamic horizontal scroll-edge detection & tactile-friction opacity controller for tab bars.

export const DEFAULT_FRICTION_SPAN_PX = 28;
export const EDGE_EPSILON_PX = 1;
export const MAX_EDGE_BLUR_PX = 6;
export const MAX_EDGE_SHIFT_PX = 6;

function clamp(value, min, max) {
  return Math.min(max, Math.max(min, value));
}

function round3(value) {
  return Math.round(value * 1000) / 1000;
}

function safeMetric(value) {
  const num = Number(value);
  return Number.isFinite(num) && num > 0 ? num : 0;
}

/**
 * Nonlinear damped ease-out cubic friction curve across [EDGE_EPSILON_PX, frictionSpan].
 * Yields 0 at rest against an edge and rises briskly with smooth resistance as content crosses.
 */
export function computeFrictionCurve(distancePx, frictionSpan = DEFAULT_FRICTION_SPAN_PX) {
  const dist = safeMetric(distancePx);
  if (dist <= EDGE_EPSILON_PX) return 0;
  const span = Math.max(1, safeMetric(frictionSpan) - EDGE_EPSILON_PX);
  const t = clamp((dist - EDGE_EPSILON_PX) / span, 0, 1);
  return round3(1 - (1 - t) ** 3);
}

/**
 * Computes layered edge veil opacity, blur, and micro-translation from horizontal scroll geometry.
 */
export function computeTabEdgeState({
  scrollLeft = 0,
  scrollWidth = 0,
  clientWidth = 0,
  frictionSpan = DEFAULT_FRICTION_SPAN_PX,
  maxBlurPx = MAX_EDGE_BLUR_PX,
  maxShiftPx = MAX_EDGE_SHIFT_PX,
} = {}) {
  const sw = safeMetric(scrollWidth);
  const cw = safeMetric(clientWidth);
  const maxScroll = Math.max(0, sw - cw);
  const blurCap = safeMetric(maxBlurPx);
  const shiftCap = safeMetric(maxShiftPx);

  if (maxScroll <= EDGE_EPSILON_PX) {
    return {
      overflow: false,
      leftDistance: 0,
      rightDistance: 0,
      leftOpacity: 0,
      rightOpacity: 0,
      leftBlurPx: 0,
      rightBlurPx: 0,
      leftShiftPx: round3(-shiftCap),
      rightShiftPx: round3(shiftCap),
      hasLeft: false,
      hasRight: false,
    };
  }

  const leftDistance = clamp(safeMetric(scrollLeft), 0, maxScroll);
  const rightDistance = Math.max(0, maxScroll - leftDistance);
  const leftOpacity = computeFrictionCurve(leftDistance, frictionSpan);
  const rightOpacity = computeFrictionCurve(rightDistance, frictionSpan);

  return {
    overflow: true,
    leftDistance: round3(leftDistance),
    rightDistance: round3(rightDistance),
    leftOpacity,
    rightOpacity,
    leftBlurPx: round3(leftOpacity * blurCap),
    rightBlurPx: round3(rightOpacity * blurCap),
    leftShiftPx: round3((leftOpacity - 1) * shiftCap),
    rightShiftPx: round3((1 - rightOpacity) * shiftCap),
    hasLeft: leftOpacity > 0,
    hasRight: rightOpacity > 0,
  };
}

/**
 * Applies computed edge-friction tokens and semantic data attributes onto the tab-bar wrapper.
 */
export function applyTabEdgeState(wrapEl, edgeState) {
  if (!wrapEl || !edgeState) return edgeState;
  const style = wrapEl.style;
  if (style && typeof style.setProperty === "function") {
    style.setProperty("--subnav-edge-left", String(edgeState.leftOpacity));
    style.setProperty("--subnav-edge-right", String(edgeState.rightOpacity));
    style.setProperty("--subnav-edge-blur-left", `${edgeState.leftBlurPx}px`);
    style.setProperty("--subnav-edge-blur-right", `${edgeState.rightBlurPx}px`);
    style.setProperty("--subnav-edge-shift-left", `${edgeState.leftShiftPx}px`);
    style.setProperty("--subnav-edge-shift-right", `${edgeState.rightShiftPx}px`);
  }
  if (typeof wrapEl.setAttribute === "function") {
    wrapEl.setAttribute("data-edge-left", edgeState.hasLeft ? "true" : "false");
    wrapEl.setAttribute("data-edge-right", edgeState.hasRight ? "true" : "false");
    wrapEl.setAttribute("data-edge-overflow", edgeState.overflow ? "true" : "false");
  }
  return edgeState;
}

/**
 * Binds passive scroll + ResizeObserver listeners to keep layered edge veils synchronized.
 */
export function bindTabBarEdgeFriction(wrapEl, scrollerEl, opts = {}) {
  if (!wrapEl || !scrollerEl) {
    return { update: () => null, revealTab: () => {}, destroy: () => {} };
  }

  const frictionSpan = opts.frictionSpan ?? DEFAULT_FRICTION_SPAN_PX;
  const win = opts.window ?? globalThis.window;
  const raf =
    opts.requestAnimationFrame ??
    (typeof globalThis.requestAnimationFrame === "function"
      ? (cb) => globalThis.requestAnimationFrame(cb)
      : null);
  const cancelRaf =
    opts.cancelAnimationFrame ??
    (typeof globalThis.cancelAnimationFrame === "function"
      ? (id) => globalThis.cancelAnimationFrame(id)
      : null);

  let rafId = null;
  let scheduled = false;
  let destroyed = false;

  const update = () => {
    if (destroyed) return null;
    const state = computeTabEdgeState({
      scrollLeft: scrollerEl.scrollLeft,
      scrollWidth: scrollerEl.scrollWidth,
      clientWidth: scrollerEl.clientWidth,
      frictionSpan,
    });
    return applyTabEdgeState(wrapEl, state);
  };

  const scheduleUpdate = () => {
    if (destroyed) return;
    if (!raf) {
      update();
      return;
    }
    if (scheduled) return;
    scheduled = true;
    const id = raf(() => {
      scheduled = false;
      rafId = null;
      update();
    });
    if (scheduled) rafId = id;
  };

  const revealTab = (tabEl) => {
    if (destroyed || !tabEl || typeof tabEl.scrollIntoView !== "function") return;
    if (safeMetric(scrollerEl.scrollWidth) <= safeMetric(scrollerEl.clientWidth) + EDGE_EPSILON_PX) {
      update();
      return;
    }
    const reducedMotion = Boolean(win?.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches);
    try {
      tabEl.scrollIntoView({
        behavior: reducedMotion ? "auto" : "smooth",
        block: "nearest",
        inline: "nearest",
      });
    } catch {
      tabEl.scrollIntoView();
    }
    scheduleUpdate();
  };

  scrollerEl.addEventListener?.("scroll", scheduleUpdate, { passive: true });
  win?.addEventListener?.("resize", scheduleUpdate, { passive: true });

  const ResizeObserverCtor = opts.ResizeObserver ?? globalThis.ResizeObserver;
  let resizeObserver = null;
  if (typeof ResizeObserverCtor === "function") {
    resizeObserver = new ResizeObserverCtor(() => scheduleUpdate());
    resizeObserver.observe(scrollerEl);
  }

  update();

  const destroy = () => {
    if (destroyed) return;
    destroyed = true;
    scheduled = false;
    if (rafId !== null && cancelRaf) {
      cancelRaf(rafId);
      rafId = null;
    }
    scrollerEl.removeEventListener?.("scroll", scheduleUpdate);
    win?.removeEventListener?.("resize", scheduleUpdate);
    resizeObserver?.disconnect?.();
  };

  return { update, revealTab, destroy };
}
