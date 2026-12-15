// Native ES module for parsing and rendering inline action_card blocks
// across both 1-on-1 DM chat and Backchannel group chat.
import {
  createRichActionCard,
  extractLegacyDeployCards,
  isRichCardAction,
  normalizeActionDetails,
  normalizeActionLinks,
  normalizeCardActions,
  resolveSafeCardUrl,
} from "./rich-cards.js";

const ACTION_CARD_PREFIX = "[[action_card:";
const FENCED_ACTION_CARD_RE = /```[ \t]*action_card[ \t]*\r?\n([\s\S]*?)```/gi;

function normalizeActionCardPayload(obj) {
  if (!obj || typeof obj !== "object" || Array.isArray(obj)) return null;
  const title = typeof obj.title === "string" ? obj.title.trim() : "";
  if (!title) return null;
  const kind = typeof obj.kind === "string" && obj.kind.trim() ? obj.kind.trim() : "action";
  const icon = typeof obj.icon === "string" && obj.icon.trim() ? obj.icon.trim() : null;
  const subtitle = typeof obj.subtitle === "string" && obj.subtitle.trim() ? obj.subtitle.trim() : null;
  const url = typeof obj.url === "string" && obj.url.trim() ? obj.url.trim() : null;
  const rawLinks = Array.isArray(obj.links)
    ? normalizeActionLinks(obj.links, null, null).map(({ label, url: linkUrl, primary }) => ({
        label,
        url: linkUrl,
        ...(primary ? { primary: true } : {}),
      }))
    : [];
  const details = normalizeActionDetails(obj.details);
  const actions = normalizeCardActions(obj.actions);
  const out = { kind, title, subtitle, url };
  if (icon) out.icon = icon;
  if (rawLinks.length > 0) out.links = rawLinks;
  if (details.length > 0) out.details = details;
  if (actions.length > 0) out.actions = actions;
  return out;
}

/**
 * Scan from a `{` index to its matching balanced `}`, respecting JSON string
 * literals and backslash escapes. Returns the index of the closing `}` or -1.
 */
export function findBalancedJsonObjectEnd(text, openBraceIdx) {
  if (text[openBraceIdx] !== "{") return -1;
  let depth = 0;
  let inString = false;
  let escaped = false;
  for (let i = openBraceIdx; i < text.length; i++) {
    const ch = text[i];
    if (inString) {
      if (escaped) {
        escaped = false;
      } else if (ch === "\\") {
        escaped = true;
      } else if (ch === '"') {
        inString = false;
      }
      continue;
    }
    if (ch === '"') {
      inString = true;
    } else if (ch === "{") {
      depth += 1;
    } else if (ch === "}") {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return -1;
}

/**
 * Extract `[[action_card:{...}]]` blocks (single-line or multi-line, safe with
 * brackets inside JSON strings) and fenced ```` ```action_card\n{...}\n``` ````
 * blocks from a chat or Backchannel message.
 */
export function extractActionCards(rawText) {
  const input = String(rawText || "");
  if (!input) return { cleaned: "", actions: [] };

  const actions = [];
  let out = "";
  let cursor = 0;

  // 1. Scan bracketed [[action_card:{...}]] tokens with balanced JSON matching.
  while (cursor < input.length) {
    const start = input.indexOf(ACTION_CARD_PREFIX, cursor);
    if (start === -1) {
      out += input.slice(cursor);
      break;
    }
    out += input.slice(cursor, start);
    let jsonStart = start + ACTION_CARD_PREFIX.length;
    while (jsonStart < input.length && /\s/.test(input[jsonStart])) {
      jsonStart += 1;
    }
    const jsonEnd = findBalancedJsonObjectEnd(input, jsonStart);
    if (jsonEnd !== -1) {
      let closeIdx = jsonEnd + 1;
      while (closeIdx < input.length && /\s/.test(input[closeIdx])) {
        closeIdx += 1;
      }
      if (input.slice(closeIdx, closeIdx + 2) === "]]") {
        const jsonStr = input.slice(jsonStart, jsonEnd + 1);
        try {
          const parsed = normalizeActionCardPayload(JSON.parse(jsonStr));
          if (parsed) {
            actions.push(parsed);
            cursor = closeIdx + 2;
            continue;
          }
        } catch (_) {
          // Malformed JSON — preserve literal text rather than dropping half a message.
        }
      }
    }
    out += ACTION_CARD_PREFIX;
    cursor = start + ACTION_CARD_PREFIX.length;
  }

  // 2. Extract fenced ```action_card { ... } ``` blocks when the body is valid JSON with a title.
  const withoutFenced = out.replace(FENCED_ACTION_CARD_RE, (fullMatch, body) => {
    try {
      const parsed = normalizeActionCardPayload(JSON.parse(String(body || "").trim()));
      if (parsed) {
        actions.push(parsed);
        return "";
      }
    } catch (_) {}
    return fullMatch;
  });

  const baseCleaned = withoutFenced.replace(/\n{3,}/g, "\n\n").trim();
  const legacy = extractLegacyDeployCards(baseCleaned);
  if (legacy.actions.length > 0) actions.push(...legacy.actions);
  return { cleaned: legacy.cleaned, actions };
}

export function resolveSafeActionCardUrl(rawUrl, resolveUrlFn = null) {
  return resolveSafeCardUrl(rawUrl, resolveUrlFn);
}

function salvageTruncatedActionCardTitle(rawText) {
  if (!/\[\[action_card:/i.test(rawText)) return "";
  const m = /"title"\s*:\s*("(?:\\.|[^"\\])+")/.exec(rawText);
  if (!m) return "";
  try {
    const decoded = JSON.parse(m[1]);
    return typeof decoded === "string" ? decoded.trim() : "";
  } catch (_) {
    return "";
  }
}

export function stripActionCardTokensForSnippet(rawText) {
  const raw = String(rawText || "");
  if (!raw) return "";
  const hadImage = /\[\[image:[^\]]+\]\]/i.test(raw);
  const { cleaned, actions } = extractActionCards(raw);
  const plain = cleaned
    .replace(/\[\[image:[^\]]+\]\]/gi, "Photo")
    .replace(/\[\[action_card:[\s\S]*$/i, "")
    .replace(/\[\[[^\]]+\]\]/g, "")
    .replace(/\s+/g, " ")
    .trim();
  if (plain) return plain;
  if (actions.length > 0) return actions[0].title;
  const salvaged = salvageTruncatedActionCardTitle(raw);
  if (salvaged) return salvaged;
  return hadImage ? "Photo" : "";
}

export function actionChipStyle(kind, explicitIcon = null) {
  const key = String(explicitIcon || "").trim() || String(kind || "").trim();
  switch (key) {
    case "heart":
    case "bluesky_like":
      return {
        svg: `<svg width="12" height="12" viewBox="0 0 24 24" fill="currentColor"><path d="M12 21.35l-1.45-1.32C5.4 15.36 2 12.28 2 8.5 2 5.42 4.42 3 7.5 3c1.74 0 3.41.81 4.5 2.09C13.09 3.81 14.76 3 16.5 3 19.58 3 22 5.42 22 8.5c0 3.78-3.4 6.86-8.55 11.54L12 21.35z"/></svg>`,
        accent: "#f472b6", bg: "rgba(244, 114, 182, 0.12)", border: "rgba(244, 114, 182, 0.30)",
      };
    case "repost":
    case "bluesky_repost":
      return {
        svg: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><polyline points="17 1 21 5 17 9"/><path d="M3 11V9a4 4 0 0 1 4-4h14"/><polyline points="7 23 3 19 7 15"/><path d="M21 13v2a4 4 0 0 1-4 4H3"/></svg>`,
        accent: "#34d399", bg: "rgba(52, 211, 153, 0.12)", border: "rgba(52, 211, 153, 0.30)",
      };
    case "user_plus":
    case "bluesky_follow":
      return {
        svg: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M16 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2"/><circle cx="8.5" cy="7" r="4"/><line x1="20" y1="8" x2="20" y2="14"/><line x1="23" y1="11" x2="17" y2="11"/></svg>`,
        accent: "#38bdf8", bg: "rgba(56, 189, 248, 0.12)", border: "rgba(56, 189, 248, 0.30)",
      };
    case "user_minus":
    case "bluesky_unfollow":
      return {
        svg: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M16 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2"/><circle cx="8.5" cy="7" r="4"/><line x1="17" y1="11" x2="23" y2="11"/></svg>`,
        accent: "#94a3b8", bg: "rgba(148, 163, 184, 0.12)", border: "rgba(148, 163, 184, 0.28)",
      };
    case "bluesky":
    case "bluesky_post":
    case "bluesky_profile":
    case "bluesky_scroll":
      return {
        svg: `<svg viewBox="0 0 600 530" width="12" height="12" fill="currentColor"><path d="m135.72 44.03c66.496 49.921 138.02 151.14 164.28 205.46 26.262-54.316 97.782-155.54 164.28-205.46 47.98-36.021 125.72-63.892 125.72 24.795 0 17.712-10.155 148.79-16.111 170.07-20.703 73.984-96.144 92.854-163.25 81.433 117.3 19.964 147.14 86.092 82.697 152.22-122.39 125.59-175.91-31.511-189.63-71.766-2.514-7.3797-3.6904-10.832-3.7077-7.8964-0.0174-2.9357-1.1937 0.51669-3.7077 7.8964-13.714 40.255-67.233 197.36-189.63 71.766-64.444-66.128-34.605-132.26 82.697-152.22-67.108 11.421-142.55-7.4491-163.25-81.433-5.9562-21.282-16.111-152.36-16.111-170.07 0-88.687 77.742-60.816 125.72-24.795z"/></svg>`,
        accent: "#38bdf8", bg: "rgba(0, 133, 255, 0.14)", border: "rgba(56, 189, 248, 0.32)",
      };
    case "music_play":
      return {
        svg: `<svg width="11" height="11" viewBox="0 0 16 16" fill="currentColor"><path d="M4 2.8v10.4a.8.8 0 0 0 1.22.68l8.4-5.2a.8.8 0 0 0 0-1.36l-8.4-5.2A.8.8 0 0 0 4 2.8Z"/></svg>`,
        accent: "#fb7185", bg: "rgba(251, 113, 133, 0.14)", border: "rgba(251, 113, 133, 0.34)",
      };
    case "music":
    case "music_queue":
    case "playlist_add":
    case "playlist_remove":
    case "playlist_rename":
      return {
        svg: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/></svg>`,
        accent: "#fb7185", bg: "rgba(244, 63, 94, 0.13)", border: "rgba(251, 113, 133, 0.32)",
      };
    case "lightbulb":
    case "totem_home":
      return {
        svg: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M9 18h6"/><path d="M10 22h4"/><path d="M12 2a7 7 0 0 0-4 12.7V17h8v-2.3A7 7 0 0 0 12 2z"/></svg>`,
        accent: "#fbbf24",
        bg: "linear-gradient(135deg, rgba(251, 191, 36, 0.18), rgba(245, 158, 11, 0.08))",
        border: "rgba(251, 191, 36, 0.38)",
      };
    case "camera":
    case "camera_glance":
      return {
        svg: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M23 19a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4l2-3h6l2 3h4a2 2 0 0 1 2 2z"/><circle cx="12" cy="13" r="4"/></svg>`,
        accent: "#22d3ee",
        bg: "linear-gradient(135deg, rgba(34, 211, 238, 0.16), rgba(56, 189, 248, 0.08))",
        border: "rgba(34, 211, 238, 0.36)",
      };
    case "schedule":
      return {
        svg: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><polyline points="12 7 12 12 15 15"/></svg>`,
        accent: "#a78bfa", bg: "rgba(167, 139, 250, 0.12)", border: "rgba(167, 139, 250, 0.32)",
      };
    case "deploy":
    case "device_deploy":
      return {
        svg: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><rect x="6" y="2" width="12" height="20" rx="2.5"/><path d="M12 18h.01"/><path d="M9.5 10.5 12 8l2.5 2.5"/><path d="M12 8v6"/></svg>`,
        accent: "#38bdf8",
        bg: "linear-gradient(135deg, rgba(56, 189, 248, 0.14), rgba(59, 130, 246, 0.08))",
        border: "rgba(56, 189, 248, 0.32)",
      };
    case "warning":
    case "device_deploy_error":
      return {
        svg: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M10.29 3.86 1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z"/><line x1="12" y1="9" x2="12" y2="13"/><line x1="12" y1="17" x2="12.01" y2="17"/></svg>`,
        accent: "#fbbf24",
        bg: "rgba(251, 191, 36, 0.12)",
        border: "rgba(251, 191, 36, 0.34)",
      };
    case "check":
    case "studio_complete":
      return {
        svg: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"/></svg>`,
        accent: "#34d399", bg: "linear-gradient(135deg, rgba(16, 185, 129, 0.16), rgba(56, 189, 248, 0.12))", border: "rgba(52, 211, 153, 0.38)",
      };
    case "pause":
    case "studio_halt":
      return {
        svg: `<svg width="12" height="12" viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="4" width="4" height="16" rx="1"/><rect x="14" y="4" width="4" height="16" rx="1"/></svg>`,
        accent: "#fbbf24", bg: "rgba(251, 191, 36, 0.13)", border: "rgba(251, 191, 36, 0.34)",
      };
    case "story":
    case "story_reply":
      return {
        svg: `<svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3l2.2 5.2L19.5 10l-5.3 1.8L12 17l-2.2-5.2L4.5 10l5.3-1.8L12 3z"/></svg>`,
        accent: "#a78bfa", bg: "rgba(167, 139, 250, 0.15)", border: "rgba(167, 139, 250, 0.34)",
      };
    case "photo":
    case "image":
    case "graphic":
      return {
        svg: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="18" rx="3"/><circle cx="8.5" cy="8.5" r="1.5"/><polyline points="21 15 16 10 5 21"/></svg>`,
        accent: "#38bdf8", bg: "rgba(56, 189, 248, 0.15)", border: "rgba(56, 189, 248, 0.32)",
      };
    case "peer_dm":
      return {
        svg: `<svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><line x1="22" y1="2" x2="11" y2="13"/><polygon points="22 2 15 22 11 13 2 9 22 2"/></svg>`,
        accent: "#38bdf8", bg: "rgba(56, 189, 248, 0.15)", border: "rgba(56, 189, 248, 0.32)",
      };
    default:
      return {
        svg: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><polygon points="13 2 3 14 12 14 11 22 21 10 12 10 13 2"/></svg>`,
        accent: "#93c5fd", bg: "rgba(147, 197, 253, 0.12)", border: "rgba(147, 197, 253, 0.28)",
      };
  }
}

export function createActionChip(actionOrDescriptor, opts = {}) {
  const isDescriptor = Boolean(actionOrDescriptor?.visual && actionOrDescriptor?.payload);
  const action = isDescriptor ? actionOrDescriptor.payload : actionOrDescriptor;
  const style = isDescriptor ? actionOrDescriptor.visual : actionChipStyle(action.kind || "", action.icon);
  if (isRichCardAction(action)) {
    return createRichActionCard(action, style, opts);
  }
  const ownerAgentId = opts.ownerAgentId || null;
  const resolveUrlFn =
    typeof opts.resolveUrl === "function"
      ? opts.resolveUrl
      : typeof globalThis.resolveHubAssetUrl === "function"
        ? (u) => globalThis.resolveHubAssetUrl(u, ownerAgentId)
        : null;
  const safeHref = resolveSafeActionCardUrl(action.url, resolveUrlFn);
  const tag = safeHref ? "a" : "div";
  const chip = document.createElement(tag);
  if (safeHref) {
    chip.href = safeHref;
    chip.target = "_blank";
    chip.rel = "noopener noreferrer";
  }
  chip.className = "action-card-chip inline-flex items-center gap-2 max-w-[92%] px-3 py-1.5 rounded-xl border backdrop-blur-xs transition-transform"
    + (safeHref ? " hover:brightness-115 cursor-pointer" : "");
  chip.style.background = style.bg;
  chip.style.borderColor = style.border;

  const iconEl = document.createElement("span");
  iconEl.className = "action-card-icon w-6 h-6 rounded-lg flex items-center justify-center shrink-0";
  iconEl.style.background = "var(--sc-action-icon-bg, rgba(0, 0, 0, 0.28))";
  iconEl.style.color = style.accent;
  iconEl.innerHTML = style.svg;
  chip.appendChild(iconEl);

  const textWrap = document.createElement("div");
  textWrap.className = "min-w-0 leading-snug";
  const titleEl = document.createElement("div");
  titleEl.className = "action-card-title text-[12px] font-semibold text-[#f2f4f8]";
  titleEl.textContent = isDescriptor ? actionOrDescriptor.title : action.title;
  textWrap.appendChild(titleEl);
  const subText = isDescriptor ? actionOrDescriptor.blurb : (action.subtitle ? String(action.subtitle).replaceAll(" · ", " — ") : "");
  if (subText) {
    const subEl = document.createElement("div");
    subEl.className = "action-card-sub text-[10.5px] text-[#b4b7c4]";
    subEl.textContent = subText;
    textWrap.appendChild(subEl);
  }
  chip.appendChild(textWrap);

  if (safeHref) {
    const ext = document.createElement("span");
    ext.className = "action-card-ext text-[11px] shrink-0 pl-0.5";
    ext.style.color = style.accent;
    ext.textContent = "↗";
    chip.appendChild(ext);
  }
  return chip;
}

if (typeof window !== "undefined") {
  window.SubcoreActionCards = {
    extractActionCards,
    resolveSafeActionCardUrl,
    stripActionCardTokensForSnippet,
    actionChipStyle,
    createActionChip,
    isRichCardAction,
  };
}
