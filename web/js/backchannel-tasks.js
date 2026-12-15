// Native ES module for Backchannel shared task triage and tracking.
const DEFAULT_VISIBLE_LIMIT = 5;

let cachedTasks = [];
let cachedParticipants = [];
let modalOpen = false;
let activeTab = "open";
let showAll = false;
let draftPriority = "normal";
let lastListSig = "";
let onTasksMutated = null;

const $ = (id) => document.getElementById(id);
const apiUrl = (p) => (typeof globalThis.resolveHubAssetUrl === "function" ? globalThis.resolveHubAssetUrl(p) : p);
const esc = (v) => String(v ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const nextStatus = (s) => (s === "triage" ? "active" : s === "active" ? "done" : "triage");
const openTasks = () => cachedTasks.filter((t) => t && t.status !== "done");
const doneTasks = () => cachedTasks.filter((t) => t && t.status === "done");

function statusMeta(status) {
  if (status === "active") {
    return { title: "Active — click to mark done", cls: "text-sky-400 hover:text-sky-300", svg: `<svg viewBox="0 0 16 16" class="w-4 h-4" fill="none" aria-hidden="true"><circle cx="8" cy="8" r="6" stroke="currentColor" stroke-width="1.5"/><circle cx="8" cy="8" r="2.75" fill="currentColor"/></svg>` };
  }
  if (status === "done") {
    return { title: "Done — click to reopen", cls: "text-emerald-400 hover:text-emerald-300", svg: `<svg viewBox="0 0 16 16" class="w-4 h-4" fill="none" aria-hidden="true"><circle cx="8" cy="8" r="6" stroke="currentColor" stroke-width="1.5"/><path d="M5.4 8.2 7.2 10l3.5-3.8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>` };
  }
  return { title: "Triage — click to start", cls: "text-[#7a7f90] hover:text-[#cfd3df]", svg: `<svg viewBox="0 0 16 16" class="w-4 h-4" fill="none" aria-hidden="true"><circle cx="8" cy="8" r="6" stroke="currentColor" stroke-width="1.5" stroke-dasharray="2.5 2.5"/></svg>` };
}

function assigneeOptions() {
  const seen = new Set();
  return cachedParticipants.reduce((acc, p) => {
    const id = String(p?.id || "").trim();
    if (id && !seen.has(id)) { seen.add(id); acc.push({ id, name: String(p?.name || id).trim() }); }
    return acc;
  }, []);
}

function formatPrLabel(url) {
  const clean = String(url || "").trim().replace(/\/+$/, "");
  const m = clean.match(/\/(?:pull|merge_requests)\/(\d+)$/i);
  return m ? `PR #${m[1]}` : "PR";
}

function cleanLivePhase(phase, title) {
  const clean = String(phase || "").replace(/\s+/g, " ").trim();
  if (!clean) return "";
  const t = String(title || "").replace(/\s+/g, " ").trim();
  return t && clean.toLowerCase() === t.toLowerCase() ? "" : clean;
}

function formatStepLabel(step, maxSteps) {
  const s = Number(step), m = Number(maxSteps);
  return Number.isFinite(s) && Number.isFinite(m) && s > 0 && m > 0 ? `${s}/${m}` : "";
}

function unlinkedLiveWork() {
  const shown = new Set();
  for (const t of openTasks()) {
    if (t.studio_live || t.execution_state === "running") {
      const aid = String(t.live_work?.agent_id || t.execution?.agent_id || "").trim().toLowerCase();
      if (aid) shown.add(aid);
    }
  }
  const out = [];
  for (const p of cachedParticipants) {
    const id = String(p?.id || "").trim();
    const studio = p?.studio;
    if (!id || !studio?.active || shown.has(id.toLowerCase())) continue;
    out.push({
      agent_id: id,
      agent_name: String(p?.name || id).trim(),
      title: String(studio.title || "").trim(),
      phase: cleanLivePhase(studio.phase || studio.last_note, studio.title),
      step: Number(studio.step) || 0,
      max_steps: Number(studio.max_steps) || 0,
    });
  }
  return out;
}

function renderExecutionBadges(t) {
  const parts = [];
  if (t.studio_live || t.execution_state === "running") {
    const lw = t.live_work || null;
    const stepLabel = formatStepLabel(lw?.step, lw?.max_steps);
    const label = stepLabel ? `Studio ${stepLabel}` : "Studio";
    const tooltip = [lw?.title || t.execution?.studio_title, lw?.phase].filter(Boolean).join(" — ");
    const titleAttr = tooltip ? ` title="${esc(tooltip)}"` : "";
    parts.push(`<span${titleAttr} class="px-1.5 py-0.5 rounded-md bg-sky-400/15 text-sky-300 border border-sky-400/25 text-[10px] font-medium shrink-0">${esc(label)}</span>`);
  } else if (t.is_stale_claim || t.execution_state === "stale_claim") {
    const mins = Number.isFinite(t.stale_minutes) ? `${t.stale_minutes}m` : "15m+";
    parts.push(`<span title="Claimed without an active Studio run or linked PR" class="px-1.5 py-0.5 rounded-md bg-amber-400/15 text-amber-300 border border-amber-400/30 text-[10px] font-medium shrink-0">Stale · ${esc(mins)}</span>`);
  } else if (t.execution_state === "checkpointed") {
    parts.push(`<span class="px-1.5 py-0.5 rounded-md bg-white/[0.06] text-[#9ea3b2] border border-white/[0.08] text-[10px] font-medium shrink-0">Paused</span>`);
  } else if (t.execution_state === "halted") {
    parts.push(`<span class="px-1.5 py-0.5 rounded-md bg-rose-400/12 text-rose-300 border border-rose-400/25 text-[10px] font-medium shrink-0">Halted</span>`);
  } else if (t.status === "active" && t.execution_state === "unstarted") {
    parts.push(`<span class="text-[10px] text-[#7a7f90] shrink-0">Unstarted</span>`);
  }
  if (t.pr_url && /^https?:\/\//i.test(t.pr_url)) {
    parts.push(`<a href="${esc(t.pr_url)}" target="_blank" rel="noopener noreferrer" class="px-1.5 py-0.5 rounded-md bg-emerald-400/12 text-emerald-300 hover:text-emerald-200 border border-emerald-400/25 text-[10px] font-medium shrink-0">${esc(formatPrLabel(t.pr_url))}</a>`);
  }
  return parts.join("");
}

export function formatTasksTriggerSummary(tasks) {
  const open = (Array.isArray(tasks) ? tasks : []).filter((t) => t && t.status !== "done");
  const count = open.length;
  const stale = open.filter((t) => t.is_stale_claim).length;
  const running = open.filter((t) => t.studio_live || t.execution_state === "running").length;
  const tone = stale > 0 ? "stale" : running > 0 ? "live" : "idle";
  const details = [];
  if (count > 0) details.push(`${count} open`);
  if (running > 0) details.push(`${running} live`);
  if (stale > 0) details.push(`${stale} stale`);
  const title = details.length ? `Tasks · ${details.join(" · ")}` : "Room tasks";
  return { count, tone, title };
}

function renderTasksPill() {
  const pill = $("btnBcTasksPill");
  const text = $("bcTasksPillText");
  const countEl = $("bcTasksPillCount");
  if (!pill || !text) return;
  const { count, tone, title } = formatTasksTriggerSummary(cachedTasks);
  text.textContent = "Tasks";
  if (countEl) {
    countEl.textContent = count > 0 ? String(count) : "";
    countEl.classList.toggle("hidden", count === 0);
  }
  pill.dataset.taskTone = tone;
  pill.title = title;
  pill.setAttribute("aria-label", title);
  pill.setAttribute("aria-expanded", modalOpen ? "true" : "false");
}

function renderAssigneeSelect(sel) {
  if (!sel) return;
  const prev = sel.value;
  const opts = assigneeOptions();
  sel.innerHTML = `<option value="">Unassigned</option>` + opts.map((o) => `<option value="${esc(o.id)}">${esc(o.name)}</option>`).join("");
  if (prev && opts.some((o) => o.id === prev)) sel.value = prev;
}

function renderPriorityButton() {
  const btn = $("bcTaskPriorityBtn");
  if (!btn) return;
  const high = draftPriority === "high";
  btn.textContent = high ? "High" : "Normal";
  btn.className = high
    ? "h-8 px-2.5 rounded-xl border border-amber-400/40 bg-amber-400/10 text-amber-300 text-[11.5px] font-medium cursor-pointer shrink-0"
    : "h-8 px-2.5 rounded-xl border border-white/[0.10] bg-[#0a0b10] text-[#9ea3b2] hover:text-[#f0f2f8] text-[11.5px] font-medium cursor-pointer shrink-0";
}

function showFeedback(message, isError = false) {
  const el = $("bcTasksFeedback");
  if (!el) return;
  el.textContent = message || "";
  el.className = message ? `text-[11.5px] ${isError ? "text-rose-400" : "text-emerald-400"}` : "hidden text-[11.5px]";
}

function renderTasksModal() {
  const listEl = $("bcTasksList");
  if (!listEl) return;
  const openList = openTasks();
  const doneList = doneTasks();
  const activeCls = "px-2.5 py-1 rounded-lg bg-white/[0.11] text-[#f4f6fb] text-[11.5px] font-medium cursor-pointer";
  const idleCls = "px-2.5 py-1 rounded-lg text-[#8a8e9c] hover:text-[#e4e6ee] text-[11.5px] font-medium cursor-pointer";
  const tabOpen = $("bcTasksTabOpen"), tabDone = $("bcTasksTabDone");
  if (tabOpen) { tabOpen.className = activeTab === "open" ? activeCls : idleCls; tabOpen.textContent = openList.length ? `Open (${openList.length})` : "Open"; }
  if (tabDone) { tabDone.className = activeTab === "done" ? activeCls : idleCls; tabDone.textContent = doneList.length ? `Done (${doneList.length})` : "Done"; }
  $("bcTasksFooter")?.classList.toggle("hidden", activeTab !== "done" || doneList.length === 0);

  renderAssigneeSelect($("bcTaskAssigneeSelect"));
  renderPriorityButton();

  const items = activeTab === "done" ? doneList : openList;
  const opts = assigneeOptions();
  const liveUnlinked = activeTab === "open" ? unlinkedLiveWork() : [];
  const sig = JSON.stringify({ activeTab, showAll, opts, items, liveUnlinked });
  if (sig === lastListSig) return;
  lastListSig = sig;

  if (!items.length && !liveUnlinked.length) {
    listEl.innerHTML = `<div class="py-6 text-center text-[12px] text-[#6d7182]">${activeTab === "done" ? "No completed tasks." : "No open tasks."}</div>`;
    return;
  }

  const visible = showAll ? items : items.slice(0, DEFAULT_VISIBLE_LIMIT);
  const remaining = items.length - visible.length;
  const tasksHtml = visible.map((t) => {
    const meta = statusMeta(t.status);
    const isHigh = t.priority === "high";
    const isDone = t.status === "done";
    const aid = t.assignee_id || "";
    const optHtml = `<option value="">Unassigned</option>` +
      opts.map((o) => `<option value="${esc(o.id)}"${o.id === aid ? " selected" : ""}>${esc(o.name)}</option>`).join("") +
      (aid && !opts.some((o) => o.id === aid) ? `<option value="${esc(aid)}" selected>${esc(t.assignee_name || aid)}</option>` : "");
    const badges = renderExecutionBadges(t);
    const livePhase = (t.studio_live || t.execution_state === "running")
      ? cleanLivePhase(t.live_work?.phase, t.title)
      : "";
    const subText = livePhase
      ? `<span class="text-[11px] text-sky-300/90 truncate" title="${esc(livePhase)}">${esc(livePhase)}</span>`
      : (t.note ? `<span class="text-[11px] text-[#7c8092] truncate">${esc(t.note)}</span>` : "");
    const metaLine = (badges || subText)
      ? `<div class="flex items-center gap-1.5 min-w-0 mt-0.5">${badges}${subText}</div>`
      : "";
    return `<div class="group flex items-start gap-2.5 px-2 py-2 rounded-xl hover:bg-white/[0.04]" data-task-id="${t.id}">
      <button type="button" data-action="cycle" title="${esc(meta.title)}" class="mt-0.5 shrink-0 cursor-pointer ${meta.cls}">${meta.svg}</button>
      <div class="flex-1 min-w-0">
        <div class="text-[12.5px] leading-snug break-words ${isDone ? "line-through text-[#717585]" : "text-[#eef0f6]"}">${esc(t.title)}</div>
        ${metaLine}
      </div>
      <div class="flex items-center gap-1.5 shrink-0">
        <button type="button" data-action="priority" title="${isHigh ? "High priority — click for normal" : "Set high priority"}" class="px-1.5 h-6 rounded-lg text-[10.5px] font-medium cursor-pointer ${isHigh ? "bg-amber-400/15 text-amber-300 border border-amber-400/30" : "text-[#6c7082] hover:text-[#cfd3df] opacity-0 group-hover:opacity-100 focus:opacity-100"}">${isHigh ? "High" : "!"}</button>
        <select data-action="assignee" aria-label="Assignee" class="h-6 max-w-[104px] bg-[#0a0b10] border border-white/[0.08] rounded-lg px-1.5 text-[11px] text-[#b4b8c6] focus:outline-none focus:border-sky-400 cursor-pointer">${optHtml}</select>
        <button type="button" data-action="delete" title="Delete task" aria-label="Delete task" class="w-6 h-6 rounded-lg text-[#6c7082] hover:text-rose-400 hover:bg-white/[0.06] flex items-center justify-center cursor-pointer opacity-0 group-hover:opacity-100 focus:opacity-100">✕</button>
      </div>
    </div>`;
  }).join("") + (remaining > 0 ? `<button type="button" data-action="load-more" class="w-full py-1.5 text-[11.5px] text-[#8a8e9c] hover:text-[#f0f2f8] cursor-pointer">Load more (${remaining})</button>` : "");

  const unlinkedHtml = liveUnlinked.length
    ? `<div class="${items.length ? "mt-2 pt-2 border-t border-white/[0.06]" : ""} space-y-1">${liveUnlinked.map((w) => {
        const stepLabel = formatStepLabel(w.step, w.max_steps);
        const badge = stepLabel ? `Studio ${stepLabel}` : "Studio";
        const detail = w.phase || w.title || "Working";
        const tooltip = [w.title, w.phase].filter(Boolean).join(" — ");
        return `<div class="flex items-center justify-between gap-2 px-2 py-1.5 rounded-xl bg-white/[0.02]">
          <div class="flex items-center gap-1.5 min-w-0">
            <span class="text-[11.5px] font-medium text-[#cfd3df] shrink-0">${esc(w.agent_name)}</span>
            <span class="text-[11px] text-sky-300/90 truncate" title="${esc(tooltip)}">${esc(detail)}</span>
          </div>
          <span class="px-1.5 py-0.5 rounded-md bg-sky-400/15 text-sky-300 border border-sky-400/25 text-[10px] font-medium shrink-0">${esc(badge)}</span>
        </div>`;
      }).join("")}</div>`
    : "";

  listEl.innerHTML = tasksHtml + unlinkedHtml;
}

async function mutateRequest(url, options, fallbackErr) {
  showFeedback("");
  try {
    const r = await fetch(apiUrl(url), options);
    if (!r.ok) { showFeedback((await r.text()) || fallbackErr, true); return false; }
    const data = await r.json().catch(() => null);
    if (Array.isArray(data?.tasks)) {
      cachedTasks = data.tasks;
      lastListSig = "";
      renderTasksPill();
      if (modalOpen) renderTasksModal();
    }
    onTasksMutated?.();
    return true;
  } catch {
    showFeedback(fallbackErr, true);
    return false;
  }
}

const jsonPost = (url, body, err) =>
  mutateRequest(url, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) }, err);

export function openBackchannelTasksModal() {
  const modal = $("bcTasksModal");
  if (!modal) return;
  modalOpen = true; showAll = false; lastListSig = ""; showFeedback("");
  modal.classList.remove("hidden");
  renderTasksPill(); renderTasksModal();
  $("bcTaskTitleInput")?.focus();
}

export function closeBackchannelTasksModal() {
  modalOpen = false; lastListSig = "";
  $("bcTasksModal")?.classList.add("hidden");
  renderTasksPill();
}

export function syncBackchannelTasks(tasks, participants, mutateCallback) {
  cachedTasks = Array.isArray(tasks) ? tasks : [];
  cachedParticipants = Array.isArray(participants) ? participants : [];
  if (typeof mutateCallback === "function") onTasksMutated = mutateCallback;
  renderTasksPill();
  if (modalOpen) renderTasksModal();
}

function wireEvents() {
  const modal = $("bcTasksModal"), listEl = $("bcTasksList"), titleInput = $("bcTaskTitleInput");
  $("btnBcTasksPill")?.addEventListener("click", () => (modalOpen ? closeBackchannelTasksModal() : openBackchannelTasksModal()));
  $("bcTasksModalCloseBtn")?.addEventListener("click", closeBackchannelTasksModal);
  modal?.addEventListener("click", (e) => { if (e.target === modal) closeBackchannelTasksModal(); });
  document.addEventListener("keydown", (e) => { if (e.key === "Escape" && modalOpen) closeBackchannelTasksModal(); });

  for (const [id, tab] of [["bcTasksTabOpen", "open"], ["bcTasksTabDone", "done"]]) {
    $(id)?.addEventListener("click", () => { activeTab = tab; showAll = false; lastListSig = ""; renderTasksModal(); });
  }
  $("bcTaskPriorityBtn")?.addEventListener("click", () => { draftPriority = draftPriority === "high" ? "normal" : "high"; renderPriorityButton(); });

  $("bcTaskAddForm")?.addEventListener("submit", async (e) => {
    e.preventDefault();
    const title = (titleInput?.value || "").trim();
    if (!title) return;
    if (await jsonPost("/api/backchannel/tasks", { title, priority: draftPriority, assignee_id: $("bcTaskAssigneeSelect")?.value || null }, "Could not add task.")) {
      if (titleInput) titleInput.value = "";
      draftPriority = "normal"; activeTab = "open"; lastListSig = "";
      renderPriorityButton(); renderTasksModal();
    }
  });

  listEl?.addEventListener("click", async (e) => {
    const btn = e.target.closest("[data-action]");
    if (!btn) return;
    const action = btn.dataset.action;
    if (action === "load-more") { showAll = true; lastListSig = ""; renderTasksModal(); return; }
    const id = Number(btn.closest("[data-task-id]")?.dataset.taskId);
    const task = cachedTasks.find((t) => t.id === id);
    if (!task) return;
    if (action === "cycle") {
      const targetStatus = nextStatus(task.status);
      if (targetStatus === "active" && !task.assignee_id) {
        showFeedback("Assign an owner before starting this task.", true);
        btn.closest("[data-task-id]")?.querySelector('select[data-action="assignee"]')?.focus();
        return;
      }
      await jsonPost(`/api/backchannel/tasks/${id}`, { status: targetStatus }, "Could not update task.");
    }
    else if (action === "priority") await jsonPost(`/api/backchannel/tasks/${id}`, { priority: task.priority === "high" ? "normal" : "high" }, "Could not update priority.");
    else if (action === "delete") await mutateRequest(`/api/backchannel/tasks/${id}`, { method: "DELETE" }, "Could not delete task.");
  });

  listEl?.addEventListener("change", async (e) => {
    const sel = e.target.closest('select[data-action="assignee"]');
    if (!sel) return;
    const id = Number(sel.closest("[data-task-id]")?.dataset.taskId);
    if (id) await jsonPost(`/api/backchannel/tasks/${id}`, sel.value ? { assignee_id: sel.value } : { clear_assignee: true }, "Could not reassign task.");
  });

  $("btnBcTasksClearDone")?.addEventListener("click", () => mutateRequest("/api/backchannel/tasks/clear-done", { method: "POST" }, "Could not clear done tasks."));
}

if (typeof document !== "undefined") {
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", wireEvents, { once: true });
  else wireEvents();
}
