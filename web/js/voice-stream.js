// Native ES module: first-sentence SSE TTS streaming queue & Settings voice picker.

const DEFAULT_VOICE_ID = "am_michael";
let activeAbortController = null;
let previewAudio = null;
let previewBlobUrl = null;
let cachedVoiceCatalog = null;

function apiUrl(path) {
  return typeof globalThis.resolveHubAssetUrl === "function" ? globalThis.resolveHubAssetUrl(path) : path;
}

function currentAgentId() {
  try {
    return (typeof globalThis.activeAgentId === "string" && globalThis.activeAgentId.trim())
      || localStorage.getItem("subcore_active_agent")
      || "primary";
  } catch {
    return "primary";
  }
}

function voiceStorageKey(agentId = currentAgentId()) {
  return `subcore_voice_model_${agentId || "primary"}`;
}

function readStoredVoice(agentId = currentAgentId()) {
  try {
    return localStorage.getItem(voiceStorageKey(agentId))
      || (agentId === "primary" ? localStorage.getItem("subcore_voice_model") : null)
      || null;
  } catch {
    return null;
  }
}

function writeStoredVoice(voiceId, agentId = currentAgentId()) {
  if (!voiceId) return;
  try { localStorage.setItem(voiceStorageKey(agentId), voiceId); } catch {}
}

export function base64AudioToBlobUrl(b64, mime = "audio/wav") {
  const bin = atob(b64);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
  return URL.createObjectURL(new Blob([bytes], { type: mime }));
}

export function cancelActiveVoiceStream() {
  if (!activeAbortController) return;
  try { activeAbortController.abort(); } catch {}
  activeAbortController = null;
}

/** Stream `POST /api/voice/turn/stream`, starting sentence 0 immediately while queuing subsequent chunks. */
export async function runStreamingVoiceTurn({
  payload, player, isSessionActive,
  onSpeaker, onHandoff, onChunkText, onStartSpeaking, onDone, onPlaybackFinished, onAutoplayBlocked,
}) {
  cancelActiveVoiceStream();
  const ctrl = new AbortController();
  activeAbortController = ctrl;

  const queue = [];
  const createdUrls = [];
  let isPlaying = false, streamEnded = false, startedSpeaking = false, finishedNotified = false;
  let lastBlobUrl = null, donePayload = null, spokenSoFar = "";

  const notifyFinishedIfReady = () => {
    if (ctrl.signal.aborted) { finishedNotified = true; return; }
    if (!finishedNotified && streamEnded && !isPlaying && queue.length === 0) {
      finishedNotified = true;
      onPlaybackFinished?.(lastBlobUrl);
    }
  };

  const playNext = async () => {
    if (isPlaying || queue.length === 0) { notifyFinishedIfReady(); return; }
    if (!isSessionActive?.() || ctrl.signal.aborted) { queue.length = 0; finishedNotified = true; return; }
    const item = queue.shift();
    isPlaying = true;
    lastBlobUrl = item.url;
    if (!startedSpeaking) { startedSpeaking = true; onStartSpeaking?.(item.url); }
    player.src = item.url;
    player.volume = 1.0;
    player.currentTime = 0;
    player.onended = () => { isPlaying = false; playNext(); };
    player.onerror = () => { isPlaying = false; playNext(); };
    try {
      await player.play();
    } catch {
      isPlaying = false;
      queue.length = 0;
      finishedNotified = true;
      onAutoplayBlocked?.(item.url);
    }
  };

  const resp = await fetch(apiUrl("/api/voice/turn/stream"), {
    method: "POST",
    headers: { "Content-Type": "application/json", Accept: "text/event-stream" },
    body: JSON.stringify(payload),
    signal: ctrl.signal,
  });
  if (!resp.ok || !resp.body) throw new Error(await resp.text().catch(() => `HTTP ${resp.status}`));

  const reader = resp.body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";

  const handleEvent = (ev) => {
    if (!ev || typeof ev !== "object") return;
    if (ev.type === "speaker" && ev.speaker) {
      onSpeaker?.(ev.speaker);
    } else if (ev.type === "handoff") {
      onHandoff?.(ev);
    } else if (ev.type === "audio" && ev.audio_base64) {
      if (ev.text) {
        spokenSoFar = spokenSoFar ? `${spokenSoFar} ${ev.text}` : ev.text;
        onChunkText?.(spokenSoFar);
      }
      if (isSessionActive?.() && !ctrl.signal.aborted) {
        const url = base64AudioToBlobUrl(ev.audio_base64, ev.audio_mime || "audio/wav");
        createdUrls.push(url);
        queue.push({ url, index: ev.index ?? 0 });
        if (!isPlaying) playNext();
      }
    } else if (ev.type === "done") {
      donePayload = ev;
      onDone?.(ev);
    } else if (ev.type === "error") {
      throw new Error(ev.error || "Voice stream failed");
    }
  };

  try {
    while (true) {
      const { value, done } = await reader.read();
      if (done) break;
      buffer += decoder.decode(value, { stream: true });
      const frames = buffer.split(/\r?\n\r?\n/);
      buffer = frames.pop() || "";
      for (const frame of frames) {
        const raw = frame.split(/\r?\n/).filter((l) => l.startsWith("data:")).map((l) => l.slice(5).trim()).join("\n");
        if (!raw || raw === "keep-alive") continue;
        try { handleEvent(JSON.parse(raw)); } catch (err) { if (!(err instanceof SyntaxError)) throw err; }
      }
    }
  } finally {
    if (activeAbortController === ctrl) activeAbortController = null;
    streamEnded = true;
    notifyFinishedIfReady();
    setTimeout(() => {
      for (const u of createdUrls) { if (u !== lastBlobUrl) { try { URL.revokeObjectURL(u); } catch {} } }
    }, 60_000);
  }
  return donePayload;
}

export function populateVoiceSelect(selectEl, voices, selectedId) {
  if (!selectEl || !Array.isArray(voices) || voices.length === 0) return;
  const groups = new Map();
  for (const v of voices) {
    const key = v.accent || "Other";
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key).push(v);
  }
  selectEl.innerHTML = "";
  for (const [accent, items] of groups.entries()) {
    const og = document.createElement("optgroup");
    og.label = accent === "US" ? "US English" : accent === "UK" ? "UK English" : accent;
    for (const v of items) {
      const opt = document.createElement("option");
      opt.value = v.id;
      opt.textContent = v.label;
      og.appendChild(opt);
    }
    selectEl.appendChild(og);
  }
  if (selectedId && [...selectEl.options].some((o) => o.value === selectedId)) selectEl.value = selectedId;
}

export async function ensureVoiceCatalog(agentId = null) {
  const headers = agentId ? { "X-Subcore-Agent": agentId } : undefined;
  const r = await fetch(apiUrl("/api/voice/voices"), { cache: "no-store", headers });
  if (!r.ok) return null;
  const data = await r.json();
  if (Array.isArray(data.voices) && data.voices.length > 0) cachedVoiceCatalog = data.voices;
  return data;
}

export async function syncAgentVoiceSelection(preferredVoice = null) {
  const cfgSel = document.getElementById("cfgVoiceSelect");
  const barSel = document.getElementById("voiceModelSelect");
  const agentId = currentAgentId();
  let selected = (preferredVoice || "").trim() || null;
  let voices = cachedVoiceCatalog;
  if (!voices || !selected) {
    try {
      const data = await ensureVoiceCatalog(agentId);
      if (data) {
        voices = data.voices || voices;
        if (!selected && data.selected_voice) selected = data.selected_voice;
      }
    } catch {}
  }
  selected = selected || readStoredVoice(agentId) || DEFAULT_VOICE_ID;
  if (voices) {
    populateVoiceSelect(cfgSel, voices, selected);
    populateVoiceSelect(barSel, voices, selected);
  } else {
    for (const el of [cfgSel, barSel]) {
      if (el && [...el.options].some((o) => o.value === selected)) el.value = selected;
    }
  }
  writeStoredVoice(selected, agentId);
}

async function persistSelectedVoice(voiceId) {
  if (!voiceId) return;
  const agentId = currentAgentId();
  writeStoredVoice(voiceId, agentId);
  for (const id of ["cfgVoiceSelect", "voiceModelSelect"]) {
    const el = document.getElementById(id);
    if (el && el.value !== voiceId) el.value = voiceId;
  }
  try {
    await fetch(apiUrl("/api/config"), {
      method: "POST",
      headers: { "Content-Type": "application/json", "X-Subcore-Agent": agentId },
      body: JSON.stringify({ tts_voice: voiceId }),
    });
  } catch {}
}

export async function previewVoiceById(voiceId, btn = null, agentId = null) {
  const voice = (voiceId || "").trim() || DEFAULT_VOICE_ID;
  const origLabel = btn ? (btn.dataset.origLabel || btn.textContent || "Preview") : "Preview";
  if (btn) {
    btn.dataset.origLabel = origLabel;
    btn.disabled = true;
    btn.textContent = "Playing…";
  }
  try {
    if (previewAudio) { previewAudio.pause(); previewAudio = null; }
    if (previewBlobUrl) { URL.revokeObjectURL(previewBlobUrl); previewBlobUrl = null; }
    const headers = { "Content-Type": "application/json" };
    if (agentId) headers["X-Subcore-Agent"] = agentId;
    const r = await fetch(apiUrl("/api/voice/preview"), {
      method: "POST",
      headers,
      body: JSON.stringify({ voice }),
    });
    if (!r.ok) throw new Error(await r.text());
    const data = await r.json();
    previewBlobUrl = base64AudioToBlobUrl(data.audio_base64, data.audio_mime || "audio/wav");
    previewAudio = new Audio(previewBlobUrl);
    const resetBtn = () => { if (btn) { btn.disabled = false; btn.textContent = origLabel; } };
    previewAudio.onended = resetBtn;
    previewAudio.onerror = resetBtn;
    await previewAudio.play();
  } catch {
    if (btn) {
      btn.disabled = false;
      btn.textContent = "Unavailable";
      setTimeout(() => { if (btn.textContent === "Unavailable") btn.textContent = origLabel; }, 1800);
    }
  }
}

async function previewSelectedVoice() {
  const voice = document.getElementById("cfgVoiceSelect")?.value || readStoredVoice() || DEFAULT_VOICE_ID;
  const btn = document.getElementById("btnPreviewVoice");
  await previewVoiceById(voice, btn, currentAgentId());
}

export function syncVoiceReflexSettings(cfg) {
  if (!cfg) return;
  const toggle = document.getElementById("cfgVoiceReflexToggle");
  const fields = document.getElementById("cfgVoiceReflexFields");
  const urlEl = document.getElementById("cfgVoiceReflexUrl");
  const modelEl = document.getElementById("cfgVoiceReflexModel");
  const labelEl = document.getElementById("cfgVoiceReflexLabel");
  const enabled = !!cfg.voice_reflex_enabled;
  if (toggle) toggle.setAttribute("aria-checked", enabled ? "true" : "false");
  if (fields) fields.classList.toggle("hidden", !enabled);
  if (urlEl) urlEl.value = cfg.voice_reflex_url || "";
  if (modelEl) modelEl.value = cfg.voice_reflex_model || "";
  if (labelEl) {
    labelEl.textContent = enabled
      ? `Active: ${cfg.voice_reflex_backend || "fast local reflex + main brain handoff"}`
      : "Off — all live voice turns go directly to the main brain.";
  }
}

export function readVoiceReflexConfigPayload() {
  const toggle = document.getElementById("cfgVoiceReflexToggle");
  if (!toggle) return {};
  return {
    voice_reflex_enabled: toggle.getAttribute("aria-checked") === "true",
    voice_reflex_url: (document.getElementById("cfgVoiceReflexUrl")?.value || "").trim(),
    voice_reflex_model: (document.getElementById("cfgVoiceReflexModel")?.value || "").trim(),
  };
}

async function wireVoicePickerControls() {
  const cfgSel = document.getElementById("cfgVoiceSelect");
  const barSel = document.getElementById("voiceModelSelect");
  cfgSel?.addEventListener("change", () => persistSelectedVoice(cfgSel.value));
  barSel?.addEventListener("change", () => persistSelectedVoice(barSel.value));
  document.getElementById("btnPreviewVoice")?.addEventListener("click", () => previewSelectedVoice());
  const reflexToggle = document.getElementById("cfgVoiceReflexToggle");
  reflexToggle?.addEventListener("click", () => {
    const next = reflexToggle.getAttribute("aria-checked") !== "true";
    reflexToggle.setAttribute("aria-checked", next ? "true" : "false");
    document.getElementById("cfgVoiceReflexFields")?.classList.toggle("hidden", !next);
    const labelEl = document.getElementById("cfgVoiceReflexLabel");
    if (labelEl) {
      labelEl.textContent = next
        ? "Enabled — Save Changes to apply fast local banter + main brain handoff."
        : "Off — Save Changes to route all live voice turns directly to the main brain.";
    }
  });
  await syncAgentVoiceSelection();
}

if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", wireVoicePickerControls);
else wireVoicePickerControls();
