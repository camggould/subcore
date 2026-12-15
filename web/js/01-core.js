// Multi-agent routing: automatically scope all /api/* requests to the selected agent
let activeAgentId = localStorage.getItem("subcore_active_agent") || "primary";

// Non-destructive DOM update helpers: prevent periodic 2.5s/3s refreshes from
// tearing down unchanged DOM nodes and resetting scroll positions or hover states.
function setHtmlIfChanged(el, nextHtml, sig = null) {
  if (!el) return false;
  const key = sig != null ? String(sig) : String(nextHtml);
  if (el._lastDomSig === key) return false;
  const prevTop = el.scrollTop;
  const prevLeft = el.scrollLeft;
  el._lastDomSig = key;
  el.innerHTML = nextHtml;
  if (prevTop > 0) el.scrollTop = prevTop;
  if (prevLeft > 0) el.scrollLeft = prevLeft;
  return true;
}

function isSameDomSig(el, sig) {
  if (!el) return true;
  const key = String(sig);
  if (el._lastDomSig === key) return true;
  el._lastDomSig = key;
  return false;
}
const _origFetch = window.fetch.bind(window);
window.fetch = function(input, init) {
  let target = input;
  if (typeof target === "string" && target.startsWith("/api/") && window.__TAURI__?.core?.invoke) {
    target = `http://127.0.0.1:8080${target}`;
  }
  const urlStr = typeof target === "string" ? target : (target instanceof Request ? target.url : String(target || ""));
  const isApi = urlStr.includes("/api/") && !urlStr.includes("/api/agents");
  if (isApi && activeAgentId) {
    const nextInit = { ...(init || {}) };
    const hdrs = new Headers(nextInit.headers || (target instanceof Request ? target.headers : undefined));
    if (!hdrs.has("X-Subcore-Agent")) {
      hdrs.set("X-Subcore-Agent", activeAgentId);
    }
    nextInit.headers = hdrs;
    return _origFetch(target, nextInit);
  }
  return _origFetch(target, init);
};

// Dual-mode bridge: native Tauri IPC for OS actions / primary agent, HTTP /api/* for multi-agent & PWA
const NATIVE_ONLY_CMDS = new Set(["open_external_url", "open_workspace_file"]);
async function invoke(cmd, args = {}) {
  if (window.__TAURI__?.core?.invoke && (NATIVE_ONLY_CMDS.has(cmd) || activeAgentId === "primary")) {
    return window.__TAURI__.core.invoke(cmd, args);
  }
  const apiUrl = (p) => resolveHubAssetUrl(p);
  if (cmd === "get_snapshot") {
    const r = await fetch(apiUrl("/api/snapshot"));
    if (!r.ok) throw new Error(await r.text());
    return r.json();
  }
  if (cmd === "send_message") {
    const r = await fetch(apiUrl("/api/message"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        text: args.text,
        reply_to_id: args.replyToId ?? args.reply_to_id ?? null,
      }),
    });
    if (!r.ok) throw new Error(await r.text());
    return r.json();
  }
  if (cmd === "sync_coros_now") {
    const r = await fetch(apiUrl("/api/sync"), { method: "POST" });
    if (!r.ok) throw new Error(await r.text());
    return r.json();
  }
  if (cmd === "toggle_plasticity") {
    const r = await fetch(apiUrl("/api/plasticity"), { method: "POST" });
    if (!r.ok) throw new Error(await r.text());
    const j = await r.json();
    return j.locked;
  }
  if (cmd === "trigger_sleep_cycle") {
    const r = await fetch(apiUrl("/api/dream"), { method: "POST" });
    if (!r.ok) throw new Error(await r.text());
    return r.json();
  }
  if (cmd === "log_note") {
    const r = await fetch(apiUrl("/api/note"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ note: args.note }),
    });
    if (!r.ok) throw new Error(await r.text());
    const j = await r.json();
    return j.message;
  }
  if (cmd === "read_workspace_file") {
    const r = await fetch(apiUrl(`/api/file?path=${encodeURIComponent(args.path)}`));
    if (!r.ok) throw new Error(await r.text());
    return r.json();
  }
  if (cmd === "list_checkins") {
    const r = await fetch(apiUrl("/api/checkins"));
    if (!r.ok) throw new Error(await r.text());
    return r.json();
  }
  if (cmd === "upsert_checkin") {
    const r = await fetch(apiUrl("/api/checkins"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(args.checkin),
    });
    if (!r.ok) throw new Error(await r.text());
    return r.json();
  }
  if (cmd === "delete_checkin") {
    const r = await fetch(apiUrl(`/api/checkins/${args.id}`), { method: "DELETE" });
    if (!r.ok) throw new Error(await r.text());
    return null;
  }
  if (cmd === "correct_vibe") {
    const r = await fetch("/api/vibe/correct", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ vibe: args.vibe }),
    });
    if (!r.ok) throw new Error(await r.text());
    const j = await r.json();
    return j.snapshot || j;
  }
  if (cmd === "trigger_curiosity_forage") {
    const r = await fetch("/api/curiosity/forage", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ topic: args.topic || null, mode: args.mode || null }),
    });
    if (!r.ok) throw new Error(await r.text());
    return r.json();
  }
  if (cmd === "get_totem_status") {
    const r = await fetch("/api/actuators/totem");
    if (!r.ok) throw new Error(await r.text());
    return r.json();
  }
  if (cmd === "trigger_totem_action") {
    const r = await fetch("/api/actuators/totem", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        action: args.action,
        target: args.target,
        setting: args.setting || null,
        value: args.value || null,
        reason: args.reason || null,
      }),
    });
    if (!r.ok) throw new Error(await r.text());
    return r.json();
  }
  throw new Error(`Unsupported command in web mode: ${cmd}`);
}

const hubWorkspace = document.getElementById("hubWorkspace");
const leftSidebar = document.getElementById("leftSidebar");
const sidebarToggleBtn = document.getElementById("sidebarToggleBtn");
const railSettingsBtn = document.getElementById("railSettingsBtn");

let activeHubTab = "overview";
let activeMindSubtab = "overview";
let activeWorldSubtab = null; // null = bento dashboard, or "bluesky"|"news"|"building"|"music"
let playlistExpanded = false;
let cachedPlaylistTracks = [];

const MIND_DETAIL_META = {
  obsessions: {
    title: "Obsessions & Memory",
    explainer: "Long-arc topics your companion keeps returning to, alongside how many memories are still vivid vs fading into archive.",
  },
  horizon: {
    title: "Day Horizon & Tensions",
    explainer: "A rough sketch of today's energy beats and unresolved threads pulling at your companion's attention.",
  },
  skills: {
    title: "Intentions & Myelinated Skills",
    explainer: "Armed promises trigger automatically when a cue shows up later; myelinated skills are Studio patterns that worked well enough to become reflexes.",
  },
  people: {
    title: "People & Taste Gravity",
    explainer: "Relational memory clusters around people and the aesthetic or topic directions currently pulling vs feeling satiated.",
  },
  rem: {
    title: "REM Bridges",
    explainer: "Cross-memory connections synthesized during quiet sleep or when you trigger Dream.",
  },
  thoughts: {
    title: "Private Thoughts",
    explainer: "Internal reflections generated between conversations without social performance pressure.",
  },
  actions: {
    title: "Actions",
    explainer: "Recent autonomous actions taken across connected tools and devices.",
  },
};

function openMindDetail(section) {
  if (!section || section === "overview" || !MIND_DETAIL_META[section]) {
    activeMindSubtab = "overview";
    document.getElementById("mindDashboardView")?.classList.remove("hidden");
    document.getElementById("mindDetailView")?.classList.add("hidden");
    document.getElementById("btnMindBack")?.classList.add("hidden");
    const hdr = document.getElementById("mindHeaderTitle");
    if (hdr) hdr.textContent = "Mind";
    if (typeof updateCustomizeToolbarVisibility === "function") updateCustomizeToolbarVisibility();
    return;
  }
  if (typeof setHubEditMode === "function") setHubEditMode(false);
  activeMindSubtab = section;
  const meta = MIND_DETAIL_META[section];
  document.getElementById("mindDashboardView")?.classList.add("hidden");
  document.getElementById("mindDetailView")?.classList.remove("hidden");
  document.getElementById("btnMindBack")?.classList.remove("hidden");
  const hdr = document.getElementById("mindHeaderTitle");
  if (hdr) hdr.textContent = meta.title;
  const exp = document.getElementById("mindDetailExplainer");
  if (exp) exp.textContent = meta.explainer;
  document.querySelectorAll("[data-mind-detail]").forEach((el) => {
    el.classList.toggle("hidden", el.dataset.mindDetail !== section);
  });
  if (typeof updateCustomizeToolbarVisibility === "function") updateCustomizeToolbarVisibility();
  if (section === "thoughts") import("./js/feeds.js").then((m) => m.ensureThoughtsLoaded());
  if (section === "actions") import("./js/feeds.js").then((m) => m.ensureActionsAuditLoaded());
}

document.getElementById("btnMindBack")?.addEventListener("click", () => openMindDetail("overview"));
document.querySelectorAll("[data-open-mind]").forEach((card) => {
  card.addEventListener("click", () => {
    if (typeof hubEditMode !== "undefined" && hubEditMode) return;
    openMindDetail(card.dataset.openMind);
  });
});

const btnToggleTopics = document.getElementById("btnToggleTopics");
const topicsTray = document.getElementById("topicsTray");
const topicsBtnChev = document.getElementById("topicsBtnChev");
btnToggleTopics?.addEventListener("click", () => {
  const hidden = topicsTray?.classList.toggle("hidden");
  if (topicsBtnChev) topicsBtnChev.textContent = hidden ? "▾" : "▴";
  if (!hidden) document.getElementById("addTopicInput")?.focus();
});
document.getElementById("addTopicForm")?.addEventListener("submit", async (e) => {
  e.preventDefault();
  const inp = document.getElementById("addTopicInput");
  const topic = (inp?.value || "").trim();
  if (!topic) return;
  if (inp) inp.value = "";
  try {
    const r = await fetch(resolveHubAssetUrl("/api/curiosity/interests"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ topic, salience: 0.90 }),
    });
    if (r.ok) refreshSnapshot();
  } catch {}
});

function setHubTab(tabName) {
  if (typeof setGlobalStage === "function") setGlobalStage("agent");
  if (typeof setHubEditMode === "function") setHubEditMode(false);
  activeHubTab = tabName;
  document.querySelectorAll("[data-hub-panel]").forEach((el) => {
    el.classList.toggle("hidden", el.dataset.hubPanel !== tabName);
  });
  document.querySelectorAll(".hub-tab-btn").forEach((btn) => {
    const active = btn.dataset.hubTab === tabName;
    btn.className = active
      ? "hub-tab-btn px-3 py-1.5 rounded-lg text-[12px] font-medium bg-[#1d1d27] text-[#f4f4f6] cursor-pointer transition-colors shrink-0"
      : "hub-tab-btn px-3 py-1.5 rounded-lg text-[12px] font-medium text-[#8a8a94] hover:text-[#e4e4e7] cursor-pointer transition-colors shrink-0";
  });
  if (typeof updateCustomizeToolbarVisibility === "function") updateCustomizeToolbarVisibility();
  if (typeof applyTabGridLayout === "function") applyTabGridLayout(tabName);
  if (tabName === "home") loadHubTotemDevices();
  if (tabName === "world") {
    refreshWorldSenses(true);
    import("./js/feeds.js").then((m) => {
      m.ensureWorldCategoryLoaded("news");
      m.ensureWorldCategoryLoaded("building");
      m.ensureWorldCategoryLoaded("music");
    });
    if (activeWorldSubtab) openWorldDetail(activeWorldSubtab);
    else openWorldDetail(null);
  }
  if (tabName === "overview") {
    refreshWorldSenses(true);
    import("./js/feeds.js").then((m) => m.ensureWorldCategoryLoaded("news"));
    refreshSandboxesRegistry(false);
  }
  if (tabName === "sandboxes") {
    refreshSandboxesRegistry(true);
  }
  if (tabName === "inner") {
    import("./js/feeds.js").then((m) => {
      m.ensureThoughtsLoaded();
      m.ensureActionsAuditLoaded();
    });
  }
}

let registeredSandboxes = [];
let selectedSandboxId = null;
let activeSandboxViewMode = "grid"; // "grid" | "detail" | "app"
let activeSandboxApp = null; // { label, url }

function getSelectedSandbox() {
  if (!registeredSandboxes.length || !selectedSandboxId) return null;
  return registeredSandboxes.find((s) => s.id === selectedSandboxId) || null;
}

function setSandboxViewMode(mode) {
  activeSandboxViewMode = mode;
  if (mode !== "grid" && typeof setHubEditMode === "function") setHubEditMode(false);
  document.getElementById("sandboxGridView")?.classList.toggle("hidden", mode !== "grid");
  document.getElementById("sandboxDetailView")?.classList.toggle("hidden", mode !== "detail");
  document.getElementById("sandboxLiveAppView")?.classList.toggle("hidden", mode !== "app");
  if (typeof updateCustomizeToolbarVisibility === "function") updateCustomizeToolbarVisibility();
}

function renderSandboxesGrid() {
  const grid = document.getElementById("sandboxCardsGrid");
  const emptyEl = document.getElementById("sandboxEmptyState");
  if (!grid) return;
  const sbSig = JSON.stringify(
    registeredSandboxes.map((s) => [s.id, s.name, s.description, s.repo, (s.apps || []).length, (s.shared_agents || []).map((a) => a.id)])
  );
  if (!registeredSandboxes.length) {
    emptyEl?.classList.remove("hidden");
    if (!isSameDomSig(grid, "empty")) grid.innerHTML = "";
    if (typeof updateCustomizeToolbarVisibility === "function") updateCustomizeToolbarVisibility();
  } else {
    emptyEl?.classList.add("hidden");
    if (!isSameDomSig(grid, sbSig)) {
      grid.innerHTML = `<div class="hub-snap-ghost hidden"></div>` + registeredSandboxes
        .map((sb) => {
          const apps = Array.isArray(sb.apps) && sb.apps.length
            ? sb.apps
            : [{ label: "Main App", url: sb.entry_url || `/sandbox/${sb.dir}/index.html` }];
          const desc = sb.description || sb.repo || "";
          const appMeta = apps.length > 1 ? `${apps.length} apps` : "";
          const sharedAgents = Array.isArray(sb.shared_agents) ? sb.shared_agents : [];
          const sharedHtml = sharedAgents.length > 1
            ? `<div class="flex items-center -space-x-1.5" title="Shared with ${escapeHtml(sharedAgents.map((a) => a.name).join(", "))}">${sharedAgents.map((a) => {
                const init = (a.name || "A").charAt(0).toUpperCase();
                const acc = a.accent || "#38bdf8";
                return a.avatar_url
                  ? `<img src="${escapeHtml(resolveHubAssetUrl(a.avatar_url, a.id))}" alt="" class="w-5 h-5 rounded-full object-cover ring-2 ring-[#121217] bg-[#14141a]" />`
                  : `<span class="w-5 h-5 rounded-full ring-2 ring-[#121217] text-[9.5px] font-semibold text-white flex items-center justify-center" style="background:${escapeHtml(acc)}55">${escapeHtml(init)}</span>`;
              }).join("")}</div>`
            : "";
          return `
            <div data-grid-widget="${escapeHtml(sb.id)}" data-open-sandbox-detail="${escapeHtml(sb.id)}" class="group rounded-2xl bg-[#121217] hover:bg-[#16161e] border border-white/[0.07] hover:border-white/[0.14] p-5 flex flex-col justify-between gap-4 transition-colors cursor-pointer">
              <div class="space-y-1.5 min-w-0">
                <div class="flex items-center justify-between gap-2 min-w-0">
                  <div class="text-[15px] font-semibold text-[#f4f4f6] group-hover:text-white truncate">${escapeHtml(sb.name || sb.id)}</div>
                  ${sharedHtml}
                </div>
                ${desc ? `<p class="text-[12.5px] text-[#9498a6] leading-relaxed line-clamp-2">${escapeHtml(desc)}</p>` : ""}
              </div>
              <div class="flex items-center justify-between gap-2 pt-3 border-t border-white/[0.06]">
                <span class="text-[11.5px] text-[#7a7a85]">${escapeHtml(appMeta)}</span>
                <button type="button" data-quick-launch-sandbox="${escapeHtml(sb.id)}" class="ui-btn ui-btn-accent text-[11.5px] py-1 px-3">Open</button>
              </div>
            </div>
          `;
        })
        .join("");

      grid.querySelectorAll("[data-open-sandbox-detail]").forEach((card) => {
        card.addEventListener("click", () => {
          if (typeof hubEditMode !== "undefined" && hubEditMode) return;
          openSandboxDetail(card.dataset.openSandboxDetail);
        });
      });
      grid.querySelectorAll("[data-quick-launch-sandbox]").forEach((btn) => {
        btn.addEventListener("click", (e) => {
          if (typeof hubEditMode !== "undefined" && hubEditMode) return;
          e.stopPropagation();
          const sb = registeredSandboxes.find((s) => s.id === btn.dataset.quickLaunchSandbox);
          if (sb) {
            selectedSandboxId = sb.id;
            const apps = Array.isArray(sb.apps) && sb.apps.length ? sb.apps : [{ label: "Main App", url: sb.entry_url }];
            launchSandboxApp(sb, apps[0]);
          }
        });
      });
    }
    if (typeof applyTabGridLayout === "function") applyTabGridLayout("sandboxes");
    if (typeof updateCustomizeToolbarVisibility === "function") updateCustomizeToolbarVisibility();
  }

  const hubSbPrev = document.getElementById("hubSandboxesPreview");
  if (hubSbPrev) {
    const prevHtml = !registeredSandboxes.length
      ? `<div class="py-2 text-[12px] text-[#7a7a85]">No sandboxes registered yet.</div>`
      : registeredSandboxes.slice(0, 3).map((sb) => `
          <div class="py-2.5 first:pt-0 last:pb-0 flex items-center justify-between gap-3">
            <div class="min-w-0">
              <div class="text-[#eef0f6] font-medium truncate">${escapeHtml(sb.name || sb.id)}</div>
              ${sb.description ? `<div class="text-[11.5px] text-[#8a8e9c] truncate mt-0.5">${escapeHtml(sb.description)}</div>` : ""}
            </div>
            <button type="button" data-hub-sb-open="${escapeHtml(sb.id)}" class="ui-btn text-[11px] py-0.5 px-2.5 shrink-0">Open</button>
          </div>`).join("");
    if (setHtmlIfChanged(hubSbPrev, prevHtml)) {
      hubSbPrev.querySelectorAll("[data-hub-sb-open]").forEach((b) => {
        b.addEventListener("click", () => {
          const id = b.dataset.hubSbOpen;
          setHubTab("sandboxes");
          openSandboxDetail(id);
        });
      });
    }
  }
}

function openSandboxDetail(id) {
  selectedSandboxId = id;
  const sb = getSelectedSandbox();
  if (!sb) {
    setSandboxViewMode("grid");
    renderSandboxesGrid();
    return;
  }
  setSandboxViewMode("detail");

  document.getElementById("sbDetailTitle").textContent = sb.name || sb.id;
  document.getElementById("sbDetailSub").textContent = sb.description || "";
  const sharedAvEl = document.getElementById("sbDetailSharedAvatars");
  const sharedAgents = Array.isArray(sb.shared_agents) ? sb.shared_agents : [];
  if (sharedAvEl) {
    if (sharedAgents.length > 1) {
      sharedAvEl.className = "flex items-center -space-x-1.5 shrink-0";
      sharedAvEl.title = `Shared with ${sharedAgents.map((a) => a.name).join(", ")}`;
      sharedAvEl.innerHTML = sharedAgents.map((a) => {
        const init = (a.name || "A").charAt(0).toUpperCase();
        const acc = a.accent || "#38bdf8";
        return a.avatar_url
          ? `<img src="${escapeHtml(resolveHubAssetUrl(a.avatar_url, a.id))}" alt="" class="w-5 h-5 rounded-full object-cover ring-2 ring-[#0a0a0c] bg-[#14141a]" />`
          : `<span class="w-5 h-5 rounded-full ring-2 ring-[#0a0a0c] text-[9.5px] font-semibold text-white flex items-center justify-center" style="background:${escapeHtml(acc)}55">${escapeHtml(init)}</span>`;
      }).join("");
    } else {
      sharedAvEl.className = "hidden items-center -space-x-1.5 shrink-0";
      sharedAvEl.innerHTML = "";
    }
  }
  const shareBtn = document.getElementById("btnSandboxShare");
  if (shareBtn) {
    shareBtn.classList.toggle("hidden", cachedAgentsList.length < 2);
  }

  const apps = Array.isArray(sb.apps) ? sb.apps : [];
  const appsList = document.getElementById("sbDetailAppsList");
  if (appsList) {
    if (!apps.length) {
      appsList.innerHTML = `
        <div class="py-3 flex items-center justify-between gap-3">
          <div class="text-[12.5px] text-[#8a8e9c]">No web UI configured (code / CLI workspace)</div>
          ${sb.path ? `<button type="button" id="btnSbOpenFolder" class="ui-btn text-[11.5px] py-1 px-3 shrink-0">Open Folder</button>` : ""}
        </div>`;
      appsList.querySelector("#btnSbOpenFolder")?.addEventListener("click", () => {
        openLocalFileInOs(sb.path);
      });
    } else {
      appsList.innerHTML = apps
        .map((app, idx) => {
          const fullUrl = resolveHubAssetUrl(app.url);
          return `
            <div class="py-3 first:pt-1 last:pb-0 flex items-center justify-between gap-3">
              <div class="text-[13px] font-medium text-[#f0f0f2] truncate">${escapeHtml(app.label)}</div>
              <div class="flex items-center gap-1.5 shrink-0">
                <a href="${escapeHtml(fullUrl)}" target="_blank" rel="noopener" title="Open in browser" class="ui-btn text-[11px] py-1 px-2 no-underline">↗</a>
                <button type="button" data-launch-app-idx="${idx}" class="ui-btn ui-btn-accent text-[11.5px] py-1 px-3">Open</button>
              </div>
            </div>
          `;
        })
        .join("");
      appsList.querySelectorAll("[data-launch-app-idx]").forEach((btn) => {
        btn.addEventListener("click", () => {
          const app = apps[Number(btn.dataset.launchAppIdx)] || apps[0];
          launchSandboxApp(sb, app);
        });
      });
    }
  }

  const metaEl = document.getElementById("sbDetailMetaRows");
  if (metaEl) {
    const repoList = Array.isArray(sb.repos) && sb.repos.length
      ? sb.repos
      : (sb.repo ? [sb.repo] : []);
    const renderRepoHtml = (r) => {
      if (/^https?:\/\//i.test(r)) {
        return `<a href="${escapeHtml(r)}" class="text-sky-300 hover:underline truncate block">${escapeHtml(r.replace(/^https?:\/\//i, ""))}</a>`;
      }
      if (r.startsWith("/") || r.startsWith("~/")) {
        return `<a href="subcore-file://${escapeHtml(r)}" class="text-sky-300 hover:underline truncate block">${escapeHtml(r)}</a>`;
      }
      return `<span class="truncate block">${escapeHtml(r)}</span>`;
    };
    const folderVal = sb.path
      ? `<a href="subcore-file://${escapeHtml(sb.path)}" class="text-sky-300 hover:underline truncate block">${escapeHtml(sb.dir)}</a>`
      : escapeHtml(sb.dir);
    const rows = [
      ["Folder", folderVal],
      repoList.length
        ? [repoList.length === 1 ? "Repo" : `Repos (${repoList.length})`, `<div class="space-y-1 text-right">${repoList.map(renderRepoHtml).join("")}</div>`]
        : null,
      sb.last_modified ? ["Updated", escapeHtml(formatRelativeTime(sb.last_modified))] : null,
    ].filter(Boolean);
    metaEl.innerHTML = rows
      .map(([k, vHtml]) => `
        <div class="py-2.5 first:pt-0 last:pb-0 flex items-start justify-between gap-3">
          <span class="text-[#7c8090] shrink-0">${escapeHtml(k)}</span>
          <div class="text-[12.5px] text-[#e4e6f0] min-w-0 max-w-[70%] text-right">${vHtml}</div>
        </div>
      `)
      .join("");
  }

  const protoCard = document.getElementById("sbDetailProtocolCard");
  const protoText = document.getElementById("sbDetailProtocolText");
  if (sb.instructions && protoCard && protoText) {
    protoText.textContent = sb.instructions;
    protoCard.classList.remove("hidden");
  } else {
    protoCard?.classList.add("hidden");
  }
}

function launchSandboxApp(sb, app, forceReload = false) {
  activeSandboxApp = app || { label: "Main App", url: sb.entry_url || `/sandbox/${sb.dir}/index.html` };
  setSandboxViewMode("app");
  document.getElementById("sbLiveAppTitle").textContent =
    activeSandboxApp.label === "Main App" ? sb.name : `${sb.name} — ${activeSandboxApp.label}`;
  const resolved = resolveHubAssetUrl(activeSandboxApp.url);
  const fullLink = document.getElementById("linkSandboxFull");
  if (fullLink) fullLink.setAttribute("href", resolved);
  const frame = document.getElementById("sandboxFrame");
  if (frame) {
    const target = forceReload
      ? `${resolved}${resolved.includes("?") ? "&" : "?"}t=${Date.now()}`
      : resolved;
    if (forceReload || frame.dataset.appUrl !== resolved || !frame.getAttribute("src")) {
      frame.dataset.appUrl = resolved;
      frame.setAttribute("src", target);
    }
  }
}

async function refreshSandboxesRegistry(resetToGrid = false) {
  try {
    const res = await fetch(resolveHubAssetUrl("/api/sandboxes"), { cache: "no-store" });
    if (!res.ok) return;
    const data = await res.json();
    registeredSandboxes = Array.isArray(data.sandboxes) ? data.sandboxes : [];
    if (selectedSandboxId && !registeredSandboxes.some((s) => s.id === selectedSandboxId)) {
      selectedSandboxId = null;
      activeSandboxViewMode = "grid";
    }
    if (resetToGrid || activeSandboxViewMode === "grid") {
      setSandboxViewMode("grid");
      renderSandboxesGrid();
    } else if (activeSandboxViewMode === "detail") {
      openSandboxDetail(selectedSandboxId);
    }
  } catch {}
}

function openSandboxModal(editingSb = null) {
  const modal = document.getElementById("sandboxManageModal");
  if (!modal) return;
  document.getElementById("sandboxModalTitle").textContent = editingSb ? `Edit ${editingSb.name}` : "Add Sandbox";
  document.getElementById("sbFormName").value = editingSb?.name || "";
  const idEl = document.getElementById("sbFormId");
  idEl.value = editingSb?.id || "";
  idEl.readOnly = Boolean(editingSb);
  document.getElementById("sbFormEntry").value = editingSb?.entry_url || "";
  document.getElementById("sbFormDesc").value = editingSb?.description || "";
  const existingRepos = Array.isArray(editingSb?.repos) && editingSb.repos.length
    ? editingSb.repos
    : (editingSb?.repo ? [editingSb.repo] : []);
  document.getElementById("sbFormRepo").value = existingRepos.join("\n");
  document.getElementById("sbFormBench").value = editingSb?.bench_cmd || "";
  const contribCb = document.getElementById("sbFormContribution");
  const contribFields = document.getElementById("sbFormContribFields");
  if (contribCb) {
    contribCb.checked = Boolean(editingSb?.contribution_mode);
    if (contribFields) contribFields.classList.toggle("hidden", !contribCb.checked);
  }
  const prPolEl = document.getElementById("sbFormPrPolicy");
  if (prPolEl) prPolEl.value = editingSb?.pr_policy || "draft_pr";
  const maxPrEl = document.getElementById("sbFormMaxPrs");
  if (maxPrEl) maxPrEl.value = String(editingSb?.max_open_prs || 2);
  const bpEl = document.getElementById("sbFormBranchPrefix");
  if (bpEl) bpEl.value = editingSb?.branch_prefix || "agent/";
  const protEl = document.getElementById("sbFormProtectedBranches");
  if (protEl) {
    const protList = Array.isArray(editingSb?.protected_branches) && editingSb.protected_branches.length
      ? editingSb.protected_branches
      : ["main", "master"];
    protEl.value = protList.join(", ");
  }
  document.getElementById("sbFormTick").value = editingSb?.tick_cmd || "";
  document.getElementById("sbFormInstructions").value = editingSb?.instructions || "";
  document.getElementById("sbFormError").classList.add("hidden");
  const delBtn = document.getElementById("btnSandboxDelete");
  if (delBtn) delBtn.classList.toggle("hidden", !editingSb);
  const shareWrap = document.getElementById("sbFormShareWrap");
  const shareList = document.getElementById("sbFormShareList");
  const peers = cachedAgentsList.filter((a) => a.id !== activeAgentId);
  if (shareWrap && shareList) {
    if (!editingSb && peers.length > 0) {
      shareWrap.classList.remove("hidden");
      shareList.innerHTML = peers.map((p) => `
        <label class="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-[#15151d] border border-white/[0.09] text-[11.5px] text-[#cfd3df] cursor-pointer hover:border-white/[0.2]">
          <input type="checkbox" value="${escapeHtml(p.id)}" class="sb-form-share-cb accent-sky-400" />
          <span>${escapeHtml(p.name)}</span>
        </label>`).join("");
    } else {
      shareWrap.classList.add("hidden");
      shareList.innerHTML = "";
    }
  }
  modal.classList.remove("hidden");
}

function closeSandboxModal() {
  document.getElementById("sandboxManageModal")?.classList.add("hidden");
}

let sharingSandboxId = null;
function openSandboxShareModal(sb) {
  if (!sb) return;
  sharingSandboxId = sb.id;
  const modal = document.getElementById("sandboxShareModal");
  const title = document.getElementById("sandboxShareTitle");
  const list = document.getElementById("sandboxShareAgentsList");
  if (!modal || !list) return;
  if (title) title.textContent = `Share ${sb.name || sb.id}`;
  const currentSharedIds = new Set((sb.shared_agents || []).map((a) => a.id));
  const peers = cachedAgentsList.filter((a) => a.id !== activeAgentId);
  if (!peers.length) {
    list.innerHTML = `<div class="text-[12.5px] text-[#8a8e9c] py-3">Create another agent with + in the left rail to co-work on this sandbox.</div>`;
  } else {
    list.innerHTML = peers.map((p) => {
      const checked = currentSharedIds.has(p.id);
      const init = (p.name || "A").charAt(0).toUpperCase();
      const acc = p.accent || "#38bdf8";
      const av = p.avatar_url
        ? `<img src="${escapeHtml(resolveHubAssetUrl(p.avatar_url, p.id))}" alt="" class="w-8 h-8 rounded-full object-cover border border-white/[0.12] shrink-0" />`
        : `<span class="w-8 h-8 rounded-full text-[12px] font-semibold text-white flex items-center justify-center shrink-0" style="background:${escapeHtml(acc)}44">${escapeHtml(init)}</span>`;
      return `
        <label class="flex items-center justify-between gap-3 p-3 rounded-xl bg-[#15151d] border border-white/[0.07] hover:border-white/[0.15] cursor-pointer transition-colors">
          <div class="flex items-center gap-2.5 min-w-0">
            ${av}
            <div class="min-w-0">
              <div class="text-[13px] font-medium text-[#f0f2f8] truncate">${escapeHtml(p.name)}</div>
              <div class="text-[11px] text-[#7c8090] truncate">Read &amp; write access</div>
            </div>
          </div>
          <input type="checkbox" value="${escapeHtml(p.id)}" ${checked ? "checked" : ""} class="sb-share-modal-cb w-4 h-4 accent-sky-400 cursor-pointer" />
        </label>`;
    }).join("");
  }
  modal.classList.remove("hidden");
}

function closeSandboxShareModal() {
  document.getElementById("sandboxShareModal")?.classList.add("hidden");
  sharingSandboxId = null;
}

document.getElementById("btnSandboxShare")?.addEventListener("click", () => {
  const sb = getSelectedSandbox();
  if (sb) openSandboxShareModal(sb);
});
document.getElementById("sandboxShareCloseBtn")?.addEventListener("click", closeSandboxShareModal);
document.getElementById("btnSandboxShareCancel")?.addEventListener("click", closeSandboxShareModal);
document.getElementById("sandboxShareModal")?.addEventListener("click", (e) => {
  if (e.target.id === "sandboxShareModal") closeSandboxShareModal();
});
document.getElementById("btnSandboxShareSave")?.addEventListener("click", async () => {
  if (!sharingSandboxId) return;
  const checkedIds = Array.from(document.querySelectorAll(".sb-share-modal-cb:checked")).map((el) => el.value);
  try {
    const res = await fetch(resolveHubAssetUrl(`/api/sandboxes/${encodeURIComponent(sharingSandboxId)}/share`), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ agent_ids: checkedIds }),
    });
    if (res.ok) {
      closeSandboxShareModal();
      await refreshSandboxesRegistry(false);
      if (selectedSandboxId) openSandboxDetail(selectedSandboxId);
    }
  } catch {}
});

document.getElementById("btnSandboxAdd")?.addEventListener("click", () => openSandboxModal(null));
document.getElementById("btnSandboxAddEmpty")?.addEventListener("click", () => openSandboxModal(null));
document.getElementById("btnSandboxEdit")?.addEventListener("click", () => {
  const sb = getSelectedSandbox();
  if (sb) openSandboxModal(sb);
});
document.getElementById("btnSandboxBackGrid")?.addEventListener("click", () => {
  setSandboxViewMode("grid");
  renderSandboxesGrid();
});
document.getElementById("btnSandboxBackDetail")?.addEventListener("click", () => {
  if (selectedSandboxId) openSandboxDetail(selectedSandboxId);
  else { setSandboxViewMode("grid"); renderSandboxesGrid(); }
});
document.getElementById("sandboxModalCloseBtn")?.addEventListener("click", closeSandboxModal);
document.getElementById("btnSandboxCancel")?.addEventListener("click", closeSandboxModal);
document.getElementById("sandboxManageModal")?.addEventListener("click", (e) => {
  if (e.target.id === "sandboxManageModal") closeSandboxModal();
});

document.getElementById("sbFormContribution")?.addEventListener("change", (e) => {
  const fields = document.getElementById("sbFormContribFields");
  if (fields) fields.classList.toggle("hidden", !e.target.checked);
});

document.getElementById("sandboxManageForm")?.addEventListener("submit", async (e) => {
  e.preventDefault();
  const errEl = document.getElementById("sbFormError");
  const name = document.getElementById("sbFormName").value.trim();
  const idRaw = document.getElementById("sbFormId").value.trim();
  const entry = document.getElementById("sbFormEntry").value.trim();
  const reposRaw = document.getElementById("sbFormRepo").value || "";
  const reposList = reposRaw
    .split(/[\n,]+/)
    .map((s) => s.trim())
    .filter(Boolean);
  const payload = {
    id: idRaw || name,
    name,
    dir: idRaw || name,
    entry_url: entry,
    description: document.getElementById("sbFormDesc").value.trim() || null,
    repo: reposList[0] || null,
    repos: reposList,
    bench_cmd: document.getElementById("sbFormBench").value.trim() || null,
    tick_cmd: document.getElementById("sbFormTick").value.trim() || null,
    instructions: document.getElementById("sbFormInstructions").value.trim() || null,
    contribution_mode: document.getElementById("sbFormContribution")?.checked ? true : null,
    pr_policy: document.getElementById("sbFormContribution")?.checked
      ? (document.getElementById("sbFormPrPolicy")?.value || "draft_pr")
      : null,
    branch_prefix: document.getElementById("sbFormContribution")?.checked
      ? (document.getElementById("sbFormBranchPrefix")?.value.trim() || "agent/")
      : null,
    protected_branches: document.getElementById("sbFormContribution")?.checked
      ? (document.getElementById("sbFormProtectedBranches")?.value || "main, master")
          .split(/[\n,]+/)
          .map((s) => s.trim())
          .filter(Boolean)
      : [],
    max_open_prs: document.getElementById("sbFormContribution")?.checked
      ? Math.max(1, Math.min(20, Number(document.getElementById("sbFormMaxPrs")?.value || 2) || 2))
      : null,
    share_with: Array.from(document.querySelectorAll(".sb-form-share-cb:checked")).map((el) => el.value),
  };
  try {
    const res = await fetch(resolveHubAssetUrl("/api/sandboxes"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
    });
    if (!res.ok) {
      const msg = await res.text();
      if (errEl) { errEl.textContent = msg || "Failed to save sandbox"; errEl.classList.remove("hidden"); }
      return;
    }
    const saved = await res.json();
    closeSandboxModal();
    selectedSandboxId = saved?.sandbox?.id || null;
    await refreshSandboxesRegistry(false);
    if (selectedSandboxId) openSandboxDetail(selectedSandboxId);
  } catch (err) {
    if (errEl) { errEl.textContent = String(err); errEl.classList.remove("hidden"); }
  }
});

document.getElementById("btnSandboxDelete")?.addEventListener("click", async () => {
  const sb = getSelectedSandbox();
  if (!sb) return;
  try {
    await fetch(resolveHubAssetUrl(`/api/sandboxes/${encodeURIComponent(sb.id)}`), { method: "DELETE" });
    closeSandboxModal();
    selectedSandboxId = null;
    await refreshSandboxesRegistry(true);
  } catch {}
});

document.getElementById("btnSandboxReload")?.addEventListener("click", () => {
  const sb = getSelectedSandbox();
  if (sb) launchSandboxApp(sb, activeSandboxApp, true);
});
document.querySelectorAll("[data-hub-tab]").forEach((btn) => {
  btn.addEventListener("click", () => setHubTab(btn.dataset.hubTab));
});

const WORLD_DETAIL_TITLES = {
  bluesky: "Bluesky",
  news: "Discoveries",
  building: "Creations",
  music: "Apple Music",
};

function openWorldDetail(section) {
  if (!section || !WORLD_DETAIL_TITLES[section]) {
    activeWorldSubtab = null;
    document.getElementById("worldDashboardView")?.classList.remove("hidden");
    document.getElementById("worldDetailView")?.classList.add("hidden");
    document.getElementById("btnWorldBack")?.classList.add("hidden");
    const hdr = document.getElementById("worldHeaderTitle");
    if (hdr) hdr.textContent = "World";
    if (typeof updateCustomizeToolbarVisibility === "function") updateCustomizeToolbarVisibility();
    return;
  }
  if (typeof setHubEditMode === "function") setHubEditMode(false);
  activeWorldSubtab = section;
  document.getElementById("worldDashboardView")?.classList.add("hidden");
  document.getElementById("worldDetailView")?.classList.remove("hidden");
  document.getElementById("btnWorldBack")?.classList.remove("hidden");
  const hdr = document.getElementById("worldHeaderTitle");
  if (hdr) hdr.textContent = WORLD_DETAIL_TITLES[section];
  document.querySelectorAll("[data-world-panel]").forEach((el) => {
    el.classList.toggle("hidden", el.dataset.worldPanel !== section);
  });
  if (typeof updateCustomizeToolbarVisibility === "function") updateCustomizeToolbarVisibility();
  import("./js/feeds.js").then((m) => m.ensureWorldCategoryLoaded(section));
}

document.getElementById("btnWorldBack")?.addEventListener("click", () => openWorldDetail(null));
document.querySelectorAll("[data-open-world]").forEach((card) => {
  card.addEventListener("click", () => {
    if (typeof hubEditMode !== "undefined" && hubEditMode) return;
    openWorldDetail(card.dataset.openWorld);
  });
});
document.querySelectorAll("[data-jump-world]").forEach((btn) => {
  btn.addEventListener("click", () => {
    const target = btn.dataset.jumpWorld || "bluesky";
    openWorldDetail(target);
    setHubTab("world");
  });
});

function syncSidebarToggleStyle() {
  if (!sidebarToggleBtn) return;
  const open = !leftSidebar.classList.contains("hidden");
  sidebarToggleBtn.className = open
    ? "w-8 h-8 rounded-lg bg-[#171722] hover:bg-[#222232] border border-[#3b76ff]/35 text-[#93c5fd] flex items-center justify-center transition-colors cursor-pointer"
    : "w-8 h-8 rounded-lg bg-[#14141a] hover:bg-[#1c1c25] border border-white/[0.07] text-[#8a8a94] hover:text-[#f4f4f6] flex items-center justify-center transition-colors cursor-pointer";
}

// Responsive behavior: on mobile (<768px) toggle between Hub and Chat; on desktop toggle Chat rail
const isNarrowViewport = () => window.innerWidth < 768;
if (isNarrowViewport() && !document.getElementById("inboxShell")) {
  hubWorkspace?.classList.add("hidden");
}
const toggleSidebar = () => {
  if (document.getElementById("inboxShell")) {
    document.dispatchEvent(new Event("subcore:toggle-contact-card"));
    return;
  }
  if (isNarrowViewport()) {
    const showingChat = !leftSidebar.classList.contains("hidden");
    leftSidebar.classList.toggle("hidden", showingChat);
    hubWorkspace?.classList.toggle("hidden", !showingChat);
  } else {
    leftSidebar.classList.toggle("hidden");
  }
  syncSidebarToggleStyle();
};
sidebarToggleBtn?.addEventListener("click", toggleSidebar);
syncSidebarToggleStyle();

function openSettingsModal(initialTab = "appearance") {
  settingsModal.classList.remove("hidden");
  setSettingsTab(initialTab);
  loadCheckins();
}
railSettingsBtn?.addEventListener("click", () => openSettingsModal("appearance"));
window.addEventListener("keydown", (e) => {
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "b") {
    e.preventDefault();
    toggleSidebar();
  }
});

const chatScroll = document.getElementById("chatScroll");
const chatList = document.getElementById("chatList");
const chatLoadMoreBanner = document.getElementById("chatLoadMoreBanner");
const btnChatLoadOlder = document.getElementById("btnChatLoadOlder");
const textForm = document.getElementById("textForm");
const textInput = document.getElementById("textInput");
const sendBtn = document.getElementById("sendBtn");
const noteBtn = document.getElementById("noteBtn");
const ttsChip = document.getElementById("ttsChip");
const plasticityToggle = document.getElementById("plasticityToggle");
const plasticitySub = document.getElementById("plasticitySub");

let islandResetTimer = null;
let lastRenderedMsgId = 0;
let oldestRenderedMsgId = null;
let chatHasMoreOlder = true;
let loadingOlderChat = false;
const renderedMsgIds = new Set();
let activeWorkingEl = null;
let remoteWorkingEl = null;
let isAnimatingBurst = false;

if (window.__TAURI__?.event?.listen) {
  window.__TAURI__.event.listen("agent-progress", (event) => {
    const payload = event?.payload;
    if (!payload || !activeWorkingEl) return;
    const labelEl = activeWorkingEl.querySelector(".work-label");
    const stepsEl = activeWorkingEl.querySelector(".work-steps");
    if (labelEl && payload.label && payload.kind !== "done") {
      labelEl.textContent = payload.label;
      showIsland("busy", payload.label);
    }
    if (payload.kind === "tool" && stepsEl && payload.label) {
      stepsEl.classList.remove("hidden");
      const item = document.createElement("div");
      item.className = "font-mono text-[11px] text-[#7a7a85]";
      item.textContent = `→ ${payload.label}`;
      stepsEl.appendChild(item);
      chatScroll.scrollTop = chatScroll.scrollHeight;
    }
  });
}

function showIsland(state, text) {
  const btn = document.getElementById("btnCorosSync");
  if (!btn) return;
  clearTimeout(islandResetTimer);
  if (state === "busy") {
    btn.textContent = text || "Syncing…";
  } else if (state === "done") {
    btn.textContent = text || "Synced";
    islandResetTimer = setTimeout(() => { btn.textContent = "Sync COROS"; }, 1800);
  } else {
    btn.textContent = "Sync COROS";
  }
}

function formatRelativeTime(iso) {
  if (!iso) return "";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  const diffSec = Math.floor((Date.now() - d.getTime()) / 1000);
  if (diffSec < 45) return "Just now";
  const diffMin = Math.floor(diffSec / 60);
  if (diffMin < 60) return `${diffMin}m ago`;
  const diffHr = Math.floor(diffMin / 60);
  if (diffHr < 24) return `${diffHr}h ago`;
  const diffDay = Math.floor(diffHr / 24);
  if (diffDay < 7) return `${diffDay}d ago`;
  const now = new Date();
  if (d.getFullYear() === now.getFullYear()) {
    return d.toLocaleDateString([], { month: "short", day: "numeric" });
  }
  return d.toLocaleDateString([], { month: "short", day: "numeric", year: "numeric" });
}

let pendingImagePayload = null;
const chatImageInput = document.getElementById("chatImageInput");
const pendingImagePreview = document.getElementById("pendingImagePreview");
const pendingImageThumb = document.getElementById("pendingImageThumb");
const pendingImageName = document.getElementById("pendingImageName");
const btnClearPendingImage = document.getElementById("btnClearPendingImage");

function clearPendingImage() {
  pendingImagePayload = null;
  if (chatImageInput) chatImageInput.value = "";
  if (pendingImagePreview) pendingImagePreview.classList.add("hidden");
  fitPrompt();
}
btnClearPendingImage?.addEventListener("click", clearPendingImage);

// Shared auto-resizing prompt composer controller reused by both 1-on-1 DM chat and Backchannel
function wirePromptComposer({ form, input, sendBtn: btn, canSend, onKeyDown } = {}) {
  const sync = () => {
    if (btn && input) {
      const allowed = canSend ? canSend() : Boolean(input.value.trim());
      btn.disabled = !allowed && !form?.classList.contains("is-busy");
    }
    if (input && !CSS.supports("field-sizing", "content")) {
      input.style.height = "auto";
      input.style.height = input.scrollHeight + "px";
    }
  };
  input?.addEventListener("input", sync);
  input?.addEventListener("keydown", (e) => {
    if (onKeyDown && onKeyDown(e) === true) return;
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      form?.requestSubmit();
    }
  });
  sync();
  return sync;
}

const fitPrompt = wirePromptComposer({
  form: textForm,
  input: textInput,
  sendBtn,
  canSend: () => Boolean(textInput.value.trim() || pendingImagePayload),
});

ttsChip.addEventListener("click", () => {
  const pressed = ttsChip.getAttribute("aria-pressed") === "true";
  if (!pressed) {
    startContinuousVoiceSession();
  } else {
    endContinuousVoiceSession();
  }
});

// + Button: real image sharing picker!
noteBtn.addEventListener("click", () => {
  chatImageInput?.click();
});

chatImageInput?.addEventListener("change", () => {
  const file = chatImageInput.files?.[0];
  if (!file) return;
  const reader = new FileReader();
  reader.onload = () => {
    const dataUrl = String(reader.result || "");
    pendingImagePayload = {
      image_base64: dataUrl,
      mime_type: file.type || "image/jpeg",
      name: file.name || "Photo",
    };
    if (pendingImageThumb) pendingImageThumb.src = dataUrl;
    if (pendingImageName) pendingImageName.textContent = file.name || "Image attached";
    if (pendingImagePreview) pendingImagePreview.classList.remove("hidden");
    fitPrompt();
    textInput.focus();
  };
  reader.readAsDataURL(file);
});

const fileDrawer = document.getElementById("fileDrawer");
const drawerFileName = document.getElementById("drawerFileName");
const drawerFilePath = document.getElementById("drawerFilePath");
const drawerBody = document.getElementById("drawerBody");
const drawerOpenBtn = document.getElementById("drawerOpenBtn");
const drawerCloseBtn = document.getElementById("drawerCloseBtn");
let activeDrawerPath = null;
let activeDrawerUrl = null;

function resolveHubAssetUrl(path, ownerAgentId = null) {
  if (!path) return "";
  if (/^(https?:\/\/|data:|blob:)/i.test(path)) return path;
  let clean = path.startsWith("/") ? path : "/" + path;
  // Attach ?agent=... for non-header requests (SSE streams, sandbox iframes, gallery images).
  // When an explicit ownerAgentId is provided (e.g. sidebar rail or Backchannel room), ALWAYS
  // target that owning agent so switching active agents never breaks another agent's avatar.
  const targetAgent = ownerAgentId || activeAgentId;
  if (
    targetAgent &&
    (ownerAgentId || targetAgent !== "primary") &&
    !clean.includes("agent=") &&
    (clean.startsWith("/api/brain/stream") || clean.startsWith("/sandbox/") || clean.startsWith("/gallery/"))
  ) {
    const [base, hash] = clean.split("#");
    const sep = base.includes("?") ? "&" : "?";
    clean = `${base}${sep}agent=${encodeURIComponent(targetAgent)}${hash ? "#" + hash : ""}`;
  }
  // In native Tauri desktop webview, served assets live on the local companion HTTP server
  if (window.__TAURI__?.core?.invoke) {
    return `http://127.0.0.1:8080${clean}`;
  }
  return clean;
}

function escapeHtml(str) {
  return String(str ?? "")
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");
}

// Shared avatar badge renderer reused by 1-on-1 chat, Backchannel, agent rail, peer DMs, and feeds
function renderAgentAvatarHtml(agent, sizeClass = "w-7 h-7", textClass = "text-[11px]", extraClass = "border border-white/[0.15]") {
  const name = (agent?.name || "S").trim();
  const initial = name.charAt(0).toUpperCase() || "S";
  const accent = agent?.accent || "#38bdf8";
  const path = agent?.avatar_url || agent?.avatarUrl || "";
  const url = path ? resolveHubAssetUrl(path, agent?.id || null) : "";
  if (url) {
    return `<span class="${sizeClass} rounded-full overflow-hidden ${extraClass} bg-[#14141a] inline-flex items-center justify-center shrink-0"><img src="${escapeHtml(url)}" alt="${escapeHtml(name)}" class="w-full h-full object-cover" onerror="this.style.display='none';this.nextElementSibling?.classList.remove('hidden');" /><span class="hidden ${textClass} font-semibold text-white">${escapeHtml(initial)}</span></span>`;
  }
  return `<span class="${sizeClass} rounded-full ${extraClass} inline-flex items-center justify-center ${textClass} font-semibold text-white shrink-0" style="background:${escapeHtml(accent)}33">${escapeHtml(initial)}</span>`;
}

function isSandboxPreviewHref(href) {
  return Boolean(href && /^\/sandbox\/[A-Za-z0-9._\-\/]+\.(html|svg)$/i.test(href.split("#")[0]));
}

function isLocalFileHref(href) {
  if (!href) return false;
  if (href.startsWith("/sandbox/") || href.startsWith("/gallery/") || href.startsWith("/api/")) return false;
  if (href.startsWith("subcore-file://") || href.startsWith("file://")) return true;
  if (/^(https?|mailto|music|vscode|cursor|obsidian|tel):/i.test(href)) return false;
  if (href.startsWith("/Users/") || href.startsWith("~/") || href.startsWith("./") || href.startsWith("/Applications/") || href.startsWith("/tmp/")) return true;
  const base = href.split("#")[0].split("?")[0].replace(/:\d+(?::\d+)?$/, "");
  return /\.(md|markdown|txt|json|jsonl|rs|toml|html|css|js|jsx|ts|tsx|py|rb|go|java|swift|c|cc|cpp|h|hpp|sh|zsh|yml|yaml|sql|csv|log|pdf|png|jpe?g|webp|svg|xml)$/i.test(
    base
  );
}

function cleanLocalFileHref(href) {
  return String(href || "")
    .replace(/^subcore-file:\/\//i, "")
    .replace(/^file:\/\//i, "")
    .trim();
}

function openLocalFileInOs(path) {
  if (!path) return;
  if (window.__TAURI__?.core?.invoke) {
    window.__TAURI__.core.invoke("open_workspace_file", { path }).catch(() => {
      fetch(resolveHubAssetUrl("/api/open"), {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ path }),
      }).catch(() => {});
    });
  } else {
    fetch(resolveHubAssetUrl("/api/open"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ path }),
    }).catch(() => {});
  }
}

function autoLinkWorkspacePaths(mdText) {
  // Strip any legacy truncated <sandbox_...> dump so broken HTML never renders in chat
  const stripped = String(mdText || "").replace(
    /<sandbox_(?:create|write|run|exec)[\s\S]*$/i,
    "\n\n_(Sandbox snippet was truncated before closing)_"
  );
  // Turn bare /sandbox/project/index.html paths into clickable live-preview links
  const withSandbox = stripped.replace(
    /(^|[\s(])(\/sandbox\/[A-Za-z0-9._\-\/]+\.(?:html|svg))/g,
    (match, prefix, sbPath) => `${prefix}[${sbPath.replace(/^\/sandbox\//, "")}](${sbPath})`
  );
  // Turn bare file:///... URLs into clickable links
  const withFileUrls = withSandbox.replace(
    /(^|[\s(→])(file:\/\/\/[^\s<>)\]]+)/g,
    (match, prefix, fileUrl) => {
      const label = decodeURIComponent(fileUrl.replace(/^file:\/\//, "").split("/").pop() || fileUrl);
      return `${prefix}[${label}](${fileUrl})`;
    }
  );
  // Turn bare /Users/... or ~/... filesystem paths into clickable links
  const withAbsPaths = withFileUrls.replace(
    /(^|[\s(→])((?:\/Users\/|~\/)[A-Za-z0-9._\-\/]+(?::\d+(?::\d+)?)?)/g,
    (match, prefix, absPath) => `${prefix}[${absPath}](subcore-file://${absPath})`
  );
  // Turn bare paths like ./data/dreams.md or data/dreams.md into clickable markdown links
  return withAbsPaths.replace(
    /(^|[\s(→])((?:\.\/)?(?:data|web|src-tauri)\/[A-Za-z0-9._\-\/]+\.(?:md|markdown|txt|json|jsonl|rs|toml|html|css|js|ts|py|sh|yml|yaml|log))/g,
    (match, prefix, filePath) => `${prefix}[${filePath}](subcore-file://${filePath})`
  );
}

function renderMarkdownHtml(rawText) {
  const linked = autoLinkWorkspacePaths(rawText);
  if (window.marked) {
    const parsed = window.marked.parse(linked, { breaks: true, gfm: true });
    const clean = window.DOMPurify
      ? window.DOMPurify.sanitize(parsed, {
          ALLOWED_URI_REGEXP: /^(?:(?:https?|mailto|music|vscode|cursor|obsidian|file|subcore-file):|[.~]?\/)/i,
        })
      : parsed;
    return clean;
  }
  const div = document.createElement("div");
  div.textContent = rawText;
  return div.innerHTML;
}

function openUrlExternally(url) {
  if (!url) return;
  if (window.__TAURI__?.core?.invoke) {
    window.__TAURI__.core.invoke("open_external_url", { url }).catch(() => {
      window.open(url, "_blank", "noopener,noreferrer");
    });
  } else {
    window.open(url, "_blank", "noopener,noreferrer");
  }
}

// Global link interceptor: handles external URLs, file:// & local paths, and sandbox links everywhere in Tauri WKWebView
document.addEventListener("click", (e) => {
  const anchor = e.target?.closest?.("a[href]");
  if (!anchor) return;
  const href = anchor.getAttribute("href") || "";
  if (!href || href === "#" || href.startsWith("javascript:")) return;
  if (isSandboxPreviewHref(href)) {
    e.preventDefault();
    e.stopPropagation();
    openSandboxDrawer(href);
    return;
  }
  if (isLocalFileHref(href)) {
    e.preventDefault();
    e.stopPropagation();
    openFileDrawer(cleanLocalFileHref(href));
    return;
  }
  const isExternal = /^(https?|music|mailto|vscode|cursor|obsidian):/i.test(href);
  if (isExternal && window.__TAURI__?.core?.invoke) {
    e.preventDefault();
    e.stopPropagation();
    openUrlExternally(href);
  }
}, true);

function wireFileLinks(container) {
  container.querySelectorAll("a[href]").forEach((a) => {
    const href = a.getAttribute("href") || "";
    if (isSandboxPreviewHref(href) || isLocalFileHref(href)) {
      a.classList.add("file-chip");
    } else {
      if (href.startsWith("/sandbox/") || href.startsWith("/gallery/")) {
        a.setAttribute("href", resolveHubAssetUrl(href));
      }
      a.setAttribute("target", "_blank");
      a.setAttribute("rel", "noopener noreferrer");
    }
  });
}

function openSandboxDrawer(sandboxHref) {
  const fullUrl = resolveHubAssetUrl(sandboxHref);
  activeDrawerPath = `./data${sandboxHref}`;
  activeDrawerUrl = fullUrl;
  const shell = document.getElementById("readerModalShell");
  if (shell) shell.className = "w-full max-w-4xl h-[84vh] rounded-2xl bg-[#111116] border border-white/[0.10] shadow-2xl flex flex-col overflow-hidden";
  drawerFileName.textContent = sandboxHref.split("/").pop() || "Sandbox";
  drawerFilePath.textContent = sandboxHref;
  drawerBody.classList.remove("p-6");
  drawerBody.classList.add("p-0");
  drawerBody.innerHTML = `<iframe src="${escapeHtml(fullUrl)}" title="Subcore Sandbox" class="w-full h-full border-0 bg-[#0a0a0d]" sandbox="allow-scripts allow-same-origin"></iframe>`;
  fileDrawer.classList.remove("hidden");
}

async function openFileDrawer(filePath) {
  activeDrawerPath = filePath;
  activeDrawerUrl = null;
  const shell = document.getElementById("readerModalShell");
  if (shell) shell.className = "w-full max-w-2xl max-h-[86vh] rounded-2xl bg-[#111116] border border-white/[0.10] shadow-2xl flex flex-col overflow-hidden";
  drawerFileName.textContent = filePath.split("/").pop() || filePath;
  drawerFilePath.textContent = filePath;
  drawerBody.classList.remove("p-0");
  drawerBody.classList.add("p-6");
  drawerBody.innerHTML = `<div class="text-[12.5px] text-[#7a7a85]">Loading…</div>`;
  fileDrawer.classList.remove("hidden");

  try {
    const file = await invoke("read_workspace_file", { path: filePath });
    activeDrawerPath = file.path;
    drawerFileName.textContent = file.name;
    drawerFilePath.textContent = file.path;
    if (file.is_markdown) {
      drawerBody.innerHTML = `<div class="md-prose">${renderMarkdownHtml(file.content)}</div>`;
      wireFileLinks(drawerBody);
    } else {
      const pre = document.createElement("pre");
      pre.className = "text-[12px] font-mono text-[#d4d4d8] whitespace-pre-wrap leading-relaxed";
      pre.textContent = file.content;
      drawerBody.innerHTML = "";
      drawerBody.appendChild(pre);
    }
  } catch (err) {
    drawerBody.innerHTML = `<div class="text-[13px] text-rose-400">${err}</div>`;
  }
}

function closeReaderModal() {
  fileDrawer.classList.add("hidden");
  if (activeDrawerUrl) {
    drawerBody.innerHTML = "";
    activeDrawerUrl = null;
  }
}
drawerCloseBtn.addEventListener("click", closeReaderModal);
fileDrawer.addEventListener("click", (e) => {
  if (e.target === fileDrawer) closeReaderModal();
});
window.addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    if (!fileDrawer.classList.contains("hidden")) closeReaderModal();
    if (!settingsModal.classList.contains("hidden")) settingsModal.classList.add("hidden");
    if (smartHomeModal && !smartHomeModal.classList.contains("hidden")) smartHomeModal.classList.add("hidden");
  }
});

drawerOpenBtn.addEventListener("click", () => {
  if (activeDrawerUrl) {
    openUrlExternally(activeDrawerUrl);
  } else if (activeDrawerPath) {
    openLocalFileInOs(activeDrawerPath);
  }
});
