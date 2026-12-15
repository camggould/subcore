// Native ES module: first-sentence SSE TTS streaming queue & Settings voice picker.

const DEFAULT_VOICE_ID = "am_michael";
let activeAbortController = null;
let previewAudio = null;
let previewBlobUrl = null;

function apiUrl(path) {
  return typeof globalThis.resolveHubAssetUrl === "function" ? globalThis.resolveHubAssetUrl(path) : path;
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
  onSpeaker, onChunkText, onStartSpeaking, onDone, onPlaybackFinished, onAutoplayBlocked,
}) {
  cancelActiveVoiceStream();
  const ctrl = new AbortController();
  activeAbortController = ctrl;

  const queue = [];
  const createdUrls = [];
  let isPlaying = false, streamEnded = false, startedSpeaking = false, finishedNotified = false;
  let lastBlobUrl = null, donePayload = null, spokenSoFar = "";

  const notifyFinishedIfReady = () => {
    if (!finishedNotified && streamEnded && !isPlaying && queue.length === 0) {
      finishedNotified = true;
      onPlaybackFinished?.(lastBlobUrl);
    }
  };

  const playNext = async () => {
    if (isPlaying || queue.length === 0) { notifyFinishedIfReady(); return; }
    if (!isSessionActive?.() || ctrl.signal.aborted) { queue.length = 0; notifyFinishedIfReady(); return; }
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

function populateVoiceSelect(selectEl, voices, selectedId) {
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

async function persistSelectedVoice(voiceId) {
  if (!voiceId) return;
  try { localStorage.setItem("subcore_voice_model", voiceId); } catch {}
  for (const id of ["cfgVoiceSelect", "voiceModelSelect"]) {
    const el = document.getElementById(id);
    if (el && el.value !== voiceId) el.value = voiceId;
  }
  try {
    await fetch(apiUrl("/api/config"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ tts_voice: voiceId }),
    });
  } catch {}
}

async function previewSelectedVoice() {
  const voice = document.getElementById("cfgVoiceSelect")?.value || DEFAULT_VOICE_ID;
  const btn = document.getElementById("btnPreviewVoice");
  if (btn) { btn.disabled = true; btn.textContent = "Playing…"; }
  try {
    if (previewAudio) { previewAudio.pause(); previewAudio = null; }
    if (previewBlobUrl) { URL.revokeObjectURL(previewBlobUrl); previewBlobUrl = null; }
    const r = await fetch(apiUrl("/api/voice/preview"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ voice }),
    });
    if (!r.ok) throw new Error(await r.text());
    const data = await r.json();
    previewBlobUrl = base64AudioToBlobUrl(data.audio_base64, data.audio_mime || "audio/wav");
    previewAudio = new Audio(previewBlobUrl);
    const resetBtn = () => { if (btn) { btn.disabled = false; btn.textContent = "Preview"; } };
    previewAudio.onended = resetBtn;
    previewAudio.onerror = resetBtn;
    await previewAudio.play();
  } catch {
    if (btn) {
      btn.disabled = false;
      btn.textContent = "Unavailable";
      setTimeout(() => { if (btn.textContent === "Unavailable") btn.textContent = "Preview"; }, 1800);
    }
  }
}

async function wireVoicePickerControls() {
  const cfgSel = document.getElementById("cfgVoiceSelect");
  const barSel = document.getElementById("voiceModelSelect");
  cfgSel?.addEventListener("change", () => persistSelectedVoice(cfgSel.value));
  barSel?.addEventListener("change", () => persistSelectedVoice(barSel.value));
  document.getElementById("btnPreviewVoice")?.addEventListener("click", () => previewSelectedVoice());
  try {
    const r = await fetch(apiUrl("/api/voice/voices"), { cache: "no-store" });
    if (!r.ok) return;
    const data = await r.json();
    const selected = data.selected_voice || localStorage.getItem("subcore_voice_model") || DEFAULT_VOICE_ID;
    populateVoiceSelect(cfgSel, data.voices, selected);
    populateVoiceSelect(barSel, data.voices, selected);
    try { localStorage.setItem("subcore_voice_model", selected); } catch {}
  } catch {}
}

if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", wireVoicePickerControls);
else wireVoicePickerControls();
