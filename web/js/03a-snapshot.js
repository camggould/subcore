const VIBE_META = {
  "Worn Thin": { color: "#f59e0b", hue: 36, freq: 2.1, amp: 0.42 },
  "Locked In": { color: "#38bdf8", hue: 202, freq: 5.2, amp: 0.78 },
  "Scattered": { color: "#fb7185", hue: 348, freq: 7.4, amp: 0.85 },
  "Off-Beat": { color: "#a78bfa", hue: 266, freq: 4.1, amp: 0.68 },
  "Clear": { color: "#67e8f9", hue: 188, freq: 3.2, amp: 0.54 },
};

function vibeWaveSvg(name, color, active) {
  const paths = {
    "Locked In": "M2 12 C6 4, 10 20, 14 12 C18 4, 22 20, 26 12",
    "Clear": "M2 12 C8 7, 14 17, 20 12 C23 10, 25 11, 26 12",
    "Worn Thin": "M2 13 C8 11, 14 15, 20 12.5 C23 11.8, 25 13, 26 13",
    "Scattered": "M2 12 L6 5 L10 19 L14 6 L18 18 L22 8 L26 12",
    "Off-Beat": "M2 14 C6 5, 11 5, 14 14 C17 21, 22 10, 26 11",
  };
  const d = paths[name] || paths["Clear"];
  return `<svg viewBox="0 0 28 24" class="w-7 h-6 shrink-0" fill="none" aria-hidden="true">
    <path d="${d}" stroke="${color}" stroke-width="${active ? 2.1 : 1.5}" stroke-linecap="round" stroke-linejoin="round" opacity="${active ? 1 : 0.62}" />
  </svg>`;
}

// Live shared telemetry state for the 6 techno-sci-fi canvases
const liveVisualState = {
  energy: 0.78,
  warmth: 0.55,
  boredom: 0.1,
  itch: 0.15,
  curiosity: 0.2,
  vibeMode: "Clear",
  hrBpm: 68,
  arousal: 0.45,
  powerWatts: 18,
  powerHistory: Array.from({ length: 48 }, () => 0.35),
  brainPulses: [],
  fabric: null,
  fabricProjected: [],
  brainNodeHeat: {
    cortex: 0.4,
    thalamus: 0.35,
    amygdala: 0.25,
    insula: 0.5,
    hippocampus: 0.3,
    dmn: 0.35,
    monologue: 0.4,
  },
};

function renderSnapshot(snap) {
  if (!snap) return;

  const ident = snap.identity;
  if (ident) {
    if (ident.name) currentAgentName = ident.name;
    const nameEl = document.getElementById("agentNameTitle");
    if (nameEl && ident.name) {
      nameEl.textContent = ident.name;
      document.title = ident.name;
    }
    const chatHeaderName = document.getElementById("chatHeaderName");
    if (chatHeaderName && ident.name) chatHeaderName.textContent = ident.name;
    const tagEl = document.getElementById("agentTagline");
    if (tagEl && ident.tagline) {
      tagEl.textContent = ident.tagline;
    }
    const avEl = document.getElementById("agentAvatarImg");
    const headerFb = document.getElementById("headerAvatarFallback");
    const chatAvEl = document.getElementById("chatHeaderAvatar");
    const chatFb = document.getElementById("chatHeaderAvatarFallback");
    const peekEl = document.getElementById("composerPeekAvatar");
    const initial = (ident.name || "S").slice(0, 1).toUpperCase();
    if (headerFb) headerFb.textContent = initial;
    if (chatFb) chatFb.textContent = initial;

    if (ident.avatar_url) {
      const avSrc = resolveHubAssetUrl(ident.avatar_url);
      currentAgentAvatarUrl = avSrc;
      if (avEl) {
        if (avEl.getAttribute("src") !== avSrc) avEl.setAttribute("src", avSrc);
        avEl.classList.remove("hidden");
      }
      if (headerFb) headerFb.classList.add("hidden");
      if (chatAvEl) {
        if (chatAvEl.getAttribute("src") !== avSrc) chatAvEl.setAttribute("src", avSrc);
        chatAvEl.classList.remove("hidden");
      }
      if (chatFb) chatFb.classList.add("hidden");
      if (peekEl) {
        if (peekEl.getAttribute("src") !== avSrc) peekEl.setAttribute("src", avSrc);
        peekEl.classList.remove("hidden");
      }
    } else {
      currentAgentAvatarUrl = "";
      if (avEl) avEl.classList.add("hidden");
      if (headerFb) headerFb.classList.remove("hidden");
      if (chatAvEl) chatAvEl.classList.add("hidden");
      if (chatFb) chatFb.classList.remove("hidden");
      if (peekEl) peekEl.classList.add("hidden");
    }
  }

  const studio = snap.studio;
  const studioCard = document.getElementById("liveStudioCard");
  const peekWrapEl = document.getElementById("composerPeekWrap");
  const peekImgEl = document.getElementById("composerPeekAvatar");
  if (studioCard) {
    if (studio && studio.active) {
      studioCard.classList.remove("hidden");
      startStudioFlowAnimation();
      const tEl = document.getElementById("studioCardTitle");
      const mEl = document.getElementById("studioCardMeta");
      const pEl = document.getElementById("studioCardPhase");
      const sEl = document.getElementById("studioCardSteps");
      const orbAv = document.getElementById("studioOrbAvatar");
      if (tEl) tEl.textContent = studio.title || "Creative Studio";
      if (orbAv) {
        if (currentAgentAvatarUrl) {
          if (orbAv.getAttribute("src") !== currentAgentAvatarUrl) orbAv.setAttribute("src", currentAgentAvatarUrl);
          orbAv.classList.remove("hidden");
        } else {
          orbAv.classList.add("hidden");
        }
      }
      let elapsedBit = "";
      if (studio.started_at) {
        const secs = Math.max(0, Math.floor((Date.now() - Date.parse(studio.started_at)) / 1000));
        const mins = Math.floor(secs / 60);
        elapsedBit = mins >= 60 ? `${Math.floor(mins / 60)}h ${mins % 60}m` : (mins > 0 ? `${mins}m` : `${secs}s`);
      }
      if (mEl) mEl.textContent = elapsedBit;
      if (pEl) pEl.textContent = studio.phase || studio.last_note || "Working in studio…";
      if (sEl) {
        const steps = Array.isArray(studio.recent_steps) ? studio.recent_steps.slice(-5) : [];
        const stepsHtml = steps.length > 0
          ? steps
              .map((st, idx) => {
                const isLive = idx === steps.length - 1;
                return `<div class="flex items-center gap-2.5"><span class="flow-step-pip ${isLive ? "live" : ""}"></span><span class="${isLive ? "text-[#f8f9fc] font-medium" : "text-[#dce2f4]/65"} truncate">${escapeHtml(st.phase)}</span></div>`;
              })
              .join("")
          : "";
        setHtmlIfChanged(sEl, stepsHtml);
      }
      if (peekImgEl) peekImgEl.classList.add("hidden");
      if (peekWrapEl) peekWrapEl.style.paddingTop = "0px";
    } else {
      studioCard.classList.add("hidden");
      stopStudioFlowAnimation();
      if (peekImgEl && currentAgentAvatarUrl) peekImgEl.classList.remove("hidden");
      if (peekWrapEl) {
        peekWrapEl.style.paddingTop = "";
        if (!textForm.classList.contains("is-busy")) {
          peekWrapEl.classList.remove("is-thinking");
        }
      }
    }
  }

  const p = snap.policy;
  const st = snap.state;

  if (p) {
    liveVisualState.vibeMode = p.mode || "Clear";
    const meta = VIBE_META[p.mode] || VIBE_META["Clear"];
    const heroVibeEl = document.getElementById("heroVibe");
    if (heroVibeEl) heroVibeEl.textContent = p.mode;
    const heroTone = document.getElementById("heroTone");
    if (heroTone) {
      heroTone.textContent = `${p.effort} effort`;
      heroTone.style.color = meta.color;
    }
    const heroWhisperEl = document.getElementById("heroWhisper");
    if (heroWhisperEl) heroWhisperEl.textContent = p.rationale;

    const vibeList = document.getElementById("vibeList");
    const vibes = p.vibes || [];
    const vibesSig = vibes.map((v) => `${v.name}:${v.pct}`).join("|");
    if (vibeList && vibes.length > 0 && !isSameDomSig(vibeList, vibesSig)) {
      vibeList.innerHTML = "";
      vibes.forEach((v, idx) => {
        const isTop = idx === 0;
        const vm = VIBE_META[v.name] || VIBE_META["Clear"];
        const row = document.createElement("button");
        row.type = "button";
        row.title = `Click to calibrate: I'm "${v.name}" right now`;
        row.className = "w-full text-left flex items-center gap-3 rounded-xl px-2 py-1.5 -mx-2 hover:bg-white/[0.04] transition-colors cursor-pointer";
        row.innerHTML = `
          ${vibeWaveSvg(v.name, vm.color, isTop)}
          <div class="flex-1 min-w-0 space-y-1.5">
            <div class="flex items-center justify-between text-[12.5px]">
              <span class="${isTop ? "text-[#f4f4f6] font-medium" : "text-[#9a9aa6]"}">${escapeHtml(v.name)}</span>
              <span class="tabular text-[12px] ${isTop ? "text-[#f4f4f6] font-semibold" : "text-[#6e6e77]"}">${v.pct}%</span>
            </div>
            <div class="vibe-track">
              <div class="vibe-fill" style="width: ${Math.max(3, v.pct)}%; background: ${isTop ? vm.color : "var(--sc-bar-idle, rgba(255,255,255,0.22))"}"></div>
            </div>
          </div>
        `;
        row.addEventListener("click", async () => {
          showIsland("busy", `Calibrating ${v.name}…`);
          try {
            const updated = await invoke("correct_vibe", { vibe: v.name });
            renderSnapshot(updated);
            showIsland("done", `Calibrated`);
          } catch (_) {
            showIsland("rest");
          }
        });
        vibeList.appendChild(row);
      });
    }
  }

  if (st) {
    const open = !st.plasticity_locked;
    plasticityToggle?.setAttribute("aria-checked", String(open));
    const hrs = p ? `${p.learned_hours}h modeled` : "Weights open";
    if (plasticitySub) plasticitySub.textContent = open ? hrs : "Weights frozen";
  }

  const t = snap.latest_tick;
function renderMacFocusIcon(category) {
  const cat = String(category || "").toLowerCase();
  if (cat.includes("code") || cat.includes("dev") || cat.includes("terminal")) {
    return `<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><polyline points="16 18 22 12 16 6"/><polyline points="8 6 2 12 8 18"/></svg>`;
  }
  if (cat.includes("browser") || cat.includes("web")) {
    return `<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="M3.6 9h16.8M3.6 15h16.8M12 3a13 13 0 0 0 0 18M12 3a13 13 0 0 1 0 18"/></svg>`;
  }
  if (cat.includes("writ") || cat.includes("note") || cat.includes("doc")) {
    return `<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 20h9"/><path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z"/></svg>`;
  }
  if (cat.includes("comm") || cat.includes("chat") || cat.includes("mail")) {
    return `<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M21 11.5a8.38 8.38 0 0 1-.9 3.8 8.5 8.5 0 0 1-7.6 4.7 8.38 8.38 0 0 1-3.8-.9L3 21l1.9-5.7a8.38 8.38 0 0 1-.9-3.8 8.5 8.5 0 0 1 4.7-7.6 8.38 8.38 0 0 1 3.8-.9h.5a8.48 8.48 0 0 1 8 8v.5Z"/></svg>`;
  }
  return `<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="13" rx="2"/><path d="M8 21h8M12 17v4"/></svg>`;
}

function renderSolarIllustration(phaseRaw, elevDeg) {
  const p = String(phaseRaw || "").toLowerCase();
  const isNight = p.includes("night") || (elevDeg != null && elevDeg < -6);
  const isTwilight = p.includes("dusk") || p.includes("dawn") || p.includes("twilight") || p.includes("golden");
  if (isNight) {
    return `<svg width="44" height="36" viewBox="0 0 44 36" fill="none">
      <line x1="4" y1="28" x2="40" y2="28" stroke="rgba(148,163,184,0.22)" stroke-width="1.2" stroke-linecap="round"/>
      <path d="M25 9.5a8.5 8.5 0 1 0 7.5 12.2A7 7 0 0 1 25 9.5Z" fill="#a5b4fc" fill-opacity="0.88"/>
      <circle cx="11" cy="11" r="1.1" fill="#e2e8f0" opacity="0.7"/>
      <circle cx="35" cy="10" r="0.9" fill="#e2e8f0" opacity="0.55"/>
      <circle cx="15" cy="20" r="0.8" fill="#c7d2fe" opacity="0.5"/>
    </svg>`;
  }
  const norm = Math.max(0, Math.min(1, ((elevDeg ?? 25) + 5) / 65));
  const sy = (26 - norm * 17).toFixed(1);
  const sx = isTwilight ? 30 : 22;
  const sunColor = isTwilight ? "#fb923c" : "#fcd34d";
  return `<svg width="44" height="36" viewBox="0 0 44 36" fill="none">
    <path d="M6 28 A16 16 0 0 1 38 28" stroke="rgba(252,211,77,0.28)" stroke-width="1.2" stroke-dasharray="2.5 2.5"/>
    <line x1="4" y1="28" x2="40" y2="28" stroke="rgba(148,163,184,0.25)" stroke-width="1.2" stroke-linecap="round"/>
    <circle cx="${sx}" cy="${sy}" r="5.5" fill="${sunColor}" opacity="0.25"/>
    <circle cx="${sx}" cy="${sy}" r="3.4" fill="${sunColor}"/>
  </svg>`;
}

function renderWorkoutShowcase(summaryText) {
  const raw = String(summaryText || "").trim();
  if (!raw) {
    return `<div class="text-[12px] text-[#7a7a85]">No workouts recorded yet.</div>`;
  }

  // Case 1: Daily activity summary — e.g. "2026-12-04: Exercise, 2 min (4,241 steps, 678 kcal)"
  const dailyMatch = /^(\d{4}-\d{2}-\d{2}):\s*(.+)$/.exec(raw);
  if (dailyMatch) {
    const [, dateStr, rest] = dailyMatch;
    const prettyDate = formatRelativeTime(`${dateStr}T12:00:00Z`) || dateStr;
    const stepsM = /([\d,]+)\s*steps/i.exec(rest);
    const kcalM = /([\d,]+)\s*kcal/i.exec(rest);
    const minM = /(\d+\s*(?:min|hr|h\b[^,)]*))/i.exec(rest);
    const label = rest.split(/[,(:]/)[0].trim() || "Daily Activity";
    const activityGlyph = `<svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><polyline points="22 12 18 12 15 21 9 3 6 12 2 12"/></svg>`;
    return `
      <div class="space-y-3">
        <div class="flex items-center justify-between gap-3">
          <div class="flex items-center gap-3 min-w-0">
            <span class="w-9 h-9 rounded-xl bg-emerald-500/15 border border-emerald-400/25 text-emerald-300 flex items-center justify-center shrink-0">${activityGlyph}</span>
            <div class="min-w-0 leading-tight">
              <div class="text-[13.5px] font-semibold text-[#f4f6fa]">${escapeHtml(label)}</div>
              <div class="text-[11px] text-emerald-300/75 mt-0.5">Daily Movement</div>
            </div>
          </div>
          <span class="text-[11.5px] text-[#8a8e9c] shrink-0">${escapeHtml(prettyDate)}</span>
        </div>
        <div class="grid grid-cols-3 gap-3 pt-2.5 border-t border-white/[0.06]">
          <div>
            <div class="text-[10.5px] text-[#7a7e8c]">Active Time</div>
            <div class="text-[13.5px] font-semibold text-[#f4f6fa] tabular mt-0.5">${escapeHtml(minM ? minM[1] : "--")}</div>
          </div>
          <div>
            <div class="text-[10.5px] text-[#7a7e8c]">Steps</div>
            <div class="text-[13.5px] font-semibold text-sky-300 tabular mt-0.5">${escapeHtml(stepsM ? stepsM[1] : "--")}</div>
          </div>
          <div>
            <div class="text-[10.5px] text-[#7a7e8c]">Active Burn</div>
            <div class="text-[13.5px] font-semibold text-amber-300 tabular mt-0.5">${escapeHtml(kcalM ? `${kcalM[1]} kcal` : "--")}</div>
          </div>
        </div>
      </div>`;
  }

  // Case 2: Specific COROS workout — e.g. "2026-12-01 Indoor Run: 38:47, 4.38 km, avg HR 160 bpm, pace 8:51 /km"
  const m = /^(\d{4}-\d{2}-\d{2})\s+([^:]+):\s*(.+)$/.exec(raw);
  if (!m) {
    const activityGlyph = `<svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><polyline points="22 12 18 12 15 21 9 3 6 12 2 12"/></svg>`;
    return `<div class="flex items-center gap-3"><span class="w-9 h-9 rounded-xl bg-emerald-500/15 border border-emerald-400/25 text-emerald-300 flex items-center justify-center shrink-0">${activityGlyph}</span><div class="text-[12.5px] text-[#d4d8e2] leading-snug">${escapeHtml(raw)}</div></div>`;
  }
  const [, dateStr, title, body] = m;
  const prettyDate = formatRelativeTime(`${dateStr}T12:00:00Z`) || dateStr;
  const parts = body.split(",").map((s) => s.trim()).filter(Boolean);
  let duration = "--", distance = "--", avgHr = "--", pace = "--";
  for (const p of parts) {
    if (/km|mi\b/i.test(p) && !/\/km|\/mi/i.test(p)) distance = p;
    else if (/pace/i.test(p)) pace = p.replace(/^pace\s*/i, "");
    else if (/hr|bpm/i.test(p)) avgHr = p.replace(/^avg\s*hr\s*/i, "");
    else if (/^\d+:\d+/.test(p) || /\bmin\b/i.test(p)) duration = p;
  }
  const isRun = /run|trail|track/i.test(title);
  const sportGlyph = isRun
    ? `<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="15" cy="4.5" r="1.8"/><path d="m7 21 3-6 2.5 2 1.5 4M9.5 11.5l3-3 3.5 2 3-1.5M6 13.5l3.5-2"/></svg>`
    : `<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><polyline points="22 12 18 12 15 21 9 3 6 12 2 12"/></svg>`;
  return `
    <div class="space-y-3">
      <div class="flex items-center justify-between gap-3">
        <div class="flex items-center gap-3 min-w-0">
          <span class="w-9 h-9 rounded-xl bg-emerald-500/15 border border-emerald-400/25 text-emerald-300 flex items-center justify-center shrink-0">${sportGlyph}</span>
          <div class="min-w-0 leading-tight">
            <div class="text-[13.5px] font-semibold text-[#f4f6fa]">${escapeHtml(title.trim())}</div>
            <div class="text-[11px] text-emerald-300/75 mt-0.5">Latest Activity</div>
          </div>
        </div>
        <span class="text-[11.5px] text-[#8a8e9c] shrink-0">${escapeHtml(prettyDate)}</span>
      </div>
      <div class="grid grid-cols-4 gap-3 pt-2.5 border-t border-white/[0.06]">
        <div>
          <div class="text-[10.5px] text-[#7a7e8c]">Distance</div>
          <div class="text-[13.5px] font-semibold text-[#f4f6fa] tabular mt-0.5">${escapeHtml(distance)}</div>
        </div>
        <div>
          <div class="text-[10.5px] text-[#7a7e8c]">Duration</div>
          <div class="text-[13.5px] font-semibold text-[#f4f6fa] tabular mt-0.5">${escapeHtml(duration)}</div>
        </div>
        <div>
          <div class="text-[10.5px] text-[#7a7e8c]">Avg HR</div>
          <div class="text-[13.5px] font-semibold text-rose-300 tabular mt-0.5">${escapeHtml(avgHr)}</div>
        </div>
        <div>
          <div class="text-[10.5px] text-[#7a7e8c]">Pace</div>
          <div class="text-[13.5px] font-semibold text-sky-300 tabular mt-0.5">${escapeHtml(pace)}</div>
        </div>
      </div>
    </div>`;
}

let macMusicPlayBusy = false;
async function playOnMacAppleMusic(payload, triggerBtn = null) {
  if (macMusicPlayBusy) return;
  macMusicPlayBusy = true;
  const toast = document.getElementById("macMusicStatusToast");
  const origHtml = triggerBtn ? triggerBtn.innerHTML : null;
  if (triggerBtn) {
    triggerBtn.disabled = true;
    triggerBtn.classList.add("opacity-70");
  }
  try {
    const r = await fetch(resolveHubAssetUrl("/api/music/play-mac"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload || {}),
    });
    const data = await r.json().catch(() => ({}));
    if (!r.ok) throw new Error(data.detail || "Could not launch Apple Music");
    if (toast) {
      toast.textContent = data.detail || "Opened in Apple Music";
      toast.classList.remove("hidden");
      setTimeout(() => toast.classList.add("hidden"), 3200);
    }
    if (triggerBtn) {
      triggerBtn.innerHTML = `<svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"/></svg>`;
      setTimeout(() => {
        if (origHtml != null) triggerBtn.innerHTML = origHtml;
        triggerBtn.disabled = false;
        triggerBtn.classList.remove("opacity-70");
      }, 1400);
    }
  } catch (err) {
    if (toast) {
      toast.textContent = String(err.message || err);
      toast.classList.remove("hidden");
      setTimeout(() => toast.classList.add("hidden"), 3500);
    }
    if (triggerBtn) {
      if (origHtml != null) triggerBtn.innerHTML = origHtml;
      triggerBtn.disabled = false;
      triggerBtn.classList.remove("opacity-70");
    }
  } finally {
    setTimeout(() => { macMusicPlayBusy = false; }, 1200);
  }
}

document.getElementById("btnPlayRotationMac")?.addEventListener("click", (e) => {
  const playlistName = document.getElementById("worldPlaylistTitle")?.textContent?.trim() || null;
  playOnMacAppleMusic(playlistName ? { playlist_name: playlistName } : {}, e.currentTarget);
});

function renderPlaylistTracklist(tracks) {
  cachedPlaylistTracks = tracks || [];
  const prevEl = document.getElementById("hubPlaylistPreview");
  const fullEl = document.getElementById("hubPlaylistFullList");

  const makeRow = (tr, idx, showNote = false) => {
    const row = document.createElement("div");
    row.className = "group py-2.5 flex items-start gap-2.5 hover:bg-white/[0.03] -mx-2 px-2 rounded-lg transition-colors";

    const playBtn = document.createElement("button");
    playBtn.type = "button";
    playBtn.title = `Play "${tr.title}" in Apple Music`;
    playBtn.className = "w-6 h-6 rounded-md bg-rose-500/12 hover:bg-rose-500/30 border border-rose-400/20 text-rose-200 flex items-center justify-center shrink-0 mt-0.5 cursor-pointer transition-colors";
    playBtn.innerHTML = `<span class="text-[10.5px] tabular group-hover:hidden">${idx + 1}</span><svg class="hidden group-hover:block" width="10" height="10" viewBox="0 0 16 16" fill="currentColor"><path d="M4 2.8v10.4a.8.8 0 0 0 1.22.68l8.4-5.2a.8.8 0 0 0 0-1.36l-8.4-5.2A.8.8 0 0 0 4 2.8Z"/></svg>`;
    playBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      playOnMacAppleMusic({
        track_id: tr.track_id || null,
        title: tr.title,
        artist: tr.artist,
      }, playBtn);
    });

    const body = document.createElement("div");
    body.className = "min-w-0 flex-1";
    body.innerHTML = `
      <div class="text-[#f7f2f4] font-medium leading-snug">${escapeHtml(tr.title)}</div>
      <div class="text-[11.5px] text-rose-200/70">${escapeHtml(tr.artist)}</div>
      ${showNote && tr.note ? `<div class="text-[11.5px] text-[#a4929e] mt-1 leading-relaxed">${escapeHtml(tr.note)}</div>` : ""}`;

    row.appendChild(playBtn);
    row.appendChild(body);
    if (tr.added_at) {
      const ago = document.createElement("span");
      ago.className = "text-[11px] text-rose-200/50 shrink-0 tabular pt-0.5";
      ago.textContent = formatRelativeTime(tr.added_at);
      row.appendChild(ago);
    }
    return row;
  };

  const dashPrevEl = document.getElementById("worldDashPlaylistPreview");
  const expBtn = document.getElementById("btnExpandPlaylist");
  const tracksSig = cachedPlaylistTracks
    .map((tr) => `${tr.track_id || ""}|${tr.title || ""}|${tr.artist || ""}|${tr.note || ""}|${tr.added_at || ""}`)
    .join("\n");

  if (prevEl && !isSameDomSig(prevEl, `prev:${tracksSig}`)) {
    prevEl.innerHTML = "";
    if (!cachedPlaylistTracks.length) {
      prevEl.innerHTML = `<div class="py-2 text-[12px] text-rose-200/60">No curated tracks yet.</div>`;
    } else {
      cachedPlaylistTracks.slice(0, 3).forEach((tr, i) => prevEl.appendChild(makeRow(tr, i, false)));
    }
  }
  if (dashPrevEl && !isSameDomSig(dashPrevEl, `dash:${tracksSig}`)) {
    dashPrevEl.innerHTML = "";
    if (!cachedPlaylistTracks.length) {
      dashPrevEl.innerHTML = `<div class="py-2 text-[12px] text-rose-200/60">No curated tracks yet.</div>`;
    } else {
      cachedPlaylistTracks.slice(0, 3).forEach((tr, i) => dashPrevEl.appendChild(makeRow(tr, i, false)));
    }
  }
  if (fullEl && !isSameDomSig(fullEl, `full:${playlistExpanded ? 1 : 0}:${tracksSig}`)) {
    const prevTop = fullEl.scrollTop;
    fullEl.innerHTML = "";
    if (!cachedPlaylistTracks.length) {
      fullEl.innerHTML = `<div class="py-4 text-[12px] text-rose-200/60">No curated tracks yet.</div>`;
    } else {
      const limit = playlistExpanded ? cachedPlaylistTracks.length : 10;
      cachedPlaylistTracks.slice(0, limit).forEach((tr, i) => fullEl.appendChild(makeRow(tr, i, true)));
    }
    if (prevTop > 0) fullEl.scrollTop = prevTop;
  }
  if (expBtn) {
    if (cachedPlaylistTracks.length > 10) {
      expBtn.classList.remove("hidden");
      expBtn.textContent = playlistExpanded
        ? "Show fewer tracks"
        : `Show all ${cachedPlaylistTracks.length} tracks`;
    } else {
      expBtn.classList.add("hidden");
    }
  }
}

  const physSubEl = document.getElementById("physSubline");
  if (physSubEl) {
    physSubEl.textContent = snap.coros_status === "simulated"
      ? "Simulated biometrics (demo mode)"
      : "Biometrics & circadian rhythm";
  }

  if (t) {
    if (t.hr_bpm != null) liveVisualState.hrBpm = Number(t.hr_bpm);
    const hrEl = document.getElementById("valHr");
    if (hrEl) hrEl.textContent = t.hr_bpm != null ? `${Math.round(t.hr_bpm)} bpm` : "--";
    const deltaStr = p?.hrv_delta_pct != null ? ` (${p.hrv_delta_pct >= 0 ? "+" : ""}${p.hrv_delta_pct.toFixed(0)}%)` : "";
    const hrvEl = document.getElementById("valHrv");
    if (hrvEl) hrvEl.textContent = t.hrv_ms != null ? `HRV ${Math.round(t.hrv_ms)} ms${deltaStr}` : "HRV --";
    const recEl = document.getElementById("valRecovery");
    const recPct = t.recovery_pct != null ? Math.max(0, Math.min(100, Math.round(t.recovery_pct))) : null;
    if (recEl) recEl.textContent = recPct != null ? `${recPct}%` : "--";
    const recArc = document.getElementById("recoveryRingArc");
    if (recArc) {
      if (recPct != null) {
        recArc.setAttribute("stroke-dashoffset", String((88 * (1 - recPct / 100)).toFixed(1)));
        recArc.setAttribute("stroke", recPct >= 70 ? "#34d399" : recPct >= 40 ? "#38bdf8" : "#fb7185");
      } else {
        recArc.setAttribute("stroke-dashoffset", "88");
      }
    }
    const stressEl = document.getElementById("valStress");
    const stressVal = t.stress_score != null ? Math.round(t.stress_score) : null;
    if (stressEl) stressEl.textContent = stressVal != null ? `${stressVal}` : "--";
    const stressBar = document.getElementById("stressBarFill");
    if (stressBar) {
      stressBar.style.width = stressVal != null ? `${Math.max(6, Math.min(100, stressVal))}%` : "0%";
    }
    const sleepHrs = t.sleep_hours != null ? ` (${t.sleep_hours.toFixed(1)}h)` : "";
    const sleepEl = document.getElementById("valSleep");
    if (sleepEl) sleepEl.textContent = t.sleep_score != null ? `${Math.round(t.sleep_score)}${sleepHrs}` : "--";
    const sleepBar = document.getElementById("sleepBarFill");
    if (sleepBar) {
      sleepBar.style.width = t.sleep_score != null ? `${Math.max(6, Math.min(100, Math.round(t.sleep_score)))}%` : "0%";
    }
    const focusEl = document.getElementById("valFocus");
    const focusStreakEl = document.getElementById("valFocusStreak");
    const focusIconSlot = document.getElementById("macFocusIconSlot");
    if (focusEl) focusEl.textContent = t.mac_app_category || "Idle";
    if (focusStreakEl) {
      const mins = p ? Math.round(p.focus_streak_min) : 0;
      focusStreakEl.textContent = mins > 0 ? `${mins}m streak` : "Active now";
    }
    if (focusIconSlot) setHtmlIfChanged(focusIconSlot, renderMacFocusIcon(t.mac_app_category));

    const wkEl = document.getElementById("workoutSummary");
    if (wkEl) {
      if (t.last_workout_summary) {
        setHtmlIfChanged(wkEl, renderWorkoutShowcase(t.last_workout_summary), t.last_workout_summary);
      } else {
        setHtmlIfChanged(wkEl, `<div class="text-[12px] text-[#7c8090]">No wearable activity synced yet.</div>`, "empty");
      }
    }
  }

  const th = snap.thalamus;
  if (th) {
    const solarEl = document.getElementById("valSolar");
    const solarElevEl = document.getElementById("valSolarElev");
    const solarArtSlot = document.getElementById("solarArtSlot");
    const phase = (th.solar_phase || "").replaceAll("_", " ");
    if (solarEl) solarEl.textContent = phase || "--";
    if (solarElevEl) {
      solarElevEl.textContent = th.solar_elevation_deg != null ? `${Math.round(th.solar_elevation_deg)}° altitude` : "";
    }
    if (solarArtSlot) setHtmlIfChanged(solarArtSlot, renderSolarIllustration(th.solar_phase, th.solar_elevation_deg));
  }

  const en = snap.energy;
  const enEl = document.getElementById("valEnergy");
  if (en && enEl) {
    const localMw = Number(en.avg_local_mw || 0);
    const localStr = localMw >= 1000
      ? `${(localMw / 1000).toFixed(2)} W`
      : `${localMw.toFixed(0)} mW`;
    const macWatts = en.battery_system_watts != null ? Number(en.battery_system_watts) : null;
    enEl.textContent = macWatts != null ? `${macWatts.toFixed(1)} W` : localStr;
    enEl.title = `Mac system: ${macWatts != null ? `${macWatts.toFixed(1)} W` : "--"} | Subcore hub: ${localStr} | Saved: ${Math.round(en.est_joules_saved_24h || 0)} J`;
    const displayWatts = macWatts ?? (localMw / 1000);
    const wNorm = Math.max(0.08, Math.min(1, displayWatts / 45));
    liveVisualState.powerWatts = displayWatts;
    liveVisualState.powerHistory.push(wNorm);
    if (liveVisualState.powerHistory.length > 48) liveVisualState.powerHistory.shift();
  }
  const offEl = document.getElementById("valOffload");
  const offArc = document.getElementById("offloadRingArc");
  if (en && offEl) {
    const offPct = Math.max(0, Math.min(100, Math.round(en.offload_ratio_pct || 0)));
    offEl.textContent = `${offPct}%`;
    offEl.title = en.wakeups_saved_24h > 0 ? `${en.wakeups_saved_24h} cloud wakeups saved` : "Local offload";
    if (offArc) offArc.setAttribute("stroke-dashoffset", String((88 * (1 - offPct / 100)).toFixed(1)));
  }
  const lc = snap.locus_coeruleus;
  const arEl = document.getElementById("valArousal");
  if (lc && arEl) {
    liveVisualState.arousal = Number(lc.arousal || 0.4);
    arEl.textContent = `Arousal ${Math.round(lc.arousal * 100)}%`;
  }
  const sty = snap.style;
  const styEl = document.getElementById("valStyle");
  if (sty && styEl) {
    const reg = (sty.turn_register || "riff").replace(/^./, (c) => c.toUpperCase());
    styEl.textContent = `${reg} (~${sty.target_words}w)`;
  }
  const sr = snap.social_rhythm;
  const srEl = document.getElementById("valSocialRhythm");
  if (sr && srEl) {
    const fmtHr = (h) => {
      const hr = Number(h) % 24;
      if (hr === 0) return "12a";
      if (hr < 12) return `${hr}a`;
      if (hr === 12) return "12p";
      return `${hr - 12}p`;
    };
    const peaks = (sr.peak_hours || []).slice(0, 3).map(fmtHr).join(", ");
    srEl.textContent = peaks ? `Peak hours ${peaks}` : `${sr.total_chats_observed} chats`;
  }
  const cur = snap.curiosity;
  const curEl = document.getElementById("valCuriosity");
  const curSubEl = document.getElementById("valCuriositySub");
  if (cur && curEl) {
    curEl.textContent = `${Math.round((cur.curiosity_pressure || 0) * 100)}%`;
    if (curSubEl) {
      const n = cur.forages_today || 0;
      curSubEl.textContent = n === 1 ? "1 exploration today" : `${n} explorations today`;
    }
  }

  const ins = snap.insula;
  if (ins) {
    const eVal = Math.max(0, Math.min(1, Number(ins.energy ?? 0.78)));
    const wPct = Math.round((ins.comfort_warmth ?? 0.55) * 100);
    const bPct = Math.round((ins.boredom ?? 0) * 100);
    const cPct = Math.round((ins.creative_itch ?? 0) * 100);
    const stam = (ins.stamina ?? 1.0).toFixed(2);
    liveVisualState.energy = eVal;
    liveVisualState.warmth = Number(ins.comfort_warmth ?? 0.55);
    liveVisualState.boredom = Number(ins.boredom ?? 0);
    liveVisualState.itch = Number(ins.creative_itch ?? 0);
    liveVisualState.curiosity = Number(ins.curiosity_debt ?? 0);
    liveVisualState.socialSat = Number(ins.social_saturation ?? 0);

    const insEl = document.getElementById("valInsula");
    const insSubEl = document.getElementById("valInsulaSub");
    if (insEl) insEl.textContent = `${wPct}%`;
    if (insSubEl) {
      insSubEl.textContent = wPct >= 72
        ? "Warm & grounded"
        : wPct >= 45
          ? "Settled baseline"
          : "Cool / distant";
    }

    // Abstract Charge Aura in sticky header
    const auraEl = document.getElementById("hubEnergyAura");
    const auraBars = document.getElementById("chargeAuraBars");
    const auraLbl = document.getElementById("hubEnergyStateLabel");
    const stLabel = (ins.energy_state || "charged").replace(/^./, (c) => c.toUpperCase());
    const auraColor = eVal <= 0.25 ? "#fb7185" : eVal <= 0.55 ? "#fbbf24" : "#34d399";
    if (auraLbl) auraLbl.textContent = stLabel;
    if (auraEl) auraEl.title = `${stLabel} — ${ins.felt_texture || ""}`;
    if (auraBars) {
      const spans = auraBars.querySelectorAll("span");
      const heights = [0.45, 0.75, 1.0, 0.8, 0.52];
      spans.forEach((sp, i) => {
        const activeThreshold = (i + 1) / spans.length;
        const lit = eVal >= activeThreshold - 0.14;
        sp.style.height = `${Math.round(4 + heights[i] * 9 * (lit ? 1 : 0.45))}px`;
        sp.style.background = lit ? auraColor : "var(--sc-bar-idle, rgba(255,255,255,0.16))";
        sp.style.boxShadow = lit ? `0 0 8px ${auraColor}` : "none";
      });
    }

    const endo = ins.endocrine || {};
    liveVisualState.endocrine = {
      drive: endo.drive ?? 0.34,
      strain: endo.strain ?? 0.14,
      bonding: endo.bonding ?? 0.42,
      quiet: endo.quiet ?? 0.14,
      agitation: endo.agitation ?? 0.0,
      valence: endo.valence ?? 0.12,
      arousal: endo.arousal ?? 0.36,
      emotion: endo.emotion_label || "steady",
      tide: endo.tide_label || "Even tide",
    };

    const polEl = document.getElementById("valSubstratePolicy");
    if (polEl) {
      const lean = (ins.preferred_action || "rest").replaceAll("_", " ");
      polEl.textContent = `Leaning ${lean}`;
    }
    const domEl = document.getElementById("hubDominantPull");
    if (domEl) {
      domEl.textContent = endo.tide_label || ((ins.dominant_drive || "steady").replaceAll("_", " ").replace(/^./, (c) => c.toUpperCase()));
    }
    const emoEl = document.getElementById("hubEmotionTag");
    if (emoEl) {
      const em = (endo.emotion_label || "steady").replace(/^./, (c) => c.toUpperCase());
      emoEl.textContent = em;
    }
    const orbEl = document.getElementById("hubEndoOrb");
    if (orbEl) {
      const emoColors = {
        furious: "#ef4444",
        frustrated: "#f97316",
        anxious: "#fb7185",
        melancholy: "#818cf8",
        annoyed: "#f59e0b",
        electric: "#38bdf8",
        proud: "#22d3ee",
        tender: "#f472b6",
        wistful: "#a78bfa",
        warm: "#fbbf24",
        hushed: "#6366f1",
        steady: "#34d399",
      };
      const col = emoColors[endo.emotion_label || "steady"] || "#34d399";
      orbEl.style.background = col;
      orbEl.style.boxShadow = `0 0 12px ${col}`;
    }
    const stamEl = document.getElementById("hubStaminaBadge");
    if (stamEl) stamEl.textContent = `${stam}× stamina`;

    const texEl = document.getElementById("hubFeltTexture");
    if (texEl && ins.felt_texture) texEl.textContent = ins.felt_texture;

    // Clean spacious borderless flush drive meters (zero squishing, zero nested boxes)
    const drivesEl = document.getElementById("hubDrivesList");
    if (drivesEl) {
      const tiles = [
        { label: "Warmth", val: `${wPct}%`, pct: wPct, color: "#f59e0b" },
        { label: "Creative itch", val: `${cPct}%`, pct: cPct, color: "#38bdf8" },
        { label: "Restlessness", val: `${bPct}%`, pct: bPct, color: bPct >= 65 ? "#fb7185" : "#a78bfa" },
      ];
      setHtmlIfChanged(drivesEl, tiles.map((r) => `
        <div class="min-w-0 space-y-1.5">
          <div class="text-[11px] text-[#9aa0b4] truncate">${r.label}</div>
          <div class="text-[15px] font-semibold text-[#f4f6fa] tabular leading-none">${r.val}</div>
          <div class="w-full h-1 rounded-full bg-white/[0.10] overflow-hidden">
            <div class="h-full rounded-full transition-all duration-300" style="width:${Math.max(4, r.pct)}%;background:${r.color}"></div>
          </div>
        </div>
      `).join(""));
    }

    // 4-D Endocrine Chemical Tide micro-strip (borderless flush meters)
    const endoStripEl = document.getElementById("hubEndocrineStrip");
    if (endoStripEl) {
      const dPct = Math.round((endo.drive ?? 0.34) * 100);
      const sPct = Math.round((endo.strain ?? 0.14) * 100);
      const bdPct = Math.round((endo.bonding ?? 0.42) * 100);
      const qPct = Math.round((endo.quiet ?? 0.14) * 100);
      const strainCol = (endo.agitation ?? 0) >= 0.30 ? "#ef4444" : "#fb7185";
      const hormones = [
        { label: "Drive", pct: dPct, color: "#38bdf8" },
        { label: "Strain", pct: sPct, color: strainCol },
        { label: "Bonding", pct: bdPct, color: "#f472b6" },
        { label: "Quiet", pct: qPct, color: "#818cf8" },
      ];
      setHtmlIfChanged(endoStripEl, hormones.map((h) => `
        <div class="min-w-0 space-y-1">
          <div class="flex items-center justify-between gap-1 text-[10.5px]">
            <span class="text-[#8a8fa4]">${h.label}</span>
            <span class="text-[#d4d8e6] tabular font-medium">${h.pct}%</span>
          </div>
          <div class="w-full h-[3px] rounded-full bg-white/[0.08] overflow-hidden">
            <div class="h-full rounded-full transition-all duration-500" style="width:${Math.max(5, h.pct)}%;background:${h.color};box-shadow:0 0 8px ${h.color}88"></div>
          </div>
        </div>
      `).join(""));
    }
  }

  // Music rotation (clean 1D flush rows, zero nested cards)
  const pl = snap.playlist;
  if (pl) {
    const tracks = pl.tracks || [];
    const tEl = document.getElementById("hubPlaylistTitle");
    const wtEl = document.getElementById("worldPlaylistTitle");
    const wdTitleEl = document.getElementById("worldDashPlaylistTitle");
    const cEl = document.getElementById("hubPlaylistCount");
    const wCountEl = document.getElementById("worldMusicCount");
    const wdCountEl = document.getElementById("worldDashMusicCount");
    if (tEl) tEl.textContent = pl.name || `${currentAgentName}'s Rotation`;
    if (wtEl) wtEl.textContent = pl.name || "Curated Rotation";
    if (wdTitleEl) wdTitleEl.textContent = pl.name || "Curated Rotation";
    if (cEl) cEl.textContent = `${tracks.length} tracks`;
    if (wCountEl) wCountEl.textContent = `${tracks.length} tracks`;
    if (wdCountEl) wdCountEl.textContent = `Apple Music · ${tracks.length} tracks`;
    renderPlaylistTracklist(tracks);
  }

  // Flush Memory Vitality columns + Mind Dashboard proportional vitality bar
  const mv = snap.memory_vitality;
  const mvGrid = document.getElementById("memoryVitalityGrid");
  if (mv && mvGrid) {
    setHtmlIfChanged(mvGrid, `
      <div class="pr-3">
        <div class="text-[11px] text-violet-200/70">Vivid</div>
        <div class="text-[16px] font-semibold text-violet-100 tabular mt-0.5">${mv.vivid_count}</div>
      </div>
      <div class="px-3">
        <div class="text-[11px] text-sky-200/70">Fading</div>
        <div class="text-[16px] font-semibold text-sky-200 tabular mt-0.5">${mv.blurred_count}</div>
      </div>
      <div class="pl-3">
        <div class="text-[11px] text-[#9a9eb0]">Forgotten</div>
        <div class="text-[16px] font-semibold text-[#c4c8d6] tabular mt-0.5">${mv.faded_count}</div>
      </div>
    `);
  }
  const vitBar = document.getElementById("mindVitalityBar");
  const vitStats = document.getElementById("mindVitalityStats");
  if (mv && vitBar && vitStats) {
    const total = Math.max(1, (mv.vivid_count || 0) + (mv.blurred_count || 0) + (mv.faded_count || 0));
    const vPct = ((mv.vivid_count || 0) / total) * 100;
    const bPct = ((mv.blurred_count || 0) / total) * 100;
    const fPct = ((mv.faded_count || 0) / total) * 100;
    setHtmlIfChanged(vitBar, `
      ${vPct > 0 ? `<div class="h-full rounded-full bg-violet-400" style="width:${Math.max(2, vPct).toFixed(1)}%"></div>` : ""}
      ${bPct > 0 ? `<div class="h-full rounded-full bg-sky-400/80" style="width:${Math.max(2, bPct).toFixed(1)}%"></div>` : ""}
      ${fPct > 0 ? `<div class="h-full rounded-full bg-white/25" style="width:${Math.max(2, fPct).toFixed(1)}%"></div>` : ""}
    `);
    setHtmlIfChanged(vitStats, `
      <span class="text-violet-200">${mv.vivid_count} vivid</span>
      <span class="text-sky-200/80">${mv.blurred_count} fading</span>
      <span class="text-[#9a9eb0]">${mv.faded_count} archive</span>
    `);
  }

  // Flush Obsessions & Mind Shifts (full detail + compact bento preview)
  const dmn = snap.dmn;
  const dmnList = document.getElementById("dmnList");
  const dmnPrev = document.getElementById("mindObsessionsPreview");
  if (dmn) {
    const items = [...(dmn.active_threads || []), ...(dmn.evolved_threads || [])];
    if (dmnList) {
      const dmnHtml = items.length > 0
        ? items.slice(0, 6).map((item) => {
            const tag = item.status === "evolved" ? "Mind shifted" : `${Math.round(item.conviction * 100)}%`;
            const ago = formatRelativeTime(item.updated_at || item.created_at);
            return `
              <div class="py-3.5 first:pt-1 last:pb-0 space-y-1">
                <div class="flex items-center justify-between gap-2">
                  <span class="text-[#f4f2ff] font-semibold capitalize truncate">${escapeHtml(item.slug.replaceAll("-", " "))}</span>
                  <div class="flex items-center gap-2.5 shrink-0 text-[11px]">
                    ${ago ? `<span class="text-violet-200/55">${ago}</span>` : ""}
                    <span class="text-violet-200 font-medium tabular">${tag}</span>
                  </div>
                </div>
                <div class="text-[#c6c4dc] text-[12.5px] leading-relaxed">${escapeHtml(item.thesis)}</div>
              </div>`;
          }).join("")
        : `<div class="py-2 text-[12px] text-violet-200/60">No active obsessions yet.</div>`;
      setHtmlIfChanged(dmnList, dmnHtml);
    }
    if (dmnPrev) {
      const dmnPrevHtml = items.length > 0
        ? items.slice(0, 2).map((item) => {
            const pct = item.status === "evolved" ? 100 : Math.max(8, Math.min(100, Math.round((item.conviction || 0) * 100)));
            const tag = item.status === "evolved" ? "Shifted" : `${pct}%`;
            return `
              <div class="py-2.5 first:pt-0 last:pb-0 space-y-1.5">
                <div class="flex items-center justify-between gap-2">
                  <span class="text-[#f4f2ff] font-medium capitalize truncate">${escapeHtml(item.slug.replaceAll("-", " "))}</span>
                  <span class="text-[11px] text-violet-200/85 tabular shrink-0">${tag}</span>
                </div>
                <div class="w-full h-1 rounded-full bg-violet-300/15 overflow-hidden">
                  <div class="h-full rounded-full bg-gradient-to-r from-violet-400 to-sky-300" style="width:${pct}%"></div>
                </div>
              </div>`;
          }).join("")
        : `<div class="py-2 text-[12px] text-violet-200/60">No active obsessions yet.</div>`;
      setHtmlIfChanged(dmnPrev, dmnPrevHtml);
    }
  }

  if (snap.stories) {
    updateStoryRing(snap.stories);
  }

  // Only use legacy associative / working_memory counts as a fallback before the live Pattern Fabric loads,
  // otherwise two pollers fight over #valWorkMem / #valEngramsCount / #valVoicesCount and cause flicker!
  if (!liveVisualState.fabric) {
    const assoc = snap.associative;
    if (assoc) {
      const engEl = document.getElementById("valEngramsCount");
      const voiEl = document.getElementById("valVoicesCount");
      if (engEl) engEl.textContent = String(assoc.total_engrams ?? 0);
      if (voiEl) voiEl.textContent = String((assoc.known_speakers || []).length);
    }
    const wm = snap.working_memory;
    const valWmEl = document.getElementById("valWorkMem");
    if (wm && valWmEl) {
      const tokens = String(wm.active_topic || wm.emotional_climate || "Idle")
        .split(/\s*[·,]\s*/)
        .map((s) => s.trim())
        .filter(Boolean);
      const concise = tokens.slice(0, 2).join(", ") || "Idle";
      setTextWithFade(valWmEl, concise);
      valWmEl.title = tokens.join(", ");
    }
  }

  refreshWorldSenses();

  const mono = snap.monologue;
  if (mono) {
    import("./js/feeds.js").then((m) => m.seedThoughtsFromSnapshot(mono.recent_entries || []));
  }

  // Collapsible Recent Topics & Focus tray (click to explore, × to drop, form above to steer)
  const chipsEl = document.getElementById("interestsChips");
  const topicsLbl = document.getElementById("topicsBtnLabel");
  if (cur && chipsEl) {
    const topList = (cur.top_interests || []).slice(0, 10);
    if (topicsLbl) topicsLbl.textContent = topList.length ? `Topics (${topList.length})` : "Topics";
    const topicsSig = topList.map((i) => `${i.slug}:${i.topic}`).join("|");
    if (!isSameDomSig(chipsEl, topicsSig)) {
      chipsEl.innerHTML = "";
      for (const item of topList) {
        const wrap = document.createElement("span");
        wrap.className = "inline-flex items-center rounded-lg bg-[#181822] border border-white/[0.08] overflow-hidden";
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "px-2.5 py-1 text-[11.5px] text-[#d8dce8] hover:text-white hover:bg-white/[0.05] cursor-pointer transition-colors max-w-[240px] truncate";
        btn.textContent = item.topic;
        btn.title = `Explore ${item.topic}`;
        btn.addEventListener("click", () => runCuriosityForage(item.topic, null));
        const del = document.createElement("button");
        del.type = "button";
        del.className = "px-1.5 py-1 text-[11px] text-[#6e7280] hover:text-rose-300 hover:bg-rose-500/15 cursor-pointer transition-colors";
        del.textContent = "×";
        del.title = `Remove "${item.topic}"`;
        del.addEventListener("click", async (ev) => {
          ev.stopPropagation();
          try {
            await fetch(resolveHubAssetUrl(`/api/curiosity/interests/${encodeURIComponent(item.slug)}`), { method: "DELETE" });
            refreshSnapshot();
          } catch {}
        });
        wrap.appendChild(btn);
        wrap.appendChild(del);
        chipsEl.appendChild(wrap);
      }
    }
  }

  if (th) {
    const salSec = document.getElementById("salienceSection");
    const salList = document.getElementById("salienceList");
    const deltas = th.top_salience || [];
    if (salSec && salList) {
      if (deltas.length > 0) {
        salSec.classList.remove("hidden");
        const salHtml = deltas
          .map((d) => {
            const sign = d.z_score >= 0 ? "+" : "";
            return `<div class="py-2 flex items-center justify-between gap-2"><span class="text-[#d4d4d8] truncate" title="${escapeHtml(d.detail)}">${escapeHtml(d.label)}</span><span class="tabular font-mono text-[11px] text-sky-300 shrink-0">${sign}${d.z_score.toFixed(1)}σ</span></div>`;
          })
          .join("");
        setHtmlIfChanged(salList, salHtml);
      } else {
        salSec.classList.add("hidden");
      }
    }
  }

  // Seed Actions Audit from snapshot if not paginated yet
  if (Array.isArray(snap.recent_actions)) {
    import("./js/feeds.js").then((m) => m.seedActionsAuditFromSnapshot(snap.recent_actions));
  }

  const msgs = snap.chat_history || [];
  if (!isAnimatingBurst && msgs.length > 0) {
    let addedAny = false;
    for (const m of msgs) {
      const id = m.id != null ? Number(m.id) : null;
      if (id != null && (renderedMsgIds.has(id) || id <= lastRenderedMsgId)) {
        const existingNode = chatList.querySelector(`[data-msg-id="${id}"]`);
        const reactRow = existingNode?.querySelector('[data-reactions-row="1"]');
        if (reactRow) {
          renderMessageReactionsBar(
            reactRow,
            m.reactions || [],
            (emoji) => reactToDmMessage(id, emoji),
            m.role === "user"
          );
        }
        continue;
      }
      const trimmed = (m.content || "").trim();
      const optMatch = Array.from(chatList.querySelectorAll(`[data-optimistic="${m.role}"]`))
        .find((node) => (node.dataset.optimisticText || "") === trimmed);
      if (optMatch) {
        if (id != null) {
          // Replace optimistic node with fully interactive row (swipe-to-reply + reactions + quote)
          const hydrated = buildMessageElement(m.role, m.content, m.mode, m.proactive, m.timestamp, {
            msgId: id,
            replyPreview: m.reply_preview || null,
            reactions: m.reactions || [],
            onReply: setDmReplyTarget,
            onReact: reactToDmMessage,
          });
          optMatch.replaceWith(hydrated);
          renderedMsgIds.add(id);
          if (id > lastRenderedMsgId) lastRenderedMsgId = id;
          if (oldestRenderedMsgId === null || id < oldestRenderedMsgId) oldestRenderedMsgId = id;
        }
        continue;
      }
      appendMessage(m.role, m.content, m.mode, m.proactive, m.timestamp, {
        msgId: id,
        replyPreview: m.reply_preview || null,
        reactions: m.reactions || [],
        onReply: setDmReplyTarget,
        onReact: reactToDmMessage,
      });
      if (id != null) {
        renderedMsgIds.add(id);
        if (id > lastRenderedMsgId) lastRenderedMsgId = id;
        if (oldestRenderedMsgId === null || id < oldestRenderedMsgId) oldestRenderedMsgId = id;
      }
      if (m.proactive && lastRenderedMsgId > 0 && addedAny) speak(m.content);
      addedAny = true;
    }
    if (chatHasMoreOlder && oldestRenderedMsgId != null && oldestRenderedMsgId > 1) {
      chatLoadMoreBanner?.classList.remove("hidden");
    }
  }

  // Cross-device live typing indicator when iPhone (or another client) has a turn in flight
  const remoteThinking = !!snap.chat_in_flight && !activeWorkingEl;
  const remotePeekWrap = document.getElementById("composerPeekWrap");
  if (remoteThinking) {
    if (!remoteWorkingEl) {
      remoteWorkingEl = createImessageTypingRow();
      chatList.appendChild(remoteWorkingEl);
      chatScroll.scrollTop = chatScroll.scrollHeight;
    }
    if (remotePeekWrap) remotePeekWrap.classList.add("is-thinking");
  } else if (remoteWorkingEl) {
    remoteWorkingEl.remove();
    remoteWorkingEl = null;
    if (remotePeekWrap && !activeWorkingEl) remotePeekWrap.classList.remove("is-thinking");
  }
}

function setCorosSyncButtonsState(state, detail = "") {
  const btns = [document.getElementById("btnCorosSync")].filter(Boolean);
  const physSub = document.getElementById("physSubline");
  const setNote = document.getElementById("settingsCorosNote");
  const spinnerSvg = `<svg class="animate-spin w-3.5 h-3.5 text-sky-300" viewBox="0 0 24 24" fill="none"><circle class="opacity-25" cx="12" cy="12" r="10" stroke="currentColor" stroke-width="3"/><path class="opacity-90" fill="currentColor" d="M4 12a8 8 0 0 1 8-8v3a5 5 0 0 0-5 5H4Z"/></svg>`;
  const checkSvg = `<svg class="w-3.5 h-3.5 text-emerald-300" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><polyline points="4 10.5 8 14.5 16 6"/></svg>`;

  for (const btn of btns) {
    if (state === "busy") {
      btn.disabled = true;
      btn.innerHTML = `${spinnerSvg}<span>Syncing…</span>`;
    } else if (state === "done") {
      btn.disabled = false;
      btn.innerHTML = `${checkSvg}<span class="text-emerald-300">Synced</span>`;
    } else if (state === "error") {
      btn.disabled = false;
      btn.innerHTML = `<span class="text-rose-300">Sync failed</span>`;
    } else {
      btn.disabled = false;
      btn.textContent = "Sync";
    }
  }
  if (state === "done") {
    const msg = detail || "Synced just now";
    if (physSub) physSub.textContent = msg;
    if (setNote) setNote.textContent = msg;
  } else if (state === "error") {
    const msg = detail || "COROS sync failed — check credentials";
    if (physSub) physSub.textContent = msg;
    if (setNote) setNote.textContent = msg;
  }
}

async function triggerCorosSync() {
  clearTimeout(islandResetTimer);
  setCorosSyncButtonsState("busy");
  try {
    const snap = await invoke("sync_coros_now");
    renderSnapshot(snap);
    setCorosSyncButtonsState("done", "Synced just now");
    islandResetTimer = setTimeout(() => setCorosSyncButtonsState("rest"), 2400);
  } catch (err) {
    setCorosSyncButtonsState("error", `Sync failed: ${err}`);
    islandResetTimer = setTimeout(() => setCorosSyncButtonsState("rest"), 3500);
  }
}

document.getElementById("btnCorosSync")?.addEventListener("click", triggerCorosSync);
document.getElementById("btnExpandPlaylist")?.addEventListener("click", () => {
  playlistExpanded = !playlistExpanded;
  renderPlaylistTracklist(cachedPlaylistTracks);
});

plasticityToggle.addEventListener("click", async () => {
  try {
    const locked = await invoke("toggle_plasticity");
    plasticityToggle.setAttribute("aria-checked", String(!locked));
    plasticitySub.textContent = locked ? "Weights frozen" : "Weights open";
  } catch (_) {}
});

async function runDreamCycle() {
  showIsland("busy", "Dreaming…");
  try {
    const res = await invoke("trigger_sleep_cycle");
    appendMessage("assistant", `Dream cycle complete (${res.events_processed} events → ${res.dreams_path}).\n\n${res.preview}`, "Dream");
    showIsland("done", "Dream saved");
  } catch (err) {
    appendMessage("assistant", `Dream cycle failed: ${err}`);
    showIsland("rest", "Dream failed");
  }
}

async function runCuriosityForage(topic = null, mode = null) {
  const label = mode === "sandbox_tinker"
    ? (topic ? `Tinkering: ${topic}…` : "Tinkering in sandbox…")
    : mode === "visual_art"
      ? "Looking at art…"
      : mode === "revisit"
        ? "Revisiting older find…"
        : (topic ? `Exploring ${topic}…` : "Exploring curiosity…");
  showIsland("busy", label);
  try {
    const exp = await invoke("trigger_curiosity_forage", { topic, mode });
    const linkBit = exp.url ? ` ([open](${exp.url}))` : "";
    const imgBit = exp.image_url ? `\n\n![${exp.title}](${exp.image_url})` : "";
    const prefix = exp.mode === "sandbox_tinker"
      ? `Built **${exp.title}** in my sandbox${linkBit}.`
      : exp.mode === "visual_art"
        ? `Sat with **${exp.title}**${linkBit}.`
        : exp.mode === "revisit"
          ? `Came back to **${exp.title}**${linkBit}.`
          : `Read **${exp.title}**${linkBit}.`;
    appendMessage(
      "assistant",
      `${prefix}${imgBit}\n\n${exp.reflection}`,
      exp.mode === "sandbox_tinker" ? "Sandbox" : "Curiosity"
    );
    showIsland("done", exp.mode === "sandbox_tinker" ? "Sandbox ready" : "Find saved");
    refreshSnapshot();
  } catch (err) {
    appendMessage("assistant", `Curiosity dive skipped: ${err}`);
    showIsland("rest", "Explore skipped");
  }
}

let studioAnimRaf = null;
let studioAnimStart = performance.now();
const STUDIO_HUE_STOPS = [206, 188, 258, 308, 16, 206];
function sampleStudioUnisonHue(phase01) {
  const n = STUDIO_HUE_STOPS.length - 1;
  const scaled = (((phase01 % 1) + 1) % 1) * n;
  const i = Math.floor(scaled);
  const f = scaled - i;
  const s = f * f * (3 - 2 * f);
  let h0 = STUDIO_HUE_STOPS[i], h1 = STUDIO_HUE_STOPS[i + 1];
  let diff = h1 - h0;
  if (diff > 180) diff -= 360;
  if (diff < -180) diff += 360;
  return ((h0 + diff * s) % 360 + 360) % 360;
}

function renderStudioFlowFrame(now) {
  const card = document.getElementById("liveStudioCard");
  const bgC = document.getElementById("studioBgCanvas");
  const orbC = document.getElementById("studioOrbCanvas");
  if (!card || card.classList.contains("hidden") || !bgC || !orbC) {
    studioAnimRaf = null;
    return;
  }
  const t = (now - studioAnimStart) / 1000;
  const hue = sampleStudioUnisonHue((t / 28) % 1);
  card.style.setProperty("--flow-h", hue.toFixed(1));

  const bgCtx = bgC.getContext("2d");
  const w = bgC.width, h = bgC.height;
  bgCtx.clearRect(0, 0, w, h);
  bgCtx.save();
  bgCtx.globalCompositeOperation = "lighter";
  const cy = h * 0.77, amp = h * 0.21;
  const bloom = bgCtx.createRadialGradient(w * 0.5, cy, 8, w * 0.5, cy, w * 0.5);
  bloom.addColorStop(0, `hsla(${hue}, 96%, 62%, 0.28)`);
  bloom.addColorStop(0.45, `hsla(${hue}, 90%, 48%, 0.13)`);
  bloom.addColorStop(1, "rgba(0,0,0,0)");
  bgCtx.fillStyle = bloom;
  bgCtx.fillRect(0, 0, w, h);

  const cols = 82, rows = 12;
  for (let r = 0; r < rows; r++) {
    const rn = r / (rows - 1);
    const cw = Math.max(0, 1 - Math.abs(rn - 0.5) * 1.75);
    const l = 54 + 26 * cw;
    for (let c = 0; c < cols; c++) {
      const xn = c / (cols - 1);
      const env = Math.pow(Math.sin(xn * Math.PI), 1.6);
      const y = cy + (Math.sin(xn * 6.4 - t * 1.35 + rn * 1.32) * 0.74 + Math.cos(xn * 10.6 + t * 0.85 - rn * 2.3) * 0.15) * amp * env + (rn - 0.5) * amp * 1.18 * Math.sin(xn * 4.2 + t * 0.72) * env;
      bgCtx.fillStyle = `hsla(${hue}, 94%, ${l.toFixed(1)}%, ${((0.1 + 0.56 * env) * (0.35 + 0.65 * cw)).toFixed(3)})`;
      bgCtx.beginPath();
      bgCtx.arc(xn * w, y, 1.0 + 1.3 * env, 0, Math.PI * 2);
      bgCtx.fill();
    }
  }
  for (const s of [{ l: 76, a: 0.8, ph: 0, f: 6.2, amp: 0.9, lw: 2.1 }, { l: 64, a: 0.42, ph: 1.4, f: 5.0, amp: 0.72, lw: 1.5 }]) {
    bgCtx.beginPath();
    for (let i = 0; i <= 90; i++) {
      const xn = i / 90;
      const env = Math.pow(Math.sin(xn * Math.PI), 1.65);
      const y = cy + Math.sin(xn * s.f - t * 1.4 + s.ph) * amp * s.amp * env;
      if (i === 0) bgCtx.moveTo(xn * w, y); else bgCtx.lineTo(xn * w, y);
    }
    bgCtx.strokeStyle = `hsla(${hue}, 98%, ${s.l}%, ${s.a})`;
    bgCtx.lineWidth = s.lw;
    bgCtx.shadowColor = `hsla(${hue}, 100%, 66%, 0.85)`;
    bgCtx.shadowBlur = 15;
    bgCtx.stroke();
  }
  bgCtx.restore();

  const oCtx = orbC.getContext("2d");
  const os = orbC.width, ocx = os / 2, ocy = os / 2, orad = os * 0.44, subH = (hue + 18) % 360;
  oCtx.clearRect(0, 0, os, os);
  oCtx.save();
  oCtx.globalCompositeOperation = "lighter";
  const core = oCtx.createRadialGradient(ocx, ocy, 2, ocx, ocy, orad * 1.05);
  core.addColorStop(0, `hsla(${hue}, 100%, 72%, 0.34)`);
  core.addColorStop(0.55, `hsla(${subH}, 92%, 52%, 0.16)`);
  core.addColorStop(1, "rgba(0,0,0,0)");
  oCtx.fillStyle = core;
  oCtx.fillRect(0, 0, os, os);
  for (const p of [{ a: 2, b: 3, d: 0.4, rot: t * 0.65, h: hue, l: 72, al: 0.68, lw: os * 0.022 }, { a: 3, b: 2, d: 1.3, rot: -t * 0.5, h: subH, l: 64, al: 0.52, lw: os * 0.018 }]) {
    oCtx.save();
    oCtx.translate(ocx, ocy);
    oCtx.rotate(p.rot);
    oCtx.beginPath();
    const br = 0.78 + 0.14 * Math.sin(t * 1.5 + p.d);
    for (let i = 0; i <= 80; i++) {
      const th = (i / 80) * Math.PI * 2;
      const px = Math.sin(p.a * th + t * 0.75) * orad * 0.72 * br;
      const py = Math.sin(p.b * th + p.d) * orad * 0.72 * br;
      if (i === 0) oCtx.moveTo(px, py); else oCtx.lineTo(px, py);
    }
    oCtx.closePath();
    oCtx.strokeStyle = `hsla(${p.h}, 96%, ${p.l}%, ${p.al})`;
    oCtx.lineWidth = p.lw;
    oCtx.shadowColor = `hsla(${p.h}, 100%, 66%, 0.8)`;
    oCtx.shadowBlur = os * 0.08;
    oCtx.stroke();
    oCtx.restore();
  }
  for (let k = 0; k < 2; k++) {
    oCtx.beginPath();
    for (let i = 0; i <= 56; i++) {
      const u = i / 56;
      const x = (u * 2 - 1) * orad * 1.02 + ocx;
      const y = ocy + Math.sin(u * 6.8 - t * 1.9 + k * 2.1) * orad * (k === 0 ? 0.25 : 0.18) * Math.pow(Math.sin(u * Math.PI), 1.45);
      if (i === 0) oCtx.moveTo(x, y); else oCtx.lineTo(x, y);
    }
    oCtx.strokeStyle = `hsla(${k === 0 ? hue : subH}, 98%, ${k === 0 ? 80 : 68}%, ${k === 0 ? 0.88 : 0.56})`;
    oCtx.lineWidth = os * (k === 0 ? 0.025 : 0.018);
    oCtx.stroke();
  }
  oCtx.restore();

  studioAnimRaf = requestAnimationFrame(renderStudioFlowFrame);
}

function startStudioFlowAnimation() {
  if (!studioAnimRaf) studioAnimRaf = requestAnimationFrame(renderStudioFlowFrame);
}
function stopStudioFlowAnimation() {
  if (studioAnimRaf) {
    cancelAnimationFrame(studioAnimRaf);
    studioAnimRaf = null;
  }
}

const liveStudioCardEl = document.getElementById("liveStudioCard");
const studioExpandBtn = document.getElementById("studioExpandBtn");
const studioDrawer = document.getElementById("studioDrawer");
const studioWaveSpacer = document.getElementById("studioWaveSpacer");
function toggleStudioPeeking(e) {
  if (e && e.target.closest("#studioStopBtn")) return;
  if (!liveStudioCardEl || !studioDrawer) return;
  const nowPeeking = liveStudioCardEl.classList.toggle("is-peeking");
  studioDrawer.classList.toggle("hidden", nowPeeking);
  if (studioExpandBtn) studioExpandBtn.textContent = nowPeeking ? "▴" : "▾";
  if (studioWaveSpacer) studioWaveSpacer.classList.toggle("hidden", nowPeeking);
}
if (liveStudioCardEl) {
  liveStudioCardEl.addEventListener("click", toggleStudioPeeking);
}

const studioStopBtn = document.getElementById("studioStopBtn");
if (studioStopBtn) {
  studioStopBtn.addEventListener("click", async (e) => {
    e.stopPropagation();
    studioStopBtn.disabled = true;
    studioStopBtn.textContent = "Halting…";
    try {
      await fetch(resolveHubAssetUrl("/api/studio/stop"), { method: "POST" });
      refreshSnapshot();
    } catch (_) {}
    setTimeout(() => {
      studioStopBtn.disabled = false;
      studioStopBtn.textContent = "Halt build";
    }, 2500);
  });
}

// Chat scroll-up pagination
async function loadOlderChatMessages() {
  if (loadingOlderChat || !chatHasMoreOlder || oldestRenderedMsgId == null) return;
  loadingOlderChat = true;
  if (btnChatLoadOlder) btnChatLoadOlder.textContent = "Loading…";
  try {
    const res = await fetch(resolveHubAssetUrl(`/api/chat/messages?before_id=${oldestRenderedMsgId}&limit=40`));
    if (!res.ok) throw new Error(await res.text());
    const page = await res.json();
    const older = Array.isArray(page.messages) ? page.messages : [];
    chatHasMoreOlder = !!page.has_more;
    if (older.length > 0) {
      const prevScrollHeight = chatScroll.scrollHeight;
      const prevScrollTop = chatScroll.scrollTop;
      const frag = document.createDocumentFragment();
      let prevMs = null;
      for (const m of older) {
        const id = m.id != null ? Number(m.id) : null;
        if (id != null && renderedMsgIds.has(id)) continue;
        if (m.timestamp) {
          const d = new Date(m.timestamp);
          const ms = d.getTime();
          if (!Number.isNaN(ms) && (prevMs === null || Math.abs(ms - prevMs) >= 15 * 60 * 1000)) {
            const parts = formatImessageDivider(d);
            const sep = document.createElement("div");
            sep.className = "flex justify-center items-center gap-1 pt-3 pb-1 text-[11px] text-[#7a7a85] select-none";
            sep.innerHTML = `<span class="font-semibold">${parts.lead}</span><span>${parts.tail}</span>`;
            frag.appendChild(sep);
            prevMs = ms;
          }
        }
        const node = buildMessageElement(m.role, m.content, m.mode, m.proactive, m.timestamp, {
          msgId: id,
          replyPreview: m.reply_preview || null,
          reactions: m.reactions || [],
          onReply: setDmReplyTarget,
          onReact: reactToDmMessage,
        });
        frag.appendChild(node);
        if (id != null) {
          renderedMsgIds.add(id);
          if (oldestRenderedMsgId === null || id < oldestRenderedMsgId) oldestRenderedMsgId = id;
        }
      }
      chatList.insertBefore(frag, chatList.firstChild);
      chatScroll.scrollTop = prevScrollTop + (chatScroll.scrollHeight - prevScrollHeight);
    }
    if (!chatHasMoreOlder || older.length === 0) {
      chatLoadMoreBanner?.classList.add("hidden");
    }
  } catch (err) {
    console.error("loadOlderChatMessages failed:", err);
  } finally {
    loadingOlderChat = false;
    if (btnChatLoadOlder) btnChatLoadOlder.textContent = "Load older messages";
  }
}
btnChatLoadOlder?.addEventListener("click", loadOlderChatMessages);
chatScroll?.addEventListener("scroll", () => {
  if (chatScroll.scrollTop < 48 && chatHasMoreOlder && !loadingOlderChat && oldestRenderedMsgId != null && oldestRenderedMsgId > 1) {
    loadOlderChatMessages();
  }
});

const btnExploreNow = document.getElementById("btnExploreNow");
if (btnExploreNow) {
  btnExploreNow.addEventListener("click", () => runCuriosityForage(null, null));
}

let dmPendingReply = null;

function setDmReplyTarget(target) {
  dmPendingReply = target || null;
  const banner = document.getElementById("chatReplyBanner");
  const senderEl = document.getElementById("chatReplySender");
  const snipEl = document.getElementById("chatReplySnippet");
  if (!banner) return;
  if (!dmPendingReply) {
    banner.classList.add("hidden");
    return;
  }
  if (senderEl) senderEl.textContent = `Replying to ${dmPendingReply.sender || "message"}`;
  if (snipEl) snipEl.textContent = dmPendingReply.snippet || "";
  banner.classList.remove("hidden");
  textInput?.focus();
}

function clearDmReplyTarget() {
  setDmReplyTarget(null);
}

document.getElementById("btnClearChatReply")?.addEventListener("click", clearDmReplyTarget);

async function reactToDmMessage(msgId, emoji) {
  if (msgId == null || !emoji) return;
  try {
    const r = await fetch(resolveHubAssetUrl("/api/chat/react"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ message_id: Number(msgId), emoji }),
    });
    if (!r.ok) return;
    const data = await r.json();
    const row = chatList.querySelector(`[data-msg-id="${CSS.escape(String(msgId))}"]`);
    const reactBar = row?.querySelector('[data-reactions-row="1"]');
    if (reactBar && Array.isArray(data.reactions)) {
      renderMessageReactionsBar(
        reactBar,
        data.reactions,
        (em) => reactToDmMessage(msgId, em),
        row?.dataset.msgRole === "user"
      );
    }
  } catch {}
}

textForm.addEventListener("submit", async (e) => {
  e.preventDefault();
  if (textForm.classList.contains("is-busy")) return;
  const text = textInput.value.trim();
  const imagePayload = pendingImagePayload;
  const replyTarget = dmPendingReply;
  if (!text && !imagePayload) return;
  textInput.value = "";
  if (imagePayload) clearPendingImage();
  if (replyTarget) clearDmReplyTarget();

  if (!imagePayload && text === "/home") {
    fitPrompt();
    try {
      const t = await invoke("get_totem_status");
      if (!t.running) {
        appendMessage("assistant", `Totem hub is not reachable (${t.detail}). Start \`totemd\` on your Mac.`, "Home");
      } else {
        const devLines = (t.devices || []).map((d) => `- **${d.room ? `${d.room}/` : ""}${d.display_name || d.name}** — ${d.state}`).join("\n");
        const sceneBit = (t.scenes || []).length ? `\n\nScenes: ${t.scenes.join(", ")}` : "";
        appendMessage(
          "assistant",
          `Totem hub online at \`${t.hub_url}\` (${t.device_count} devices, ${t.room_count} rooms).\n\n${devLines || "_No devices added yet._"}${sceneBit}`,
          "Home"
        );
      }
    } catch (err) {
      appendMessage("assistant", `Totem status check failed: ${err}`, "Home");
    }
    return;
  }

  if (!imagePayload && (text === "/explore" || text.startsWith("/explore "))) {
    fitPrompt();
    const topic = text.slice("/explore".length).trim() || null;
    await runCuriosityForage(topic, null);
    return;
  }

  if (!imagePayload && (text === "/tinker" || text.startsWith("/tinker "))) {
    fitPrompt();
    const idea = text.slice("/tinker".length).trim() || null;
    await runCuriosityForage(idea, "sandbox_tinker");
    return;
  }

  if (!imagePayload && (text === "/art" || text.startsWith("/art "))) {
    fitPrompt();
    const topic = text.slice("/art".length).trim() || null;
    await runCuriosityForage(topic, "visual_art");
    return;
  }

  if (!imagePayload && text === "/revisit") {
    fitPrompt();
    await runCuriosityForage(null, "revisit");
    return;
  }

  if (!imagePayload && text === "/dream") {
    fitPrompt();
    await runDreamCycle();
    return;
  }

  if (!imagePayload && (text === "/notebook" || text === "/inner")) {
    fitPrompt();
    openFileDrawer("./data/inner_notebook.md");
    return;
  }

  if (!imagePayload && text === "/sync") {
    fitPrompt();
    await triggerCorosSync();
    return;
  }

  if (!imagePayload && text.startsWith("/note ")) {
    appendMessage("user", text);
    fitPrompt();
    try {
      const msg = await invoke("log_note", { note: text.slice(6) });
      appendMessage("assistant", msg, "Memory");
      refreshSnapshot();
    } catch (err) {
      appendMessage("assistant", `Failed to log note: ${err}`);
    }
    return;
  }

  // Render optimistic user message (with inline data-URL preview if sharing an image)
  if (imagePayload) {
    const optWrap = document.createElement("div");
    optWrap.dataset.optimisticImage = "1";
    optWrap.className = "group flex justify-end items-end gap-2";
    const col = document.createElement("div");
    col.className = "flex flex-col items-end gap-1.5 max-w-[82%]";
    const img = document.createElement("img");
    img.src = imagePayload.image_base64;
    img.alt = "Shared photo";
    img.className = "max-w-[240px] max-h-[240px] rounded-2xl object-cover border border-white/[0.12] shadow-md";
    col.appendChild(img);
    if (text) {
      const b = document.createElement("div");
      b.className = "user-bubble max-w-full whitespace-pre-wrap break-words";
      b.textContent = text;
      col.appendChild(b);
    }
    optWrap.appendChild(col);
    chatList.appendChild(optWrap);
    chatScroll.scrollTop = chatScroll.scrollHeight;
  } else {
    appendMessage("user", text, null, false, null, {
      optimistic: true,
      replyPreview: replyTarget || null,
    });
  }

  textForm.classList.add("is-busy");
  const peekWrap = document.getElementById("composerPeekWrap");
  if (peekWrap) peekWrap.classList.add("is-thinking");
  sendBtn.disabled = false;

  const workingEl = createImessageTypingRow();
  chatList.appendChild(workingEl);
  chatScroll.scrollTop = chatScroll.scrollHeight;
  activeWorkingEl = workingEl;

  try {
    let reply;
    if (imagePayload) {
      const resp = await fetch(resolveHubAssetUrl("/api/chat/image"), {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          image_base64: imagePayload.image_base64,
          mime_type: imagePayload.mime_type,
          caption: text || null,
          source: "desktop",
          reply_to_id: replyTarget ? Number(replyTarget.id) : null,
        }),
      });
      if (!resp.ok) throw new Error(await resp.text());
      const data = await resp.json();
      // Remove temporary optimistic preview so server canonical [[image:/gallery/...]] renders cleanly
      chatList.querySelectorAll('[data-optimistic-image="1"]').forEach((n) => n.remove());
      reply = data.reply;
    } else {
      reply = await invoke("send_message", {
        text,
        replyToId: replyTarget ? Number(replyTarget.id) : null,
      });
    }
    workingEl.remove();
    activeWorkingEl = null;
    const bubbles = Array.isArray(reply?.bubbles) && reply.bubbles.length > 0
      ? reply.bubbles
      : (reply?.text?.trim() ? [reply.text.trim()] : []);

    const hasRecentAssistantBubble = (txt) => {
      const target = (txt || "").trim();
      const nodes = Array.from(chatList.querySelectorAll('[data-msg-id]')).slice(-8);
      return nodes.some((n) => (n.dataset.msgRole === "assistant") && (n.dataset.msgRaw || "").trim() === target);
    };

    if (reply?.silent_closure || bubbles.length === 0) {
      // Silent closure
    } else if (bubbles.length === 1) {
      if (!hasRecentAssistantBubble(bubbles[0])) {
        appendMessage("assistant", bubbles[0], reply.policy?.mode, false, null, { optimistic: true });
      }
      speak(bubbles[0]);
    } else {
      isAnimatingBurst = true;
      try {
        if (!hasRecentAssistantBubble(bubbles[0])) {
          appendMessage("assistant", bubbles[0], reply.policy?.mode, false, null, { optimistic: true });
        }
        for (let i = 1; i < bubbles.length; i++) {
          if (hasRecentAssistantBubble(bubbles[i])) continue;
          const typingEl = createImessageTypingRow();
          chatList.appendChild(typingEl);
          chatScroll.scrollTop = chatScroll.scrollHeight;
          const delayMs = Math.min(2100, Math.max(950, 800 + bubbles[i].length * 14));
          await new Promise((r) => setTimeout(r, delayMs));
          typingEl.remove();
          appendMessage("assistant", bubbles[i], null, false, null, { optimistic: true });
        }
        speak(bubbles.join(" "));
      } finally {
        isAnimatingBurst = false;
      }
    }
    refreshSnapshot();
  } catch (err) {
    workingEl.remove();
    activeWorkingEl = null;
    chatList.querySelectorAll('[data-optimistic-image="1"]').forEach((n) => n.remove());
    appendMessage("assistant", `Error: ${err}`);
  } finally {
    textForm.classList.remove("is-busy");
    if (peekWrap) peekWrap.classList.remove("is-thinking");
    fitPrompt();
  }
});
