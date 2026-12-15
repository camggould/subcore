// Dynamic @mention matching, HTML-safe chat bubble formatting, and live composer highlighting.
// Strictly system-agnostic: mentionable participants are derived dynamically at runtime.

const HEX_COLOR_RE = /^#(?:[0-9a-f]{3}|[0-9a-f]{6})$/i;
const WORD_CHAR_RE = /[A-Za-z0-9_]/;
const SKIP_TAGS = new Set(["code", "pre", "a", "script", "style", "kbd", "samp", "textarea"]);
const GENERIC_USER_NAMES = new Set(["user", "you", "me"]);

function escapeHtml(str) {
  return String(str ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

function escapeRegExp(str) {
  return String(str).replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

export function sanitizeMentionAccent(raw, fallback = "#38bdf8") {
  const s = typeof raw === "string" ? raw.trim() : "";
  return HEX_COLOR_RE.test(s) ? s : fallback;
}

export function collectMentionParticipants({
  roomParticipants = [],
  agents = [],
  activeAgent = null,
  userName = "",
  extra = [],
} = {}) {
  const byKey = new Map();
  const ordered = [];

  const upsert = (entry, fallbackKind = "agent") => {
    if (!entry) return;
    const name = String(entry.name || "").trim();
    const id = String(entry.id || "").trim();
    if (!name) return;
    const key = (id || name).toLowerCase();
    const nameKey = name.toLowerCase();
    const accent = sanitizeMentionAccent(entry.accent, fallbackKind === "user" ? "#64748b" : "#38bdf8");
    const existing = byKey.get(key) || byKey.get(`name:${nameKey}`);
    if (existing) {
      if (!existing.accent && accent) existing.accent = accent;
      if (!existing.id && id) existing.id = id;
      return;
    }
    const item = { id: id || nameKey, name, accent, kind: entry.kind || fallbackKind };
    byKey.set(key, item);
    byKey.set(`name:${nameKey}`, item);
    ordered.push(item);
  };

  for (const p of Array.isArray(roomParticipants) ? roomParticipants : []) upsert(p, "agent");
  for (const p of Array.isArray(extra) ? extra : []) upsert(p, "agent");
  for (const a of Array.isArray(agents) ? agents : []) upsert(a, "agent");
  if (activeAgent?.name) upsert(activeAgent, "agent");

  const cleanUser = String(userName || "").trim();
  if (cleanUser && !GENERIC_USER_NAMES.has(cleanUser.toLowerCase())) {
    upsert({ id: "user", name: cleanUser, accent: "#38bdf8", kind: "user" }, "user");
  }
  return ordered;
}

function buildMentionRegex(participants) {
  if (!Array.isArray(participants) || !participants.length) return null;
  const aliasMap = new Map();
  const tokens = [];
  const register = (rawToken, participant) => {
    const token = String(rawToken || "").trim();
    if (!token) return;
    const key = token.toLowerCase();
    if (aliasMap.has(key)) return;
    aliasMap.set(key, participant);
    tokens.push(token);
  };

  for (const p of participants) register(p.name, p);
  for (const p of participants) {
    if (p.id && p.id.toLowerCase() !== "user" && p.id.toLowerCase() !== p.name.toLowerCase()) {
      register(p.id, p);
    }
  }
  if (!tokens.length) return null;
  tokens.sort((a, b) => b.length - a.length);
  return { regex: new RegExp(`@(${tokens.map(escapeRegExp).join("|")})(?![A-Za-z0-9_])`, "gi"), aliasMap };
}

export function findMentionMatches(text, participants) {
  const src = String(text ?? "");
  if (!src || !src.includes("@")) return [];
  const compiled = buildMentionRegex(participants);
  if (!compiled) return [];

  const matches = [];
  compiled.regex.lastIndex = 0;
  let m;
  while ((m = compiled.regex.exec(src)) !== null) {
    const start = m.index;
    if (start > 0 && WORD_CHAR_RE.test(src[start - 1])) continue;
    const participant = compiled.aliasMap.get(m[1].toLowerCase());
    if (!participant) continue;
    matches.push({ start, end: start + m[0].length, raw: m[0], participant });
  }
  return matches;
}

function formatPlainSegmentMentions(segment, participants, isUserBubble) {
  const matches = findMentionMatches(segment, participants);
  if (!matches.length) return segment;

  let out = "";
  let cursor = 0;
  for (const hit of matches) {
    if (hit.start > cursor) out += segment.slice(cursor, hit.start);
    const accent = sanitizeMentionAccent(hit.participant.accent);
    const idAttr = escapeHtml(hit.participant.id || hit.participant.name);
    const userCls = isUserBubble ? " mention-chip-user bc-mention-chip-user" : "";
    const selfCls = hit.participant.kind === "user" ? " mention-chip-self" : "";
    out += `<span class="mention-chip bc-mention-chip${userCls}${selfCls}" style="--mention-accent:${accent};" data-mention-id="${idAttr}">@${escapeHtml(hit.participant.name)}</span>`;
    cursor = hit.end;
  }
  return cursor < segment.length ? out + segment.slice(cursor) : out;
}

export function formatMentionsInHtml(rawHtml, participants, { isUserBubble = false } = {}) {
  const html = String(rawHtml ?? "");
  if (!html || !html.includes("@") || !Array.isArray(participants) || !participants.length) return html;

  const parts = html.split(/(<\/?[A-Za-z][^>]*>|<!--[\s\S]*?-->)/g);
  const skipStack = [];
  let out = "";

  for (const part of parts) {
    if (!part) continue;
    if (part.startsWith("<")) {
      out += part;
      if (part.startsWith("<!--")) continue;
      const closeMatch = /^<\/([A-Za-z][A-Za-z0-9-]*)\b/.exec(part);
      if (closeMatch) {
        const tag = closeMatch[1].toLowerCase();
        for (let i = skipStack.length - 1; i >= 0; i--) {
          if (skipStack[i] === tag) { skipStack.splice(i, 1); break; }
        }
        continue;
      }
      if (/\/>$/.test(part)) continue;
      const openMatch = /^<([A-Za-z][A-Za-z0-9-]*)\b([^>]*)>/.exec(part);
      if (openMatch) {
        const tag = openMatch[1].toLowerCase();
        const isExistingChip = tag === "span" && /\bclass\s*=\s*["'][^"']*\b(?:mention-chip|bc-mention-chip)\b/i.test(openMatch[2] || "");
        if (SKIP_TAGS.has(tag) || isExistingChip) skipStack.push(tag);
      }
    } else if (skipStack.length > 0 || !part.includes("@")) {
      out += part;
    } else {
      out += formatPlainSegmentMentions(part, participants, isUserBubble);
    }
  }
  return out;
}

export function formatComposerMentionsHtml(rawText, participants) {
  const src = String(rawText ?? "");
  if (!src) return { html: "", hasMentions: false };
  const matches = findMentionMatches(src, participants);
  if (!matches.length) return { html: "", hasMentions: false };

  let out = "";
  let cursor = 0;
  for (const hit of matches) {
    if (hit.start > cursor) out += escapeHtml(src.slice(cursor, hit.start));
    const accent = sanitizeMentionAccent(hit.participant.accent);
    const selfCls = hit.participant.kind === "user" ? " mention-composer-token-self" : "";
    out += `<mark class="mention-composer-token${selfCls}" style="--mention-accent:${accent};">${escapeHtml(hit.raw)}</mark>`;
    cursor = hit.end;
  }
  if (cursor < src.length) out += escapeHtml(src.slice(cursor));
  if (src.endsWith("\n")) out += "\u200b";
  return { html: out, hasMentions: true };
}

const activeComposerControllers = new Set();
const sharedMentionContext = { roomParticipants: [], agents: [], activeAgent: null, userName: "" };

export function setMentionContext(partial = {}) {
  if (!partial || typeof partial !== "object") return;
  if ("roomParticipants" in partial) sharedMentionContext.roomParticipants = Array.isArray(partial.roomParticipants) ? partial.roomParticipants : [];
  if ("agents" in partial) sharedMentionContext.agents = Array.isArray(partial.agents) ? partial.agents : [];
  if ("activeAgent" in partial) sharedMentionContext.activeAgent = partial.activeAgent || null;
  if ("userName" in partial) sharedMentionContext.userName = typeof partial.userName === "string" ? partial.userName : "";
  syncAllMentionComposers();
}

export function getMentionParticipants(extra = []) {
  return collectMentionParticipants({ ...sharedMentionContext, extra });
}

export function syncAllMentionComposers() {
  for (const ctrl of activeComposerControllers) ctrl.sync();
}

export function attachMentionComposer(textarea, getParticipants) {
  if (!textarea || typeof document === "undefined") return { sync() {}, destroy() {} };
  if (textarea.__subcoreMentionCtrl) {
    textarea.__subcoreMentionCtrl.sync();
    return textarea.__subcoreMentionCtrl;
  }

  let wrap = textarea.parentElement;
  let createdWrap = false;
  if (!wrap || !wrap.classList.contains("mention-input-wrap")) {
    wrap = document.createElement("div");
    wrap.className = "mention-input-wrap";
    textarea.parentNode?.insertBefore(wrap, textarea);
    wrap.appendChild(textarea);
    createdWrap = true;
  }

  let backdrop = wrap.querySelector(":scope > .mention-input-backdrop");
  if (!backdrop) {
    backdrop = document.createElement("div");
    backdrop.className = "mention-input-backdrop";
    backdrop.setAttribute("aria-hidden", "true");
    wrap.insertBefore(backdrop, textarea);
  }

  let isComposing = false;
  let lastRenderKey = "";

  const syncGeometry = () => {
    if (!backdrop) return;
    if (textarea.clientWidth > 0) backdrop.style.width = `${textarea.clientWidth}px`;
    backdrop.scrollTop = textarea.scrollTop;
    backdrop.scrollLeft = textarea.scrollLeft;
  };

  const sync = () => {
    const val = textarea.value || "";
    if (!val || isComposing || !val.includes("@")) {
      wrap.classList.remove("has-mention-backdrop");
      if (backdrop.innerHTML) backdrop.innerHTML = "";
      lastRenderKey = "";
      return;
    }
    const participants = typeof getParticipants === "function" ? getParticipants() : [];
    const key = `${val}\0${participants.map((p) => `${p.id}:${p.name}:${p.accent}`).join("|")}`;
    if (key !== lastRenderKey) {
      lastRenderKey = key;
      const { html, hasMentions } = formatComposerMentionsHtml(val, participants);
      if (!hasMentions) {
        wrap.classList.remove("has-mention-backdrop");
        if (backdrop.innerHTML) backdrop.innerHTML = "";
        return;
      }
      backdrop.innerHTML = html;
      wrap.classList.add("has-mention-backdrop");
    }
    syncGeometry();
  };

  const onCompositionStart = () => { isComposing = true; wrap.classList.remove("has-mention-backdrop"); };
  const onCompositionEnd = () => { isComposing = false; sync(); };
  const onFormResetOrSubmit = () => requestAnimationFrame(sync);

  textarea.addEventListener("input", sync);
  textarea.addEventListener("change", sync);
  textarea.addEventListener("scroll", syncGeometry);
  textarea.addEventListener("subcore:mention-sync", sync);
  textarea.addEventListener("compositionstart", onCompositionStart);
  textarea.addEventListener("compositionend", onCompositionEnd);
  textarea.form?.addEventListener("submit", onFormResetOrSubmit);
  textarea.form?.addEventListener("reset", onFormResetOrSubmit);

  const resizeObserver = typeof ResizeObserver === "function" ? new ResizeObserver(syncGeometry) : null;
  resizeObserver?.observe(textarea);

  const ctrl = {
    sync,
    destroy() {
      activeComposerControllers.delete(ctrl);
      textarea.removeEventListener("input", sync);
      textarea.removeEventListener("change", sync);
      textarea.removeEventListener("scroll", syncGeometry);
      textarea.removeEventListener("subcore:mention-sync", sync);
      textarea.removeEventListener("compositionstart", onCompositionStart);
      textarea.removeEventListener("compositionend", onCompositionEnd);
      textarea.form?.removeEventListener("submit", onFormResetOrSubmit);
      textarea.form?.removeEventListener("reset", onFormResetOrSubmit);
      resizeObserver?.disconnect();
      wrap.classList.remove("has-mention-backdrop");
      if (createdWrap && wrap.parentNode) {
        wrap.parentNode.insertBefore(textarea, wrap);
        wrap.remove();
      } else {
        backdrop.remove();
      }
      delete textarea.__subcoreMentionCtrl;
    },
  };

  textarea.__subcoreMentionCtrl = ctrl;
  activeComposerControllers.add(ctrl);
  sync();
  return ctrl;
}
