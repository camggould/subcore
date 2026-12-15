// Renders the iMessage-style Inbox Rail (unified DMs + Rooms, search, compose menu, theme toggle).
import { apiUrl, isThreadUnread } from "./api.js";
import { buildPeerDmPreview } from "./peer-dms-meta.js";
import { getPeerDmThreads, getUnifiedThreads, hasUnreadPeerDms, setRailTab, setSearchQuery } from "./store.js";

export const esc = (s) =>
  String(s ?? "").replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

export function formatShortTime(iso) {
  if (!iso) return "";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  const diffSec = Math.max(0, Math.floor((Date.now() - d.getTime()) / 1000));
  if (diffSec < 60) return "now";
  if (diffSec < 3600) return `${Math.floor(diffSec / 60)}m`;
  if (diffSec < 86400) return `${Math.floor(diffSec / 3600)}h`;
  if (diffSec < 86400 * 6) return d.toLocaleDateString(undefined, { weekday: "short" });
  return d.toLocaleDateString(undefined, { month: "short", day: "numeric" });
}

export function renderAvatar(agent, sizePx = 40, ringClass = "", title = "") {
  const name = agent?.name || "S";
  const initial = name.trim().charAt(0).toUpperCase() || "S";
  const accent = agent?.accent || "#38bdf8";
  const src = agent?.avatar_url ? apiUrl(agent.avatar_url, agent.id || agent.agent_id) : "";
  const style = `width:${sizePx}px;height:${sizePx}px;background:${esc(accent)}28`;
  const titleAttr = title ? ` title="${esc(title)}"` : "";
  if (src) {
    return `<span class="inbox-avatar ${ringClass}" style="${style}"${titleAttr}><img src="${esc(src)}" alt="" onerror="this.style.display='none';this.nextElementSibling.style.display='flex';" /><span class="inbox-avatar-fallback" style="display:none">${esc(initial)}</span></span>`;
  }
  return `<span class="inbox-avatar ${ringClass}" style="${style}"${titleAttr}><span class="inbox-avatar-fallback">${esc(initial)}</span></span>`;
}

export function renderRoomCollage(members = [], size = 40) {
  const list = Array.isArray(members) ? members.slice(0, 2) : [];
  if (!list.length) return `<span class="inbox-avatar inbox-room-empty" style="width:${size}px;height:${size}px">#</span>`;
  if (list.length === 1) return renderAvatar(list[0], size);
  const sub = Math.round(size * 0.64);
  return `<span class="inbox-collage" style="width:${size}px;height:${size}px"><span class="inbox-collage-a">${renderAvatar(list[0], sub)}</span><span class="inbox-collage-b">${renderAvatar(list[1], sub)}</span></span>`;
}

function buildRowHtml(item, state) {
  const isActive = !state.connectionsOpen && state.activeThread.kind === item.kind && state.activeThread.id === item.id;
  const unread = isThreadUnread(
    item.kind, item.id, item.data.last_message_id, state.readMap, state.connectionsOpen ? null : state.activeThread
  );
  const time = formatShortTime(item.data.last_at);
  let avatarHtml = "";
  let previewText = "";
  let previewLive = false;

  if (item.kind === "dm") {
    const d = item.data;
    const hasNewStory = Number(d.unseen_stories || 0) > 0;
    const ring = hasNewStory ? "inbox-ring-story" : d.studio_active ? "inbox-ring-studio" : "";
    const avTitle = hasNewStory ? `View ${d.name || d.agent_id}'s Story` : "";
    avatarHtml = renderAvatar({ id: d.agent_id, name: d.name, accent: d.accent, avatar_url: d.avatar_url }, 40, ring, avTitle);
    if (d.chat_in_flight) { previewText = "Replying…"; previewLive = true; }
    else if (d.studio_active) { previewText = "Working in studio"; previewLive = true; }
    else if (d.last_snippet) previewText = `${d.last_role === "user" ? "You: " : ""}${d.last_snippet}`;
    else previewText = d.tagline || "No messages yet";
  } else if (item.kind === "peer_dm") {
    const p = item.data;
    avatarHtml = renderRoomCollage(p.participants, 40);
    const preview = buildPeerDmPreview(p);
    previewText = preview.text;
    previewLive = preview.live;
  } else {
    const r = item.data;
    avatarHtml = renderRoomCollage(r.members, 40);
    const active = Array.isArray(r.active_agents) ? r.active_agents : [];
    if (active.length) {
      previewText = `${active.slice(0, 2).map((a) => a.agent_name || a.agent_id).join(", ")} replying…`;
      previewLive = true;
    } else if (r.last_snippet) {
      previewText = r.last_sender_name ? `${r.last_sender_name}: ${r.last_snippet}` : r.last_snippet;
    } else {
      const n = (r.members || []).length;
      previewText = n ? `${n} ${n === 1 ? "agent" : "agents"}` : "Empty room";
    }
  }

  return `<button type="button" class="inbox-row${isActive ? " is-active" : ""}${unread ? " is-unread" : ""}" data-inbox-kind="${item.kind}" data-inbox-id="${esc(item.id)}"><span class="inbox-unread-slot">${unread ? '<span class="inbox-unread-dot" aria-label="Unread"></span>' : ""}</span>${avatarHtml}<span class="inbox-row-body"><span class="inbox-row-top"><span class="inbox-row-name">${esc(item.name)}</span><span class="inbox-row-time">${esc(time)}</span></span><span class="inbox-row-sub${previewLive ? " is-live" : ""}">${esc(previewText)}</span></span></button>`;
}

export function mountInboxRail(actions) {
  const listEl = document.getElementById("inboxThreadList");
  const searchEl = document.getElementById("inboxSearchInput");
  const composeBtn = document.getElementById("btnInboxCompose");
  const composeMenu = document.getElementById("inboxComposePopover");
  const themeBtn = document.getElementById("btnThemeToggle");
  const tabBtns = Array.from(document.querySelectorAll("[data-rail-tab]"));
  const peersUnreadDot = document.getElementById("inboxPeersUnreadDot");

  tabBtns.forEach((btn) => {
    btn.addEventListener("click", () => setRailTab(btn.dataset.railTab));
  });

  const closeCompose = () => {
    composeMenu?.classList.add("hidden");
    composeBtn?.setAttribute("aria-expanded", "false");
  };

  searchEl?.addEventListener("input", () => setSearchQuery(searchEl.value));
  composeBtn?.addEventListener("click", (e) => {
    e.stopPropagation();
    const open = composeMenu?.classList.contains("hidden");
    composeMenu?.classList.toggle("hidden", !open);
    composeBtn.setAttribute("aria-expanded", open ? "true" : "false");
  });
  document.getElementById("btnComposeNewRoom")?.addEventListener("click", () => { closeCompose(); actions.openNewRoom(); });
  document.getElementById("btnComposeNewAgent")?.addEventListener("click", () => { closeCompose(); actions.openNewAgent(); });
  themeBtn?.addEventListener("click", () => actions.toggleTheme());

  document.addEventListener("click", (e) => {
    if (composeMenu && !composeMenu.classList.contains("hidden") && !composeMenu.contains(e.target) && !composeBtn?.contains(e.target)) {
      closeCompose();
    }
  });
  document.addEventListener("keydown", (e) => { if (e.key === "Escape") closeCompose(); });

  listEl?.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-inbox-kind]");
    if (!btn) return;
    if (btn.dataset.inboxKind === "dm") {
      if (e.target.closest(".inbox-ring-story") && actions.openStoryFor) return actions.openStoryFor(btn.dataset.inboxId);
      actions.selectDm(btn.dataset.inboxId);
    } else if (btn.dataset.inboxKind === "room") actions.selectRoom(btn.dataset.inboxId);
    else if (btn.dataset.inboxKind === "peer_dm") actions.selectPeerDm(btn.dataset.inboxId);
  });

  let lastSig = "";
  return function renderRail(state) {
    if (themeBtn) {
      const label = state.theme === "light" ? "Switch to Dark theme" : "Switch to Light theme";
      themeBtn.title = label;
      themeBtn.setAttribute("aria-label", label);
    }
    const isPeersTab = state.railTab === "peers";
    tabBtns.forEach((btn) => {
      const active = btn.dataset.railTab === state.railTab;
      btn.classList.toggle("is-active", active);
      btn.setAttribute("aria-selected", active ? "true" : "false");
    });
    peersUnreadDot?.classList.toggle("hidden", !hasUnreadPeerDms());
    if (!listEl) return;
    const items = isPeersTab ? getPeerDmThreads() : getUnifiedThreads();
    if (!items.length && state.loaded) {
      const emptySig = `empty:${state.railTab}:${state.searchQuery}`;
      if (emptySig !== lastSig) {
        lastSig = emptySig;
        const msg = state.searchQuery
          ? "No matching threads"
          : isPeersTab ? "No agent DMs yet" : "No conversations yet";
        listEl.innerHTML = `<div class="inbox-empty">${msg}</div>`;
      }
      return;
    }
    const html = items.map((item) => buildRowHtml(item, state)).join("");
    if (html !== lastSig) {
      lastSig = html;
      listEl.innerHTML = html;
    }
  };
}
