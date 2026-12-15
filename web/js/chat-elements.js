// Shared rich chat element descriptor contract for full chat rendering and compact reply previews.
// Every rich element (action cards, embeds, media, peer DMs, custom tags) resolves to one
// descriptor: { type, kind, icon, title, blurb, visual, payload }.
import {
  actionChipStyle,
  createActionChip,
  extractActionCards,
  findBalancedJsonObjectEnd,
  resolveSafeActionCardUrl,
} from "./action-cards.js";
import { isRichCardAction } from "./rich-cards.js";

const KIND_META = {
  device_deploy: ["deploy", "Device deploy"],
  device_deploy_error: ["warning", "Deploy paused"],
  studio_complete: ["check", "Studio update"],
  studio_halt: ["pause", "Studio paused"],
  music_play: ["music_play", "Music"],
  music_queue: ["music", "Music"],
  playlist_add: ["music", "Music"],
  playlist_remove: ["music", "Music"],
  playlist_rename: ["music", "Music"],
  totem_home: ["lightbulb", "Home action"],
  camera_glance: ["camera", "Camera glance"],
  schedule: ["schedule", "Schedule"],
  bluesky_like: ["heart", "Bluesky"],
  bluesky_repost: ["repost", "Bluesky"],
  bluesky_follow: ["user_plus", "Bluesky"],
  bluesky_unfollow: ["user_minus", "Bluesky"],
  bluesky_post: ["bluesky", "Bluesky post"],
  bluesky_profile: ["bluesky", "Bluesky"],
  bluesky_scroll: ["bluesky", "Bluesky"],
  story_reply: ["story", "Story reply"],
  image: ["photo", "Photo"],
  graphic: ["graphic", "Graphic"],
  peer_dm: ["peer_dm", "Peer DM"],
};

const collapseWs = (t) => String(t || "").replace(/\s+/g, " ").trim();
const truncateText = (t, maxLen) => (!maxLen || String(t || "").length <= maxLen ? String(t || "") : `${String(t).slice(0, Math.max(1, maxLen - 1)).trimEnd()}…`);
const humanizeTag = (tag) => { const w = String(tag || "").split("_").filter(Boolean).join(" "); return w ? w[0].toUpperCase() + w.slice(1) : "Card"; };
const tryJson = (raw) => { try { const o = JSON.parse(raw); return o && typeof o === "object" && !Array.isArray(o) ? o : null; } catch (_) { return null; } };

export const iconKeyForKind = (kind) => (KIND_META[String(kind || "").trim()] || ["action"])[0];
export const fallbackTitleForKind = (kind) => (KIND_META[String(kind || "").trim()] || [null, "Action card"])[1];
export const chatElementVisual = (kind, explicitIcon = null) => actionChipStyle(kind, explicitIcon || iconKeyForKind(kind));

function makeDescriptor(type, kind, title, blurb, payload, explicitIcon = null) {
  const normKind = collapseWs(kind) || "action";
  const icon = collapseWs(explicitIcon) || iconKeyForKind(normKind);
  return {
    type, kind: normKind, icon,
    title: collapseWs(title) || fallbackTitleForKind(normKind),
    blurb: collapseWs(blurb),
    visual: chatElementVisual(normKind, icon),
    payload,
  };
}

export function describeActionCard(action) {
  const kind = collapseWs(action?.kind) || "action";
  const sub = action?.subtitle ? String(action.subtitle).replaceAll(" · ", " — ") : "";
  return makeDescriptor("action_card", kind, action?.title || "", sub || action?.details?.[0] || action?.links?.[0]?.label || "", action, action?.icon);
}

export function describeBskyPost(post) {
  const handle = collapseWs(String(post?.handle || "").replace(/^@/, ""));
  return makeDescriptor("bsky_post", "bluesky_post", handle ? `@${handle}` : (collapseWs(post?.author_name) || "Bluesky post"), post?.text || "", post);
}

export const describeStoryReply = (story) => makeDescriptor("story_reply", "story_reply", story?.title || "Story reply", story?.caption || "", story);
export const describeMedia = (media, isSvg = false) => makeDescriptor("media", isSvg ? "graphic" : "image", isSvg ? "Graphic" : "Photo", "", media);
export const describePeerDm = (meta, body = "") => {
  const peer = collapseWs(meta?.peer_name || meta?.peer_id || "");
  return makeDescriptor("peer_dm", "peer_dm", peer ? `DM with ${peer}` : "Peer DM", "", { meta, body });
};
export const describeGenericTag = (tag, obj) =>
  makeDescriptor("generic", "card", collapseWs(obj?.title || obj?.label || obj?.name || "") || humanizeTag(tag), collapseWs(obj?.subtitle || obj?.text || obj?.summary || obj?.caption || ""), obj || { tag }, obj?.icon);

function peelTag(input, tagName, onPayload) {
  const prefix = `[[${tagName}:`;
  let out = "", cursor = 0;
  while (cursor < input.length) {
    const start = input.indexOf(prefix, cursor);
    if (start === -1) return out + input.slice(cursor);
    out += input.slice(cursor, start);
    let body = start + prefix.length;
    while (body < input.length && /\s/.test(input[body])) body += 1;
    if (input[body] === "{") {
      const end = findBalancedJsonObjectEnd(input, body);
      if (end !== -1) {
        let close = end + 1;
        while (close < input.length && /\s/.test(input[close])) close += 1;
        if (input.slice(close, close + 2) === "]]" && onPayload(input.slice(body, end + 1)) !== false) { cursor = close + 2; continue; }
      }
    } else {
      const end = input.indexOf("]]", body);
      if (end !== -1 && onPayload(input.slice(body, end).trim()) !== false) { cursor = end + 2; continue; }
    }
    out += prefix;
    cursor = start + prefix.length;
  }
  return out;
}

function salvageJsonField(raw, key) {
  const m = new RegExp(`"${key}"\\s*:\\s*("(?:\\\\.|[^"\\\\])+")`).exec(raw);
  if (!m) return "";
  try { const v = JSON.parse(m[1]); return typeof v === "string" ? collapseWs(v) : ""; } catch (_) { return ""; }
}

/** Single parser for ALL rich chat elements; both full chat rendering and reply previews pull from this result. */
export function parseChatElements(rawText, opts = {}) {
  const role = opts.role || "any";
  const normalizeSvg = typeof opts.normalizeSvg === "function" ? opts.normalizeSvg : (s) => s;
  const salvageTruncated = Boolean(opts.salvageTruncated);
  let working = String(rawText || "");
  if (!working.trim()) return { cleaned: "", elements: [], peerDm: null, story: null, images: [], bskyCards: [], actions: [] };

  let peerDm = null, story = null;
  const images = [], bskyCards = [], actions = [], genericCards = [], mediaFlags = [];

  if (working.trimStart().startsWith("[[peer_dm:")) {
    let capturedMeta = null;
    const afterPeer = peelTag(working.trimStart(), "peer_dm", (payload) => {
      if (capturedMeta) return false;
      const meta = tryJson(payload);
      if (!meta) return false;
      capturedMeta = meta;
      return true;
    });
    if (capturedMeta) {
      const body = afterPeer.trim();
      peerDm = { meta: capturedMeta, body };
      if (role !== "any") return { cleaned: body, elements: [describePeerDm(capturedMeta, body)], peerDm, story: null, images: [], bskyCards: [], actions: [] };
      working = body;
    }
  }

  if (role === "user" || role === "any") {
    working = peelTag(working, "story_reply", (payload) => { if (story) return true; const o = tryJson(payload); if (!o) return false; story = o; return true; });
    const legacyStory = /^\(replying to your story:\s*"([\s\S]*?)"\)\s*/i.exec(working);
    if (legacyStory) { if (!story) story = { caption: legacyStory[1], mood_color: "#A78BFA" }; working = working.slice(legacyStory[0].length); }
  }

  const pushMedia = (path, isSvg = false) => { images.push(path); mediaFlags.push({ path, isSvg }); return ""; };
  working = working.replace(/\[\[image:(\/(?:gallery|sandbox)\/[A-Za-z0-9._\-\/]+)\]\]/g, (_, p) => pushMedia(p));
  if (salvageTruncated) working = peelTag(working, "image", (p) => { pushMedia(p); return true; });
  working = working.replace(/\[!\[[^\]]*\]\((\/(?:gallery|sandbox)\/[A-Za-z0-9._\-\/]+\.(?:png|jpe?g|webp|gif|svg))\)\]\([^)]+\)/gi, (_, p) => pushMedia(p));
  working = working.replace(/!\[[^\]]*\]\((\/(?:gallery|sandbox)\/[A-Za-z0-9._\-\/]+\.(?:png|jpe?g|webp|gif|svg))\)/gi, (_, p) => pushMedia(p));
  working = working.replace(/(?:```(?:svg|xml|html)?\s*)?(<svg\b[\s\S]*?<\/svg>)(?:\s*```)?/gi, (_, svg) => pushMedia("data:image/svg+xml;charset=utf-8," + encodeURIComponent(normalizeSvg(svg)), true));

  if (role === "assistant" || role === "any") {
    working = peelTag(working, "bsky_post", (payload) => { const o = tryJson(payload); if (!o || (!o.text && !salvageTruncated)) return false; bskyCards.push(o); return true; });
    const actRes = extractActionCards(working);
    working = actRes.cleaned;
    actions.push(...actRes.actions);
  }

  if (salvageTruncated) {
    working = working.replace(/\[\[([a-z0-9_]{1,32}):([\s\S]*?)\]\]/gi, (_, tag, payload) => { genericCards.push(describeGenericTag(tag, tryJson(payload.trim()))); return ""; });
    const idx = working.indexOf("[[");
    if (idx !== -1) {
      const tail = working.slice(idx), low = tail.toLowerCase();
      if (!actions.length && low.startsWith("[[action_card:")) {
        const kind = salvageJsonField(tail, "kind") || "action";
        actions.push({ kind, icon: salvageJsonField(tail, "icon") || null, title: salvageJsonField(tail, "title") || fallbackTitleForKind(kind), subtitle: salvageJsonField(tail, "subtitle") || null, url: null });
      } else if (!bskyCards.length && low.startsWith("[[bsky_post:")) bskyCards.push({ handle: salvageJsonField(tail, "handle"), text: salvageJsonField(tail, "text") });
      else if (!story && low.startsWith("[[story_reply:")) story = { title: salvageJsonField(tail, "title") || "Story reply", caption: salvageJsonField(tail, "caption") };
      else if (!genericCards.length) {
        const m = /^\[\[([a-z0-9_]{1,32}):/i.exec(tail);
        if (m) genericCards.push(describeGenericTag(m[1], { icon: salvageJsonField(tail, "icon"), title: salvageJsonField(tail, "title"), subtitle: salvageJsonField(tail, "subtitle") }));
      }
      working = working.slice(0, idx);
    }
  }

  const elements = [
    ...actions.map(describeActionCard), ...bskyCards.map(describeBskyPost),
    ...(story ? [describeStoryReply(story)] : []), ...(peerDm ? [describePeerDm(peerDm.meta, peerDm.body)] : []),
    ...genericCards, ...mediaFlags.map((m) => describeMedia(m.path, m.isSvg)),
  ];
  return { cleaned: working.trim(), elements, peerDm, story, images, bskyCards, actions };
}

function combineTitleBlurb(title, blurb, maxLen = 110) {
  const [t, b] = [collapseWs(title), collapseWs(blurb)];
  if (!b || b.toLowerCase() === t.toLowerCase()) return truncateText(t, maxLen);
  return truncateText(t ? `${t} — ${b}` : b, maxLen);
}

export function summarizeMessageForReply(rawText, maxLen = 110) {
  const parsed = parseChatElements(rawText, { role: "any", salvageTruncated: true });
  const prose = collapseWs(parsed.cleaned);
  if (prose) {
    const media = parsed.elements.find((e) => e.type === "media");
    const snippet = truncateText(prose, maxLen);
    return { kind: media?.kind || null, icon: media?.icon || null, title: null, blurb: snippet, snippet };
  }
  const d = parsed.elements[0];
  if (d) return { kind: d.kind, icon: d.icon, title: d.title || null, blurb: d.blurb, snippet: combineTitleBlurb(d.title, d.blurb, maxLen) };
  return { kind: null, icon: null, title: null, blurb: "", snippet: "" };
}

export function resolveReplyPreviewDisplay(replyPreview, maxLen = 110) {
  if (!replyPreview) return { kind: null, icon: null, title: null, blurb: "Message", visual: null, text: "Message" };
  if (typeof replyPreview === "string") {
    const s = summarizeMessageForReply(replyPreview, maxLen);
    return { kind: s.kind, icon: s.icon, title: s.title, blurb: s.blurb, visual: s.kind ? chatElementVisual(s.kind, s.icon) : null, text: s.snippet || s.title || "Message" };
  }
  const explicitKind = typeof replyPreview.kind === "string" && replyPreview.kind.trim() ? replyPreview.kind.trim() : null;
  const explicitIcon = typeof replyPreview.icon === "string" && replyPreview.icon.trim() ? replyPreview.icon.trim() : null;
  const explicitTitle = typeof replyPreview.title === "string" && replyPreview.title.trim() ? collapseWs(replyPreview.title) : null;
  const rawSnippet = String(replyPreview.snippet || "");

  if (explicitKind) {
    let blurb = typeof replyPreview.blurb === "string" ? collapseWs(replyPreview.blurb) : "";
    if (!blurb && rawSnippet) {
      const clean = collapseWs(rawSnippet);
      if (explicitTitle) {
        const prefix = `${explicitTitle} — `;
        blurb = clean.startsWith(prefix) ? collapseWs(clean.slice(prefix.length)) : (clean.toLowerCase() === explicitTitle.toLowerCase() ? "" : clean);
      } else blurb = clean;
    }
    const title = explicitTitle || (blurb ? null : fallbackTitleForKind(explicitKind));
    const icon = explicitIcon || iconKeyForKind(explicitKind);
    return { kind: explicitKind, icon, title, blurb, visual: chatElementVisual(explicitKind, icon), text: combineTitleBlurb(title || "", blurb, maxLen) || fallbackTitleForKind(explicitKind) };
  }
  const parsed = summarizeMessageForReply(rawSnippet, maxLen);
  if (parsed.kind || parsed.snippet) {
    return { kind: parsed.kind, icon: parsed.icon, title: parsed.title, blurb: parsed.blurb, visual: parsed.kind ? chatElementVisual(parsed.kind, parsed.icon) : null, text: parsed.snippet || parsed.title || "Message" };
  }
  if (explicitTitle) return { kind: null, icon: null, title: explicitTitle, blurb: "", visual: null, text: truncateText(explicitTitle, maxLen) };
  return { kind: null, icon: null, title: null, blurb: "Message", visual: null, text: "Message" };
}

export function renderReplyPreviewLine(containerEl, replyPreview, opts = {}) {
  if (!containerEl) return null;
  const summary = resolveReplyPreviewDisplay(replyPreview, opts.maxLen || 110);
  if (typeof containerEl.replaceChildren === "function") containerEl.replaceChildren();
  else { containerEl.innerHTML = ""; containerEl.textContent = ""; if (Array.isArray(containerEl.children)) containerEl.children.length = 0; }
  if (!summary.kind || !summary.visual) { containerEl.textContent = summary.text || "Message"; return summary; }

  const row = document.createElement("span");
  row.className = "reply-preview-line";
  row.dataset.replyKind = summary.kind;

  const iconEl = document.createElement("span");
  iconEl.className = "reply-preview-icon";
  iconEl.setAttribute("aria-hidden", "true");
  iconEl.style.color = summary.visual.accent;
  iconEl.style.background = summary.visual.bg;
  iconEl.style.borderColor = summary.visual.border;
  iconEl.innerHTML = summary.visual.svg;
  row.appendChild(iconEl);

  const textEl = document.createElement("span");
  textEl.className = "reply-preview-text";
  const addPart = (cls, text) => { const s = document.createElement("span"); s.className = cls; s.textContent = text; textEl.appendChild(s); };
  if (summary.title) addPart("reply-preview-title", summary.title);
  if (summary.title && summary.blurb) addPart("reply-preview-sep", " — ");
  if (summary.blurb) addPart("reply-preview-blurb", summary.blurb);
  row.appendChild(textEl);
  containerEl.appendChild(row);
  return summary;
}

if (typeof window !== "undefined") {
  window.SubcoreActionCards = {
    extractActionCards,
    resolveSafeActionCardUrl,
    stripActionCardTokensForSnippet: (raw) => summarizeMessageForReply(raw, 0).snippet,
    actionChipStyle,
    chatElementVisual,
    describeActionCard,
    fallbackTitleForKind,
    iconKeyForKind,
    parseChatElements,
    summarizeMessageForReply,
    resolveReplyPreviewDisplay,
    renderReplyPreviewLine,
    createActionChip,
    isRichCardAction,
  };
}
