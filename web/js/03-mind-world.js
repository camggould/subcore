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
    const initial = (ident.name || "M").slice(0, 1).toUpperCase();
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
        if (steps.length > 0) {
          sEl.innerHTML = steps
            .map((st, idx) => {
              const isLive = idx === steps.length - 1;
              return `<div class="flex items-center gap-2.5"><span class="flow-step-pip ${isLive ? "live" : ""}"></span><span class="${isLive ? "text-[#f8f9fc] font-medium" : "text-[#dce2f4]/65"} truncate">${escapeHtml(st.phase)}</span></div>`;
            })
            .join("");
        } else {
          sEl.innerHTML = "";
        }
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
    if (vibeList && vibes.length > 0) {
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
              <div class="vibe-fill" style="width: ${Math.max(3, v.pct)}%; background: ${isTop ? vm.color : "rgba(255,255,255,0.22)"}"></div>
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

  if (prevEl) {
    prevEl.innerHTML = "";
    if (!cachedPlaylistTracks.length) {
      prevEl.innerHTML = `<div class="py-2 text-[12px] text-rose-200/60">No curated tracks yet.</div>`;
    } else {
      cachedPlaylistTracks.slice(0, 3).forEach((tr, i) => prevEl.appendChild(makeRow(tr, i, false)));
    }
  }
  if (dashPrevEl) {
    dashPrevEl.innerHTML = "";
    if (!cachedPlaylistTracks.length) {
      dashPrevEl.innerHTML = `<div class="py-2 text-[12px] text-rose-200/60">No curated tracks yet.</div>`;
    } else {
      cachedPlaylistTracks.slice(0, 3).forEach((tr, i) => dashPrevEl.appendChild(makeRow(tr, i, false)));
    }
  }
  if (fullEl) {
    fullEl.innerHTML = "";
    if (!cachedPlaylistTracks.length) {
      fullEl.innerHTML = `<div class="py-4 text-[12px] text-rose-200/60">No curated tracks yet.</div>`;
    } else {
      const limit = playlistExpanded ? cachedPlaylistTracks.length : 10;
      cachedPlaylistTracks.slice(0, limit).forEach((tr, i) => fullEl.appendChild(makeRow(tr, i, true)));
    }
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
    if (recArc && recPct != null) {
      recArc.setAttribute("stroke-dashoffset", String((88 * (1 - recPct / 100)).toFixed(1)));
      recArc.setAttribute("stroke", recPct >= 70 ? "#34d399" : recPct >= 40 ? "#38bdf8" : "#fb7185");
    }
    const stressEl = document.getElementById("valStress");
    const stressVal = t.stress_score != null ? Math.round(t.stress_score) : null;
    if (stressEl) stressEl.textContent = stressVal != null ? `${stressVal}` : "--";
    const stressBar = document.getElementById("stressBarFill");
    if (stressBar && stressVal != null) {
      stressBar.style.width = `${Math.max(6, Math.min(100, stressVal))}%`;
    }
    const sleepHrs = t.sleep_hours != null ? ` (${t.sleep_hours.toFixed(1)}h)` : "";
    const sleepEl = document.getElementById("valSleep");
    if (sleepEl) sleepEl.textContent = t.sleep_score != null ? `${Math.round(t.sleep_score)}${sleepHrs}` : "--";
    const sleepBar = document.getElementById("sleepBarFill");
    if (sleepBar && t.sleep_score != null) {
      sleepBar.style.width = `${Math.max(6, Math.min(100, Math.round(t.sleep_score)))}%`;
    }
    const focusEl = document.getElementById("valFocus");
    const focusStreakEl = document.getElementById("valFocusStreak");
    const focusIconSlot = document.getElementById("macFocusIconSlot");
    if (focusEl) focusEl.textContent = t.mac_app_category || "Idle";
    if (focusStreakEl) {
      const mins = p ? Math.round(p.focus_streak_min) : 0;
      focusStreakEl.textContent = mins > 0 ? `${mins}m streak` : "Active now";
    }
    if (focusIconSlot) focusIconSlot.innerHTML = renderMacFocusIcon(t.mac_app_category);

    const wkEl = document.getElementById("workoutSummary");
    if (wkEl && t.last_workout_summary) {
      wkEl.innerHTML = renderWorkoutShowcase(t.last_workout_summary);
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
    if (solarArtSlot) solarArtSlot.innerHTML = renderSolarIllustration(th.solar_phase, th.solar_elevation_deg);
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
        sp.style.background = lit ? auraColor : "rgba(255,255,255,0.16)";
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
      drivesEl.innerHTML = tiles.map((r) => `
        <div class="min-w-0 space-y-1.5">
          <div class="text-[11px] text-[#9aa0b4] truncate">${r.label}</div>
          <div class="text-[15px] font-semibold text-[#f4f6fa] tabular leading-none">${r.val}</div>
          <div class="w-full h-1 rounded-full bg-white/[0.10] overflow-hidden">
            <div class="h-full rounded-full transition-all duration-300" style="width:${Math.max(4, r.pct)}%;background:${r.color}"></div>
          </div>
        </div>
      `).join("");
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
      endoStripEl.innerHTML = hormones.map((h) => `
        <div class="min-w-0 space-y-1">
          <div class="flex items-center justify-between gap-1 text-[10.5px]">
            <span class="text-[#8a8fa4]">${h.label}</span>
            <span class="text-[#d4d8e6] tabular font-medium">${h.pct}%</span>
          </div>
          <div class="w-full h-[3px] rounded-full bg-white/[0.08] overflow-hidden">
            <div class="h-full rounded-full transition-all duration-500" style="width:${Math.max(5, h.pct)}%;background:${h.color};box-shadow:0 0 8px ${h.color}88"></div>
          </div>
        </div>
      `).join("");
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
    mvGrid.innerHTML = `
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
    `;
  }
  const vitBar = document.getElementById("mindVitalityBar");
  const vitStats = document.getElementById("mindVitalityStats");
  if (mv && vitBar && vitStats) {
    const total = Math.max(1, (mv.vivid_count || 0) + (mv.blurred_count || 0) + (mv.faded_count || 0));
    const vPct = ((mv.vivid_count || 0) / total) * 100;
    const bPct = ((mv.blurred_count || 0) / total) * 100;
    const fPct = ((mv.faded_count || 0) / total) * 100;
    vitBar.innerHTML = `
      ${vPct > 0 ? `<div class="h-full rounded-full bg-violet-400" style="width:${Math.max(2, vPct).toFixed(1)}%"></div>` : ""}
      ${bPct > 0 ? `<div class="h-full rounded-full bg-sky-400/80" style="width:${Math.max(2, bPct).toFixed(1)}%"></div>` : ""}
      ${fPct > 0 ? `<div class="h-full rounded-full bg-white/25" style="width:${Math.max(2, fPct).toFixed(1)}%"></div>` : ""}
    `;
    vitStats.innerHTML = `
      <span class="text-violet-200">${mv.vivid_count} vivid</span>
      <span class="text-sky-200/80">${mv.blurred_count} fading</span>
      <span class="text-[#9a9eb0]">${mv.faded_count} archive</span>
    `;
  }

  // Flush Obsessions & Mind Shifts (full detail + compact bento preview)
  const dmn = snap.dmn;
  const dmnList = document.getElementById("dmnList");
  const dmnPrev = document.getElementById("mindObsessionsPreview");
  if (dmn) {
    const items = [...(dmn.active_threads || []), ...(dmn.evolved_threads || [])];
    if (dmnList) {
      if (items.length > 0) {
        dmnList.innerHTML = items.slice(0, 6).map((item) => {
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
        }).join("");
      } else {
        dmnList.innerHTML = `<div class="py-2 text-[12px] text-violet-200/60">No active obsessions yet.</div>`;
      }
    }
    if (dmnPrev) {
      if (items.length > 0) {
        dmnPrev.innerHTML = items.slice(0, 2).map((item) => {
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
        }).join("");
      } else {
        dmnPrev.innerHTML = `<div class="py-2 text-[12px] text-violet-200/60">No active obsessions yet.</div>`;
      }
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
  if (mono && !thoughtsPaginated) {
    renderThoughtsEntries(mono.recent_entries || [], false);
  }

  // Collapsible Recent Topics tray (clickable buttons to trigger exploration!)
  const chipsEl = document.getElementById("interestsChips");
  const topicsLbl = document.getElementById("topicsBtnLabel");
  if (cur && chipsEl) {
    const topList = (cur.top_interests || []).slice(0, 8);
    if (topicsLbl) topicsLbl.textContent = topList.length ? `Topics (${topList.length})` : "Topics";
    chipsEl.innerHTML = "";
    for (const item of topList) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "ui-btn text-[11.5px] py-1 px-2.5";
      btn.textContent = item.topic;
      btn.title = `Explore ${item.topic}`;
      btn.addEventListener("click", () => runCuriosityForage(item.topic, null));
      chipsEl.appendChild(btn);
    }
  }

  if (th) {
    const salSec = document.getElementById("salienceSection");
    const salList = document.getElementById("salienceList");
    const deltas = th.top_salience || [];
    if (salSec && salList) {
      if (deltas.length > 0) {
        salSec.classList.remove("hidden");
        salList.innerHTML = "";
        for (const d of deltas) {
          const row = document.createElement("div");
          row.className = "py-2 flex items-center justify-between gap-2";
          const sign = d.z_score >= 0 ? "+" : "";
          row.innerHTML = `<span class="text-[#d4d4d8] truncate" title="${escapeHtml(d.detail)}">${escapeHtml(d.label)}</span><span class="tabular font-mono text-[11px] text-sky-300 shrink-0">${sign}${d.z_score.toFixed(1)}σ</span>`;
          salList.appendChild(row);
        }
      } else {
        salSec.classList.add("hidden");
      }
    }
  }

  // Seed Actions Audit from snapshot if not paginated yet
  if (Array.isArray(snap.recent_actions) && !actionsPaginated) {
    renderActionsAuditEntries(snap.recent_actions, false);
  }

  const msgs = snap.chat_history || [];
  if (!isAnimatingBurst && msgs.length > 0) {
    let addedAny = false;
    for (const m of msgs) {
      const id = m.id != null ? Number(m.id) : null;
      if (id != null && (renderedMsgIds.has(id) || id <= lastRenderedMsgId)) {
        continue;
      }
      const trimmed = (m.content || "").trim();
      const optMatch = Array.from(chatList.querySelectorAll(`[data-optimistic="${m.role}"]`))
        .find((node) => (node.dataset.optimisticText || "") === trimmed);
      if (optMatch) {
        optMatch.removeAttribute("data-optimistic");
        optMatch.removeAttribute("data-optimistic-text");
        if (id != null) {
          optMatch.dataset.msgId = String(id);
          renderedMsgIds.add(id);
          if (id > lastRenderedMsgId) lastRenderedMsgId = id;
          if (oldestRenderedMsgId === null || id < oldestRenderedMsgId) oldestRenderedMsgId = id;
        }
        continue;
      }
      appendMessage(m.role, m.content, m.mode, m.proactive, m.timestamp, { msgId: id });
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
  const btns = [
    document.getElementById("btnCorosSync"),
    document.getElementById("btnSettingsCorosSync"),
  ].filter(Boolean);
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
      btn.textContent = btn.id === "btnSettingsCorosSync" ? "Sync Now" : "Sync COROS";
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
document.getElementById("btnSettingsCorosSync")?.addEventListener("click", triggerCorosSync);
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
        const node = buildMessageElement(m.role, m.content, m.mode, m.proactive, m.timestamp, { msgId: id });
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

textForm.addEventListener("submit", async (e) => {
  e.preventDefault();
  if (textForm.classList.contains("is-busy")) return;
  const text = textInput.value.trim();
  const imagePayload = pendingImagePayload;
  if (!text && !imagePayload) return;
  textInput.value = "";
  if (imagePayload) clearPendingImage();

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

  if (!imagePayload && (text === "/scratchpad" || text === "/persona")) {
    fitPrompt();
    openFileDrawer("./data/persona_memory.md");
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
    appendMessage("user", text, null, false, null, { optimistic: true });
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
        }),
      });
      if (!resp.ok) throw new Error(await resp.text());
      const data = await resp.json();
      // Remove temporary optimistic preview so server canonical [[image:/gallery/...]] renders cleanly
      chatList.querySelectorAll('[data-optimistic-image="1"]').forEach((n) => n.remove());
      reply = data.reply;
    } else {
      reply = await invoke("send_message", { text });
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

async function refreshSnapshot() {
  try {
    const snap = await invoke("get_snapshot");
    renderSnapshot(snap);
    fetchFabricSnapshot();
  } catch (err) {
    console.error("refreshSnapshot failed:", err);
  }
}

async function fetchFabricSnapshot() {
  try {
    const r = await fetch(resolveHubAssetUrl("/api/fabric"));
    if (!r.ok) return;
    const fab = await r.json();
    liveVisualState.fabric = fab;
    renderFabricViews(fab);
  } catch {}
}

function setTextWithFade(el, nextText) {
  if (!el) return;
  const clean = String(nextText ?? "").trim() || "--";
  const prev = el.dataset.fadeText;
  if (prev === clean) return;
  el.dataset.fadeText = clean;
  if (!prev || prev === "--") {
    el.textContent = clean;
    el.style.opacity = "1";
    return;
  }
  if (el._fadeTimer) clearTimeout(el._fadeTimer);
  el.style.opacity = "0";
  el._fadeTimer = setTimeout(() => {
    el.textContent = clean;
    el.style.opacity = "1";
    el._fadeTimer = null;
  }, 190);
}

function renderFabricViews(fab) {
  if (!fab) return;
  const ticker = document.getElementById("brainTicker");
  if (ticker && fab.felt_line) setTextWithFade(ticker, fab.felt_line);
  const fp = document.getElementById("fabricFootprintLabel");
  if (fp) fp.textContent = `${fab.memory_kb || 0} KB`;
  const cellsEl = document.getElementById("valEngramsCount");
  if (cellsEl) cellsEl.textContent = `${fab.cell_count} / ${fab.capacity}`;
  const synEl = document.getElementById("valVoicesCount");
  if (synEl) synEl.textContent = String(fab.edge_count ?? 0);
  const focusEl = document.getElementById("valWorkMem");
  if (focusEl && Array.isArray(fab.cells) && fab.cells.length > 0) {
    const top = fab.cells.find((c) => c.kind !== "person") || fab.cells[0];
    const nextFocus = top ? top.label : "Settled";
    setTextWithFade(focusEl, nextFocus);
    focusEl.title = nextFocus;
  }

  // Mind Bento Previews + Drill-In Fabric Detail
  const horSumEl = document.getElementById("fabricHorizonSummary");
  const horTenEl = document.getElementById("fabricHorizonTension");
  const horBeatsEl = document.getElementById("fabricHorizonBeats");
  const hor = fab.day_horizon;
  if (horSumEl) horSumEl.textContent = hor?.summary || "No forward day simulation yet.";
  if (horTenEl) horTenEl.textContent = hor?.anchor_tension ? `${Math.round(hor.anchor_tension * 100)}% open pull` : "";
  const beats = hor?.beats || [];
  if (horBeatsEl) {
    horBeatsEl.innerHTML = beats.map((b) => `
      <div class="py-1 space-y-0.5">
        <div class="text-[11px] text-[#8a8e9c]">${escapeHtml(b.window)}</div>
        <div class="text-[12.5px] font-medium text-[#eef0f6] leading-snug">${escapeHtml(b.label)}</div>
        <div class="text-[11px] text-sky-300/80 tabular">${Math.round((b.energy_est || 0) * 100)}% energy</div>
      </div>
    `).join("");
  }
  const miniPullEl = document.getElementById("mindHorizonPull");
  if (miniPullEl) miniPullEl.textContent = hor?.anchor_tension ? `${Math.round(hor.anchor_tension * 100)}% pull` : "";
  const miniBarsEl = document.getElementById("mindHorizonMiniBars");
  if (miniBarsEl) {
    if (beats.length > 0) {
      miniBarsEl.innerHTML = beats.slice(0, 4).map((b) => {
        const pct = Math.max(14, Math.min(100, Math.round((b.energy_est || 0.2) * 100)));
        const shortWin = String(b.window || "").split(/\s+/)[0] || "";
        return `
          <div class="flex flex-col items-center justify-end h-full gap-1.5 min-w-0">
            <div class="w-full flex-1 flex items-end">
              <div class="w-full rounded-t-md bg-gradient-to-t from-sky-500/35 via-sky-400/65 to-violet-300/85 transition-all" style="height:${pct}%"></div>
            </div>
            <span class="text-[10.5px] text-[#7c8090] truncate w-full text-center">${escapeHtml(shortWin)}</span>
          </div>`;
      }).join("");
    } else {
      miniBarsEl.innerHTML = `<div class="col-span-4 text-[12px] text-[#7a7a85] self-center">Waiting for day rhythm…</div>`;
    }
  }
  const tens = fab.open_tensions || [];
  const miniHorLine = document.getElementById("mindHorizonPreviewLine");
  if (miniHorLine) {
    miniHorLine.textContent = tens.length > 0
      ? `${tens.length} open ${tens.length === 1 ? "tension" : "tensions"} — ${tens[0].label}`
      : (hor?.summary || "No unresolved tensions.");
  }

  const tenListEl = document.getElementById("fabricTensionsList");
  if (tenListEl) {
    tenListEl.innerHTML = tens.length === 0
      ? `<div class="py-2 text-[#7a7a85]">No multi-day unresolved tensions orbiting yet.</div>`
      : tens.map((c) => `
          <div class="py-2.5 flex items-center justify-between gap-3 cursor-pointer hover:bg-white/[0.02] rounded-lg px-1" onclick="openFabricCellModal(${c.id})">
            <div class="text-[#eef0f6] leading-snug">${escapeHtml(c.label)}</div>
            <span class="text-[11.5px] text-amber-300 tabular shrink-0">${Math.round((c.tension || 0) * 100)}%</span>
          </div>
        `).join("");
  }

  const intents = fab.armed_intentions || [];
  const skills = fab.myelinated_skills || [];
  const intCountEl = document.getElementById("mindIntentionsCount");
  const skCountEl = document.getElementById("mindSkillsCount");
  const skPrevEl = document.getElementById("mindSkillsPreview");
  if (intCountEl) intCountEl.textContent = String(intents.length);
  if (skCountEl) skCountEl.textContent = String(skills.length);
  if (skPrevEl) {
    if (skills.length > 0) skPrevEl.textContent = skills[0].motor?.target || skills[0].label;
    else if (intents.length > 0) skPrevEl.textContent = intents[0].label;
    else skPrevEl.textContent = "No armed promises or graduated skills yet.";
  }

  const intEl = document.getElementById("fabricIntentionsList");
  if (intEl) {
    intEl.innerHTML = intents.length === 0
      ? `<div class="py-2 text-[#7a7a85]">No armed cue intentions right now.</div>`
      : intents.map((c) => `
          <div class="py-2.5 flex items-start justify-between gap-3">
            <div class="min-w-0">
              <div class="text-[#eef0f6] leading-snug">${escapeHtml(c.label)}</div>
              <div class="text-[11px] text-[#8a8e9c] mt-0.5">Armed ${escapeHtml(c.age_label)}</div>
            </div>
            <button type="button" class="ui-btn shrink-0" onclick="forgetFabricCell(${c.id})">Let go</button>
          </div>
        `).join("");
  }

  const skEl = document.getElementById("fabricSkillsList");
  if (skEl) {
    skEl.innerHTML = skills.length === 0
      ? `<div class="py-2 text-[#7a7a85]">No myelinated Studio tools graduated yet.</div>`
      : skills.map((c) => `
          <div class="py-2.5 flex items-start justify-between gap-3">
            <div class="min-w-0">
              <div class="text-emerald-300 font-medium">${escapeHtml(c.motor?.target || c.label)}</div>
              <div class="text-[12px] text-[#b4b9c8] leading-snug mt-0.5">${escapeHtml(c.label)}</div>
            </div>
            <button type="button" class="ui-btn shrink-0" onclick="openFabricCellModal(${c.id})">Inspect</button>
          </div>
        `).join("");
  }

  const people = fab.people_clusters || [];
  const pplChipsEl = document.getElementById("mindPeopleChips");
  if (pplChipsEl) {
    pplChipsEl.innerHTML = people.length === 0
      ? `<span class="text-[12px] text-[#7a7a85]">Relational map forming…</span>`
      : people.slice(0, 6).map((p) => {
          const tone = p.valence >= 0.25
            ? "bg-amber-400/12 border-amber-300/28 text-amber-100"
            : p.valence <= -0.2
              ? "bg-rose-400/12 border-rose-300/28 text-rose-100"
              : "bg-sky-400/12 border-sky-300/25 text-sky-100";
          return `<span class="px-2.5 py-1 rounded-full text-[11.5px] font-medium border ${tone} truncate max-w-[150px]">${escapeHtml(p.label)}</span>`;
        }).join("");
  }

  const pplEl = document.getElementById("fabricPeopleList");
  if (pplEl) {
    pplEl.innerHTML = people.length === 0
      ? `<div class="py-2 text-[#7a7a85]">No relational clusters formed yet.</div>`
      : people.map((p) => {
          const warmth = p.valence >= 0.25 ? "warm" : p.valence <= -0.2 ? "guarded" : "neutral";
          const nbCount = (p.neighbors || []).length;
          return `
            <div class="py-2.5 flex items-center justify-between gap-3 cursor-pointer hover:bg-white/[0.02] rounded-lg px-1" onclick="openFabricCellModal(${p.id})">
              <div class="min-w-0">
                <div class="text-[#eef0f6] font-medium">${escapeHtml(p.label)}</div>
                <div class="text-[11px] text-[#8a8e9c] mt-0.5">${nbCount} linked memories, ${warmth} posture</div>
              </div>
              <span class="text-[11.5px] text-sky-300 tabular">${Math.round((p.myelination || 0) * 100)}%</span>
            </div>
          `;
        }).join("");
  }

  const pull = fab.taste_pull || [];
  const stale = fab.taste_satiated || [];
  const tasteBarEl = document.getElementById("mindTasteBar");
  const tasteSumEl = document.getElementById("mindTasteSummary");
  if (tasteBarEl && tasteSumEl) {
    const tot = Math.max(1, pull.length + stale.length);
    const pullPct = (pull.length / tot) * 100;
    const stalePct = (stale.length / tot) * 100;
    tasteBarEl.innerHTML = `
      ${pull.length ? `<div class="h-full rounded-full bg-amber-400/85" style="width:${Math.max(8, pullPct).toFixed(1)}%"></div>` : ""}
      ${stale.length ? `<div class="h-full rounded-full bg-white/20" style="width:${Math.max(8, stalePct).toFixed(1)}%"></div>` : ""}
    `;
    tasteSumEl.innerHTML = `
      <span class="text-amber-300/90">${pull.length} pulling in</span>
      <span>${stale.length} satiated</span>
    `;
  }

  const tasteEl = document.getElementById("fabricTasteList");
  if (tasteEl) {
    const rows = [];
    for (const t of pull.slice(0, 6)) {
      rows.push(`
        <div class="py-2 flex items-center justify-between gap-3 cursor-pointer hover:bg-white/[0.02] rounded-lg px-1" onclick="openFabricCellModal(${t.id})">
          <div class="text-[#dfe3ee] leading-snug">${escapeHtml(t.label)}</div>
          <span class="text-[11px] text-amber-300 shrink-0">Pulling in</span>
        </div>
      `);
    }
    for (const s of stale.slice(0, 4)) {
      rows.push(`
        <div class="py-2 flex items-center justify-between gap-3 cursor-pointer hover:bg-white/[0.02] rounded-lg px-1" onclick="openFabricCellModal(${s.id})">
          <div class="text-[#8a8e9c] leading-snug">${escapeHtml(s.label)}</div>
          <span class="text-[11px] text-[#7a7a85] shrink-0">Satiated</span>
        </div>
      `);
    }
    tasteEl.innerHTML = rows.length ? rows.join("") : `<div class="py-2 text-[#7a7a85]">Taste gravity still forming.</div>`;
  }

  const bridges = fab.rem_bridges || [];
  const remCountEl = document.getElementById("mindRemCount");
  const remPrevEl = document.getElementById("mindRemPreview");
  if (remCountEl) remCountEl.textContent = String(bridges.length);
  if (remPrevEl) {
    remPrevEl.textContent = bridges.length > 0
      ? bridges[0].insight
      : "No bridges yet — press Dream or let quiet sleep run.";
  }

  const remEl = document.getElementById("fabricRemList");
  if (remEl) {
    remEl.innerHTML = bridges.length === 0
      ? `<div class="py-2 text-[#7a7a85]">No overnight REM bridges yet. Press Dream or let quiet sleep run overnight.</div>`
      : bridges.map((b) => `
          <div class="py-3 space-y-1">
            <div class="text-[13px] text-[#eef0f6] leading-snug">${escapeHtml(b.insight)}</div>
            <div class="text-[11.5px] text-violet-300/80 leading-snug">Bridged "${escapeHtml(b.parent_a_label)}" with "${escapeHtml(b.parent_b_label)}"</div>
          </div>
        `).join("");
  }
}

function ensureFabricCellModal() {
  let modal = document.getElementById("fabricCellModal");
  if (modal) return modal;
  modal = document.createElement("div");
  modal.id = "fabricCellModal";
  modal.className = "hidden fixed inset-0 z-50 bg-black/70 backdrop-blur-sm flex items-center justify-center p-4";
  modal.innerHTML = `
    <div class="w-full max-w-md rounded-2xl bg-[#111218]/95 border border-white/[0.10] shadow-2xl p-5 space-y-4">
      <div class="flex items-start justify-between gap-3">
        <div class="min-w-0">
          <div id="fcModalKind" class="text-[11.5px] text-sky-300 capitalize"></div>
          <h3 id="fcModalTitle" class="text-[15px] font-semibold text-[#f4f4f8] leading-snug mt-0.5"></h3>
        </div>
        <button type="button" id="fcModalClose" class="ui-btn shrink-0">Close</button>
      </div>
      <div id="fcModalBars" class="grid grid-cols-2 gap-3 text-[11.5px]"></div>
      <div id="fcModalMotor" class="hidden text-[12.5px] text-emerald-300 border-l-2 border-emerald-400/50 pl-3 py-0.5"></div>
      <div id="fcModalNeighbors" class="space-y-1.5 pt-2 border-t border-white/[0.07]"></div>
      <div class="flex items-center justify-between pt-2 border-t border-white/[0.07]">
        <span id="fcModalMeta" class="text-[11.5px] text-[#8a8e9c]"></span>
        <button type="button" id="fcModalForget" class="ui-btn text-rose-300">Let go</button>
      </div>
    </div>
  `;
  modal.addEventListener("click", (e) => {
    if (e.target === modal) modal.classList.add("hidden");
  });
  document.body.appendChild(modal);
  modal.querySelector("#fcModalClose")?.addEventListener("click", () => modal.classList.add("hidden"));
  return modal;
}

window.forgetFabricCell = async function(cellId) {
  try {
    await fetch(resolveHubAssetUrl("/api/fabric/forget"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ cell_id: cellId }),
    });
    document.getElementById("fabricCellModal")?.classList.add("hidden");
    await fetchFabricSnapshot();
  } catch {}
};

function renderSoundscapeState(ss) {
  if (!ss) return;
  const tog = document.getElementById("toggleAmbientSoundscape");
  const lbl = document.getElementById("soundscapeToggleLabel");
  const cue = document.getElementById("soundscapeCueText");
  const badge = document.getElementById("soundscapeIconBadge");
  const glow = document.getElementById("soundscapeAmbientGlow");
  if (tog) tog.checked = Boolean(ss.enabled);
  if (lbl) lbl.textContent = ss.enabled ? "On" : "Off";
  if (cue) cue.textContent = ss.last_error ? "Unavailable" : (ss.enabled ? (ss.texture_cue || "Listening") : "Off");
  document.getElementById("btnSoundscapeSample")?.classList.toggle("hidden", !ss.enabled);
  if (badge) {
    badge.className = ss.enabled
      ? "w-8 h-8 rounded-xl bg-violet-500/18 border border-violet-400/35 text-violet-300 flex items-center justify-center shrink-0"
      : "w-8 h-8 rounded-xl bg-white/[0.05] border border-white/[0.09] text-[#7a7e8c] flex items-center justify-center shrink-0";
  }
  if (glow) glow.style.opacity = ss.enabled ? "0.42" : "0.12";
  const lowPct = Math.max(0, Math.min(100, Math.round((ss.band_low || 0) * 100)));
  const midPct = Math.max(0, Math.min(100, Math.round((ss.band_mid || 0) * 100)));
  const highPct = Math.max(0, Math.min(100, Math.round((ss.band_high || 0) * 100)));
  const low = document.getElementById("ssLowVal");
  const mid = document.getElementById("ssMidVal");
  const high = document.getElementById("ssHighVal");
  if (low) low.textContent = ss.enabled ? `${lowPct}%` : "--";
  if (mid) mid.textContent = ss.enabled ? `${midPct}%` : "--";
  if (high) high.textContent = ss.enabled ? `${highPct}%` : "--";
  const setBar = (id, pct) => {
    const el = document.getElementById(id);
    if (!el) return;
    el.style.height = ss.enabled ? `${Math.max(14, pct)}%` : "14%";
    el.style.opacity = ss.enabled ? "0.92" : "0.22";
  };
  setBar("ssLowBar", lowPct);
  setBar("ssMidBar", midPct);
  setBar("ssHighBar", highPct);
}

async function fetchSoundscapeState() {
  try {
    const r = await fetch(resolveHubAssetUrl("/api/soundscape"));
    if (r.ok) renderSoundscapeState(await r.json());
  } catch {}
}

document.getElementById("toggleAmbientSoundscape")?.addEventListener("change", async (e) => {
  try {
    const r = await fetch(resolveHubAssetUrl("/api/soundscape/toggle"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ enabled: Boolean(e.target.checked) }),
    });
    if (r.ok) renderSoundscapeState(await r.json());
  } catch {}
});

document.getElementById("btnSoundscapeSample")?.addEventListener("click", async (e) => {
  const btn = e.currentTarget;
  btn.disabled = true;
  btn.textContent = "Listening…";
  try {
    await fetch(resolveHubAssetUrl("/api/soundscape/sample"), { method: "POST" });
    await fetchSoundscapeState();
  } catch {}
  btn.disabled = false;
  btn.textContent = "Listen";
});
fetchSoundscapeState();

window.openFabricCellModal = function(cellId) {
  const fab = liveVisualState.fabric;
  if (!fab || !Array.isArray(fab.cells)) return;
  const cell = fab.cells.find((c) => c.id === cellId)
    || (fab.armed_intentions || []).find((c) => c.id === cellId)
    || (fab.myelinated_skills || []).find((c) => c.id === cellId)
    || (fab.people_clusters || []).find((c) => c.id === cellId);
  if (!cell) return;
  const modal = ensureFabricCellModal();
  modal.querySelector("#fcModalKind").textContent = `${cell.kind} pattern (${cell.age_label})`;
  modal.querySelector("#fcModalTitle").textContent = cell.label;
  const bar = (label, pct, color) => `
    <div>
      <div class="flex justify-between text-[#9aa0b4]"><span>${label}</span><span class="tabular text-[#eef0f6]">${Math.round(pct)}%</span></div>
      <div class="h-1.5 rounded-full bg-white/[0.07] mt-1 overflow-hidden"><div class="h-full rounded-full ${color}" style="width:${Math.max(4, Math.min(100, Math.round(pct)))}%"></div></div>
    </div>
  `;
  const valPct = ((cell.valence + 1) * 0.5) * 100;
  const valColor = cell.valence >= 0.15 ? "bg-amber-400" : cell.valence <= -0.15 ? "bg-rose-400" : "bg-sky-400";
  modal.querySelector("#fcModalBars").innerHTML =
    bar("Vitality", (cell.vitality || 0) * 100, "bg-sky-400") +
    bar("Myelination", (cell.myelination || 0) * 100, "bg-emerald-400") +
    bar("Emotional Charge", valPct, valColor) +
    bar("Satiation", (cell.adaptation || 0) * 100, "bg-violet-400");

  const motorEl = modal.querySelector("#fcModalMotor");
  if (cell.motor && cell.motor.payload) {
    motorEl.classList.remove("hidden");
    motorEl.textContent = `${cell.motor.kind}: ${cell.motor.payload}`;
  } else {
    motorEl.classList.add("hidden");
  }

  const nbEl = modal.querySelector("#fcModalNeighbors");
  const nbs = cell.neighbors || [];
  nbEl.innerHTML = nbs.length === 0
    ? `<div class="text-[12px] text-[#7a7a85]">No strong synaptic neighbors yet.</div>`
    : `<div class="text-[11px] text-[#8a8e9c]">Connected memories</div>` + nbs.map((n) => `
        <button type="button" onclick="openFabricCellModal(${n.id})" class="w-full text-left py-1.5 px-2 rounded-lg hover:bg-white/[0.05] flex items-center justify-between gap-2 text-[12px] text-[#d8dce8] cursor-pointer">
          <span class="leading-snug">${escapeHtml(n.label)}</span>
          <span class="text-[11px] text-[#8a8e9c] tabular shrink-0">${Math.round(n.weight * 100)}%</span>
        </button>
      `).join("");

  modal.querySelector("#fcModalMeta").textContent = `Fired ${cell.fire_count} times across ${cell.distinct_days} days`;
  modal.querySelector("#fcModalForget").onclick = () => window.forgetFabricCell(cell.id);
  modal.classList.remove("hidden");
};

document.getElementById("btnFabricProject")?.addEventListener("click", async (e) => {
  const btn = e.currentTarget;
  btn.disabled = true;
  btn.textContent = "…";
  try {
    await fetch(resolveHubAssetUrl("/api/fabric/project"), { method: "POST" });
    await fetchFabricSnapshot();
  } catch {}
  btn.disabled = false;
  btn.textContent = "Project";
});

document.getElementById("btnFabricRem")?.addEventListener("click", async (e) => {
  const btn = e.currentTarget;
  btn.disabled = true;
  btn.textContent = "…";
  try {
    await fetch(resolveHubAssetUrl("/api/fabric/rem"), { method: "POST" });
    await fetchFabricSnapshot();
  } catch {}
  btn.disabled = false;
  btn.textContent = "Dream";
});

document.getElementById("brainConstellationCanvas")?.addEventListener("click", (e) => {
  const pts = liveVisualState.fabricProjected || [];
  if (!pts.length) return;
  const rect = e.currentTarget.getBoundingClientRect();
  const mx = e.clientX - rect.left;
  const my = e.clientY - rect.top;
  let best = null;
  let bestD2 = 22 * 22;
  for (const p of pts) {
    const dx = p.x - mx, dy = p.y - my;
    const d2 = dx * dx + dy * dy;
    if (d2 < bestD2) {
      bestD2 = d2;
      best = p.cell;
    }
  }
  if (best) window.openFabricCellModal(best.id);
});

const settingsBtn = document.getElementById("settingsBtn");
const settingsModal = document.getElementById("settingsModal");
const settingsCloseBtn = document.getElementById("settingsCloseBtn");
const checkinsList = document.getElementById("checkinsList");
const checkinCountBadge = document.getElementById("checkinCountBadge");
const addCheckinForm = document.getElementById("addCheckinForm");

async function loadCheckins() {
  try {
    const items = await invoke("list_checkins");
    const activeCount = items.filter((c) => c.enabled).length;
    checkinCountBadge.textContent = `${activeCount}/${items.length} on`;
    checkinsList.innerHTML = "";
    for (const item of items) {
      const card = document.createElement("div");
      card.className = "rounded-xl bg-[#16161c] border border-white/[0.06] p-3.5 space-y-2";

      const top = document.createElement("div");
      top.className = "flex items-center justify-between gap-2";

      const meta = document.createElement("div");
      meta.className = "min-w-0";
      const kindLabel = item.kind === "daily" ? `Daily at ${item.trigger_key}` : `Trigger: ${item.trigger_key.replaceAll("_", " ")}`;
      meta.innerHTML = `<div class="text-[13px] font-medium text-[#f0f0f2] truncate">${item.label}</div><div class="text-[11px] text-[#7a7a85]">${kindLabel}</div>`;

      const right = document.createElement("div");
      right.className = "flex items-center gap-2 shrink-0";

      if (item.kind === "daily") {
        const timeInput = document.createElement("input");
        timeInput.type = "time";
        timeInput.value = item.trigger_key;
        timeInput.className = "bg-[#0e0e13] border border-white/[0.08] rounded-md px-1.5 py-0.5 text-[11.5px] text-[#e4e4e7] tabular";
        timeInput.addEventListener("change", async () => {
          await invoke("upsert_checkin", { checkin: { ...item, trigger_key: timeInput.value } });
          loadCheckins();
        });
        right.appendChild(timeInput);
      }

      const sw = document.createElement("button");
      sw.type = "button";
      sw.className = "dh-toggle dh-toggle-sm";
      sw.setAttribute("role", "switch");
      sw.setAttribute("aria-checked", String(item.enabled));
      sw.innerHTML = "<span></span>";
      sw.addEventListener("click", async () => {
        const next = !item.enabled;
        await invoke("upsert_checkin", { checkin: { ...item, enabled: next } });
        loadCheckins();
      });
      right.appendChild(sw);

      if (item.kind === "daily" && item.id != null) {
        const del = document.createElement("button");
        del.type = "button";
        del.className = "text-[11px] text-[#6e6e77] hover:text-rose-400 px-1 cursor-pointer";
        del.textContent = "✕";
        del.title = "Delete check-in";
        del.addEventListener("click", async () => {
          await invoke("delete_checkin", { id: item.id });
          loadCheckins();
        });
        right.appendChild(del);
      }

      top.appendChild(meta);
      top.appendChild(right);

      const promptEl = document.createElement("p");
      promptEl.className = "text-[11.5px] text-[#9a9aa3] leading-snug";
      promptEl.textContent = item.prompt;

      card.appendChild(top);
      card.appendChild(promptEl);
      checkinsList.appendChild(card);
    }
  } catch (_) {}
}

const SETTINGS_TITLES = {
  setup: "Setup & Config",
  appearance: "Appearance",
  checkins: "Check-ins",
  shortcuts: "Connections & Shortcuts",
  learning: "Adaptive Learning",
};

function setSettingsTab(which) {
  const target = SETTINGS_TITLES[which] ? which : "appearance";
  const titleEl = document.getElementById("settingsSectionTitle");
  if (titleEl) titleEl.textContent = SETTINGS_TITLES[target];
  document.querySelectorAll("[data-settings-panel]").forEach((p) => {
    p.classList.toggle("hidden", p.dataset.settingsPanel !== target);
  });
  document.querySelectorAll(".settings-nav-btn").forEach((btn) => {
    const active = btn.dataset.settingsTab === target;
    btn.className = active
      ? "settings-nav-btn w-full text-left px-3 py-2 rounded-xl text-[12.5px] font-medium bg-[#1a1a24] text-[#f4f4f6] cursor-pointer"
      : "settings-nav-btn w-full text-left px-3 py-2 rounded-xl text-[12.5px] font-medium text-[#8a8a94] hover:text-[#e4e4e7] cursor-pointer";
  });
  if (target === "setup") loadHubConfig();
  if (target === "checkins") loadCheckins();
  if (target === "shortcuts") loadIosIngestSettings();
}
document.querySelectorAll(".settings-nav-btn").forEach((btn) => {
  btn.addEventListener("click", () => setSettingsTab(btn.dataset.settingsTab));
});

async function loadIosIngestSettings() {
  const inp = document.getElementById("iosIngestTokenInput");
  const badge = document.getElementById("iosTokenSourceBadge");
  try {
    const r = await fetch(resolveHubAssetUrl("/api/settings/ios-ingest"));
    if (!r.ok) return;
    const data = await r.json();
    if (inp) inp.value = data.token || "";
    if (badge) {
      badge.textContent = data.source === "app"
        ? "Saved in Mac app"
        : data.source === "env"
          ? "Loaded from .env"
          : "Not required (open Tailnet)";
    }
  } catch (_) {}
}

function flashIosTokenStatus(msg) {
  const el = document.getElementById("iosTokenStatusMsg");
  if (!el) return;
  el.textContent = msg;
  el.classList.remove("hidden");
  setTimeout(() => el.classList.add("hidden"), 2600);
}

document.getElementById("btnGenIosToken")?.addEventListener("click", async () => {
  try {
    const r = await fetch(resolveHubAssetUrl("/api/settings/ios-ingest"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ generate: true }),
    });
    if (!r.ok) return;
    const data = await r.json();
    const inp = document.getElementById("iosIngestTokenInput");
    if (inp) inp.value = data.token || "";
    await loadIosIngestSettings();
    try { await navigator.clipboard?.writeText(data.token || ""); } catch (_) {}
    flashIosTokenStatus("Generated, saved, and copied to clipboard.");
  } catch (_) {}
});

document.getElementById("btnSaveIosToken")?.addEventListener("click", async () => {
  const inp = document.getElementById("iosIngestTokenInput");
  const token = inp ? inp.value.trim() : "";
  try {
    const r = await fetch(resolveHubAssetUrl("/api/settings/ios-ingest"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ token }),
    });
    if (!r.ok) return;
    await loadIosIngestSettings();
    flashIosTokenStatus(token ? "Token saved — active immediately." : "Token cleared.");
  } catch (_) {}
});

document.getElementById("btnCopyShortcutsJson")?.addEventListener("click", async (e) => {
  const btn = e.currentTarget;
  const sample = document.getElementById("shortcutsJsonSample")?.textContent || "";
  try {
    await navigator.clipboard?.writeText(sample);
    btn.textContent = "Copied";
    setTimeout(() => { btn.textContent = "Copy"; }, 1400);
  } catch (_) {}
});

// Dedicated Smart Home Settings Modal (custom light names + autonomic habits)
const smartHomeModal = document.getElementById("smartHomeModal");
const smartHomeCloseBtn = document.getElementById("smartHomeCloseBtn");
document.getElementById("btnOpenSmartHomeSettings")?.addEventListener("click", () => {
  smartHomeModal?.classList.remove("hidden");
  loadTotemStatus();
  refreshWorldSenses(true);
});
smartHomeCloseBtn?.addEventListener("click", () => smartHomeModal?.classList.add("hidden"));
smartHomeModal?.addEventListener("click", (e) => {
  if (e.target === smartHomeModal) smartHomeModal.classList.add("hidden");
});

async function loadTotemStatus() {
  const badge = document.getElementById("totemBadge");
  const devList = document.getElementById("totemDevicesList");
  const scnList = document.getElementById("totemScenesList");
  if (!badge || !devList || !scnList) return;
  try {
    const t = await invoke("get_totem_status");
    if (t.running) {
      badge.textContent = `${t.device_count} online`;
      badge.className = "text-[11px] text-emerald-300";
    } else {
      badge.textContent = t.installed ? "Offline" : "Not installed";
      badge.className = "text-[11px] text-amber-300";
    }
    devList.innerHTML = "";
    for (const d of (t.devices || []).slice(0, 12)) {
      const targetName = d.room ? `${d.room}/${d.name}` : d.name;
      const isOn = String(d.state || "").toLowerCase().startsWith("on");
      const currentLabel = d.display_name || d.name;
      const row = document.createElement("div");
      row.className = "rounded-xl bg-[#101016] border border-white/[0.07] p-2.5 flex items-center gap-2";

      const toggleBtn = document.createElement("button");
      toggleBtn.type = "button";
      toggleBtn.className = isOn
        ? "w-8 h-8 rounded-lg bg-amber-400/20 border border-amber-400/40 text-amber-300 text-[12px] flex items-center justify-center cursor-pointer shrink-0"
        : "w-8 h-8 rounded-lg bg-[#1a1a24] border border-white/[0.08] text-[#7a7a85] text-[12px] flex items-center justify-center cursor-pointer shrink-0";
      toggleBtn.textContent = isOn ? "☀" : "○";
      toggleBtn.title = `Toggle ${currentLabel}`;
      toggleBtn.addEventListener("click", async () => {
        try {
          await invoke("trigger_totem_action", {
            action: isOn ? "off" : "on",
            target: targetName,
            reason: "Smart home modal tap",
          });
          loadTotemStatus();
          loadHubTotemDevices();
        } catch (_) {}
      });

      const nameInput = document.createElement("input");
      nameInput.type = "text";
      nameInput.value = currentLabel;
      nameInput.placeholder = d.name;
      nameInput.className = "flex-1 min-w-0 bg-[#171720] border border-white/[0.08] rounded-lg px-2.5 py-1.5 text-[12.5px] text-[#f0f0f2] focus:outline-none focus:border-[#3b76ff]";

      const saveBtn = document.createElement("button");
      saveBtn.type = "button";
      saveBtn.className = "px-2.5 py-1.5 rounded-lg bg-[#1f2230] hover:bg-[#2a2f44] border border-white/[0.08] text-[11.5px] text-[#d4e0ff] cursor-pointer shrink-0";
      saveBtn.textContent = "Save";
      saveBtn.addEventListener("click", async () => {
        const alias = nameInput.value.trim();
        saveBtn.textContent = "…";
        try {
          const r = await fetch(resolveHubAssetUrl("/api/actuators/totem/rename"), {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ device_name: d.name, alias }),
          });
          if (!r.ok) throw new Error(await r.text());
          saveBtn.textContent = "Saved";
          setTimeout(() => { saveBtn.textContent = "Save"; }, 1200);
          loadHubTotemDevices();
        } catch (_) {
          saveBtn.textContent = "Error";
          setTimeout(() => { saveBtn.textContent = "Save"; }, 1500);
        }
      });

      row.appendChild(toggleBtn);
      row.appendChild(nameInput);
      row.appendChild(saveBtn);
      devList.appendChild(row);
    }
    if (!(t.devices || []).length) {
      devList.innerHTML = `<div class="text-[12px] text-[#7a7a85]">${escapeHtml(t.detail || "No lights discovered.")}</div>`;
    }
    scnList.innerHTML = "";
    for (const s of (t.scenes || []).slice(0, 8)) {
      const chip = document.createElement("button");
      chip.type = "button";
      chip.className = "px-2.5 py-1 rounded-full bg-[#1a1a24] hover:bg-[#232333] border border-white/[0.08] text-[11px] text-[#c7d7ff] cursor-pointer";
      chip.textContent = s;
      chip.addEventListener("click", async () => {
        try {
          await invoke("trigger_totem_action", { action: "scene", target: s, reason: "Smart home scene tap" });
          loadTotemStatus();
          loadHubTotemDevices();
        } catch (_) {}
      });
      scnList.appendChild(chip);
    }
  } catch (err) {
    badge.textContent = "Error";
    devList.innerHTML = `<div class="text-[12px] text-rose-400">${escapeHtml(String(err))}</div>`;
  }
}

document.getElementById("btnTotemRefresh")?.addEventListener("click", loadTotemStatus);

let expandedLightName = null;
const LIGHT_COLOR_PRESETS = [
  { label: "Amber", hex: "#ffa64d" },
  { label: "Sunset", hex: "#ff7640" },
  { label: "Coral", hex: "#ff605c" },
  { label: "Rose", hex: "#f472b6" },
  { label: "Violet", hex: "#8b5cf6" },
  { label: "Cobalt", hex: "#3b82f6" },
  { label: "Cyan", hex: "#22d3ee" },
  { label: "Mint", hex: "#34d399" },
];
const LIGHT_TEMP_PRESETS = [
  { label: "2200K", value: "2200" },
  { label: "2700K", value: "2700" },
  { label: "3800K", value: "3800" },
  { label: "5000K", value: "5000" },
];

function lightIndicatorColor(d, isOn) {
  if (!isOn) return "rgba(148, 163, 184, 0.30)";
  if (d.hue != null && (d.saturation == null || d.saturation > 0.15)) {
    return `hsl(${Math.round(d.hue)}, 90%, 62%)`;
  }
  const k = d.color_temp_kelvin || 3000;
  if (k <= 2600) return "#ff9f43";
  if (k <= 3400) return "#fbbf24";
  if (k >= 4600) return "#93c5fd";
  return "#fde68a";
}

async function loadHubTotemDevices() {
  const badge = document.getElementById("hubTotemBadge");
  const grid = document.getElementById("hubTotemDevices");
  if (!badge || !grid) return;
  try {
    const t = await invoke("get_totem_status");
    badge.textContent = t.running ? `${t.device_count} online` : "Offline";
    badge.className = t.running ? "text-[11px] text-emerald-300" : "text-[11px] text-amber-300";
    grid.innerHTML = "";
    for (const d of (t.devices || []).slice(0, 8)) {
      const targetName = d.room ? `${d.room}/${d.name}` : d.name;
      const label = d.display_name || d.name;
      const isOn = d.on != null ? !!d.on : String(d.state || "").toLowerCase().startsWith("on");
      const brightness = d.brightness != null ? Math.max(5, Math.min(100, Number(d.brightness))) : (isOn ? 100 : 50);
      const glowCol = lightIndicatorColor(d, isOn);
      const isExpanded = expandedLightName === d.name;

      const tile = document.createElement("div");
      tile.className = (isExpanded ? "col-span-2 " : "") + (isOn
        ? "rounded-xl bg-[#181822] border border-amber-400/30 transition-all overflow-hidden"
        : "rounded-xl bg-[#14141b] border border-white/[0.07] transition-all overflow-hidden");

      const header = document.createElement("div");
      header.className = "px-3 py-2.5 flex items-center justify-between gap-2 cursor-pointer hover:bg-white/[0.03] transition-colors";
      header.addEventListener("click", () => {
        expandedLightName = expandedLightName === d.name ? null : d.name;
        loadHubTotemDevices();
      });

      const left = document.createElement("div");
      left.className = "flex items-center gap-2.5 min-w-0";
      left.innerHTML = `
        <span class="w-3 h-3 rounded-full shrink-0" style="background:${glowCol};${isOn ? `box-shadow:0 0 10px ${glowCol}` : ""}"></span>
        <div class="min-w-0">
          <div class="font-medium text-[#f0f0f2] truncate">${escapeHtml(label)}</div>
          <div class="text-[11px] text-[#7a7a88] truncate">${escapeHtml(d.room || "Room")}</div>
        </div>`;

      const right = document.createElement("div");
      right.className = "flex items-center gap-2 shrink-0";
      const stLabel = document.createElement("span");
      stLabel.className = isOn ? "text-[11px] text-amber-200 tabular" : "text-[11px] text-[#6e6e7a]";
      stLabel.textContent = isOn ? `${brightness}%` : "Off";

      const pwrBtn = document.createElement("button");
      pwrBtn.type = "button";
      pwrBtn.title = isOn ? `Turn off ${label}` : `Turn on ${label}`;
      pwrBtn.className = isOn
        ? "w-7 h-7 rounded-lg bg-amber-400/20 hover:bg-amber-400/32 border border-amber-300/40 text-amber-200 flex items-center justify-center cursor-pointer"
        : "w-7 h-7 rounded-lg bg-white/[0.05] hover:bg-white/[0.11] border border-white/[0.09] text-[#8a8e9c] flex items-center justify-center cursor-pointer";
      pwrBtn.innerHTML = `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"><path d="M18.36 6.64a9 9 0 1 1-12.73 0"/><line x1="12" y1="2" x2="12" y2="12"/></svg>`;
      pwrBtn.addEventListener("click", async (e) => {
        e.stopPropagation();
        try {
          await invoke("trigger_totem_action", { action: isOn ? "off" : "on", target: targetName, reason: "Hub tap" });
          loadHubTotemDevices();
        } catch (_) {}
      });

      right.appendChild(stLabel);
      right.appendChild(pwrBtn);
      header.appendChild(left);
      header.appendChild(right);
      tile.appendChild(header);

      if (isExpanded) {
        const panel = document.createElement("div");
        panel.className = "px-3.5 pb-3.5 pt-2.5 border-t border-white/[0.07] space-y-3";

        // Brightness slider
        const brRow = document.createElement("div");
        brRow.className = "space-y-1.5";
        const brTop = document.createElement("div");
        brTop.className = "flex items-center justify-between text-[11px]";
        const brVal = document.createElement("span");
        brVal.className = "text-amber-200 font-medium tabular";
        brVal.textContent = `${brightness}%`;
        brTop.innerHTML = `<span class="text-[#8a8e9c]">Brightness</span>`;
        brTop.appendChild(brVal);

        const slider = document.createElement("input");
        slider.type = "range";
        slider.min = "5";
        slider.max = "100";
        slider.value = String(brightness);
        slider.className = "light-range w-full";
        slider.addEventListener("input", () => {
          brVal.textContent = `${slider.value}%`;
        });
        slider.addEventListener("change", async () => {
          try {
            await invoke("trigger_totem_action", {
              action: "set",
              target: targetName,
              setting: "brightness",
              value: String(slider.value),
              reason: "Dimmer slider",
            });
            loadHubTotemDevices();
          } catch (_) {}
        });
        brRow.appendChild(brTop);
        brRow.appendChild(slider);
        panel.appendChild(brRow);

        // Color temperature presets
        const tempRow = document.createElement("div");
        tempRow.className = "flex items-center justify-between gap-2";
        tempRow.innerHTML = `<span class="text-[11px] text-[#8a8e9c] shrink-0">Warmth</span>`;
        const tempBtns = document.createElement("div");
        tempBtns.className = "flex items-center gap-1.5 flex-wrap justify-end";
        for (const tp of LIGHT_TEMP_PRESETS) {
          const tb = document.createElement("button");
          tb.type = "button";
          tb.className = "ui-btn px-2 py-0.5 text-[11px] tabular";
          tb.textContent = tp.label;
          tb.addEventListener("click", async () => {
            try {
              await invoke("trigger_totem_action", {
                action: "set",
                target: targetName,
                setting: "color-temp",
                value: tp.value,
                reason: "Warmth preset",
              });
              loadHubTotemDevices();
            } catch (_) {}
          });
          tempBtns.appendChild(tb);
        }
        tempRow.appendChild(tempBtns);
        panel.appendChild(tempRow);

        // RGB color swatches + custom picker
        const colRow = document.createElement("div");
        colRow.className = "flex items-center justify-between gap-2";
        colRow.innerHTML = `<span class="text-[11px] text-[#8a8e9c] shrink-0">Color</span>`;
        const swatches = document.createElement("div");
        swatches.className = "flex items-center gap-1.5 flex-wrap justify-end";
        for (const sw of LIGHT_COLOR_PRESETS) {
          const sb = document.createElement("button");
          sb.type = "button";
          sb.title = sw.label;
          sb.className = "w-5 h-5 rounded-full border border-white/25 hover:scale-110 transition-transform cursor-pointer";
          sb.style.background = sw.hex;
          sb.addEventListener("click", async () => {
            try {
              await invoke("trigger_totem_action", {
                action: "set",
                target: targetName,
                setting: "color",
                value: sw.hex,
                reason: `Color preset (${sw.label})`,
              });
              loadHubTotemDevices();
            } catch (_) {}
          });
          swatches.appendChild(sb);
        }
        const customPicker = document.createElement("input");
        customPicker.type = "color";
        customPicker.value = "#ffa64d";
        customPicker.title = "Custom light color";
        customPicker.className = "w-6 h-5 rounded border border-white/20 bg-transparent cursor-pointer";
        customPicker.addEventListener("change", async () => {
          try {
            await invoke("trigger_totem_action", {
              action: "set",
              target: targetName,
              setting: "color",
              value: customPicker.value,
              reason: "Custom color picker",
            });
            loadHubTotemDevices();
          } catch (_) {}
        });
        swatches.appendChild(customPicker);
        colRow.appendChild(swatches);
        panel.appendChild(colRow);

        tile.appendChild(panel);
      }

      grid.appendChild(tile);
    }
    if (!(t.devices || []).length) {
      const rawDetail = String(t.detail || "").trim();
      const looksRawErr = !t.running
        || rawDetail.startsWith("{")
        || rawDetail.startsWith("[")
        || /error|refused|connect|timed out|failed|unavailable|offline|exit status|not running/i.test(rawDetail);
      const cleanMsg = looksRawErr
        ? "Smart home bridge offline"
        : (rawDetail || "No lights paired");
      grid.innerHTML = `<div class="col-span-2 py-2 text-[12px] text-[#7a7a85]">${escapeHtml(cleanMsg)}</div>`;
    }
  } catch (_) {
    badge.textContent = "Offline";
    badge.className = "text-[11px] text-[#7a7a85]";
    grid.innerHTML = `<div class="col-span-2 py-2 text-[12px] text-[#7a7a85]">Smart home bridge offline</div>`;
  }
}

document.getElementById("btnDmnDrift")?.addEventListener("click", async () => {
  const btn = document.getElementById("btnDmnDrift");
  if (btn) btn.textContent = "…";
  try {
    await fetch(resolveHubAssetUrl("/api/dmn/wander"), { method: "POST" });
    await refreshSnapshot();
  } catch (_) {}
  if (btn) btn.textContent = "Drift";
});

settingsBtn?.addEventListener("click", () => openSettingsModal("appearance"));
settingsCloseBtn?.addEventListener("click", () => settingsModal.classList.add("hidden"));
settingsModal?.addEventListener("click", (e) => {
  if (e.target === settingsModal) settingsModal.classList.add("hidden");
});

// ---- Mind Tab: Paginated Private Thoughts & Actions Audit ----
let thoughtsEntries = [];
let thoughtsOldestId = null;
let thoughtsHasMore = false;
let thoughtsPaginated = false;

function renderThoughtsEntries(entries, append = false) {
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
    monoList.innerHTML = `<div class="py-4 text-[12.5px] text-[#6e6e77]">Quiet inner pocket — click Think to peek inside.</div>`;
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
    monoList.innerHTML = thoughtsEntries.map((e) => {
      const ic = thoughtIconMeta(e);
      const ago = formatRelativeTime(e.timestamp);
      return `
        <div class="py-3.5 first:pt-1 flex items-start gap-3">
          <span title="${escapeHtml(ic.title)}" class="w-7 h-7 rounded-lg border flex items-center justify-center shrink-0 mt-0.5 ${ic.cls}">${ic.svg}</span>
          <div class="flex-1 min-w-0 text-[#d8dae4] leading-relaxed">${escapeHtml(e.content)}</div>
          <span class="text-[11px] text-[#7a7a88] shrink-0 pt-1 tabular">${ago || ""}</span>
        </div>`;
    }).join("");
  }
  if (moreBtn) {
    moreBtn.classList.toggle("hidden", !thoughtsHasMore && thoughtsEntries.length < 4);
  }
  const prevThoughts = document.getElementById("mindThoughtsPreview");
  if (prevThoughts) {
    if (thoughtsEntries.length === 0) {
      prevThoughts.innerHTML = `<div class="py-2 text-[12px] text-[#7a7a85]">Quiet right now.</div>`;
    } else {
      prevThoughts.innerHTML = thoughtsEntries.slice(0, 2).map((e) => {
        const ago = formatRelativeTime(e.timestamp);
        return `
          <div class="py-2.5 first:pt-0 last:pb-0 flex items-start justify-between gap-3">
            <div class="text-[#cfd3df] leading-snug line-clamp-2 min-w-0">${escapeHtml(e.content)}</div>
            <span class="text-[11px] text-[#7a7a88] shrink-0 tabular pt-0.5">${ago || ""}</span>
          </div>`;
      }).join("");
    }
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
function ensureThoughtsLoaded() {
  if (!thoughtsPaginated) loadThoughtsPage(null);
}
document.getElementById("btnLoadMoreThoughts")?.addEventListener("click", () => {
  loadThoughtsPage(thoughtsOldestId);
});

let actionsEntries = [];
let actionsOldestId = null;
let actionsHasMore = false;
let actionsPaginated = false;

function renderActionsAuditEntries(entries, append = false) {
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
    list.innerHTML = `<div class="py-4 text-[12.5px] text-[#6e6e77]">No autonomous actions recorded yet.</div>`;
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
    list.innerHTML = actionsEntries.map((a) => {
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
    }).join("");
  }
  if (moreBtn) {
    moreBtn.classList.toggle("hidden", !actionsHasMore && actionsEntries.length < 6);
  }
  const prevActions = document.getElementById("mindActionsPreview");
  if (prevActions) {
    if (actionsEntries.length === 0) {
      prevActions.innerHTML = `<div class="py-2 text-[12px] text-[#7a7a85]">No recent actions.</div>`;
    } else {
      prevActions.innerHTML = actionsEntries.slice(0, 3).map((a) => {
        const ago = formatRelativeTime(a.timestamp);
        return `
          <div class="py-2 first:pt-0 last:pb-0 flex items-center justify-between gap-3">
            <span class="text-[#cfd3df] truncate min-w-0">${escapeHtml(a.summary)}</span>
            <span class="text-[11px] text-[#7a7a88] shrink-0 tabular">${ago || ""}</span>
          </div>`;
      }).join("");
    }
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
function ensureActionsAuditLoaded() {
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

function ensureWorldCategoryLoaded(cat) {
  if (worldCategoryState[cat] && !worldCategoryState[cat].loaded) {
    loadWorldCategoryPage(cat, true);
  }
}

document.getElementById("btnLoadMoreNews")?.addEventListener("click", () => loadWorldCategoryPage("news", false));
document.getElementById("btnLoadMoreBuilding")?.addEventListener("click", () => loadWorldCategoryPage("building", false));

addCheckinForm.addEventListener("submit", async (e) => {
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
  addCheckinForm.reset();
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
function connectBrainStream() {
  if (activeBrainEventSource) {
    try { activeBrainEventSource.close(); } catch {}
    activeBrainEventSource = null;
  }
  fetch(resolveHubAssetUrl("/api/brain/activations"))
    .then((r) => (r.ok ? r.json() : []))
    .then((list) => {
      if (Array.isArray(list) && list.length > 0) pulseBrainNode(list[0]);
    })
    .catch(() => {});
  if (typeof EventSource === "undefined") return;
  try {
    const es = new EventSource(resolveHubAssetUrl("/api/brain/stream"));
    activeBrainEventSource = es;
    es.addEventListener("activation", (msg) => {
      try {
        const ev = JSON.parse(msg.data);
        if (ev && ev.organ === "chat_sync") {
          refreshSnapshot();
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
  btn.disabled = true;
  btn.textContent = "…";
  try {
    await fetch(resolveHubAssetUrl("/api/monologue/think"), { method: "POST" });
    await loadThoughtsPage(null);
    await refreshSnapshot();
  } catch {}
  btn.disabled = false;
  btn.textContent = "Think";
});
