// ---- Mind Tab: Paginated Private Thoughts & Actions Audit ----
import { buildScopedStreamUrl, isAgentResponseCurrent, shouldAcceptBrainEvent } from "./chat-agent-guard.js";

function currentActiveAgentId() {
  return typeof activeAgentId === "string" && activeAgentId.trim() ? activeAgentId.trim() : "primary";
}

let thoughtsEntries = [];
let thoughtsOldestId = null;
let thoughtsHasMore = false;
let thoughtsPaginated = false;

export function renderThoughtsEntries(entries, append = false) {
  const monoList = document.getElementById("monologueList");
  const moreBtn = document.getElementById("btnLoadMoreThoughts");
  if (!monoList) return;
  if (append) {
    const seen = new Set(thoughtsEntries.map((x) => x.id));
    for (const e of entries) {
      if (!seen.has(e.id)) thoughtsEntries.push(e);
    }
  } else {
    thoughtsEntries = [...entries];
  }
  if (thoughtsEntries.length > 0) {
    const last = thoughtsEntries[thoughtsEntries.length - 1];
    if (last?.id != null) thoughtsOldestId = Number(last.id);
  }
  if (thoughtsEntries.length === 0) {
    setHtmlIfChanged(monoList, `<div class="py-4 text-[12.5px] text-[#6e6e77]">Quiet inner pocket — click Think to peek inside.</div>`);
  } else {
    const thoughtIconMeta = (e) => {
      const act = String(e.impulse_action || "").toLowerCase();
      const k = String(e.kind || "thought").toLowerCase();
      if (e.acted_on) {
        if (act.includes("studio") || act.includes("tinker")) {
          return {
            title: `Acted on ${act.replaceAll("_", " ")}`,
            cls: "bg-emerald-500/14 border-emerald-400/28 text-emerald-300",
            svg: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="16 18 22 12 16 6"/><polyline points="8 6 2 12 8 18"/></svg>`,
          };
        }
        if (act.includes("ping") || act.includes("excitement") || act.includes("message")) {
          return {
            title: `Acted on ${act.replaceAll("_", " ")}`,
            cls: "bg-sky-500/14 border-sky-400/28 text-sky-300",
            svg: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="13 2 3 14 12 14 11 22 21 10 12 10 13 2"/></svg>`,
          };
        }
        return {
          title: `Acted on ${(act || "impulse").replaceAll("_", " ")}`,
          cls: "bg-emerald-500/14 border-emerald-400/28 text-emerald-300",
          svg: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"/></svg>`,
        };
      }
      if (e.impulse_action) {
        return {
          title: `Held ${act.replaceAll("_", " ")}`,
          cls: "bg-white/[0.05] border-white/[0.10] text-[#9a9aa8]",
          svg: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><line x1="10" y1="9" x2="10" y2="15"/><line x1="14" y1="9" x2="14" y2="15"/></svg>`,
        };
      }
      if (k === "dmn_whisper") {
        return {
          title: "Obsession drift",
          cls: "bg-violet-500/14 border-violet-400/28 text-violet-300",
          svg: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a7.5 7.5 0 1 0-2.6 3.5"/></svg>`,
        };
      }
      if (k === "autonomic") {
        return {
          title: "Autonomic reflex",
          cls: "bg-amber-500/14 border-amber-400/28 text-amber-300",
          svg: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 18h6"/><path d="M10 22h4"/><path d="M12 2a7 7 0 0 0-4 12.7V17h8v-2.3A7 7 0 0 0 12 2z"/></svg>`,
        };
      }
      return {
        title: "Inner thought",
        cls: "bg-teal-500/14 border-teal-400/28 text-teal-300",
        svg: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M17.5 19H9a7 7 0 1 1 6.71-9h1.79a4.5 4.5 0 1 1 0 9Z"/></svg>`,
      };
    };
    setHtmlIfChanged(monoList, thoughtsEntries.map((e) => {
      const ic = thoughtIconMeta(e);
      const ago = formatRelativeTime(e.timestamp);
      return `
        <div class="py-3.5 first:pt-1 flex items-start gap-3">
          <span title="${escapeHtml(ic.title)}" class="w-7 h-7 rounded-lg border flex items-center justify-center shrink-0 mt-0.5 ${ic.cls}">${ic.svg}</span>
          <div class="flex-1 min-w-0 text-[#d8dae4] leading-relaxed">${escapeHtml(e.content)}</div>
          <span class="text-[11px] text-[#7a7a88] shrink-0 pt-1 tabular">${ago || ""}</span>
        </div>`;
    }).join(""));
  }
  if (moreBtn) {
    moreBtn.classList.toggle("hidden", !thoughtsHasMore && thoughtsEntries.length < 4);
  }
  const prevThoughts = document.getElementById("mindThoughtsPreview");
  if (prevThoughts) {
    const prevThoughtsHtml = thoughtsEntries.length === 0
      ? `<div class="py-2 text-[12px] text-[#7a7a85]">Quiet right now.</div>`
      : thoughtsEntries.slice(0, 2).map((e) => {
          const ago = formatRelativeTime(e.timestamp);
          return `
            <div class="py-2.5 first:pt-0 last:pb-0 flex items-start justify-between gap-3">
              <div class="text-[#cfd3df] leading-snug line-clamp-2 min-w-0">${escapeHtml(e.content)}</div>
              <span class="text-[11px] text-[#7a7a88] shrink-0 tabular pt-0.5">${ago || ""}</span>
            </div>`;
        }).join("");
    setHtmlIfChanged(prevThoughts, prevThoughtsHtml);
  }
}

async function loadThoughtsPage(beforeId = null) {
  const moreBtn = document.getElementById("btnLoadMoreThoughts");
  if (moreBtn) moreBtn.textContent = "Loading…";
  try {
    const qs = beforeId != null ? `?before_id=${beforeId}&limit=10` : `?limit=5`;
    const r = await fetch(resolveHubAssetUrl(`/api/monologue/page${qs}`));
    if (!r.ok) return;
    const data = await r.json();
    thoughtsHasMore = !!data.has_more;
    thoughtsPaginated = true;
    renderThoughtsEntries(data.entries || [], beforeId != null);
  } catch (_) {}
  if (moreBtn) moreBtn.textContent = "Load older thoughts";
}
export function seedThoughtsFromSnapshot(entries) {
  if (!thoughtsPaginated) renderThoughtsEntries(entries || [], false);
}

export function ensureThoughtsLoaded() {
  if (!thoughtsPaginated) loadThoughtsPage(null);
}
document.getElementById("btnLoadMoreThoughts")?.addEventListener("click", () => {
  loadThoughtsPage(thoughtsOldestId);
});

let actionsEntries = [];
let actionsOldestId = null;
let actionsHasMore = false;
let actionsPaginated = false;

export function renderActionsAuditEntries(entries, append = false) {
  const list = document.getElementById("actionsAuditList");
  const countEl = document.getElementById("actionsAuditCount");
  const moreBtn = document.getElementById("btnLoadMoreActions");
  if (!list) return;
  if (append) {
    const seen = new Set(actionsEntries.map((x) => x.id));
    for (const a of entries) {
      if (!seen.has(a.id)) actionsEntries.push(a);
    }
  } else {
    actionsEntries = [...entries];
  }
  if (actionsEntries.length > 0) {
    const last = actionsEntries[actionsEntries.length - 1];
    if (last?.id != null) actionsOldestId = Number(last.id);
  }
  if (countEl) countEl.textContent = actionsEntries.length ? `${actionsEntries.length} shown` : "";
  if (actionsEntries.length === 0) {
    setHtmlIfChanged(list, `<div class="py-4 text-[12.5px] text-[#6e6e77]">No autonomous actions recorded yet.</div>`);
  } else {
    const actionIconMeta = (raw) => {
      const key = String(raw || "action").toLowerCase();
      if (key === "totem" || key === "totem_home" || key === "wiz_scene") {
        return {
          title: "Smart Home",
          cls: "bg-amber-500/14 border-amber-400/30 text-amber-300",
          svg: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 18h6"/><path d="M10 22h4"/><path d="M12 2a7 7 0 0 0-4 12.7V17h8v-2.3A7 7 0 0 0 12 2z"/></svg>`,
        };
      }
      if (key === "apple_music") {
        return {
          title: "Apple Music",
          cls: "bg-rose-500/14 border-rose-400/30 text-rose-300",
          svg: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/></svg>`,
        };
      }
      if (key === "agent_playlist") {
        return {
          title: "Curated Playlist",
          cls: "bg-pink-500/14 border-pink-400/30 text-pink-300",
          svg: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15V6"/><path d="M18.5 18a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5Z"/><path d="M12 12H3"/><path d="M16 6H3"/><path d="M12 18H3"/></svg>`,
        };
      }
      if (key === "bluesky") {
        return {
          title: "Bluesky",
          cls: "bg-sky-500/14 border-sky-400/30 text-sky-300",
          svg: `<svg viewBox="0 0 600 530" width="13" height="13" fill="currentColor"><path d="m135.72 44.03c66.496 49.921 138.02 151.14 164.28 205.46 26.262-54.316 97.782-155.54 164.28-205.46 47.98-36.021 125.72-63.892 125.72 24.795 0 17.712-10.155 148.79-16.111 170.07-20.703 73.984-96.144 92.854-163.25 81.433 117.3 19.964 147.14 86.092 82.697 152.22-122.39 125.59-175.91-31.511-189.63-71.766-2.514-7.3797-3.6904-10.832-3.7077-7.8964-0.0174-2.9357-1.1937 0.51669-3.7077 7.8964-13.714 40.255-67.233 197.36-189.63 71.766-64.444-66.128-34.605-132.26 82.697-152.22-67.108 11.421-142.55-7.4491-163.25-81.433-5.9562-21.282-16.111-152.36-16.111-170.07 0-88.687 77.742-60.816 125.72-24.795z"/></svg>`,
        };
      }
      if (key === "ios_push") {
        return {
          title: "iOS Push",
          cls: "bg-indigo-500/14 border-indigo-400/30 text-indigo-300",
          svg: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18 8A6 6 0 0 0 6 8c0 7-3 9-3 9h18s-3-2-3-9"/><path d="M13.73 21a2 2 0 0 1-3.46 0"/></svg>`,
        };
      }
      if (key.includes("studio") || key.includes("sandbox")) {
        return {
          title: "Studio",
          cls: "bg-emerald-500/14 border-emerald-400/30 text-emerald-300",
          svg: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="16 18 22 12 16 6"/><polyline points="8 6 2 12 8 18"/></svg>`,
        };
      }
      return {
        title: key.replaceAll("_", " ").replace(/\b\w/g, (c) => c.toUpperCase()),
        cls: "bg-white/[0.06] border-white/[0.12] text-[#c4c8d4]",
        svg: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="13 2 3 14 12 14 11 22 21 10 12 10 13 2"/></svg>`,
      };
    };
    setHtmlIfChanged(list, actionsEntries.map((a) => {
      const ago = formatRelativeTime(a.timestamp);
      const stLow = String(a.status || "").toLowerCase();
      const ok = stLow === "executed" || stLow === "ok" || stLow === "sent";
      const statusDot = ok ? "bg-emerald-400" : stLow === "error" ? "bg-rose-400" : "bg-amber-400";
      const ic = actionIconMeta(a.actuator);
      return `
        <div class="py-3 first:pt-1 flex items-start gap-3">
          <div class="relative shrink-0 mt-0.5">
            <span title="${escapeHtml(ic.title)}" class="w-7 h-7 rounded-lg border flex items-center justify-center ${ic.cls}">${ic.svg}</span>
            <span title="${escapeHtml(a.status || "recorded")}" class="absolute -bottom-0.5 -right-0.5 w-2 h-2 rounded-full ${statusDot} ring-2 ring-[#121217]"></span>
          </div>
          <div class="flex-1 min-w-0 text-[12.5px] text-[#d4d8e4] leading-snug pt-0.5">${escapeHtml(a.summary)}</div>
          <span class="text-[11px] text-[#7a7a88] shrink-0 pt-1 tabular">${ago || ""}</span>
        </div>`;
    }).join(""));
  }
  if (moreBtn) {
    moreBtn.classList.toggle("hidden", !actionsHasMore && actionsEntries.length < 6);
  }
  const prevActions = document.getElementById("mindActionsPreview");
  if (prevActions) {
    const prevActionsHtml = actionsEntries.length === 0
      ? `<div class="py-2 text-[12px] text-[#7a7a85]">No recent actions.</div>`
      : actionsEntries.slice(0, 3).map((a) => {
          const ago = formatRelativeTime(a.timestamp);
          return `
            <div class="py-2 first:pt-0 last:pb-0 flex items-center justify-between gap-3">
              <span class="text-[#cfd3df] truncate min-w-0">${escapeHtml(a.summary)}</span>
              <span class="text-[11px] text-[#7a7a88] shrink-0 tabular">${ago || ""}</span>
            </div>`;
        }).join("");
    setHtmlIfChanged(prevActions, prevActionsHtml);
  }
}

async function loadActionsPage(beforeId = null) {
  const moreBtn = document.getElementById("btnLoadMoreActions");
  if (moreBtn) moreBtn.textContent = "Loading…";
  try {
    const qs = beforeId != null ? `?before_id=${beforeId}&limit=10` : `?limit=5`;
    const r = await fetch(resolveHubAssetUrl(`/api/actions/page${qs}`));
    if (!r.ok) return;
    const data = await r.json();
    actionsHasMore = !!data.has_more;
    actionsPaginated = true;
    renderActionsAuditEntries(data.actions || [], beforeId != null);
  } catch (_) {}
  if (moreBtn) moreBtn.textContent = "Load older actions";
}
export function seedActionsAuditFromSnapshot(entries) {
  if (!actionsPaginated) renderActionsAuditEntries(entries || [], false);
}

export function ensureActionsAuditLoaded() {
  if (!actionsPaginated) loadActionsPage(null);
}
document.getElementById("btnLoadMoreActions")?.addEventListener("click", () => {
  loadActionsPage(actionsOldestId);
});

// ---- World Catalogue: Paginated Discoveries / Building / Music Digs + Click-to-Read ----
const worldCategoryState = {
  news: { items: [], offset: 0, hasMore: true, loaded: false },
  building: { items: [], offset: 0, hasMore: true, loaded: false },
  music: { items: [], offset: 0, hasMore: true, loaded: false },
};

function openExperienceReader(ex) {
  if (ex.mode === "sandbox_tinker" && ex.url && isSandboxPreviewHref(ex.url)) {
    openSandboxDrawer(ex.url);
    return;
  }
  activeDrawerPath = null;
  activeDrawerUrl = ex.url || null;
  const shell = document.getElementById("readerModalShell");
  if (shell) shell.className = "w-full max-w-2xl max-h-[86vh] rounded-2xl bg-[#111116] border border-white/[0.10] shadow-2xl flex flex-col overflow-hidden";
  const modeClean = (ex.mode || ex.source || "discovery").replaceAll("_", " ").replace(/\b\w/g, (c) => c.toUpperCase());
  const ago = formatRelativeTime(ex.created_at || ex.timestamp);
  drawerFileName.textContent = ex.title || "Discovery";
  drawerFilePath.textContent = ago ? `${modeClean} — ${ago}` : modeClean;
  drawerBody.classList.remove("p-0");
  drawerBody.classList.add("p-6");
  const imgSrc = ex.image_url ? resolveHubAssetUrl(ex.image_url) : "";
  const imgHtml = imgSrc
    ? `<img src="${escapeHtml(imgSrc)}" alt="${escapeHtml(ex.title)}" class="w-full max-h-72 object-cover rounded-xl border border-white/[0.08] mb-5" />`
    : "";
  const extBtn = ex.url
    ? `<div class="pt-4 mt-5 border-t border-white/[0.06]"><a href="${escapeHtml(ex.url)}" target="_blank" rel="noopener noreferrer" class="ui-btn ui-btn-accent no-underline">Open original source ↗</a></div>`
    : "";
  drawerBody.innerHTML = `${imgHtml}<h3 class="text-[18px] font-semibold text-[#f4f4f6] mb-3 leading-snug">${escapeHtml(ex.title)}</h3><div class="md-prose text-[14px] text-[#c8cad6] leading-relaxed">${renderMarkdownHtml(ex.reflection || "")}</div>${extBtn}`;
  wireFileLinks(drawerBody);
  fileDrawer.classList.remove("hidden");
}

function renderWorldCategory(cat) {
  const st = worldCategoryState[cat];
  if (!st) return;
  const gridId = cat === "news" ? "worldNewsGrid" : cat === "building" ? "worldBuildingGrid" : "worldMusicDigsGrid";
  const btnId = cat === "news" ? "btnLoadMoreNews" : cat === "building" ? "btnLoadMoreBuilding" : null;
  const grid = document.getElementById(gridId);
  const btn = btnId ? document.getElementById(btnId) : null;
  if (!grid) return;
  grid.innerHTML = "";
  if (st.items.length === 0) {
    const emptyText = cat === "building"
      ? "No sandbox builds yet — click Tinker to spark one."
      : cat === "music"
        ? "No music research notes yet."
        : "No discoveries yet — click Explore to forage.";
    grid.innerHTML = `<div class="col-span-full rounded-2xl bg-[#121217] border border-white/[0.07] p-6 text-center text-[12.5px] text-[#7a7a85]">${emptyText}</div>`;
  } else {
    const prettyMode = (raw) => {
      const k = String(raw || "discovery").toLowerCase();
      if (k === "sandbox_tinker") return "Sandbox Build";
      if (k === "visual_art") return "Visual Art";
      if (k === "essay_critique") return "Essay";
      if (k === "music_dig") return "Music Dig";
      if (k === "revisit") return "Revisit";
      return k.replaceAll("_", " ").replace(/\b\w/g, (c) => c.toUpperCase());
    };
    for (const ex of st.items) {
      const card = document.createElement("article");
      card.className = "group rounded-2xl bg-[#121217] hover:bg-[#171720] border border-white/[0.07] hover:border-white/[0.15] overflow-hidden flex flex-col cursor-pointer transition-all";
      const imgSrc = ex.image_url ? resolveHubAssetUrl(ex.image_url) : "";
      const ago = formatRelativeTime(ex.created_at || ex.timestamp);
      const modeLabel = prettyMode(ex.mode || ex.source);
      const accentText = cat === "building"
        ? "text-emerald-300"
        : cat === "music"
          ? "text-rose-300"
          : "text-sky-300";
      card.innerHTML = `
        ${imgSrc ? `<div class="h-40 w-full overflow-hidden bg-[#0a0b10] border-b border-white/[0.05]"><img src="${escapeHtml(imgSrc)}" alt="${escapeHtml(ex.title)}" class="w-full h-full object-cover group-hover:scale-[1.03] transition-transform duration-300" loading="lazy" /></div>` : ""}
        <div class="p-4 flex-1 flex flex-col justify-between gap-2.5">
          <div class="space-y-1.5">
            <div class="flex items-center justify-between gap-2 text-[11px]">
              <span class="font-medium ${accentText}">${escapeHtml(modeLabel)}</span>
              <span class="text-[#7a7a88]">${ago || ""}</span>
            </div>
            <h3 class="text-[14.5px] font-semibold text-[#f4f6fa] leading-snug group-hover:text-white line-clamp-2">${escapeHtml(ex.title)}</h3>
            <p class="text-[12.5px] text-[#9a9aa8] leading-relaxed line-clamp-3">${escapeHtml(ex.reflection || "")}</p>
          </div>
          <div class="pt-1 text-[11.5px] font-medium text-[#9ebcff] opacity-85 group-hover:opacity-100">
            ${ex.mode === "sandbox_tinker" ? "Launch interactive build →" : "Read note →"}
          </div>
        </div>
      `;
      card.addEventListener("click", () => openExperienceReader(ex));
      grid.appendChild(card);
    }
  }
  if (btn) btn.classList.toggle("hidden", !st.hasMore);

  // Populate World Dashboard Bento Previews for Discoveries & Creations
  if (cat === "news") {
    const prev = document.getElementById("worldDashNewsPreview");
    const cnt = document.getElementById("worldDashNewsCount");
    if (cnt) cnt.textContent = st.items.length ? `${st.items.length}${st.hasMore ? "+" : ""} reads` : "";
    if (prev) {
      if (!st.items.length) {
        prev.innerHTML = `<div class="col-span-full text-[12px] text-[#7a7a85] py-2">No discoveries yet — click Explore.</div>`;
      } else {
        prev.innerHTML = st.items.slice(0, 3).map((ex) => {
          const imgSrc = ex.image_url ? resolveHubAssetUrl(ex.image_url) : "";
          const ago = formatRelativeTime(ex.created_at || ex.timestamp);
          return `
            <div class="rounded-xl bg-[#0e0e13] border border-white/[0.06] overflow-hidden flex flex-col">
              ${imgSrc ? `<div class="h-24 w-full overflow-hidden bg-[#0a0b10] border-b border-white/[0.05]"><img src="${escapeHtml(imgSrc)}" alt="" class="w-full h-full object-cover" loading="lazy" /></div>` : ""}
              <div class="p-3 space-y-1 flex-1">
                <div class="flex items-center justify-between gap-2 text-[10.5px] text-[#7a7a88]">
                  <span class="text-sky-300/90 truncate">${escapeHtml((ex.source || "Discovery").replaceAll("_", " "))}</span>
                  <span class="shrink-0">${ago || ""}</span>
                </div>
                <div class="text-[13px] font-semibold text-[#f0f2f8] leading-snug line-clamp-2">${escapeHtml(ex.title)}</div>
                <div class="text-[11.5px] text-[#8a8e9c] leading-snug line-clamp-2">${escapeHtml(ex.reflection || "")}</div>
              </div>
            </div>`;
        }).join("");
      }
    }
    const hubNewsPrev = document.getElementById("hubDiscoveriesPreview");
    if (hubNewsPrev) {
      if (!st.items.length) {
        hubNewsPrev.innerHTML = `<div class="py-2 text-[12px] text-[#7a7a85]">No discoveries yet.</div>`;
      } else {
        hubNewsPrev.innerHTML = st.items.slice(0, 3).map((ex) => `
          <div class="py-2.5 first:pt-0 last:pb-0 space-y-0.5">
            <div class="text-[#eef0f6] font-medium line-clamp-1">${escapeHtml(ex.title)}</div>
            <div class="text-[11.5px] text-[#8a8e9c] line-clamp-1">${escapeHtml(ex.reflection || "")}</div>
          </div>`).join("");
      }
    }
  } else if (cat === "building") {
    const prev = document.getElementById("worldDashBuildingPreview");
    const cnt = document.getElementById("worldDashBuildingCount");
    if (cnt) cnt.textContent = st.items.length ? `${st.items.length}${st.hasMore ? "+" : ""}` : "";
    if (prev) {
      if (!st.items.length) {
        prev.innerHTML = `<div class="col-span-full text-[12px] text-[#7a7a85]">No creations yet.</div>`;
      } else {
        prev.innerHTML = st.items.slice(0, 2).map((ex) => {
          const ago = formatRelativeTime(ex.created_at || ex.timestamp);
          return `
            <div class="rounded-xl bg-[#0e0e13] border border-white/[0.06] px-3.5 py-2.5 flex items-center justify-between gap-3">
              <div class="min-w-0">
                <div class="text-[13px] font-medium text-[#e6e8f0] truncate">${escapeHtml(ex.title)}</div>
                <div class="text-[11.5px] text-[#8a8e9c] truncate mt-0.5">${escapeHtml(ex.reflection || "")}</div>
              </div>
              <span class="text-[11px] text-[#7a7a88] shrink-0">${ago || ""}</span>
            </div>`;
        }).join("");
      }
    }
  }
}

async function loadWorldCategoryPage(cat, reset = false) {
  const st = worldCategoryState[cat];
  if (!st) return;
  if (reset) {
    st.items = [];
    st.offset = 0;
    st.hasMore = true;
  }
  try {
    const r = await fetch(resolveHubAssetUrl(`/api/experiences/page?category=${encodeURIComponent(cat)}&offset=${st.offset}&limit=8`));
    if (!r.ok) return;
    const data = await r.json();
    const incoming = Array.isArray(data.items) ? data.items : (Array.isArray(data.experiences) ? data.experiences : []);
    st.items = st.items.concat(incoming);
    st.offset = st.items.length;
    st.hasMore = !!data.has_more;
    st.loaded = true;
    renderWorldCategory(cat);
  } catch (_) {}
}

export function ensureWorldCategoryLoaded(cat) {
  if (worldCategoryState[cat] && !worldCategoryState[cat].loaded) {
    loadWorldCategoryPage(cat, true);
  }
}

export function resetFeedsState() {
  thoughtsEntries = [];
  thoughtsOldestId = null;
  thoughtsHasMore = false;
  thoughtsPaginated = false;
  actionsEntries = [];
  actionsOldestId = null;
  actionsHasMore = false;
  actionsPaginated = false;
  Object.values(worldCategoryState).forEach((s) => {
    s.items = [];
    s.offset = 0;
    s.hasMore = true;
    s.loaded = false;
  });
}

document.getElementById("btnLoadMoreNews")?.addEventListener("click", () => loadWorldCategoryPage("news", false));
document.getElementById("btnLoadMoreBuilding")?.addEventListener("click", () => loadWorldCategoryPage("building", false));

const checkinFormEl = document.getElementById("addCheckinForm");
checkinFormEl?.addEventListener("submit", async (e) => {
  e.preventDefault();
  const label = document.getElementById("newCheckinLabel").value.trim();
  const time = document.getElementById("newCheckinTime").value.trim();
  const prompt = document.getElementById("newCheckinPrompt").value.trim();
  if (!label || !time || !prompt) return;
  await invoke("upsert_checkin", {
    checkin: {
      id: null,
      label,
      kind: "daily",
      trigger_key: time,
      prompt,
      cooldown_min: 1440,
      enabled: true,
      last_fired_at: null,
    },
  });
  checkinFormEl.reset();
  document.getElementById("newCheckinTime").value = "15:00";
  loadCheckins();
});

// Anatomical Brain Regions (normalized within full-bleed silhouette — zero labels on canvas!)
const BRAIN_NODES = {
  cortex:      { x: 0.30, y: 0.42, color: "#818cf8" }, // Prefrontal / Frontal lobe
  insula:      { x: 0.46, y: 0.50, color: "#f59e0b" }, // Insular cortex
  amygdala:    { x: 0.48, y: 0.64, color: "#fb7185" }, // Deep limbic amygdala
  thalamus:    { x: 0.55, y: 0.57, color: "#38bdf8" }, // Central thalamus relay
  hippocampus: { x: 0.61, y: 0.63, color: "#34d399" }, // Temporal / Hippocampus
  dmn:         { x: 0.69, y: 0.41, color: "#c084fc" }, // Posterior parietal / DMN
  monologue:   { x: 0.43, y: 0.34, color: "#2dd4bf" }, // Broca / Inner voice
};
const BRAIN_EDGES = [
  ["cortex", "monologue"], ["cortex", "insula"], ["cortex", "thalamus"],
  ["monologue", "insula"], ["monologue", "dmn"], ["insula", "amygdala"],
  ["insula", "thalamus"], ["amygdala", "thalamus"], ["amygdala", "hippocampus"],
  ["thalamus", "hippocampus"], ["thalamus", "dmn"], ["hippocampus", "dmn"],
];

function pulseBrainNode(ev) {
  if (!ev || !ev.organ) return;
  const ticker = document.getElementById("brainTicker");
  if (ticker && ev.label) {
    ticker.textContent = String(ev.label).replaceAll(" · ", " — ");
  }
  const mapOrgan = (o) => {
    if (o === "curiosity" || o === "basal_ganglia" || o === "voice") return "monologue";
    if (BRAIN_NODES[o]) return o;
    return "cortex";
  };
  const target = mapOrgan(ev.organ);
  liveVisualState.brainNodeHeat[target] = Math.min(1, (liveVisualState.brainNodeHeat[target] || 0.3) + 0.72);
  const color = ev.valence > 0.25 ? "#34d399" : ev.valence < -0.25 ? "#fb7185" : (BRAIN_NODES[target]?.color || "#38bdf8");
  for (const [a, b] of BRAIN_EDGES) {
    if (a === target || b === target) {
      liveVisualState.brainPulses.push({
        from: a === target ? a : b,
        to: a === target ? b : a,
        t: 0,
        speed: 0.013 + Math.random() * 0.011,
        color,
      });
    }
  }
  if (liveVisualState.brainPulses.length > 28) {
    liveVisualState.brainPulses.splice(0, liveVisualState.brainPulses.length - 28);
  }
}

let activeBrainEventSource = null;

export function disconnectBrainStream() {
  if (activeBrainEventSource) {
    try { activeBrainEventSource.close(); } catch {}
    activeBrainEventSource = null;
  }
}

export function connectBrainStream() {
  disconnectBrainStream();
  const streamAgentId = currentActiveAgentId();
  fetch(resolveHubAssetUrl("/api/brain/activations", streamAgentId))
    .then((r) => (r.ok ? r.json() : []))
    .then((list) => {
      if (!isAgentResponseCurrent(streamAgentId, currentActiveAgentId())) return;
      if (Array.isArray(list) && list.length > 0) pulseBrainNode(list[0]);
    })
    .catch(() => {});
  if (typeof EventSource === "undefined") return;
  try {
    const streamUrl = resolveHubAssetUrl(buildScopedStreamUrl("/api/brain/stream", streamAgentId), streamAgentId);
    const es = new EventSource(streamUrl);
    activeBrainEventSource = es;
    es.addEventListener("activation", (msg) => {
      try {
        const ev = JSON.parse(msg.data);
        const liveAgentId = currentActiveAgentId();
        if (
          !shouldAcceptBrainEvent({
            streamAgentId,
            activeAgentId: liveAgentId,
            isCurrentSource: activeBrainEventSource === es,
            event: ev,
          })
        ) {
          if (activeBrainEventSource === es && !isAgentResponseCurrent(streamAgentId, liveAgentId)) {
            disconnectBrainStream();
          }
          return;
        }
        if (ev && ev.organ === "chat_sync") {
          refreshSnapshot();
          return;
        }
        if (ev && ev.organ === "permissions") {
          document.dispatchEvent(new CustomEvent("subcore:permissions-changed", { detail: ev }));
          return;
        }
        if (ev && ev.organ === "fabric") {
          fetchFabricSnapshot();
        }
        pulseBrainNode(ev);
      } catch {}
    });
  } catch {}
}

document.getElementById("btnMonologueThink")?.addEventListener("click", async (e) => {
  const btn = e.currentTarget;
  const reqAgentId = currentActiveAgentId();
  btn.disabled = true;
  btn.textContent = "…";
  try {
    await fetch(resolveHubAssetUrl("/api/monologue/think"), { method: "POST" });
    if (isAgentResponseCurrent(reqAgentId, currentActiveAgentId())) {
      await loadThoughtsPage(null);
      await refreshSnapshot();
    }
  } catch {}
  btn.disabled = false;
  btn.textContent = "Think";
});
