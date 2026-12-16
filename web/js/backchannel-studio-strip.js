// Slim top-of-chat Flow Studio cards for desktop/web Backchannel.
// Mirrors iOS BackchannelFlowStudioCard: leads with task title, tap-to-open for live steps.
import {
  AGENT_PALETTE_BANDS,
  UNISON_HUE_STOPS,
  distinctPaletteMap,
  paletteStops,
  phaseOffset,
  sampleHue,
  sampleUnisonHue,
} from "./studio-palette.js";

export {
  AGENT_PALETTE_BANDS,
  UNISON_HUE_STOPS,
  distinctPaletteMap,
  paletteStops,
  phaseOffset,
  sampleHue,
  sampleUnisonHue,
};

const FRAME_INTERVAL_MS = 1000 / 15; // 15 fps cap, matching iOS TimelineView

let lastStructureSig = "";
let animRaf = null;
let animStart = 0;
let lastFrameMs = 0;
let observersWired = false;
const cardAnimMeta = new Map();

function esc(value) {
  return String(value ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

function normalizeText(raw) {
  return String(raw ?? "").replace(/\s+/g, " ").trim();
}

export function resolveStudioTaskTitle(studio) {
  if (!studio || typeof studio !== "object") return "Creative Studio";
  const cleanTitle = normalizeText(studio.title);
  if (cleanTitle && cleanTitle.toLowerCase() !== "creative studio") {
    return cleanTitle;
  }
  const cleanGoal = normalizeText(studio.goal);
  if (cleanGoal) return cleanGoal;
  const cleanPhase = normalizeText(studio.phase);
  if (cleanPhase) return cleanPhase;
  const cleanNote = normalizeText(studio.last_note);
  if (cleanNote) return cleanNote;
  return "Creative Studio";
}

export function buildStudioStripItems(participants) {
  if (!Array.isArray(participants) || !participants.length) return [];
  const palettes = distinctPaletteMap(participants);
  const items = [];
  for (const p of participants) {
    if (!p || !p.studio || !p.studio.active) continue;
    const st = p.studio;
    const taskTitle = resolveStudioTaskTitle(st);
    const detail = normalizeText(st.phase) || normalizeText(st.last_note) || "";
    const hueStops = palettes.get(p.id) || paletteStops(p.id, p.accent);
    items.push({
      id: p.id,
      name: normalizeText(p.name) || "Agent",
      accent: p.accent || "#38bdf8",
      avatarUrl: p.avatar_url || "",
      taskTitle,
      detail,
      hueStops,
      phaseOffset: phaseOffset(p.id),
      participant: p,
    });
  }
  return items;
}

export function isLightTheme() {
  return (
    typeof document !== "undefined" &&
    document.documentElement?.getAttribute("data-theme") === "light"
  );
}

function prefersReducedMotion() {
  return (
    typeof window !== "undefined" &&
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches
  );
}

function isStripVisible() {
  if (typeof document === "undefined") return false;
  if (document.hidden) return false;
  const stage = document.getElementById("backchannelStageView");
  const strip = document.getElementById("bcStudioStrip");
  if (!strip || strip.classList.contains("hidden")) return false;
  if (stage && stage.classList.contains("hidden")) return false;
  return strip.querySelectorAll(".bc-studio-card").length > 0;
}

export function drawWaveCanvas(canvas, t, hue, isLight) {
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const w = canvas.width;
  const h = canvas.height;
  const cy = h * 0.62;
  const amp = h * 0.31;

  ctx.clearRect(0, 0, w, h);
  ctx.save();
  ctx.globalCompositeOperation = isLight ? "source-over" : "lighter";

  const bloom = ctx.createRadialGradient(w * 0.5, cy, 4, w * 0.5, cy, w * 0.48);
  if (isLight) {
    bloom.addColorStop(0, `hsla(${hue}, 76%, 54%, 0.20)`);
    bloom.addColorStop(0.5, `hsla(${hue}, 66%, 60%, 0.08)`);
    bloom.addColorStop(1, "rgba(255,255,255,0)");
  } else {
    bloom.addColorStop(0, `hsla(${hue}, 94%, 60%, 0.26)`);
    bloom.addColorStop(0.45, `hsla(${hue}, 88%, 46%, 0.11)`);
    bloom.addColorStop(1, "rgba(0,0,0,0)");
  }
  ctx.fillStyle = bloom;
  ctx.fillRect(0, 0, w, h);

  const cols = 38;
  const rows = 5;
  for (let r = 0; r < rows; r++) {
    const rn = r / (rows - 1);
    const cw = Math.max(0, 1 - Math.abs(rn - 0.5) * 1.75);
    const light = isLight ? 44 + 12 * (1 - cw) : 54 + 26 * cw;
    const sat = isLight ? 84 : 92;
    for (let c = 0; c < cols; c++) {
      const xn = c / (cols - 1);
      const env = Math.pow(Math.sin(xn * Math.PI), 1.6);
      const wave1 = Math.sin(xn * 6.4 - t * 1.35 + rn * 1.32);
      const wave2 = Math.cos(xn * 10.6 + t * 0.85 - rn * 2.3) * 0.18;
      const spread = (rn - 0.5) * amp * 1.15 * Math.sin(xn * 4.2 + t * 0.72);
      const y = cy + (wave1 * 0.74 + wave2 * 0.32) * amp * env + spread * env;
      const alpha = (isLight ? 0.14 + 0.48 * env : 0.1 + 0.52 * env) * (0.38 + 0.62 * cw);
      ctx.fillStyle = `hsla(${hue}, ${sat}%, ${light.toFixed(1)}%, ${alpha.toFixed(3)})`;
      ctx.beginPath();
      ctx.arc(xn * w, y, 0.9 + 1.0 * env, 0, Math.PI * 2);
      ctx.fill();
    }
  }

  const silks = isLight
    ? [
        { s: 86, l: 44, a: 0.76, ph: 0, f: 6.2, amp: 0.9, lw: 1.7 },
        { s: 76, l: 52, a: 0.46, ph: 1.4, f: 5.0, amp: 0.72, lw: 1.2 },
      ]
    : [
        { s: 96, l: 74, a: 0.76, ph: 0, f: 6.2, amp: 0.9, lw: 1.7 },
        { s: 92, l: 62, a: 0.4, ph: 1.4, f: 5.0, amp: 0.72, lw: 1.2 },
      ];
  for (const s of silks) {
    ctx.beginPath();
    for (let i = 0; i <= 64; i++) {
      const xn = i / 64;
      const env = Math.pow(Math.sin(xn * Math.PI), 1.65);
      const y = cy + Math.sin(xn * s.f - t * 1.4 + s.ph) * amp * s.amp * env;
      if (i === 0) ctx.moveTo(xn * w, y);
      else ctx.lineTo(xn * w, y);
    }
    ctx.strokeStyle = `hsla(${hue}, ${s.s}%, ${s.l}%, ${s.a})`;
    ctx.lineWidth = s.lw;
    ctx.stroke();
  }
  ctx.restore();
}

export function drawOrbCanvas(canvas, t, hue, isLight) {
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const size = canvas.width;
  const cx = size / 2;
  const cy = size / 2;
  const r = size * 0.44;
  const subHue = (hue + 18) % 360;

  ctx.clearRect(0, 0, size, size);
  ctx.save();
  ctx.globalCompositeOperation = isLight ? "source-over" : "lighter";

  const core = ctx.createRadialGradient(cx, cy, 1, cx, cy, r * 1.05);
  if (isLight) {
    core.addColorStop(0, `hsla(${hue}, 74%, 52%, 0.28)`);
    core.addColorStop(0.55, `hsla(${subHue}, 64%, 60%, 0.12)`);
    core.addColorStop(1, "rgba(255,255,255,0)");
  } else {
    core.addColorStop(0, `hsla(${hue}, 100%, 72%, 0.36)`);
    core.addColorStop(0.55, `hsla(${subHue}, 92%, 52%, 0.16)`);
    core.addColorStop(1, "rgba(0,0,0,0)");
  }
  ctx.fillStyle = core;
  ctx.fillRect(0, 0, size, size);

  const petals = isLight
    ? [
        { a: 2, b: 3, d: 0.4, rot: t * 0.65, h: hue, s: 86, l: 44, al: 0.82, lw: size * 0.036 },
        { a: 3, b: 2, d: 1.3, rot: -t * 0.5, h: subHue, s: 78, l: 50, al: 0.58, lw: size * 0.028 },
      ]
    : [
        { a: 2, b: 3, d: 0.4, rot: t * 0.65, h: hue, s: 94, l: 74, al: 0.72, lw: size * 0.034 },
        { a: 3, b: 2, d: 1.3, rot: -t * 0.5, h: subHue, s: 92, l: 64, al: 0.54, lw: size * 0.026 },
      ];
  for (const p of petals) {
    ctx.save();
    ctx.translate(cx, cy);
    ctx.rotate(p.rot);
    ctx.beginPath();
    const br = 0.78 + 0.14 * Math.sin(t * 1.5 + p.d);
    for (let i = 0; i <= 48; i++) {
      const th = (i / 48) * Math.PI * 2;
      const px = Math.sin(p.a * th + t * 0.75) * r * 0.72 * br;
      const py = Math.sin(p.b * th + p.d) * r * 0.72 * br;
      if (i === 0) ctx.moveTo(px, py);
      else ctx.lineTo(px, py);
    }
    ctx.closePath();
    ctx.strokeStyle = `hsla(${p.h}, ${p.s}%, ${p.l}%, ${p.al})`;
    ctx.lineWidth = p.lw;
    ctx.stroke();
    ctx.restore();
  }

  for (let k = 0; k < 2; k++) {
    ctx.beginPath();
    for (let i = 0; i <= 32; i++) {
      const u = i / 32;
      const x = (u * 2 - 1) * r * 1.02 + cx;
      const y =
        cy +
        Math.sin(u * 6.8 - t * 1.9 + k * 2.1) *
          r *
          (k === 0 ? 0.25 : 0.18) *
          Math.pow(Math.sin(u * Math.PI), 1.45);
      if (i === 0) ctx.moveTo(x, y);
      else ctx.lineTo(x, y);
    }
    const hUse = k === 0 ? hue : subHue;
    const sat = isLight ? (k === 0 ? 88 : 78) : 96;
    const lgt = isLight ? (k === 0 ? 42 : 52) : k === 0 ? 82 : 68;
    const alp = isLight ? (k === 0 ? 0.88 : 0.58) : k === 0 ? 0.88 : 0.56;
    ctx.strokeStyle = `hsla(${hUse}, ${sat}%, ${lgt}%, ${alp})`;
    ctx.lineWidth = size * (k === 0 ? 0.036 : 0.026);
    ctx.stroke();
  }
  ctx.restore();
}

function drawStripFrame(now) {
  const strip = document.getElementById("bcStudioStrip");
  if (!strip) return;
  const cards = strip.querySelectorAll(".bc-studio-card");
  if (!cards.length) return;
  if (!animStart) animStart = now;
  const baseT = prefersReducedMotion() ? 0 : (now - animStart) / 1000;
  const isLight = isLightTheme();

  cards.forEach((card) => {
    const id = card.dataset.bcStudioCard || "";
    const meta = cardAnimMeta.get(id);
    const stops = meta?.stops || paletteStops(id);
    const offset = meta?.offset ?? phaseOffset(id);
    const cardT = baseT + offset;
    const hue = sampleHue(cardT, stops);
    card.style.setProperty("--flow-h", hue.toFixed(1));
    const bgCanvas = card.querySelector(".bc-studio-card-bg");
    const orbCanvas = card.querySelector(".bc-studio-card-orb");
    if (bgCanvas) drawWaveCanvas(bgCanvas, cardT, hue, isLight);
    if (orbCanvas) drawOrbCanvas(orbCanvas, cardT, hue, isLight);
  });
}

function stopStripAnimation() {
  if (animRaf !== null && typeof cancelAnimationFrame === "function") {
    cancelAnimationFrame(animRaf);
  }
  animRaf = null;
}

function tickStripAnimation(now) {
  if (!isStripVisible()) {
    stopStripAnimation();
    return;
  }
  if (now - lastFrameMs >= FRAME_INTERVAL_MS) {
    lastFrameMs = now;
    drawStripFrame(now);
  }
  if (!prefersReducedMotion() && typeof requestAnimationFrame === "function") {
    animRaf = requestAnimationFrame(tickStripAnimation);
  } else {
    animRaf = null;
  }
}

function ensureStripAnimation() {
  if (!isStripVisible()) {
    stopStripAnimation();
    return;
  }
  const now = typeof performance !== "undefined" ? performance.now() : Date.now();
  drawStripFrame(now);
  lastFrameMs = now;
  if (prefersReducedMotion()) {
    stopStripAnimation();
    return;
  }
  if (animRaf === null && typeof requestAnimationFrame === "function") {
    animRaf = requestAnimationFrame(tickStripAnimation);
  }
}

export const BC_TOP_CLEARANCE_GAP_PX = 20;

export function syncBackchannelTopChrome(active, deps = null) {
  const stage =
    deps?.stage ??
    (typeof document !== "undefined" ? document.getElementById("backchannelStageView") : null);
  if (!stage) return null;

  const isActive = Boolean(active);
  stage.setAttribute("data-studio-strip-active", isActive ? "true" : "false");

  const topChrome =
    deps?.topChrome ??
    (typeof stage.querySelector === "function" ? stage.querySelector(".bc-top-chrome") : null);
  const scroll =
    deps?.scroll ??
    (typeof document !== "undefined" ? document.getElementById("bcMessagesScroll") : null);

  const wasAtBottom =
    !!scroll &&
    typeof scroll.scrollHeight === "number" &&
    typeof scroll.scrollTop === "number" &&
    typeof scroll.clientHeight === "number" &&
    scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight <= 24;

  let measuredHeight = 0;
  if (topChrome) {
    if (typeof topChrome.getBoundingClientRect === "function") {
      measuredHeight = Math.round(topChrome.getBoundingClientRect().height || 0);
    } else if (typeof topChrome.offsetHeight === "number") {
      measuredHeight = Math.round(topChrome.offsetHeight || 0);
    }
  }

  let appliedInset = null;
  if (measuredHeight > 0) {
    appliedInset = `${measuredHeight + BC_TOP_CLEARANCE_GAP_PX}px`;
    stage.style?.setProperty("--bc-top-inset", appliedInset);
  } else {
    stage.style?.removeProperty("--bc-top-inset");
  }

  if (wasAtBottom && scroll) {
    scroll.scrollTop = scroll.scrollHeight;
  }

  return { active: isActive, measuredHeight, appliedInset };
}

function wireVisibilityObservers() {
  if (observersWired || typeof document === "undefined") return;
  observersWired = true;
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) stopStripAnimation();
    else ensureStripAnimation();
  });
  const stage = document.getElementById("backchannelStageView");
  const isActive = () => {
    const strip = document.getElementById("bcStudioStrip");
    return Boolean(strip && !strip.classList.contains("hidden"));
  };
  if (typeof MutationObserver === "function") {
    if (stage) {
      new MutationObserver(() => {
        ensureStripAnimation();
        syncBackchannelTopChrome(isActive());
      }).observe(stage, {
        attributes: true,
        attributeFilter: ["class"],
      });
    }
    if (document.documentElement) {
      new MutationObserver(() => {
        if (isStripVisible()) {
          const now = typeof performance !== "undefined" ? performance.now() : Date.now();
          drawStripFrame(now);
        }
      }).observe(document.documentElement, {
        attributes: true,
        attributeFilter: ["data-theme"],
      });
    }
  }
  if (typeof ResizeObserver === "function" && stage) {
    const topChrome = stage.querySelector(".bc-top-chrome");
    if (topChrome) {
      new ResizeObserver(() => {
        syncBackchannelTopChrome(isActive());
      }).observe(topChrome);
    }
  }
}

export function renderBackchannelStudioStrip(participants, onOpenStudio, avatarRenderer) {
  if (typeof document === "undefined") return;
  const strip = document.getElementById("bcStudioStrip");
  if (!strip) return;

  const items = buildStudioStripItems(participants);
  if (!items.length) {
    strip.classList.add("hidden");
    if (strip.innerHTML) strip.innerHTML = "";
    lastStructureSig = "";
    cardAnimMeta.clear();
    stopStripAnimation();
    syncBackchannelTopChrome(false);
    return;
  }

  wireVisibilityObservers();
  strip.classList.remove("hidden");

  cardAnimMeta.clear();
  for (const item of items) {
    cardAnimMeta.set(item.id, { stops: item.hueStops, offset: item.phaseOffset });
  }

  const single = items.length === 1;
  const structureSig = `${single ? "1" : "n"}::${items.map((x) => `${x.id}|${x.avatarUrl}|${x.accent}|${x.hueStops[0]}`).join(";;")}`;

  if (structureSig !== lastStructureSig) {
    lastStructureSig = structureSig;
    const renderAvatar = typeof avatarRenderer === "function"
      ? avatarRenderer
      : (agent) => {
          const initial = (agent?.name || "A").trim().slice(0, 1).toUpperCase();
          const accent = agent?.accent || "#38bdf8";
          return `<span class="inline-flex items-center justify-center rounded-full font-semibold w-3 h-3 text-[7px]" style="background:${esc(accent)}33;color:${esc(accent)}">${esc(initial)}</span>`;
        };

    const now = typeof performance !== "undefined" ? performance.now() : Date.now();
    const baseT = animStart && !prefersReducedMotion() ? (now - animStart) / 1000 : 0;

    const cardsHtml = items
      .map((item) => {
        const tip = item.detail
          ? `${item.taskTitle} — ${item.name} · ${item.detail} (click for live steps)`
          : `${item.taskTitle} — ${item.name} (click for live steps)`;
        const initialHue = sampleHue(baseT + item.phaseOffset, item.hueStops).toFixed(1);
        return `
          <button
            type="button"
            data-bc-studio-card="${esc(item.id)}"
            title="${esc(tip)}"
            aria-label="${esc(tip)}"
            style="--flow-h:${initialHue}"
            class="bc-studio-card${single ? " is-single" : ""}"
          >
            <canvas class="bc-studio-card-bg" width="320" height="72" aria-hidden="true"></canvas>
            <span class="bc-studio-card-veil" aria-hidden="true"></span>
            <span class="bc-studio-card-content">
              <span class="bc-studio-card-orb-wrap" aria-hidden="true">
                <span class="bc-studio-card-orb-slot">
                  <canvas class="bc-studio-card-orb" width="64" height="64"></canvas>
                </span>
                <span class="bc-studio-card-badge">${renderAvatar(item.participant, "w-3 h-3", "text-[7px]")}</span>
              </span>
              <span class="bc-studio-card-title">${esc(item.taskTitle)}</span>
              <span class="bc-studio-card-agent">${esc(item.name)}</span>
              <svg class="bc-studio-card-chevron" width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <polyline points="9 18 15 12 9 6"/>
              </svg>
            </span>
          </button>`;
      })
      .join("");

    strip.innerHTML = `<div class="bc-studio-strip-track${single ? " is-single" : ""}">${cardsHtml}</div>`;
    strip.querySelectorAll("[data-bc-studio-card]").forEach((btn) => {
      btn.addEventListener("click", () => {
        if (typeof onOpenStudio === "function") {
          onOpenStudio(btn.dataset.bcStudioCard);
        }
      });
    });
  } else {
    // Update titles and tooltips in place so 2-second polls never flicker canvases.
    const cardsById = new Map();
    strip.querySelectorAll("[data-bc-studio-card]").forEach((el) => {
      cardsById.set(el.dataset.bcStudioCard, el);
    });
    for (const item of items) {
      const card = cardsById.get(item.id);
      if (!card) continue;
      const titleEl = card.querySelector(".bc-studio-card-title");
      const agentEl = card.querySelector(".bc-studio-card-agent");
      if (titleEl && titleEl.textContent !== item.taskTitle) {
        titleEl.textContent = item.taskTitle;
      }
      if (agentEl && agentEl.textContent !== item.name) {
        agentEl.textContent = item.name;
      }
      const tip = item.detail
        ? `${item.taskTitle} — ${item.name} · ${item.detail} (click for live steps)`
        : `${item.taskTitle} — ${item.name} (click for live steps)`;
      if (card.getAttribute("title") !== tip) {
        card.setAttribute("title", tip);
        card.setAttribute("aria-label", tip);
      }
    }
  }

  syncBackchannelTopChrome(true);
  ensureStripAnimation();
}
