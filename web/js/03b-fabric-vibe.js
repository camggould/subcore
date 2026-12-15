async function refreshSnapshot() {
  const reqAgentId = typeof activeAgentId === "string" ? activeAgentId : null;
  try {
    const snap = await invoke("get_snapshot");
    if (reqAgentId && typeof activeAgentId === "string" && activeAgentId !== reqAgentId) return;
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
    setHtmlIfChanged(horBeatsEl, beats.map((b) => `
      <div class="py-1 space-y-0.5">
        <div class="text-[11px] text-[#8a8e9c]">${escapeHtml(b.window)}</div>
        <div class="text-[12.5px] font-medium text-[#eef0f6] leading-snug">${escapeHtml(b.label)}</div>
        <div class="text-[11px] text-sky-300/80 tabular">${Math.round((b.energy_est || 0) * 100)}% energy</div>
      </div>
    `).join(""));
  }
  const miniPullEl = document.getElementById("mindHorizonPull");
  if (miniPullEl) miniPullEl.textContent = hor?.anchor_tension ? `${Math.round(hor.anchor_tension * 100)}% pull` : "";
  const miniBarsEl = document.getElementById("mindHorizonMiniBars");
  if (miniBarsEl) {
    const miniBarsHtml = beats.length > 0
      ? beats.slice(0, 4).map((b) => {
          const pct = Math.max(14, Math.min(100, Math.round((b.energy_est || 0.2) * 100)));
          const shortWin = String(b.window || "").split(/\s+/)[0] || "";
          return `
            <div class="flex flex-col items-center justify-end h-full gap-1.5 min-w-0">
              <div class="w-full flex-1 flex items-end">
                <div class="w-full rounded-t-md bg-gradient-to-t from-sky-500/35 via-sky-400/65 to-violet-300/85 transition-all" style="height:${pct}%"></div>
              </div>
              <span class="text-[10.5px] text-[#7c8090] truncate w-full text-center">${escapeHtml(shortWin)}</span>
            </div>`;
        }).join("")
      : `<div class="col-span-4 text-[12px] text-[#7a7a85] self-center">Waiting for day rhythm…</div>`;
    setHtmlIfChanged(miniBarsEl, miniBarsHtml);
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
    setHtmlIfChanged(tenListEl, tens.length === 0
      ? `<div class="py-2 text-[#7a7a85]">No multi-day unresolved tensions orbiting yet.</div>`
      : tens.map((c) => `
          <div class="py-2.5 flex items-center justify-between gap-3 cursor-pointer hover:bg-white/[0.02] rounded-lg px-1" onclick="openFabricCellModal(${c.id})">
            <div class="text-[#eef0f6] leading-snug">${escapeHtml(c.label)}</div>
            <span class="text-[11.5px] text-amber-300 tabular shrink-0">${Math.round((c.tension || 0) * 100)}%</span>
          </div>
        `).join(""));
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
    setHtmlIfChanged(intEl, intents.length === 0
      ? `<div class="py-2 text-[#7a7a85]">No armed cue intentions right now.</div>`
      : intents.map((c) => `
          <div class="py-2.5 flex items-start justify-between gap-3">
            <div class="min-w-0">
              <div class="text-[#eef0f6] leading-snug">${escapeHtml(c.label)}</div>
              <div class="text-[11px] text-[#8a8e9c] mt-0.5">Armed ${escapeHtml(c.age_label)}</div>
            </div>
            <button type="button" class="ui-btn shrink-0" onclick="forgetFabricCell(${c.id})">Let go</button>
          </div>
        `).join(""));
  }

  const skEl = document.getElementById("fabricSkillsList");
  if (skEl) {
    setHtmlIfChanged(skEl, skills.length === 0
      ? `<div class="py-2 text-[#7a7a85]">No myelinated Studio tools graduated yet.</div>`
      : skills.map((c) => `
          <div class="py-2.5 flex items-start justify-between gap-3">
            <div class="min-w-0">
              <div class="text-emerald-300 font-medium">${escapeHtml(c.motor?.target || c.label)}</div>
              <div class="text-[12px] text-[#b4b9c8] leading-snug mt-0.5">${escapeHtml(c.label)}</div>
            </div>
            <button type="button" class="ui-btn shrink-0" onclick="openFabricCellModal(${c.id})">Inspect</button>
          </div>
        `).join(""));
  }

  const people = fab.people_clusters || [];
  const pplChipsEl = document.getElementById("mindPeopleChips");
  if (pplChipsEl) {
    setHtmlIfChanged(pplChipsEl, people.length === 0
      ? `<span class="text-[12px] text-[#7a7a85]">Relational map forming…</span>`
      : people.slice(0, 6).map((p) => {
          const tone = p.valence >= 0.25
            ? "bg-amber-400/12 border-amber-300/28 text-amber-100"
            : p.valence <= -0.2
              ? "bg-rose-400/12 border-rose-300/28 text-rose-100"
              : "bg-sky-400/12 border-sky-300/25 text-sky-100";
          return `<span class="px-2.5 py-1 rounded-full text-[11.5px] font-medium border ${tone} truncate max-w-[150px]">${escapeHtml(p.label)}</span>`;
        }).join(""));
  }

  const pplEl = document.getElementById("fabricPeopleList");
  if (pplEl) {
    setHtmlIfChanged(pplEl, people.length === 0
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
        }).join(""));
  }

  const pull = fab.taste_pull || [];
  const stale = fab.taste_satiated || [];
  const tasteBarEl = document.getElementById("mindTasteBar");
  const tasteSumEl = document.getElementById("mindTasteSummary");
  if (tasteBarEl && tasteSumEl) {
    const tot = Math.max(1, pull.length + stale.length);
    const pullPct = (pull.length / tot) * 100;
    const stalePct = (stale.length / tot) * 100;
    setHtmlIfChanged(tasteBarEl, `
      ${pull.length ? `<div class="h-full rounded-full bg-amber-400/85" style="width:${Math.max(8, pullPct).toFixed(1)}%"></div>` : ""}
      ${stale.length ? `<div class="h-full rounded-full bg-white/20" style="width:${Math.max(8, stalePct).toFixed(1)}%"></div>` : ""}
    `);
    setHtmlIfChanged(tasteSumEl, `
      <span class="text-amber-300/90">${pull.length} pulling in</span>
      <span>${stale.length} satiated</span>
    `);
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
    setHtmlIfChanged(tasteEl, rows.length ? rows.join("") : `<div class="py-2 text-[#7a7a85]">Taste gravity still forming.</div>`);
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
    setHtmlIfChanged(remEl, bridges.length === 0
      ? `<div class="py-2 text-[#7a7a85]">No overnight REM bridges yet. Press Dream or let quiet sleep run overnight.</div>`
      : bridges.map((b) => `
          <div class="py-3 space-y-1">
            <div class="text-[13px] text-[#eef0f6] leading-snug">${escapeHtml(b.insight)}</div>
            <div class="text-[11.5px] text-violet-300/80 leading-snug">Bridged "${escapeHtml(b.parent_a_label)}" with "${escapeHtml(b.parent_b_label)}"</div>
          </div>
        `).join(""));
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
  shortcuts: "iPhone & Shortcuts",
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
      ? "settings-nav-btn md:w-full text-left px-3 py-1.5 md:py-2 rounded-xl text-[12.5px] font-medium whitespace-nowrap bg-[#1a1a24] text-[#f4f4f6] cursor-pointer"
      : "settings-nav-btn md:w-full text-left px-3 py-1.5 md:py-2 rounded-xl text-[12.5px] font-medium whitespace-nowrap text-[#8a8a94] hover:text-[#e4e4e7] cursor-pointer";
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
    const isSim = String(t.version || "").includes("sim");
    if (t.running) {
      badge.textContent = isSim ? `Simulated (${t.device_count})` : `${t.device_count} online`;
      badge.className = isSim ? "text-[11px] text-amber-300" : "text-[11px] text-emerald-300";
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
      devList.innerHTML = `<div class="flex items-center justify-between gap-2 text-[12px] text-[#7a7a85]">
        <span>${escapeHtml(t.running ? "No lights paired yet." : (t.installed ? "Totem hub offline" : "Totem hub not installed"))}</span>
        ${!t.running && t.installed ? `<button type="button" class="ui-btn text-[11px] py-1 px-2.5" onclick="restartTotemHub(this)">Restart</button>` : ""}
      </div>`;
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
    const isSim = String(t.version || "").includes("sim");
    badge.textContent = t.running
      ? (isSim ? `Simulated (${t.device_count})` : `${t.device_count} online`)
      : (t.installed ? "Offline" : "Not configured");
    badge.className = t.running
      ? (isSim ? "text-[11px] text-amber-300" : "text-[11px] text-emerald-300")
      : "text-[11px] text-amber-300";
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
      const cleanMsg = !t.installed
        ? "No smart home hub installed"
        : looksRawErr
          ? "Smart home hub offline"
          : (rawDetail || "No lights paired");
      grid.innerHTML = `<div class="col-span-2 py-2 flex items-center justify-between gap-3 text-[12px] text-[#7a7a85]">
        <span>${escapeHtml(cleanMsg)}</span>
        ${!t.running && t.installed ? `<button type="button" class="ui-btn text-[11.5px] py-1 px-2.5 shrink-0" onclick="restartTotemHub(this)">Restart Hub</button>` : ""}
      </div>`;
    }
  } catch (_) {
    badge.textContent = "Offline";
    badge.className = "text-[11px] text-[#7a7a85]";
    grid.innerHTML = `<div class="col-span-2 py-2 flex items-center justify-between gap-3 text-[12px] text-[#7a7a85]">
      <span>Smart home hub offline</span>
      <button type="button" class="ui-btn text-[11.5px] py-1 px-2.5 shrink-0" onclick="restartTotemHub(this)">Restart Hub</button>
    </div>`;
  }
}

window.restartTotemHub = async function(btn) {
  if (btn) { btn.disabled = true; btn.textContent = "Starting…"; }
  try {
    await fetch(resolveHubAssetUrl("/api/actuators/totem/restart"), { method: "POST" });
  } catch (_) {}
  await loadHubTotemDevices();
  await loadTotemStatus();
};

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
