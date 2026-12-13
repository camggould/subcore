let currentAgentName = "Subcore";
let currentAgentAvatarUrl = "";
const BUBBLE_PRESETS = ["#0A84FF", "#5E5CE6", "#10B981", "#D97757", "#FF5E57", "#BF5AF2", "#2E2E38"];

function computeContrastFg(hex) {
  const m = /^#?([0-9a-f]{6})$/i.exec((hex || "").trim());
  if (!m) return "#ffffff";
  const n = parseInt(m[1], 16);
  const r = (n >> 16) & 255, g = (n >> 8) & 255, b = n & 255;
  const lum = (0.299 * r + 0.587 * g + 0.114 * b) / 255;
  return lum > 0.68 ? "#0d0d12" : "#ffffff";
}

function applyAgentBubbleColor(hex) {
  const clean = /^#[0-9a-f]{6}$/i.test(hex) ? hex : "#0A84FF";
  document.documentElement.style.setProperty("--agent-bubble-bg", clean);
  document.documentElement.style.setProperty("--agent-bubble-fg", computeContrastFg(clean));
  try { localStorage.setItem("subcore.agentBubbleColor", clean); } catch (_) {}
  const picker = document.getElementById("bubbleColorPicker");
  if (picker) picker.value = clean;
}

(function initBubbleColorUI() {
  let saved = "#0A84FF";
  try { saved = localStorage.getItem("subcore.agentBubbleColor") || "#0A84FF"; } catch (_) {}
  applyAgentBubbleColor(saved);
  const picker = document.getElementById("bubbleColorPicker");
  if (picker) picker.addEventListener("input", (e) => applyAgentBubbleColor(e.target.value));
  const wrap = document.getElementById("bubbleColorSwatches");
  if (wrap) {
    BUBBLE_PRESETS.forEach((hex) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "w-6 h-6 rounded-full border border-white/25 cursor-pointer hover:scale-110 transition-transform";
      btn.style.background = hex;
      btn.title = hex;
      btn.addEventListener("click", () => applyAgentBubbleColor(hex));
      wrap.appendChild(btn);
    });
  }
})();

function createAvatarNode(sizeClass = "w-7 h-7", sender = null) {
  const name = sender ? (sender.name || "A") : (currentAgentName || "S");
  const avatarPath = sender ? (sender.avatar_url || sender.avatarUrl || "") : currentAgentAvatarUrl;
  const url = avatarPath ? (sender ? resolveHubAssetUrl(avatarPath, sender.id || null) : avatarPath) : "";
  const accent = sender?.accent || "";
  const initial = name.trim().slice(0, 1).toUpperCase() || "S";
  if (url) {
    const wrap = document.createElement("div");
    wrap.className = `${sizeClass} rounded-full overflow-hidden border border-white/[0.16] bg-[#14141a] flex items-center justify-center shrink-0`;
    const img = document.createElement("img");
    img.src = url;
    img.alt = name;
    img.className = "w-full h-full object-cover";
    const fb = document.createElement("span");
    fb.className = "hidden text-[11px] font-semibold text-white";
    fb.textContent = initial;
    img.onerror = () => {
      img.style.display = "none";
      fb.classList.remove("hidden");
    };
    wrap.appendChild(img);
    wrap.appendChild(fb);
    return wrap;
  }
  const fallback = document.createElement("div");
  fallback.className = `${sizeClass} rounded-full bg-[#1a1a22] border border-white/[0.12] text-[#e4e4e7] text-[11px] font-semibold flex items-center justify-center shrink-0`;
  if (accent) fallback.style.background = `${accent}33`;
  fallback.textContent = initial;
  return fallback;
}

function createImessageTypingRow() {
  const row = document.createElement("div");
  row.className = "flex items-end gap-2.5 py-1";
  row.appendChild(createAvatarNode("w-7 h-7"));
  const stack = document.createElement("div");
  stack.className = "space-y-1";
  const bubble = document.createElement("div");
  bubble.className = "imessage-typing-bubble";
  bubble.innerHTML = `<span class="imessage-dot"></span><span class="imessage-dot"></span><span class="imessage-dot"></span>`;
  stack.appendChild(bubble);
  const steps = document.createElement("div");
  steps.className = "work-steps space-y-1 pl-1 text-[11.5px] text-[#6e6e77] hidden";
  stack.appendChild(steps);
  row.appendChild(stack);
  return row;
}

let lastRenderedTimestampMs = null;

function formatShortClock(date) {
  return date.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
}

function formatImessageDivider(date) {
  const now = new Date();
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  const startOfMsg = new Date(date.getFullYear(), date.getMonth(), date.getDate());
  const diffDays = Math.round((startOfToday - startOfMsg) / 86400000);
  const clock = formatShortClock(date);
  if (diffDays === 0) return { lead: "Today", tail: clock };
  if (diffDays === 1) return { lead: "Yesterday", tail: clock };
  if (diffDays >= 2 && diffDays < 7) {
    const wd = date.toLocaleDateString([], { weekday: "long" });
    return { lead: wd, tail: clock };
  }
  const md = date.toLocaleDateString([], { month: "short", day: "numeric" });
  return { lead: md, tail: `at ${clock}` };
}

function createTimeDividerElement(date) {
  const parts = formatImessageDivider(date);
  const sep = document.createElement("div");
  sep.className = "flex justify-center items-center gap-1 pt-3 pb-1 text-[11px] text-[#7a7a85] select-none";
  sep.innerHTML = `<span class="font-semibold">${parts.lead}</span><span>${parts.tail}</span>`;
  return sep;
}

function shouldInsertTimeDivider(prevMs, date) {
  const ms = date.getTime();
  if (Number.isNaN(ms)) return false;
  if (prevMs === null) return true;
  const prev = new Date(prevMs);
  return Math.abs(ms - prevMs) >= 15 * 60 * 1000 || prev.toDateString() !== date.toDateString();
}

function maybeInsertTimeDivider(date) {
  const ms = date.getTime();
  if (Number.isNaN(ms)) return;
  if (shouldInsertTimeDivider(lastRenderedTimestampMs, date)) {
    const sep = createTimeDividerElement(date);
    if (remoteWorkingEl && remoteWorkingEl.parentNode === chatList) {
      chatList.insertBefore(sep, remoteWorkingEl);
    } else if (activeWorkingEl && activeWorkingEl.parentNode === chatList) {
      chatList.insertBefore(sep, activeWorkingEl);
    } else {
      chatList.appendChild(sep);
    }
  }
  lastRenderedTimestampMs = ms;
}

function extractBskyCards(rawText) {
  const cards = [];
  const cleaned = (rawText || "").replace(/\[\[bsky_post:(\{[^\n]*?\})\]\]/g, (_, jsonStr) => {
    try {
      const obj = JSON.parse(jsonStr);
      if (obj && obj.text) cards.push(obj);
    } catch (_) {}
    return "";
  }).trim();
  return { cleaned, cards };
}

function createBskyPostCard(post) {
  const handle = (post.handle || bskyHandleCache || "").replace(/^@/, "");
  const isSelf = post.is_self !== false && (!!bskyHandleCache ? handle.toLowerCase() === bskyHandleCache.toLowerCase() : true);
  const displayName = isSelf ? currentAgentName : (post.author_name || handle.split(".")[0]);
  const postUrl = post.url || `https://bsky.app/profile/${handle}`;
  const card = document.createElement("div");
  card.className = "max-w-[88%] rounded-2xl overflow-hidden border border-sky-400/30 shadow-[0_8px_28px_rgba(0,133,255,0.14)]";
  card.style.background = isSelf
    ? "linear-gradient(135deg, rgba(0, 133, 255, 0.16) 0%, rgba(15, 20, 32, 0.96) 55%, rgba(13, 15, 24, 0.98) 100%)"
    : "linear-gradient(135deg, rgba(14, 165, 233, 0.10) 0%, rgba(18, 20, 28, 0.96) 55%, rgba(13, 14, 20, 0.98) 100%)";

  const header = document.createElement("div");
  header.className = "flex items-center justify-between gap-2 px-3.5 pt-3 pb-2";

  const authorRow = document.createElement("div");
  authorRow.className = "flex items-center gap-2 min-w-0";
  if (isSelf) {
    authorRow.appendChild(createAvatarNode("w-7 h-7"));
  } else {
    const mono = document.createElement("div");
    mono.className = "w-7 h-7 rounded-full bg-sky-500/20 border border-sky-400/35 flex items-center justify-center text-[11px] font-bold text-sky-200 uppercase shrink-0";
    mono.textContent = handle.slice(0, 1);
    authorRow.appendChild(mono);
  }
  const nameWrap = document.createElement("div");
  nameWrap.className = "min-w-0 leading-tight";
  const nameEl = document.createElement("div");
  nameEl.className = "text-[12.5px] font-semibold text-[#f4f7fb] truncate";
  nameEl.textContent = displayName;
  const handleEl = document.createElement("div");
  handleEl.className = "text-[11px] text-sky-300/80 truncate";
  handleEl.textContent = `@${handle}`;
  nameWrap.appendChild(nameEl);
  nameWrap.appendChild(handleEl);
  authorRow.appendChild(nameWrap);

  const badge = document.createElement("span");
  badge.className = "inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[10px] font-semibold tracking-wide bg-[#0085ff]/20 border border-[#0085ff]/40 text-sky-200 shrink-0";
  badge.innerHTML = `<svg viewBox="0 0 600 530" class="w-3 h-3 fill-[#38bdf8]"><path d="m135.72 44.03c66.496 49.921 138.02 151.14 164.28 205.46 26.262-54.316 97.782-155.54 164.28-205.46 47.98-36.021 125.72-63.892 125.72 24.795 0 17.712-10.155 148.79-16.111 170.07-20.703 73.984-96.144 92.854-163.25 81.433 117.3 19.964 147.14 86.092 82.697 152.22-122.39 125.59-175.91-31.511-189.63-71.766-2.514-7.3797-3.6904-10.832-3.7077-7.8964-0.0174-2.9357-1.1937 0.51669-3.7077 7.8964-13.714 40.255-67.233 197.36-189.63 71.766-64.444-66.128-34.605-132.26 82.697-152.22-67.108 11.421-142.55-7.4491-163.25-81.433-5.9562-21.282-16.111-152.36-16.111-170.07 0-88.687 77.742-60.816 125.72-24.795z"/></svg><span>Bluesky</span>`;

  header.appendChild(authorRow);
  header.appendChild(badge);
  card.appendChild(header);

  const textEl = document.createElement("div");
  textEl.className = "px-3.5 pb-3 text-[14px] leading-relaxed text-[#f2f6ff] whitespace-pre-wrap break-words";
  textEl.textContent = post.text;
  card.appendChild(textEl);

  const footer = document.createElement("div");
  footer.className = "flex items-center justify-between px-3.5 py-2 bg-black/25 border-t border-white/[0.06] text-[11px]";
  const liveTag = document.createElement("span");
  liveTag.className = "text-sky-200/70";
  liveTag.textContent = isSelf ? "Published live to the open web" : "Shared from Bluesky";
  const link = document.createElement("a");
  link.href = postUrl;
  link.target = "_blank";
  link.rel = "noopener noreferrer";
  link.className = "font-medium text-sky-300 hover:text-sky-200 hover:underline";
  link.textContent = "Open on Bluesky ↗";
  footer.appendChild(liveTag);
  footer.appendChild(link);
  card.appendChild(footer);

  card.classList.add("cursor-pointer", "hover:border-sky-400/50", "transition-colors");
  card.addEventListener("click", (e) => {
    if (e.target?.closest?.("a")) return;
    const sel = window.getSelection?.()?.toString();
    if (sel && sel.length > 0) return;
    openUrlExternally(postUrl);
  });

  return card;
}

function extractActionCards(rawText) {
  const actions = [];
  const cleaned = (rawText || "").replace(/\[\[action_card:(\{[^\n]*?\})\]\]/g, (_, jsonStr) => {
    try {
      const obj = JSON.parse(jsonStr);
      if (obj && obj.title) actions.push(obj);
    } catch (_) {}
    return "";
  }).trim();
  return { cleaned, actions };
}

function actionChipStyle(kind) {
  switch (kind) {
    case "bluesky_like":
      return {
        svg: `<svg width="12" height="12" viewBox="0 0 24 24" fill="currentColor"><path d="M12 21.35l-1.45-1.32C5.4 15.36 2 12.28 2 8.5 2 5.42 4.42 3 7.5 3c1.74 0 3.41.81 4.5 2.09C13.09 3.81 14.76 3 16.5 3 19.58 3 22 5.42 22 8.5c0 3.78-3.4 6.86-8.55 11.54L12 21.35z"/></svg>`,
        accent: "#f472b6", bg: "rgba(244, 114, 182, 0.12)", border: "rgba(244, 114, 182, 0.30)",
      };
    case "bluesky_repost":
      return {
        svg: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><polyline points="17 1 21 5 17 9"/><path d="M3 11V9a4 4 0 0 1 4-4h14"/><polyline points="7 23 3 19 7 15"/><path d="M21 13v2a4 4 0 0 1-4 4H3"/></svg>`,
        accent: "#34d399", bg: "rgba(52, 211, 153, 0.12)", border: "rgba(52, 211, 153, 0.30)",
      };
    case "bluesky_follow":
      return {
        svg: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M16 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2"/><circle cx="8.5" cy="7" r="4"/><line x1="20" y1="8" x2="20" y2="14"/><line x1="23" y1="11" x2="17" y2="11"/></svg>`,
        accent: "#38bdf8", bg: "rgba(56, 189, 248, 0.12)", border: "rgba(56, 189, 248, 0.30)",
      };
    case "bluesky_unfollow":
      return {
        svg: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M16 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2"/><circle cx="8.5" cy="7" r="4"/><line x1="17" y1="11" x2="23" y2="11"/></svg>`,
        accent: "#94a3b8", bg: "rgba(148, 163, 184, 0.12)", border: "rgba(148, 163, 184, 0.28)",
      };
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
    case "music_queue":
    case "playlist_add":
    case "playlist_remove":
    case "playlist_rename":
      return {
        svg: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/></svg>`,
        accent: "#fb7185", bg: "rgba(244, 63, 94, 0.13)", border: "rgba(251, 113, 133, 0.32)",
      };
    case "totem_home":
      return {
        svg: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M9 18h6"/><path d="M10 22h4"/><path d="M12 2a7 7 0 0 0-4 12.7V17h8v-2.3A7 7 0 0 0 12 2z"/></svg>`,
        accent: "#fbbf24",
        bg: "linear-gradient(135deg, rgba(251, 191, 36, 0.18), rgba(245, 158, 11, 0.08))",
        border: "rgba(251, 191, 36, 0.38)",
      };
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
    case "studio_complete":
      return {
        svg: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"/></svg>`,
        accent: "#34d399", bg: "linear-gradient(135deg, rgba(16, 185, 129, 0.16), rgba(56, 189, 248, 0.12))", border: "rgba(52, 211, 153, 0.38)",
      };
    case "studio_halt":
      return {
        svg: `<svg width="12" height="12" viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="4" width="4" height="16" rx="1"/><rect x="14" y="4" width="4" height="16" rx="1"/></svg>`,
        accent: "#fbbf24", bg: "rgba(251, 191, 36, 0.13)", border: "rgba(251, 191, 36, 0.34)",
      };
    default:
      return {
        svg: `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><polygon points="13 2 3 14 12 14 11 22 21 10 12 10 13 2"/></svg>`,
        accent: "#93c5fd", bg: "rgba(147, 197, 253, 0.12)", border: "rgba(147, 197, 253, 0.28)",
      };
  }
}

let lightboxCurrentUrl = "";
let lightboxCurrentFilename = "image.png";
let lightboxZoomed = false;

function openMediaLightbox(rawPath, label = "Image") {
  const modal = document.getElementById("mediaLightboxModal");
  const img = document.getElementById("mediaLightboxImg");
  const title = document.getElementById("mediaLightboxTitle");
  const extLink = document.getElementById("btnMediaOpenExternal");
  const zoomBtn = document.getElementById("btnMediaZoom");
  if (!modal || !img) return;
  const isDataUrl = typeof rawPath === "string" && /^data:/i.test(rawPath);
  const isSvg = (typeof rawPath === "string" && (rawPath.startsWith("data:image/svg+xml") || /\.svg(\?|$)/i.test(rawPath)))
    || /\.svg$/i.test(String(label || ""));
  const fullUrl = isDataUrl ? rawPath : resolveHubAssetUrl(rawPath);
  lightboxCurrentUrl = fullUrl;
  lightboxCurrentFilename = isDataUrl
    ? (label && label !== "Image" ? label : "diagram.svg")
    : ((rawPath || "image.png").split("/").pop() || "image.png");
  lightboxZoomed = false;
  img.src = fullUrl;
  img.style.transform = "scale(1)";
  img.style.cursor = "zoom-in";
  if (isSvg) {
    img.className = "w-[min(86vw,960px)] max-h-[82vh] rounded-xl shadow-2xl border border-white/[0.12] bg-[#11121a] p-4 object-contain transition-transform duration-200 cursor-zoom-in select-none";
  } else {
    img.className = "max-w-[92vw] max-h-[82vh] rounded-xl shadow-2xl border border-white/[0.12] object-contain transition-transform duration-200 cursor-zoom-in select-none";
  }
  if (zoomBtn) zoomBtn.textContent = "Zoom";
  if (title) title.textContent = label || lightboxCurrentFilename;
  if (extLink) {
    if (isDataUrl) {
      extLink.classList.add("hidden");
    } else {
      extLink.href = fullUrl;
      extLink.classList.remove("hidden");
    }
  }
  modal.classList.remove("hidden");
}

function closeMediaLightbox() {
  document.getElementById("mediaLightboxModal")?.classList.add("hidden");
}

async function downloadMediaUrl(url, filename) {
  if (!url) return;
  try {
    const res = await fetch(url);
    const blob = await res.blob();
    const blobUrl = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = blobUrl;
    a.download = filename || "subcore-image";
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(blobUrl), 1500);
  } catch (_) {
    window.open(url, "_blank", "noopener,noreferrer");
  }
}

function toggleMediaLightboxZoom() {
  const img = document.getElementById("mediaLightboxImg");
  const zoomBtn = document.getElementById("btnMediaZoom");
  if (!img) return;
  lightboxZoomed = !lightboxZoomed;
  img.style.transform = lightboxZoomed ? "scale(1.85)" : "scale(1)";
  img.style.cursor = lightboxZoomed ? "zoom-out" : "zoom-in";
  if (zoomBtn) zoomBtn.textContent = lightboxZoomed ? "Reset" : "Zoom";
}

document.getElementById("btnMediaClose")?.addEventListener("click", closeMediaLightbox);
document.getElementById("btnMediaZoom")?.addEventListener("click", toggleMediaLightboxZoom);
document.getElementById("btnMediaDownload")?.addEventListener("click", () => {
  downloadMediaUrl(lightboxCurrentUrl, lightboxCurrentFilename);
});
document.getElementById("mediaLightboxImg")?.addEventListener("click", (e) => {
  e.stopPropagation();
  toggleMediaLightboxZoom();
});
document.getElementById("mediaLightboxBackdrop")?.addEventListener("click", (e) => {
  if (e.target === e.currentTarget) closeMediaLightbox();
});
window.addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    closeMediaLightbox();
    closeStoryViewer();
  } else if (!document.getElementById("storyViewerModal")?.classList.contains("hidden")) {
    if (document.activeElement?.id === "storyReplyInput") return;
    if (e.key === "ArrowRight" || e.key === " ") { e.preventDefault(); stepStory(1); }
    else if (e.key === "ArrowLeft") { e.preventDefault(); stepStory(-1); }
  }
});

// ---- Ephemeral 24h Agent Story Viewer ----
const storyState = {
  stories: [],
  unseenCount: 0,
  index: 0,
  progress: 0,
  timer: null,
  paused: false,
};

function updateStoryRing(storiesSnap) {
  const list = Array.isArray(storiesSnap?.active_stories) ? storiesSnap.active_stories : [];
  const unseen = Number(storiesSnap?.unseen_count || 0);
  storyState.stories = list;
  storyState.unseenCount = unseen;
  for (const triggerId of ["storyAvatarTrigger", "chatStoryAvatarTrigger"]) {
    const trigger = document.getElementById(triggerId);
    if (!trigger) continue;
    trigger.classList.remove("story-ring-unseen", "story-ring-seen", "cursor-pointer", "cursor-default");
    if (list.length > 0) {
      trigger.classList.add(unseen > 0 ? "story-ring-unseen" : "story-ring-seen", "cursor-pointer");
      trigger.title = unseen > 0 ? `${unseen} new in ${currentAgentName}'s Story` : `View ${currentAgentName}'s Story`;
    } else {
      trigger.classList.add("cursor-default");
      trigger.title = currentAgentName;
    }
  }
  const pill = document.getElementById("storyUnseenPill");
  if (pill) {
    if (unseen > 0) {
      pill.textContent = unseen === 1 ? "New story" : `${unseen} new stories`;
      pill.classList.remove("hidden");
    } else {
      pill.classList.add("hidden");
    }
  }
}

function openStoryViewer() {
  if (!storyState.stories.length) return;
  const firstUnseen = storyState.stories.findIndex((s) => !s.viewed_at);
  storyState.index = firstUnseen >= 0 ? firstUnseen : 0;
  storyState.progress = 0;
  storyState.paused = false;
  document.getElementById("storyViewerModal")?.classList.remove("hidden");
  renderCurrentStory();
  startStoryTimer();
}

function closeStoryViewer() {
  document.getElementById("storyViewerModal")?.classList.add("hidden");
  if (storyState.timer) {
    clearInterval(storyState.timer);
    storyState.timer = null;
  }
}

function startStoryTimer() {
  if (storyState.timer) clearInterval(storyState.timer);
  storyState.timer = setInterval(() => {
    if (storyState.paused || document.activeElement?.id === "storyReplyInput") return;
    storyState.progress += 0.05 / 6.8;
    const activeBar = document.querySelector(`[data-story-bar="${storyState.index}"]`);
    if (activeBar) activeBar.style.width = `${Math.min(100, storyState.progress * 100)}%`;
    if (storyState.progress >= 1) stepStory(1);
  }, 50);
}

function stepStory(delta) {
  if (delta > 0) {
    if (storyState.index + 1 < storyState.stories.length) {
      storyState.index += 1;
      storyState.progress = 0;
      renderCurrentStory();
    } else {
      closeStoryViewer();
    }
  } else {
    if (storyState.progress > 0.18) {
      storyState.progress = 0;
      renderCurrentStory();
    } else if (storyState.index > 0) {
      storyState.index -= 1;
      storyState.progress = 0;
      renderCurrentStory();
    }
  }
}

function renderCurrentStory() {
  const s = storyState.stories[storyState.index];
  if (!s) return closeStoryViewer();
  const accent = s.mood_color || "#818CF8";
  const glow = document.getElementById("storyBgGlow");
  if (glow) {
    glow.style.background = `radial-gradient(circle at 50% 24%, ${accent}44 0%, transparent 62%), radial-gradient(circle at 85% 84%, rgba(99,102,241,0.22) 0%, transparent 55%)`;
  }
  const bars = document.getElementById("storyProgressBars");
  if (bars) {
    bars.innerHTML = storyState.stories.map((_, i) => {
      const w = i < storyState.index ? 100 : (i === storyState.index ? storyState.progress * 100 : 0);
      return `<div class="flex-1 h-[2.5px] rounded-full bg-white/25 overflow-hidden"><div data-story-bar="${i}" class="h-full bg-white/95 rounded-full" style="width:${w}%"></div></div>`;
    }).join("");
  }
  const avWrap = document.getElementById("storyHeaderAvatar");
  if (avWrap) {
    avWrap.innerHTML = "";
    avWrap.appendChild(createAvatarNode("w-8 h-8"));
  }
  const nameEl = document.getElementById("storyHeaderName");
  if (nameEl) nameEl.textContent = currentAgentName;
  const ageEl = document.getElementById("storyHeaderAge");
  if (ageEl) ageEl.textContent = formatRelativeTime(s.created_at) || "Just now";
  const humanizeStorySource = (raw) => {
    const key = String(raw || "").trim().toLowerCase();
    const known = {
      bandcamp_daily: "Bandcamp Daily",
      hacker_news: "Hacker News",
      hackernews: "Hacker News",
      apple_music: "Apple Music",
      ambient_vision: "Through his eyes",
      camera: "Through his eyes",
      eyes: "Through his eyes",
      bluesky: "Bluesky",
      wikipedia: "Wikipedia",
      arxiv: "arXiv",
      studio: "Studio",
    };
    if (known[key]) return known[key];
    return String(raw || "").replace(/[_-]+/g, " ").replace(/\b\w/g, (m) => m.toUpperCase());
  };
  const kindEl = document.getElementById("storyHeaderKind");
  const isEyesStory = s.kind === "media"
    || String(s.media_path || "").includes("eyes-")
    || String(s.source || "").toLowerCase().includes("eyes")
    || String(s.source || "").toLowerCase() === "ambient_vision";
  const headerKindLabel = isEyesStory
    ? "Through his eyes"
    : ({ exploration: "Explored", studio: "Studio", music: "Listening & Music", thought: s.media_path ? "Snapshot" : "Thought" }[s.kind] || "Story");
  if (kindEl) {
    kindEl.textContent = headerKindLabel;
    kindEl.style.color = accent;
  }
  const mediaWrap = document.getElementById("storyMediaWrap");
  if (mediaWrap) {
    if (s.media_path) {
      const url = resolveHubAssetUrl(s.media_path);
      mediaWrap.innerHTML = `<img src="${escapeHtml(url)}" alt="Story visual" class="block mx-auto max-w-full w-auto h-auto max-h-[340px] object-contain rounded-2xl border border-white/15 bg-[#11121a] shadow-xl" />`;
      mediaWrap.classList.remove("hidden");
    } else {
      mediaWrap.innerHTML = "";
      mediaWrap.classList.add("hidden");
    }
  }
  const titleWrap = document.getElementById("storyTitleWrap");
  const srcEl = document.getElementById("storySourceLabel");
  const ttlEl = document.getElementById("storyTitleText");
  if (titleWrap && ttlEl) {
    if (s.title) {
      if (srcEl) {
        const pretty = s.source ? humanizeStorySource(s.source) : "";
        srcEl.textContent = pretty.toLowerCase() === headerKindLabel.toLowerCase() ? "" : pretty;
        srcEl.style.color = accent;
      }
      ttlEl.textContent = s.title;
      titleWrap.classList.remove("hidden");
    } else {
      titleWrap.classList.add("hidden");
    }
  }
  const capEl = document.getElementById("storyCaptionText");
  if (capEl) {
    capEl.textContent = s.caption || "";
    capEl.className = s.media_path
      ? "relative z-20 text-[16px] font-medium text-white/95 leading-relaxed whitespace-pre-wrap break-words"
      : "relative z-20 text-[21px] font-medium text-white/95 leading-relaxed whitespace-pre-wrap break-words";
  }
  const linkEl = document.getElementById("storyLinkPill");
  if (linkEl) {
    if (s.url) {
      linkEl.href = s.url;
      let host = "Open link";
      try { host = new URL(s.url).hostname.replace(/^www\./, ""); } catch {}
      linkEl.textContent = `${host} ↗`;
      linkEl.classList.remove("hidden");
    } else {
      linkEl.classList.add("hidden");
    }
  }
  const reactRow = document.getElementById("storyReactionsRow");
  if (reactRow) {
    reactRow.innerHTML = ["🔥", "❤️", "👀", "✨", "💀"].map((em) => {
      const sel = s.reaction === em;
      return `<button type="button" data-story-react="${em}" class="w-10 h-9 rounded-full text-[18px] flex items-center justify-center cursor-pointer transition-transform active:scale-110 ${sel ? "bg-violet-500/35 border border-violet-300/70" : "bg-white/10 hover:bg-white/18 border border-white/12"}">${em}</button>`;
    }).join("");
    reactRow.querySelectorAll("[data-story-react]").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const em = btn.dataset.storyReact;
        s.reaction = em;
        renderCurrentStory();
        const toast = document.getElementById("storyReactionToast");
        if (toast) {
          toast.textContent = `${currentAgentName} felt ${em}`;
          toast.classList.remove("hidden");
          clearTimeout(toast._t);
          toast._t = setTimeout(() => toast.classList.add("hidden"), 1500);
        }
        try {
          const r = await fetch(resolveHubAssetUrl(`/api/stories/${s.id}/react`), {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ reaction: em }),
          });
          if (r.ok) updateStoryRing(await r.json());
        } catch {}
      });
    });
  }
  // Mark viewed on first open -> immediate RL reward to Insula & PatternFabric!
  if (!s.viewed_at) {
    s.viewed_at = new Date().toISOString();
    fetch(resolveHubAssetUrl(`/api/stories/${s.id}/view`), { method: "POST" })
      .then((r) => r.ok ? r.json() : null)
      .then((snap) => { if (snap) updateStoryRing(snap); })
      .catch(() => {});
  }
}

document.getElementById("storyAvatarTrigger")?.addEventListener("click", openStoryViewer);
document.getElementById("chatStoryAvatarTrigger")?.addEventListener("click", openStoryViewer);
document.getElementById("storyUnseenPill")?.addEventListener("click", openStoryViewer);
document.getElementById("btnStoryClose")?.addEventListener("click", closeStoryViewer);
document.getElementById("storyPrevZone")?.addEventListener("click", () => stepStory(-1));
document.getElementById("storyNextZone")?.addEventListener("click", () => stepStory(1));
document.getElementById("storyViewerModal")?.addEventListener("click", (e) => {
  if (e.target === e.currentTarget) closeStoryViewer();
});
document.getElementById("storyReplyForm")?.addEventListener("submit", async (e) => {
  e.preventDefault();
  const input = document.getElementById("storyReplyInput");
  const text = (input?.value || "").trim();
  const s = storyState.stories[storyState.index];
  if (!text || !s) return;
  input.value = "";
  closeStoryViewer();
  try {
    await fetch(resolveHubAssetUrl(`/api/stories/${s.id}/reply`), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ text }),
    });
    await loadSnapshot();
  } catch {}
});

function normalizeSvgForDisplay(rawSvg) {
  let s = String(rawSvg || "").trim();
  if (!s.includes("xmlns=")) {
    s = s.replace(/<svg\b/i, '<svg xmlns="http://www.w3.org/2000/svg"');
  }
  return s;
}

function createChatMediaThumb(imgPath, label = "Shared image") {
  const isInlineSvg = typeof imgPath === "string" && imgPath.startsWith("data:image/svg+xml");
  const fullUrl = isInlineSvg ? imgPath : resolveHubAssetUrl(imgPath);
  const isSvg = isInlineSvg || /\.svg(\?|$)/i.test(String(imgPath || ""));
  const fname = isInlineSvg
    ? `diagram-${Date.now().toString(36)}.svg`
    : ((imgPath || "image").split("/").pop() || "image");
  const wrap = document.createElement("div");
  wrap.className = "group/media relative inline-block rounded-2xl overflow-hidden border border-white/[0.12] bg-[#111219] shadow-md cursor-zoom-in"
    + (isSvg ? " w-full max-w-[340px]" : "");

  const img = document.createElement("img");
  img.src = fullUrl;
  img.alt = label;
  img.loading = "lazy";
  img.className = isSvg
    ? "block w-full min-h-[150px] max-h-[300px] object-contain p-2.5 transition-transform duration-200 group-hover/media:scale-[1.01]"
    : "block max-w-[280px] max-h-[260px] w-auto h-auto object-contain transition-transform duration-200 group-hover/media:scale-[1.01]";
  wrap.appendChild(img);

  const bar = document.createElement("div");
  bar.className = "absolute top-2 right-2 flex items-center gap-1 opacity-0 group-hover/media:opacity-100 transition-opacity";

  const dlBtn = document.createElement("button");
  dlBtn.type = "button";
  dlBtn.title = "Download image";
  dlBtn.className = "w-7 h-7 rounded-lg bg-black/70 hover:bg-black/90 border border-white/15 text-white flex items-center justify-center cursor-pointer";
  dlBtn.innerHTML = `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>`;
  dlBtn.addEventListener("click", (e) => {
    e.stopPropagation();
    downloadMediaUrl(fullUrl, fname);
  });

  const expBtn = document.createElement("button");
  expBtn.type = "button";
  expBtn.title = "View full screen";
  expBtn.className = "w-7 h-7 rounded-lg bg-black/70 hover:bg-black/90 border border-white/15 text-white flex items-center justify-center cursor-pointer";
  expBtn.innerHTML = `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><polyline points="15 3 21 3 21 9"/><polyline points="9 21 3 21 3 15"/><line x1="21" y1="3" x2="14" y2="10"/><line x1="3" y1="21" x2="10" y2="14"/></svg>`;
  expBtn.addEventListener("click", (e) => {
    e.stopPropagation();
    openMediaLightbox(fullUrl, fname);
  });

  bar.appendChild(dlBtn);
  bar.appendChild(expBtn);
  wrap.appendChild(bar);
  wrap.addEventListener("click", () => openMediaLightbox(fullUrl, fname));
  return wrap;
}

function extractStoryReply(rawText) {
  const s = String(rawText || "");
  const m1 = s.match(/\[\[story_reply:(\{[^\n]*?\})\]\]/);
  if (m1) {
    try {
      const story = JSON.parse(m1[1]);
      return { cleaned: s.replace(m1[0], "").trim(), story };
    } catch {}
  }
  const m2 = s.match(/^\(replying to your story:\s*"([\s\S]*?)"\)\s*/i);
  if (m2) {
    return {
      cleaned: s.slice(m2[0].length).trim(),
      story: { caption: m2[1], mood_color: "#A78BFA" },
    };
  }
  return { cleaned: s, story: null };
}

function createStoryReplyCard(story) {
  const accent = story.mood_color || "#A78BFA";
  const wrap = document.createElement("div");
  wrap.className = "flex flex-col items-end gap-1 max-w-[280px]";
  const label = document.createElement("div");
  label.className = "text-[10.5px] font-medium text-[#9a9aa8] pr-1";
  label.textContent = `Replied to ${currentAgentName}'s story`;
  wrap.appendChild(label);

  const card = document.createElement("button");
  card.type = "button";
  card.className = "w-full text-left flex items-stretch gap-2.5 px-3 py-2.5 rounded-2xl border bg-[#14151f] hover:brightness-110 transition cursor-pointer";
  card.style.borderColor = `${accent}44`;
  card.style.backgroundImage = `radial-gradient(circle at 0% 0%, ${accent}26, transparent 65%)`;
  card.addEventListener("click", () => {
    if (storyState.stories.length) openStoryViewer();
  });

  const bar = document.createElement("div");
  bar.className = "w-[3px] rounded-full shrink-0";
  bar.style.background = accent;
  card.appendChild(bar);

  const body = document.createElement("div");
  body.className = "min-w-0 flex-1 space-y-0.5";
  if (story.title) {
    const ttl = document.createElement("div");
    ttl.className = "text-[11px] font-semibold truncate";
    ttl.style.color = accent;
    ttl.textContent = story.title;
    body.appendChild(ttl);
  }
  const cap = document.createElement("div");
  cap.className = "text-[12px] text-[#e6e7f0]/90 leading-snug line-clamp-3";
  cap.textContent = story.caption || "";
  body.appendChild(cap);
  card.appendChild(body);

  if (story.media_path) {
    const img = document.createElement("img");
    img.src = resolveHubAssetUrl(story.media_path);
    img.alt = "Story";
    img.className = "w-10 h-12 rounded-lg object-cover shrink-0 border border-white/10";
    card.appendChild(img);
  }

  wrap.appendChild(card);
  return wrap;
}

function extractChatImages(rawText) {
  const images = [];
  let text = String(rawText || "");
  // 1. Explicit [[image:/gallery/...]] or [[image:/sandbox/...]]
  text = text.replace(/\[\[image:(\/(?:gallery|sandbox)\/[A-Za-z0-9._\-\/]+)\]\]/g, (_, path) => {
    images.push(path);
    return "";
  });
  // 2. Markdown linked or standalone images pointing to /gallery/ or /sandbox/ (incl. .svg)
  text = text.replace(/\[!\[[^\]]*\]\((\/(?:gallery|sandbox)\/[A-Za-z0-9._\-\/]+\.(?:png|jpe?g|webp|gif|svg))\)\]\([^)]+\)/gi, (_, path) => {
    images.push(path);
    return "";
  });
  text = text.replace(/!\[[^\]]*\]\((\/(?:gallery|sandbox)\/[A-Za-z0-9._\-\/]+\.(?:png|jpe?g|webp|gif|svg))\)/gi, (_, path) => {
    images.push(path);
    return "";
  });
  // 3. Fenced or raw inline <svg ...>...</svg> promoted outside the bubble under the same media umbrella
  text = text.replace(/(?:```(?:svg|xml|html)?\s*)?(<svg\b[\s\S]*?<\/svg>)(?:\s*```)?/gi, (_, svgRaw) => {
    const normalized = normalizeSvgForDisplay(svgRaw);
    images.push("data:image/svg+xml;charset=utf-8," + encodeURIComponent(normalized));
    return "";
  });
  return { cleaned: text.trim(), images };
}

function createActionChip(action) {
  const style = actionChipStyle(action.kind || "");
  const tag = action.url ? "a" : "div";
  const chip = document.createElement(tag);
  if (action.url) {
    chip.href = action.url;
    chip.target = "_blank";
    chip.rel = "noopener noreferrer";
  }
  chip.className = "inline-flex items-center gap-2 max-w-[92%] px-3 py-1.5 rounded-xl border backdrop-blur-xs transition-transform"
    + (action.url ? " hover:brightness-115 cursor-pointer" : "");
  chip.style.background = style.bg;
  chip.style.borderColor = style.border;

  const iconEl = document.createElement("span");
  iconEl.className = "w-6 h-6 rounded-lg flex items-center justify-center shrink-0";
  iconEl.style.background = "rgba(0, 0, 0, 0.28)";
  iconEl.style.color = style.accent;
  iconEl.innerHTML = style.svg;
  chip.appendChild(iconEl);

  const textWrap = document.createElement("div");
  textWrap.className = "min-w-0 leading-snug";
  const titleEl = document.createElement("div");
  titleEl.className = "text-[12px] font-semibold text-[#f2f4f8]";
  titleEl.textContent = action.title;
  textWrap.appendChild(titleEl);
  if (action.subtitle) {
    const subEl = document.createElement("div");
    subEl.className = "text-[10.5px] text-[#b4b7c4]";
    subEl.textContent = String(action.subtitle).replaceAll(" · ", " — ");
    textWrap.appendChild(subEl);
  }
  chip.appendChild(textWrap);

  if (action.url) {
    const ext = document.createElement("span");
    ext.className = "text-[11px] shrink-0 pl-0.5";
    ext.style.color = style.accent;
    ext.textContent = "↗";
    chip.appendChild(ext);
  }
  return chip;
}

function extractPeerDmMeta(rawText) {
  const s = String(rawText || "");
  const m = /^\[\[peer_dm:(\{[\s\S]*?\})\]\]\s*/.exec(s);
  if (!m) return null;
  try {
    const meta = JSON.parse(m[1]);
    return { meta, body: s.slice(m[0].length).trim() };
  } catch {
    return null;
  }
}

const QUICK_REACT_EMOJIS = ["❤️", "😂", "🔥", "👍", "👀", "💀"];

function jumpToMessageElement(originEl, targetId) {
  if (targetId == null) return;
  const scope = originEl?.closest("#bcMessagesList, #chatList") || document;
  const target = scope.querySelector(`[data-msg-id="${CSS.escape(String(targetId))}"]`);
  if (!target) return;
  target.scrollIntoView({ behavior: "smooth", block: "center" });
  target.classList.remove("msg-jump-highlight");
  void target.offsetWidth;
  target.classList.add("msg-jump-highlight");
  setTimeout(() => target.classList.remove("msg-jump-highlight"), 1200);
}

function createReplyQuoteChip(replyPreview, isUser) {
  if (!replyPreview || !replyPreview.snippet) return null;
  const btn = document.createElement("button");
  btn.type = "button";
  btn.className = "msg-reply-quote";
  if (isUser) btn.style.alignSelf = "flex-end";
  const bar = document.createElement("span");
  bar.className = "msg-reply-quote-bar";
  const body = document.createElement("span");
  body.className = "min-w-0 flex-1";
  const who = document.createElement("div");
  who.className = "text-[10.5px] font-semibold text-sky-300/90 truncate";
  const rawSender = String(replyPreview.sender || "");
  who.textContent =
    rawSender === "assistant"
      ? currentAgentName
      : rawSender === "user"
        ? "You"
        : rawSender || "Reply";
  const snip = document.createElement("div");
  snip.className = "text-[11.5px] text-[#a7acb9] truncate";
  snip.textContent = String(replyPreview.snippet || "")
    .replace(/\[\[image:[^\]]+\]\]/g, "Photo")
    .replace(/\[\[[^\]]+\]\]/g, "")
    .trim() || "Photo";
  body.appendChild(who);
  body.appendChild(snip);
  btn.appendChild(bar);
  btn.appendChild(body);
  btn.addEventListener("click", (e) => {
    e.stopPropagation();
    jumpToMessageElement(btn, replyPreview.id);
  });
  return btn;
}

function renderMessageReactionsBar(barEl, reactions, onReact, alignEnd = false) {
  if (!barEl) return;
  const list = Array.isArray(reactions) ? reactions : [];
  const sig = JSON.stringify(list);
  if (barEl.dataset.reactSig === sig) return;
  barEl.dataset.reactSig = sig;
  barEl.innerHTML = "";
  barEl.className = `msg-reactions-row ${alignEnd ? "justify-end" : "justify-start"}`;
  const userName = (typeof currentUserName === "string" && currentUserName) ? currentUserName : "";
  for (const r of list) {
    if (!r || !r.emoji || !Array.isArray(r.by) || r.by.length === 0) continue;
    const isMine = r.by.some((who) => {
      const low = String(who || "").toLowerCase();
      return low === "you" || low === "user" || (userName && low === userName.toLowerCase());
    });
    const pill = document.createElement("button");
    pill.type = "button";
    pill.className = `msg-reaction-pill${isMine ? " is-mine" : ""}`;
    const whoNames = r.by.map((w) => {
      const low = String(w || "").toLowerCase();
      if (low === "user" || (userName && low === userName.toLowerCase())) return "You";
      return String(w || "");
    }).filter(Boolean);
    const shortWho = whoNames.length <= 2
      ? whoNames.join(", ")
      : `${whoNames[0]} +${whoNames.length - 1}`;
    pill.dataset.reactWho = whoNames.join(", ");
    pill.innerHTML = `<span>${escapeHtml(r.emoji)}</span><span class="text-[10.5px] text-[#aeb3c2]">${escapeHtml(shortWho)}</span>`;
    if (typeof onReact === "function") {
      pill.addEventListener("click", (e) => {
        e.stopPropagation();
        onReact(r.emoji);
      });
    }
    barEl.appendChild(pill);
  }
}

function createMessageActionsPill(onReply, onReact, isUser) {
  if (typeof onReply !== "function" && typeof onReact !== "function") return null;
  const pill = document.createElement("div");
  pill.className = "msg-actions-pill";

  if (typeof onReply === "function") {
    const replyBtn = document.createElement("button");
    replyBtn.type = "button";
    replyBtn.className = "msg-act-btn";
    replyBtn.title = "Reply";
    replyBtn.setAttribute("aria-label", "Reply to message");
    replyBtn.innerHTML = `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><polyline points="9 17 4 12 9 7"/><path d="M20 18v-2a4 4 0 0 0-4-4H4"/></svg>`;
    replyBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      onReply();
    });
    pill.appendChild(replyBtn);
  }

  if (typeof onReact === "function") {
    const reactBtn = document.createElement("button");
    reactBtn.type = "button";
    reactBtn.className = "msg-act-btn";
    reactBtn.title = "React";
    reactBtn.setAttribute("aria-label", "React to message");
    reactBtn.innerHTML = `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="M8 14s1.5 2 4 2 4-2 4-2"/><line x1="9" y1="9" x2="9.01" y2="9"/><line x1="15" y1="9" x2="15.01" y2="9"/></svg>`;

    const pop = document.createElement("div");
    pop.className = `msg-react-popover hidden ${isUser ? "align-right" : "align-left"}`;
    for (const em of QUICK_REACT_EMOJIS) {
      const opt = document.createElement("button");
      opt.type = "button";
      opt.className = "msg-react-opt";
      opt.textContent = em;
      opt.addEventListener("click", (e) => {
        e.stopPropagation();
        pop.classList.add("hidden");
        pill.classList.remove("is-open");
        onReact(em);
      });
      pop.appendChild(opt);
    }

    reactBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      const willOpen = pop.classList.contains("hidden");
      document.querySelectorAll(".msg-react-popover:not(.hidden)").forEach((p) => {
        p.classList.add("hidden");
        p.parentElement?.classList.remove("is-open");
      });
      if (willOpen) {
        pop.classList.remove("hidden");
        pill.classList.add("is-open");
        const onDocClick = () => {
          pop.classList.add("hidden");
          pill.classList.remove("is-open");
          document.removeEventListener("click", onDocClick);
        };
        setTimeout(() => document.addEventListener("click", onDocClick), 0);
      }
    });
    pill.appendChild(reactBtn);
    pill.appendChild(pop);
  }

  return pill;
}

let activeMsgContextMenu = null;

function closeMessageContextMenu() {
  if (activeMsgContextMenu) {
    activeMsgContextMenu.remove();
    activeMsgContextMenu = null;
  }
}

function showMessageContextMenu(e, { onReply, onReact, copyText }) {
  if (typeof onReply !== "function" && typeof onReact !== "function" && !copyText) return;
  e.preventDefault();
  closeMessageContextMenu();

  const menu = document.createElement("div");
  menu.className = "msg-ctx-menu";

  if (typeof onReact === "function") {
    const row = document.createElement("div");
    row.className = "msg-ctx-reacts";
    for (const em of QUICK_REACT_EMOJIS) {
      const b = document.createElement("button");
      b.type = "button";
      b.className = "msg-react-opt";
      b.textContent = em;
      b.addEventListener("click", (ev) => {
        ev.stopPropagation();
        closeMessageContextMenu();
        onReact(em);
      });
      row.appendChild(b);
    }
    menu.appendChild(row);
  }

  if (typeof onReply === "function") {
    const replyBtn = document.createElement("button");
    replyBtn.type = "button";
    replyBtn.className = "msg-ctx-item";
    replyBtn.innerHTML = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><polyline points="9 17 4 12 9 7"/><path d="M20 18v-2a4 4 0 0 0-4-4H4"/></svg><span>Reply</span>`;
    replyBtn.addEventListener("click", (ev) => {
      ev.stopPropagation();
      closeMessageContextMenu();
      onReply();
    });
    menu.appendChild(replyBtn);
  }

  if (copyText) {
    const copyBtn = document.createElement("button");
    copyBtn.type = "button";
    copyBtn.className = "msg-ctx-item";
    copyBtn.innerHTML = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg><span>Copy text</span>`;
    copyBtn.addEventListener("click", (ev) => {
      ev.stopPropagation();
      closeMessageContextMenu();
      navigator.clipboard?.writeText(copyText).catch(() => {});
    });
    menu.appendChild(copyBtn);
  }

  document.body.appendChild(menu);
  const rect = menu.getBoundingClientRect();
  const x = Math.min(Math.max(8, e.clientX), window.innerWidth - rect.width - 8);
  const y = Math.min(Math.max(8, e.clientY), window.innerHeight - rect.height - 8);
  menu.style.left = `${x}px`;
  menu.style.top = `${y}px`;
  activeMsgContextMenu = menu;

  const dismiss = () => {
    closeMessageContextMenu();
    document.removeEventListener("click", dismiss);
    document.removeEventListener("keydown", onKey);
    window.removeEventListener("scroll", dismiss, true);
  };
  const onKey = (ke) => {
    if (ke.key === "Escape") dismiss();
  };
  setTimeout(() => {
    document.addEventListener("click", dismiss);
    document.addEventListener("keydown", onKey);
    window.addEventListener("scroll", dismiss, true);
  }, 0);
}

function attachSwipeToReply(rowEl, innerEl, indicatorEl, onReply) {
  if (!rowEl || !innerEl || typeof onReply !== "function") return;
  const TRIGGER_PX = 46;
  const MAX_PX = 68;

  const setPull = (px) => {
    const clamped = Math.max(0, Math.min(MAX_PX, px));
    innerEl.style.transform = clamped > 0 ? `translate3d(${clamped}px, 0, 0)` : "";
    if (indicatorEl) {
      const ratio = Math.min(1, clamped / TRIGGER_PX);
      indicatorEl.style.opacity = clamped > 4 ? String(ratio) : "0";
      indicatorEl.style.transform = `translateY(-50%) translateX(${Math.min(34, clamped * 0.52)}px) scale(${0.65 + ratio * 0.35})`;
      indicatorEl.classList.toggle("is-armed", clamped >= TRIGGER_PX);
    }
  };

  const resetPull = (fire) => {
    innerEl.classList.remove("is-dragging");
    setPull(0);
    if (fire) onReply();
  };

  // Touch swipe right (mobile / touch web only — desktop uses right-click context menu!)
  let tStartX = 0, tStartY = 0, tTracking = false, tLocked = false, tPull = 0;
  rowEl.addEventListener("touchstart", (e) => {
    if (e.touches.length !== 1) return;
    const t = e.touches[0];
    tStartX = t.clientX;
    tStartY = t.clientY;
    tTracking = true;
    tLocked = false;
    tPull = 0;
  }, { passive: true });
  rowEl.addEventListener("touchmove", (e) => {
    if (!tTracking || e.touches.length !== 1) return;
    const t = e.touches[0];
    const dx = t.clientX - tStartX;
    const dy = t.clientY - tStartY;
    if (!tLocked) {
      if (Math.abs(dy) > 10 && Math.abs(dy) > Math.abs(dx)) {
        tTracking = false;
        return;
      }
      if (dx > 10 && dx > Math.abs(dy) * 1.2) {
        tLocked = true;
        innerEl.classList.add("is-dragging");
      } else {
        return;
      }
    }
    if (dx > 0) {
      e.preventDefault();
      tPull = Math.min(MAX_PX, dx * 0.62);
      setPull(tPull);
    }
  }, { passive: false });
  const finishTouch = () => {
    if (!tTracking && !tLocked) return;
    const armed = tLocked && tPull >= TRIGGER_PX;
    tTracking = false;
    tLocked = false;
    tPull = 0;
    resetPull(armed);
  };
  rowEl.addEventListener("touchend", finishTouch, { passive: true });
  rowEl.addEventListener("touchcancel", () => {
    tTracking = false;
    tLocked = false;
    tPull = 0;
    resetPull(false);
  }, { passive: true });
}

function buildMessageElement(role, text, mode, proactive = false, timestamp = null, opts = {}) {
  const msgDate = timestamp ? new Date(timestamp) : new Date();
  const clockText = Number.isNaN(msgDate.getTime()) ? "" : formatShortClock(msgDate);
  const el = document.createElement("div");
  if (opts.optimistic) {
    el.dataset.optimistic = role;
    el.dataset.optimisticText = (text || "").trim();
  }
  if (opts.msgId != null) {
    el.dataset.msgId = String(opts.msgId);
    el.dataset.msgRole = role;
    el.dataset.msgRaw = (text || "").trim();
  }

  // Rich presence card for agent-to-agent Direct Messages inside a dedicated chat
  const peerDm = extractPeerDmMeta(text);
  if (peerDm && peerDm.meta) {
    const m = peerDm.meta;
    const isIncoming = m.direction !== "out";
    const accent = m.peer_accent || "#38bdf8";
    const peerName = m.peer_name || m.peer_id || "Peer";
    const peerId = m.peer_id || "";
    const avHtml = renderAgentAvatarHtml(
      { id: peerId, name: peerName, avatar_url: m.peer_avatar_url || "", accent },
      "w-6 h-6",
      "text-[10px]",
      "border border-white/[0.15]"
    );

    el.className = "my-1";
    el.innerHTML = `
      <div class="rounded-2xl p-3.5 space-y-2 transition-colors" style="background: linear-gradient(135deg, ${escapeHtml(accent)}14, #14141c 65%); border: 1px solid ${escapeHtml(accent)}3a;">
        <div class="flex items-center justify-between gap-2">
          <div class="flex items-center gap-2 min-w-0">
            ${avHtml}
            <div class="text-[11.5px] text-[#aeb3c2] truncate">
              <span>${isIncoming ? "Direct message from" : "Direct message to"}</span>
              <span class="font-semibold ml-1" style="color:${escapeHtml(accent)}">${escapeHtml(peerName)}</span>
            </div>
          </div>
          <div class="flex items-center gap-2 shrink-0">
            ${clockText ? `<span class="text-[10px] text-[#787c8a] tabular-nums">${escapeHtml(clockText)}</span>` : ""}
            ${peerId ? `<button type="button" data-jump-peer="${escapeHtml(peerId)}" title="Open ${escapeHtml(peerName)}" class="text-[11px] px-2 py-0.5 rounded-full bg-white/[0.06] hover:bg-white/[0.12] text-[#d4d8e6] cursor-pointer transition-colors">→</button>` : ""}
          </div>
        </div>
        <div class="md-prose text-[13.5px] text-[#eceef6] leading-relaxed pl-8">${renderMarkdownHtml(peerDm.body)}</div>
      </div>`;
    const jumpBtn = el.querySelector("[data-jump-peer]");
    if (jumpBtn) {
      jumpBtn.addEventListener("click", () => {
        setGlobalStage("agent");
        if (jumpBtn.dataset.jumpPeer && jumpBtn.dataset.jumpPeer !== activeAgentId) {
          switchActiveAgent(jumpBtn.dataset.jumpPeer);
        }
      });
    }
    return el;
  }

  const canReply = opts.msgId != null && typeof opts.onReply === "function";
  const canReact = opts.msgId != null && typeof opts.onReact === "function";
  const senderLabel = role === "user"
    ? ((typeof currentUserName === "string" && currentUserName) ? currentUserName : "You")
    : (opts.sender ? opts.sender.name : currentAgentName);
  const triggerReply = canReply
    ? () => opts.onReply({
        id: opts.msgId,
        sender: senderLabel,
        snippet: String(text || "").replace(/\[\[image:[^\]]+\]\]/g, "Photo").replace(/\s+/g, " ").trim().slice(0, 110) || "Photo",
      })
    : null;
  const triggerReact = canReact ? (emoji) => opts.onReact(opts.msgId, emoji) : null;

  el.className = "msg-swipe-row group";
  let swipeIndicator = null;
  if (canReply) {
    swipeIndicator = document.createElement("div");
    swipeIndicator.className = "msg-swipe-indicator";
    swipeIndicator.setAttribute("aria-hidden", "true");
    swipeIndicator.innerHTML = `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round"><polyline points="9 17 4 12 9 7"/><path d="M20 18v-2a4 4 0 0 0-4-4H4"/></svg>`;
    el.appendChild(swipeIndicator);
  }

  const inner = document.createElement("div");
  inner.className = role === "user"
    ? "msg-swipe-inner flex justify-end items-end gap-2"
    : "msg-swipe-inner flex items-end gap-2.5";

  const actionsPill = createMessageActionsPill(triggerReply, triggerReact, role === "user");

  if (role === "user") {
    if (clockText) {
      const ts = document.createElement("span");
      ts.className = opts.showTimestamp
        ? "text-[10px] text-[#7c808f] pb-1 select-none tabular-nums shrink-0"
        : "text-[10px] text-[#6e6e77] opacity-0 group-hover:opacity-100 transition-opacity pb-1 select-none tabular-nums shrink-0";
      ts.textContent = clockText;
      inner.appendChild(ts);
    }

    const { cleaned: afterStory, story: storyRef } = extractStoryReply(text);
    const { cleaned: userText, images: userImages } = extractChatImages(afterStory);
    const col = document.createElement("div");
    col.className = (opts.userColClass || "flex flex-col items-end gap-1.5 max-w-[82%]") + " relative";
    const quoteEl = createReplyQuoteChip(opts.replyPreview, true);
    if (quoteEl) col.appendChild(quoteEl);
    if (storyRef) {
      col.appendChild(createStoryReplyCard(storyRef));
    }
    for (const imgPath of userImages) {
      col.appendChild(createChatMediaThumb(imgPath, "Shared photo"));
    }
    if (userText) {
      const bubble = document.createElement("div");
      bubble.className = "user-bubble max-w-full whitespace-pre-wrap break-words";
      if (opts.formatMentions && typeof formatBackchannelMentionsHtml === "function") {
        bubble.innerHTML = formatBackchannelMentionsHtml(escapeHtml(userText), true);
      } else {
        bubble.textContent = userText;
      }
      col.appendChild(bubble);
    }
    const footer = document.createElement("div");
    footer.className = "msg-footer-row align-right";
    if (actionsPill) footer.appendChild(actionsPill);
    const reactRow = document.createElement("div");
    reactRow.dataset.reactionsRow = "1";
    renderMessageReactionsBar(reactRow, opts.reactions, triggerReact, true);
    footer.appendChild(reactRow);
    col.appendChild(footer);
    inner.appendChild(col);
  } else {
    const sender = opts.sender || null;
    inner.appendChild(createAvatarNode("w-7 h-7", sender));

    const col = document.createElement("div");
    col.className = "flex-1 min-w-0 flex flex-col items-start gap-1.5 relative";

    const meta = document.createElement("div");
    meta.className = "flex items-center gap-2 text-[11px] font-medium text-[#9a9aa3] pl-1";
    const nameSpan = document.createElement("span");
    nameSpan.textContent = sender ? sender.name : currentAgentName;
    if (sender?.accent) nameSpan.style.color = sender.accent;
    meta.appendChild(nameSpan);
    if (clockText) {
      const ts = document.createElement("span");
      ts.className = opts.showTimestamp
        ? "text-[10px] font-normal text-[#7c808f] tabular-nums"
        : "text-[10px] font-normal text-[#6e6e77] opacity-0 group-hover:opacity-100 transition-opacity tabular-nums";
      ts.textContent = clockText;
      meta.appendChild(ts);
    }
    col.appendChild(meta);

    const quoteEl = createReplyQuoteChip(opts.replyPreview, false);
    if (quoteEl) col.appendChild(quoteEl);

    const { cleaned: withoutImgs, images: agentImages } = extractChatImages(text);
    const { cleaned: withoutBsky, cards: bskyCards } = extractBskyCards(withoutImgs);
    const { cleaned: proseText, actions: actionCards } = extractActionCards(withoutBsky);
    if (proseText) {
      const bubble = document.createElement("div");
      bubble.className = "agent-bubble";
      const body = document.createElement("div");
      body.className = "md-prose";
      const rendered = renderMarkdownHtml(proseText);
      body.innerHTML =
        opts.formatMentions && typeof formatBackchannelMentionsHtml === "function"
          ? formatBackchannelMentionsHtml(rendered, false)
          : rendered;
      wireFileLinks(body);
      bubble.appendChild(body);
      col.appendChild(bubble);
    }
    for (const imgPath of agentImages) {
      col.appendChild(createChatMediaThumb(imgPath, "Shared image"));
    }
    for (const cardData of bskyCards) {
      col.appendChild(createBskyPostCard(cardData));
    }
    if (actionCards.length > 0) {
      const chipsWrap = document.createElement("div");
      chipsWrap.className = "flex flex-wrap gap-1.5 pt-0.5";
      for (const act of actionCards) {
        chipsWrap.appendChild(createActionChip(act));
      }
      col.appendChild(chipsWrap);
    }
    const footer = document.createElement("div");
    footer.className = "msg-footer-row";
    const reactRow = document.createElement("div");
    reactRow.dataset.reactionsRow = "1";
    renderMessageReactionsBar(reactRow, opts.reactions, triggerReact, false);
    footer.appendChild(reactRow);
    if (actionsPill) footer.appendChild(actionsPill);
    col.appendChild(footer);
    inner.appendChild(col);
  }

  el.appendChild(inner);
  if (canReply) {
    attachSwipeToReply(el, inner, swipeIndicator, triggerReply);
  }
  if (canReply || canReact) {
    const plainCopy = String(text || "")
      .replace(/\[\[image:[^\]]+\]\]/g, "")
      .replace(/\[\[[^\]]+\]\]/g, "")
      .trim();
    el.addEventListener("contextmenu", (ev) => {
      showMessageContextMenu(ev, {
        onReply: triggerReply,
        onReact: triggerReact,
        copyText: plainCopy,
      });
    });
  }
  return el;
}

function appendMessage(role, text, mode, proactive = false, timestamp = null, opts = {}) {
  const msgDate = timestamp ? new Date(timestamp) : new Date();
  maybeInsertTimeDivider(msgDate);
  const el = buildMessageElement(role, text, mode, proactive, timestamp, opts);
  if (remoteWorkingEl && remoteWorkingEl.parentNode === chatList) {
    chatList.insertBefore(el, remoteWorkingEl);
  } else if (activeWorkingEl && activeWorkingEl.parentNode === chatList) {
    chatList.insertBefore(el, activeWorkingEl);
  } else {
    chatList.appendChild(el);
  }
  chatScroll.scrollTop = chatScroll.scrollHeight;
}

function cleanTextForSpeech(text) {
  if (!text) return "";
  return String(text)
    .replace(/\[\[[\s\S]*?\]\]/g, " ")
    .replace(/```[\s\S]*?```/g, " ")
    .replace(/<(totem_action|bsky_\w+|music_\w+|playlist_\w+|send_image|camera_glance|vision_glance|sandbox_\w+|studio_\w+|arc_\w+|craft_note|private_note|remember|set_identity|set_avatar|speaker_name|schedule_checkin|ping_later|skill_create|follow_pull|silent)\b[^>]*>[\s\S]*?<\/\1>/gi, " ")
    .replace(/<\/?[a-z][a-z0-9_-]*(?:\s+[^>]*)?\/?>/gi, " ")
    .replace(/!\[[^\]]*\]\([^)]*\)/g, " ")
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .replace(/\bhttps?:\/\/\S+/gi, " ")
    .replace(/(?:^|\s)\/(?:sandbox|gallery)\/\S+/gi, " ")
    .replace(/[`*_#]/g, "")
    .replace(/\s+/g, " ")
    .trim();
}

function speak(text) {
  if (ttsChip.getAttribute("aria-pressed") !== "true" || !("speechSynthesis" in window) || !text) return;
  const clean = cleanTextForSpeech(text);
  if (!clean) return;
  try {
    window.speechSynthesis.cancel();
    const utter = new SpeechSynthesisUtterance(clean);
    utter.rate = 1.03;
    window.speechSynthesis.speak(utter);
  } catch (_) {}
}
