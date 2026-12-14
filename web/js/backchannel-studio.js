// Native ES module for Backchannel multi-agent Studio avatar rings and inspector modal.

let cachedParticipants = [];
let cachedActiveAgents = new Map();
let selectedAgentId = null;
let modalOpen = false;
let lastRowSig = "";
let lastModalSig = "";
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

function renderParticipantsStrip() {
  const row = document.getElementById("bcParticipantsRow");
  if (!row) return;
  const sig = cachedParticipants.map(participantSig).join(";;");
  if (sig === lastRowSig) return;
  lastRowSig = sig;

  row.innerHTML = cachedParticipants
    .map((p) => {
      const accent = p.accent || "#38bdf8";
      const st = p.studio;
      const act = cachedActiveAgents.get(p.id) || null;
      const isWorking = !!(st && st.active);
      if (isWorking) {
        const stepBadge = st.step && st.max_steps ? `${st.step}/${st.max_steps}` : "Studio";
        const titleTip = `${p.name} — ${st.title || "Creative Studio"}${st.phase ? ` · ${st.phase}` : ""} (click to inspect)`;
        return `
          <button
            type="button"
            data-bc-studio-agent="${esc(p.id)}"
            title="${esc(titleTip)}"
            aria-label="${esc(titleTip)}"
            class="bc-studio-avatar-pill group"
            style="--bc-accent:${esc(accent)}"
          >
            <span class="bc-studio-ring-wrap">
              <span class="bc-studio-ring" aria-hidden="true"></span>
              <span class="bc-studio-ring-inner">${avatarMarkup(p, "w-6 h-6", "text-[10px]")}</span>
            </span>
            <span class="bc-studio-pill-text">
              <span class="font-medium text-[#f4f6fb]">${esc(p.name)}</span>
              <span class="text-white/55 tabular">${esc(stepBadge)}</span>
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
            class="bc-live-avatar-btn relative rounded-full p-0.5 cursor-pointer"
            style="--bc-accent:${esc(accent)}"
          >
            ${avatarMarkup(p, "w-7 h-7", "text-[10.5px]")}
          </button>`;
      }
      return `
        <button
          type="button"
          data-bc-idle-agent="${esc(p.id)}"
          title="${esc(p.name)} (click to @mention)"
          aria-label="Mention ${esc(p.name)}"
          class="relative rounded-full p-0.5 hover:bg-white/[0.08] transition-colors cursor-pointer"
        >
          ${avatarMarkup(p, "w-7 h-7", "text-[10.5px]")}
        </button>`;
    })
    .join("");

  row.querySelectorAll("[data-bc-studio-agent]").forEach((btn) => {
    btn.addEventListener("click", () => openBackchannelStudioModal(btn.dataset.bcStudioAgent));
  });
  row.querySelectorAll("[data-bc-idle-agent]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const p = cachedParticipants.find((x) => x.id === btn.dataset.bcIdleAgent);
      if (p && typeof onIdleAgentClick === "function") {
        onIdleAgentClick(p, null);
      }
    });
  });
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
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && modalOpen) closeBackchannelStudioModal();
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

if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", wireModalEvents);
} else {
  wireModalEvents();
}
