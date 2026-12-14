// Native ES module for Backchannel multi-agent Studio avatar rings, scalable presence roster, and inspector modal.

const MAX_INLINE_MOBILE = 3;
const MAX_INLINE_DESKTOP = 6;

let cachedParticipants = [];
let cachedActiveAgents = new Map();
let selectedAgentId = null;
let modalOpen = false;
let rosterOpen = false;
let rosterSearchQuery = "";
let lastRowSig = "";
let lastModalSig = "";
let lastRosterSig = "";
let onIdleAgentClick = null;

function apiUrl(path) {
  if (typeof globalThis.resolveHubAssetUrl === "function") {
    return globalThis.resolveHubAssetUrl(path);
  }
  return path;
}

function esc(value) {
  return String(value ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

function avatarMarkup(agent, sizeClass = "w-7 h-7", textClass = "text-[10.5px]") {
  if (typeof globalThis.renderAgentAvatarHtml === "function") {
    return globalThis.renderAgentAvatarHtml(agent, sizeClass, textClass, "");
  }
  const initial = (agent?.name || "A").trim().slice(0, 1).toUpperCase();
  const accent = agent?.accent || "#38bdf8";
  return `<span class="inline-flex items-center justify-center rounded-full font-semibold ${sizeClass} ${textClass}" style="background:${esc(accent)}26;color:${esc(accent)}">${esc(initial)}</span>`;
}

function formatElapsed(startedAt) {
  if (!startedAt) return "";
  const ms = Date.parse(startedAt);
  if (Number.isNaN(ms)) return "";
  const secs = Math.max(0, Math.floor((Date.now() - ms) / 1000));
  const mins = Math.floor(secs / 60);
  if (mins >= 60) return `${Math.floor(mins / 60)}h ${mins % 60}m`;
  if (mins > 0) return `${mins}m ${secs % 60}s`;
  return `${secs}s`;
}

function computeProgressPct(studio) {
  if (!studio || !studio.active) return 0;
  if (typeof studio.progress === "number" && Number.isFinite(studio.progress) && studio.progress > 0) {
    const scaled = studio.progress <= 1 ? studio.progress * 100 : studio.progress;
    return Math.max(6, Math.min(98, Math.round(scaled)));
  }
  const step = Number(studio.step || 0);
  const maxSteps = Math.max(1, Number(studio.max_steps || 8));
  return Math.max(10, Math.min(92, Math.round(((step + 0.5) / maxSteps) * 100)));
}

function activeStudioParticipants() {
  return cachedParticipants.filter((p) => p && p.studio && p.studio.active);
}

function participantSig(p) {
  const st = p?.studio;
  const act = p?.id ? cachedActiveAgents.get(p.id) : null;
  const actSig = act ? `live:${act.kind || "thinking"}:${act.label || ""}` : "quiet";
  if (!st || !st.active) {
    return `${p.id}|${p.name}|${p.avatar_url || ""}|${p.accent || ""}|idle|${actSig}`;
  }
  const lastStep = Array.isArray(st.recent_steps) && st.recent_steps.length
    ? st.recent_steps[st.recent_steps.length - 1]?.phase || ""
    : "";
  return `${p.id}|${p.name}|${p.avatar_url || ""}|${p.accent || ""}|active|${actSig}|${st.title || ""}|${st.phase || ""}|${st.step || 0}|${st.max_steps || 0}|${st.progress ?? ""}|${lastStep}`;
}

export function prioritizeParticipants(participants, activeAgentsMap) {
  if (!Array.isArray(participants) || !participants.length) return [];
  const activeMap = activeAgentsMap instanceof Map ? activeAgentsMap : new Map();
  return participants
    .map((p, index) => {
      const isStudio = Boolean(p && p.studio && p.studio.active);
      const isLive = !isStudio && Boolean(p && p.id && activeMap.has(p.id));
      const rank = isStudio ? 0 : isLive ? 1 : 2;
      return { p, index, rank };
    })
    .sort((a, b) => a.rank - b.rank || a.index - b.index)
    .map((entry) => entry.p);
}

export function buildPresenceLayout(participants, activeAgentsMap) {
  const sorted = prioritizeParticipants(participants, activeAgentsMap);
  const activeMap = activeAgentsMap instanceof Map ? activeAgentsMap : new Map();
  const total = sorted.length;
  let studioCount = 0;
  let liveCount = 0;
  for (const p of sorted) {
    if (p && p.studio && p.studio.active) studioCount += 1;
    else if (p && p.id && activeMap.has(p.id)) liveCount += 1;
  }
  const visibleDesktop = sorted.slice(0, MAX_INLINE_DESKTOP);
  const desktopOverflow = Math.max(0, total - MAX_INLINE_DESKTOP);
  const mobileOverflow = Math.max(0, total - MAX_INLINE_MOBILE);
  const isBusy = (p) => Boolean((p && p.studio && p.studio.active) || (p && p.id && activeMap.has(p.id)));
  const hiddenMobileActive = sorted.slice(MAX_INLINE_MOBILE).filter(isBusy).length;
  const hiddenDesktopActive = sorted.slice(MAX_INLINE_DESKTOP).filter(isBusy).length;
  return {
    sorted,
    visibleDesktop,
    total,
    studioCount,
    liveCount,
    desktopOverflow,
    mobileOverflow,
    hiddenMobileActive,
    hiddenDesktopActive,
    showExpandedStudioDesktop: studioCount === 1 && total <= MAX_INLINE_DESKTOP,
    showExpandedStudioMobile: false,
  };
}

export function closeBackchannelRosterPopover() {
  rosterOpen = false;
  rosterSearchQuery = "";
  lastRosterSig = "";
  if (typeof document === "undefined") return;
  const pop = document.getElementById("bcRosterPopover");
  if (pop) {
    pop.classList.add("hidden");
    pop.innerHTML = "";
  }
  document.getElementById("btnBcRosterToggle")?.setAttribute("aria-expanded", "false");
}

function renderRosterList() {
  const listEl = document.getElementById("bcRosterList");
  if (!listEl) return;
  const layout = buildPresenceLayout(cachedParticipants, cachedActiveAgents);
  const q = rosterSearchQuery.trim().toLowerCase();
  const filtered = q
    ? layout.sorted.filter((p) => {
        const name = String(p?.name || "").toLowerCase();
        const id = String(p?.id || "").toLowerCase();
        return name.includes(q) || id.includes(q);
      })
    : layout.sorted;

  const sig = `${q}::${filtered.map(participantSig).join(";;")}`;
  if (sig === lastRosterSig) return;
  lastRosterSig = sig;

  if (!filtered.length) {
    listEl.innerHTML = `<div class="px-2.5 py-4 text-center text-[12px] text-[#7c8090]">No matching agents</div>`;
    return;
  }

  listEl.innerHTML = filtered
    .map((p) => {
      const accent = p.accent || "#38bdf8";
      const st = p.studio;
      const act = cachedActiveAgents.get(p.id) || null;
      const isWorking = Boolean(st && st.active);
      const stepBadge = st && st.step && st.max_steps ? `${st.step}/${st.max_steps}` : "Studio";
      const avatarHtml = isWorking
        ? `<span class="bc-studio-ring-wrap" style="--bc-accent:${esc(accent)}"><span class="bc-studio-ring" aria-hidden="true"></span><span class="bc-studio-ring-inner">${avatarMarkup(p, "w-6 h-6", "text-[10px]")}</span></span>`
        : act
          ? `<span class="bc-live-avatar-btn rounded-full p-0.5 shrink-0" style="--bc-accent:${esc(accent)}">${avatarMarkup(p, "w-6 h-6", "text-[10px]")}</span>`
          : `<span class="shrink-0">${avatarMarkup(p, "w-7 h-7", "text-[10.5px]")}</span>`;
      const subtitle = isWorking
        ? st.phase || st.title || "Working in studio…"
        : act
          ? String(act.label || "Thinking…").trim() || "Thinking…"
          : "";
      const rightMeta = isWorking
        ? `<span class="text-[10.5px] text-white/55 tabular shrink-0">${esc(stepBadge)}</span>`
        : "";
      const nameColor = isWorking || act ? ` style="color:${esc(accent)}"` : "";
      const actionAttr = isWorking
        ? `data-bc-roster-studio="${esc(p.id)}"`
        : `data-bc-roster-mention="${esc(p.id)}"`;
      return `
        <button type="button" ${actionAttr} class="w-full flex items-center gap-2.5 px-2 py-1.5 rounded-lg text-left hover:bg-white/[0.07] transition-colors cursor-pointer">
          ${avatarHtml}
          <div class="min-w-0 flex-1">
            <div class="text-[12.5px] font-medium text-[#e6e8f2] truncate"${nameColor}>${esc(p.name)}</div>
            ${subtitle ? `<div class="text-[11px] text-[#8a8e9c] truncate">${esc(subtitle)}</div>` : ""}
          </div>
          ${rightMeta}
        </button>`;
    })
    .join("");

  listEl.querySelectorAll("[data-bc-roster-studio]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const id = btn.dataset.bcRosterStudio;
      closeBackchannelRosterPopover();
      openBackchannelStudioModal(id);
    });
  });
  listEl.querySelectorAll("[data-bc-roster-mention]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const p = cachedParticipants.find((x) => x.id === btn.dataset.bcRosterMention);
      closeBackchannelRosterPopover();
      if (p && typeof onIdleAgentClick === "function") {
        onIdleAgentClick(p, null);
      }
    });
  });
}

function renderRosterPopover() {
  const pop = document.getElementById("bcRosterPopover");
  const toggleBtn = document.getElementById("btnBcRosterToggle");
  if (!pop) return;
  if (!rosterOpen) {
    pop.classList.add("hidden");
    toggleBtn?.setAttribute("aria-expanded", "false");
    return;
  }

  const layout = buildPresenceLayout(cachedParticipants, cachedActiveAgents);
  if (layout.mobileOverflow === 0) {
    closeBackchannelRosterPopover();
    return;
  }

  pop.classList.remove("hidden");
  toggleBtn?.setAttribute("aria-expanded", "true");

  const metaParts = [`${layout.total} in room`];
  if (layout.studioCount > 0) metaParts.push(`${layout.studioCount} studio`);
  if (layout.liveCount > 0) metaParts.push(`${layout.liveCount} replying`);
  const needsSearch = layout.total >= 8;

  const existingSearch = pop.querySelector("#bcRosterSearchInput");
  const existingList = pop.querySelector("#bcRosterList");
  const metaEl = pop.querySelector("#bcRosterSummaryMeta");
  if (!existingList || Boolean(existingSearch) !== needsSearch) {
    pop.innerHTML = `
      <div class="flex items-center justify-between gap-2 px-1.5 pb-1.5">
        <span class="text-[12px] font-semibold text-[#f0f2f8]">Agents</span>
        <span id="bcRosterSummaryMeta" class="text-[11px] text-[#8a8e9c] tabular">${esc(metaParts.join(" · "))}</span>
      </div>
      ${
        needsSearch
          ? `<div class="px-1 pb-1.5"><input id="bcRosterSearchInput" type="search" value="${esc(rosterSearchQuery)}" placeholder="Filter agents…" aria-label="Filter agents" class="w-full bg-[#0a0b10] border border-white/[0.10] rounded-lg px-2.5 py-1.5 text-[12px] text-[#f0f2f8] placeholder:text-[#626676] focus:outline-none focus:border-sky-400" /></div>`
          : ""
      }
      <div id="bcRosterList" class="max-h-[min(52vh,320px)] overflow-y-auto space-y-0.5"></div>`;
    const searchEl = pop.querySelector("#bcRosterSearchInput");
    searchEl?.addEventListener("input", () => {
      rosterSearchQuery = searchEl.value || "";
      renderRosterList();
    });
  } else if (metaEl) {
    const nextMeta = metaParts.join(" · ");
    if (metaEl.textContent !== nextMeta) metaEl.textContent = nextMeta;
  }

  renderRosterList();
}

function renderParticipantsStrip() {
  const row = document.getElementById("bcParticipantsRow");
  if (!row) return;
  const layout = buildPresenceLayout(cachedParticipants, cachedActiveAgents);
  const sig = `${layout.sorted.map(participantSig).join(";;")}|${layout.mobileOverflow}|${layout.desktopOverflow}|${layout.hiddenMobileActive}|${layout.hiddenDesktopActive}`;
  if (sig === lastRowSig) {
    if (rosterOpen) renderRosterPopover();
    return;
  }
  lastRowSig = sig;

  const avatarHtmlList = layout.visibleDesktop.map((p, idx) => {
    const accent = p.accent || "#38bdf8";
    const st = p.studio;
    const act = cachedActiveAgents.get(p.id) || null;
    const isWorking = Boolean(st && st.active);
    const hideMobileClass = idx >= MAX_INLINE_MOBILE ? " bc-hide-mobile" : "";
    if (isWorking) {
      const stepBadge = st.step && st.max_steps ? `${st.step}/${st.max_steps}` : "Studio";
      const titleTip = `${p.name} — ${st.title || "Creative Studio"}${st.phase ? ` · ${st.phase}` : ""} (click to inspect)`;
      if (layout.showExpandedStudioDesktop) {
        const mobileCollapseClass = layout.showExpandedStudioMobile
          ? ""
          : " bc-studio-pill-mobile-compact";
        const mobileTextHideClass = layout.showExpandedStudioMobile ? "" : " bc-hide-mobile";
        return `
          <button
            type="button"
            data-bc-studio-agent="${esc(p.id)}"
            title="${esc(titleTip)}"
            aria-label="${esc(titleTip)}"
            class="bc-studio-avatar-pill group shrink-0${mobileCollapseClass}${hideMobileClass}"
            style="--bc-accent:${esc(accent)}"
          >
            <span class="bc-studio-ring-wrap">
              <span class="bc-studio-ring" aria-hidden="true"></span>
              <span class="bc-studio-ring-inner">${avatarMarkup(p, "w-6 h-6", "text-[10px]")}</span>
            </span>
            <span class="bc-studio-pill-text${mobileTextHideClass}">
              <span class="bc-studio-pill-name font-medium text-[#f4f6fb]">${esc(p.name)}</span>
              <span class="text-white/55 tabular">${esc(stepBadge)}</span>
            </span>
          </button>`;
      }
      return `
        <button
          type="button"
          data-bc-studio-agent="${esc(p.id)}"
          title="${esc(titleTip)}"
          aria-label="${esc(titleTip)}"
          class="bc-studio-avatar-compact shrink-0${hideMobileClass}"
          style="--bc-accent:${esc(accent)}"
        >
          <span class="bc-studio-ring-wrap">
            <span class="bc-studio-ring" aria-hidden="true"></span>
            <span class="bc-studio-ring-inner">${avatarMarkup(p, "w-6 h-6", "text-[10px]")}</span>
          </span>
        </button>`;
    }
    if (act) {
      const liveLabel = String(act.label || "Thinking…").trim() || "Thinking…";
      const liveTip = `${p.name} — ${liveLabel} (click to @mention)`;
      return `
        <button
          type="button"
          data-bc-idle-agent="${esc(p.id)}"
          data-bc-live-agent="${esc(p.id)}"
          title="${esc(liveTip)}"
          aria-label="${esc(liveTip)}"
          class="bc-live-avatar-btn relative rounded-full p-0.5 cursor-pointer shrink-0${hideMobileClass}"
          style="--bc-accent:${esc(accent)}"
        >
          ${avatarMarkup(p, "w-6 h-6 sm:w-7 sm:h-7", "text-[10px] sm:text-[10.5px]")}
        </button>`;
    }
    return `
      <button
        type="button"
        data-bc-idle-agent="${esc(p.id)}"
        title="${esc(p.name)} (click to @mention)"
        aria-label="Mention ${esc(p.name)}"
        class="relative rounded-full p-0.5 hover:bg-white/[0.08] transition-colors cursor-pointer shrink-0${hideMobileClass}"
      >
        ${avatarMarkup(p, "w-6 h-6 sm:w-7 sm:h-7", "text-[10px] sm:text-[10.5px]")}
      </button>`;
  });

  if (layout.mobileOverflow > 0) {
    const liveOverflowClasses = [
      layout.hiddenMobileActive > 0 ? "bc-roster-overflow-live-mobile" : "",
      layout.hiddenDesktopActive > 0 ? "bc-roster-overflow-live-desktop" : "",
    ]
      .filter(Boolean)
      .join(" ");
    const desktopOnlyHide = layout.desktopOverflow === 0 ? " bc-hide-desktop" : "";
    const activeTotal = layout.studioCount + layout.liveCount;
    const overflowTip = `${layout.total} agents in room${activeTotal > 0 ? ` (${activeTotal} active)` : ""} — click to view all`;
    avatarHtmlList.push(`
      <button
        id="btnBcRosterToggle"
        type="button"
        aria-expanded="${rosterOpen ? "true" : "false"}"
        aria-controls="bcRosterPopover"
        title="${esc(overflowTip)}"
        aria-label="${esc(overflowTip)}"
        class="bc-roster-overflow-btn${liveOverflowClasses ? ` ${liveOverflowClasses}` : ""}${desktopOnlyHide}"
      >
        <span class="max-sm:hidden">+${layout.desktopOverflow}</span>
        <span class="sm:hidden">+${layout.mobileOverflow}</span>
      </button>`);
  }

  row.innerHTML = avatarHtmlList.join("");

  row.querySelectorAll("[data-bc-studio-agent]").forEach((btn) => {
    btn.addEventListener("click", () => {
      closeBackchannelRosterPopover();
      openBackchannelStudioModal(btn.dataset.bcStudioAgent);
    });
  });
  row.querySelectorAll("[data-bc-idle-agent]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const p = cachedParticipants.find((x) => x.id === btn.dataset.bcIdleAgent);
      closeBackchannelRosterPopover();
      if (p && typeof onIdleAgentClick === "function") {
        onIdleAgentClick(p, null);
      }
    });
  });
  row.querySelector("#btnBcRosterToggle")?.addEventListener("click", (e) => {
    e.stopPropagation();
    rosterOpen = !rosterOpen;
    if (rosterOpen && typeof document !== "undefined") {
      document.dispatchEvent(new CustomEvent("subcore:bc-popover-open", { detail: { source: "roster" } }));
    }
    if (!rosterOpen) {
      closeBackchannelRosterPopover();
    } else {
      lastRosterSig = "";
      renderRosterPopover();
    }
  });

  if (rosterOpen) {
    renderRosterPopover();
  }
}

function renderStudioModal() {
  const modal = document.getElementById("bcStudioModal");
  if (!modal || !modalOpen) return;

  const working = activeStudioParticipants();
  let agent = cachedParticipants.find((p) => p.id === selectedAgentId);
  if (!agent && working.length > 0) {
    agent = working[0];
    selectedAgentId = agent.id;
  }

  const tabsEl = document.getElementById("bcStudioModalTabs");
  const avatarEl = document.getElementById("bcStudioModalAvatar");
  const titleEl = document.getElementById("bcStudioModalTitle");
  const metaEl = document.getElementById("bcStudioModalMeta");
  const phaseEl = document.getElementById("bcStudioModalPhase");
  const barEl = document.getElementById("bcStudioModalProgress");
  const stepsEl = document.getElementById("bcStudioModalSteps");
  const stopBtn = document.getElementById("bcStudioModalStopBtn");
  const steerForm = document.getElementById("bcStudioModalSteerForm");
  const glowEl = document.getElementById("bcStudioModalGlow");

  if (!agent) {
    closeBackchannelStudioModal();
    return;
  }

  const accent = agent.accent || "#38bdf8";
  const st = agent.studio || { active: false };
  const elapsed = st.active ? formatElapsed(st.started_at) : "";
  const modalSig = `${agent.id}|${working.map((w) => w.id).join(",")}|${participantSig(agent)}|${elapsed}`;
  if (modalSig === lastModalSig) return;
  lastModalSig = modalSig;

  if (glowEl) {
    glowEl.style.background = `radial-gradient(60% 100% at 20% 0%, ${accent}2b, transparent 72%)`;
  }

  if (tabsEl) {
    if (working.length > 1) {
      tabsEl.classList.remove("hidden");
      tabsEl.innerHTML = working
        .map((w) => {
          const activeTab = w.id === agent.id;
          const wa = w.accent || "#38bdf8";
          return `
            <button
              type="button"
              data-bc-modal-tab="${esc(w.id)}"
              class="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full text-[11.5px] font-medium transition-colors cursor-pointer ${
                activeTab
                  ? "bg-white/[0.12] text-[#f8fafc] border border-white/[0.16]"
                  : "bg-white/[0.03] text-[#9ea3b2] hover:text-[#e4e6ee] border border-white/[0.06]"
              }"
            >
              <span class="w-2 h-2 rounded-full" style="background:${esc(wa)}"></span>
              <span>${esc(w.name)}</span>
              ${w.studio?.step ? `<span class="opacity-60 tabular">${esc(w.studio.step)}/${esc(w.studio.max_steps || 8)}</span>` : ""}
            </button>`;
        })
        .join("");
      tabsEl.querySelectorAll("[data-bc-modal-tab]").forEach((btn) => {
        btn.addEventListener("click", () => {
          selectedAgentId = btn.dataset.bcModalTab;
          lastModalSig = "";
          renderStudioModal();
        });
      });
    } else {
      tabsEl.classList.add("hidden");
      tabsEl.innerHTML = "";
    }
  }

  if (avatarEl) {
    avatarEl.innerHTML = st.active
      ? `<span class="bc-studio-ring-wrap bc-studio-ring-lg" style="--bc-accent:${esc(accent)}"><span class="bc-studio-ring" aria-hidden="true"></span><span class="bc-studio-ring-inner">${avatarMarkup(agent, "w-9 h-9", "text-[13px]")}</span></span>`
      : avatarMarkup(agent, "w-9 h-9", "text-[13px]");
  }
  if (titleEl) {
    titleEl.textContent = st.active
      ? `${agent.name} · ${st.title || "Creative Studio"}`
      : `${agent.name} · Studio finished`;
  }
  if (metaEl) {
    const bits = [];
    if (st.active && st.step && st.max_steps) bits.push(`Step ${st.step}/${st.max_steps}`);
    if (elapsed) bits.push(elapsed);
    metaEl.textContent = st.active ? bits.join(" · ") || "Running" : "Idle";
  }
  if (phaseEl) {
    phaseEl.textContent = st.active
      ? st.phase || st.last_note || "Working in studio…"
      : st.last_note || "This Studio run wrapped up.";
  }
  if (barEl) {
    const pct = st.active ? computeProgressPct(st) : 100;
    barEl.style.width = `${pct}%`;
    barEl.style.background = accent;
    barEl.parentElement?.classList.toggle("opacity-40", !st.active);
  }
  if (stepsEl) {
    const steps = Array.isArray(st.recent_steps) ? st.recent_steps.slice(-8) : [];
    if (steps.length) {
      stepsEl.innerHTML = steps
        .map((s, idx) => {
          const isLive = st.active && idx === steps.length - 1;
          return `
            <div class="flex items-start gap-2.5 text-[12px] leading-snug">
              <span class="flow-step-pip mt-1 shrink-0 ${isLive ? "live" : ""}"></span>
              <span class="${isLive ? "text-[#f8f9fc] font-medium" : "text-[#cfd5e6]/70"} break-words">${esc(s.phase || "")}</span>
            </div>`;
        })
        .join("");
    } else {
      stepsEl.innerHTML = `<div class="text-[12px] text-[#8a8e9c]">${st.active ? "Starting first step…" : "No recent steps recorded."}</div>`;
    }
  }
  if (stopBtn) {
    stopBtn.classList.toggle("hidden", !st.active);
    stopBtn.disabled = false;
    stopBtn.textContent = "Halt build";
  }
  if (steerForm) {
    steerForm.classList.toggle("hidden", !st.active);
  }
}

export function openBackchannelStudioModal(agentId) {
  const modal = document.getElementById("bcStudioModal");
  if (!modal) return;
  selectedAgentId = agentId || activeStudioParticipants()[0]?.id || null;
  if (!selectedAgentId) return;
  modalOpen = true;
  lastModalSig = "";
  const fb = document.getElementById("bcStudioModalFeedback");
  if (fb) {
    fb.textContent = "";
    fb.classList.add("hidden");
  }
  modal.classList.remove("hidden");
  renderStudioModal();
}

export function closeBackchannelStudioModal() {
  const modal = document.getElementById("bcStudioModal");
  modalOpen = false;
  lastModalSig = "";
  modal?.classList.add("hidden");
}

export function syncBackchannelStudios(participants, idleClickHandler, activeAgents = null) {
  cachedParticipants = Array.isArray(participants) ? participants : [];
  if (Array.isArray(activeAgents)) {
    const next = new Map();
    for (const item of activeAgents) {
      if (item && item.agent_id) next.set(item.agent_id, item);
    }
    cachedActiveAgents = next;
  }
  if (typeof idleClickHandler === "function") {
    onIdleAgentClick = idleClickHandler;
  }
  renderParticipantsStrip();
  if (modalOpen) {
    renderStudioModal();
  }
}

function wireModalEvents() {
  const modal = document.getElementById("bcStudioModal");
  const closeBtn = document.getElementById("bcStudioModalCloseBtn");
  const stopBtn = document.getElementById("bcStudioModalStopBtn");
  const steerForm = document.getElementById("bcStudioModalSteerForm");
  const steerInput = document.getElementById("bcStudioModalSteerInput");
  const feedback = document.getElementById("bcStudioModalFeedback");

  closeBtn?.addEventListener("click", closeBackchannelStudioModal);
  modal?.addEventListener("click", (e) => {
    if (e.target === modal) closeBackchannelStudioModal();
  });
  document.addEventListener("click", (e) => {
    if (!rosterOpen) return;
    const wrap = document.getElementById("bcParticipantsWrap");
    if (wrap && !wrap.contains(e.target)) {
      closeBackchannelRosterPopover();
    }
  });
  document.addEventListener("subcore:bc-popover-open", (e) => {
    if (e.detail?.source !== "roster" && rosterOpen) {
      closeBackchannelRosterPopover();
    }
  });
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      if (modalOpen) closeBackchannelStudioModal();
      if (rosterOpen) closeBackchannelRosterPopover();
    }
  });

  stopBtn?.addEventListener("click", async () => {
    if (!selectedAgentId) return;
    stopBtn.disabled = true;
    stopBtn.textContent = "Stopping…";
    try {
      await fetch(apiUrl(`/api/backchannel/studio/${encodeURIComponent(selectedAgentId)}/stop`), {
        method: "POST",
      });
      if (feedback) {
        feedback.textContent = "Stop signal sent.";
        feedback.classList.remove("hidden");
      }
    } catch {
      stopBtn.disabled = false;
      stopBtn.textContent = "Halt build";
    }
  });

  steerForm?.addEventListener("submit", async (e) => {
    e.preventDefault();
    const note = (steerInput?.value || "").trim();
    if (!note || !selectedAgentId) return;
    const submitBtn = steerForm.querySelector('button[type="submit"]');
    if (submitBtn) submitBtn.disabled = true;
    try {
      const r = await fetch(
        apiUrl(`/api/backchannel/studio/${encodeURIComponent(selectedAgentId)}/steer`),
        {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ note }),
        }
      );
      if (r.ok) {
        if (steerInput) steerInput.value = "";
        if (feedback) {
          feedback.textContent = "Nudge queued for next step.";
          feedback.classList.remove("hidden");
          setTimeout(() => feedback.classList.add("hidden"), 2500);
        }
      }
    } finally {
      if (submitBtn) submitBtn.disabled = false;
    }
  });
}

if (typeof document !== "undefined") {
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", wireModalEvents);
  } else {
    wireModalEvents();
  }
}
