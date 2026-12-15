// Native ES module: strict-offline macOS SFSpeechRecognizer dictation for desktop composers.

const LEADING_PUNCT_RE = /^[,.;:!?)\]}]/;
const ERROR_COPY = {
  microphone_denied: "Microphone access denied — enable Subcore in System Settings › Privacy & Security › Microphone.",
  speech_denied: "Speech Recognition denied — enable Subcore in System Settings › Privacy & Security › Speech Recognition.",
  on_device_unavailable: "On-device speech model unavailable — enable Dictation in System Settings › Keyboard.",
  no_input_device: "No microphone input device detected.",
  audio_interrupted: "Audio input changed — dictation stopped.",
  no_speech: "No speech detected.",
  recognizer_unavailable: "On-device speech recognizer is temporarily unavailable.",
};

export function mergeDictationTranscript(prefix, transcript, suffix) {
  const pre = String(prefix || "");
  const suf = String(suffix || "");
  const clean = String(transcript || "").trim();
  if (!clean) return { value: pre + suf, caret: pre.length };
  const spaceBefore = pre.length > 0 && !/\s$/.test(pre) && !LEADING_PUNCT_RE.test(clean);
  const spaceAfter = suf.length > 0 && !/^\s/.test(suf);
  const head = spaceBefore ? `${pre} ${clean}` : `${pre}${clean}`;
  return { value: spaceAfter ? `${head} ${suf}` : `${head}${suf}`, caret: head.length };
}

export function formatSttErrorMessage(code, rawMessage) {
  return ERROR_COPY[code] || String(rawMessage || "Dictation unavailable.").trim();
}

export function createComposerSttController({ transport, composers, timerApi = globalThis }) {
  const targets = new Map();
  const errorTimers = new Map();
  let activeKey = null, activeSessionId = 0, pendingStart = false, applyingTranscript = false;
  let pendingEvents = [], anchorPrefix = "", anchorSuffix = "", unsubEvents = null;

  function clearError(key) {
    const entry = targets.get(key);
    if (!entry?.errorEl) return;
    const prev = errorTimers.get(key);
    if (prev) { timerApi.clearTimeout?.(prev); errorTimers.delete(key); }
    entry.errorEl.textContent = "";
    entry.errorEl.classList.add("hidden");
  }

  function showError(key, msg) {
    const entry = targets.get(key);
    if (!entry?.errorEl || !msg) return;
    clearError(key);
    entry.errorEl.textContent = msg;
    entry.errorEl.classList.remove("hidden");
    if (typeof timerApi.setTimeout === "function") {
      errorTimers.set(key, timerApi.setTimeout(() => clearError(key), 8000));
    }
  }

  function setListeningUi(key, on) {
    const entry = targets.get(key);
    if (!entry?.button) return;
    entry.button.setAttribute("aria-pressed", on ? "true" : "false");
    entry.button.setAttribute("aria-label", on ? "Stop dictation" : "Dictate message");
    entry.button.title = on ? "Stop dictation" : "Dictate (on-device)";
    entry.button.classList.toggle("is-listening", on);
    entry.form?.classList.toggle("is-dictating", on);
  }

  function closeStream() {
    if (typeof unsubEvents === "function") { try { unsubEvents(); } catch {} }
    unsubEvents = null;
  }

  function resetActive() {
    if (activeKey) setListeningUi(activeKey, false);
    activeKey = null; activeSessionId = 0; pendingStart = false;
    pendingEvents = []; anchorPrefix = ""; anchorSuffix = "";
    if (!transport.keepSubscribed) closeStream();
  }

  function applyTranscript(text) {
    const input = activeKey && targets.get(activeKey)?.input;
    const clean = String(text || "").trim();
    if (!input || !clean) return;
    const { value, caret } = mergeDictationTranscript(anchorPrefix, clean, anchorSuffix);
    applyingTranscript = true;
    try {
      input.value = value;
      try { input.setSelectionRange?.(caret, caret); } catch {}
      const Ev = globalThis.Event || function EventShim(type) { this.type = type; };
      input.dispatchEvent?.(new Ev("input", { bubbles: true }));
    } finally {
      applyingTranscript = false;
    }
  }

  function handleEvent(ev) {
    if (!ev || typeof ev !== "object") return;
    if (pendingStart && activeSessionId === 0) { pendingEvents.push(ev); return; }
    const sid = Number(ev.session_id || 0);
    if (!activeKey || sid === 0 || sid !== activeSessionId) return;
    if (ev.type === "listening") { clearError(activeKey); setListeningUi(activeKey, true); }
    else if (ev.type === "partial" || ev.type === "final") applyTranscript(ev.text);
    else if (ev.type === "stopped") resetActive();
    else if (ev.type === "error") {
      const key = activeKey;
      resetActive();
      showError(key, formatSttErrorMessage(ev.code, ev.message));
    }
  }

  async function stop({ immediate = false } = {}) {
    if (!activeKey && activeSessionId === 0) return;
    const sid = activeSessionId;
    if (immediate) {
      resetActive();
      await transport.stop(sid || null, true).catch(() => {});
      return;
    }
    if (activeKey) setListeningUi(activeKey, false);
    try { await transport.stop(sid || null, false); } catch { resetActive(); }
  }

  async function start(key) {
    const entry = targets.get(key);
    if (!entry || pendingStart) return;
    clearError(key);
    if (activeKey && activeKey !== key) await stop({ immediate: true });

    pendingStart = true;
    try {
      const input = entry.input;
      const val = String(input?.value || "");
      const hasSel = typeof input?.selectionStart === "number" && typeof input?.selectionEnd === "number";
      anchorPrefix = val.slice(0, hasSel ? input.selectionStart : val.length);
      anchorSuffix = val.slice(hasSel ? input.selectionEnd : val.length);
      activeKey = key;

      if (!unsubEvents) unsubEvents = await transport.subscribe(handleEvent);
      const res = await transport.start(entry.locale || null);
      const sid = Number(res?.session_id || 0);
      if (!sid) throw new Error("Could not start dictation session.");
      if (activeKey !== key) { await transport.stop(sid, true).catch(() => {}); return; }
      activeSessionId = sid;
      pendingStart = false;
      setListeningUi(key, true);
      input?.focus?.();
      const queued = pendingEvents; pendingEvents = [];
      for (const ev of queued) handleEvent(ev);
    } catch (err) {
      resetActive();
      showError(key, formatSttErrorMessage(null, err?.message || String(err)));
    } finally {
      pendingStart = false;
      pendingEvents = [];
    }
  }

  async function toggle(key) {
    if (activeKey === key && (activeSessionId !== 0 || pendingStart)) await stop({ immediate: false });
    else await start(key);
  }

  function cancelForForm(form) {
    if (activeKey && (!form || targets.get(activeKey)?.form === form)) void stop({ immediate: true });
  }

  async function probeSupport() {
    try {
      const st = await transport.status(null);
      if (st && st.supported === false) {
        for (const entry of targets.values()) if (entry.button) entry.button.hidden = true;
      }
      return st;
    } catch { return null; }
  }

  for (const spec of composers || []) {
    if (!spec?.key || !spec.button || !spec.input) continue;
    targets.set(spec.key, spec);
    spec.button.addEventListener("click", () => void toggle(spec.key));
    spec.form?.addEventListener("submit", () => cancelForForm(spec.form), { capture: true });
    spec.input.addEventListener("input", () => {
      clearError(spec.key);
      if (!applyingTranscript && activeKey === spec.key && activeSessionId !== 0) void stop({ immediate: true });
    });
    spec.input.addEventListener("keydown", (e) => {
      if (e.key === "Escape" && activeKey === spec.key) { e.preventDefault(); void stop({ immediate: false }); }
    });
  }

  return {
    start, stop, toggle, cancelForForm, handleEvent, probeSupport,
    getState: () => ({ activeKey, activeSessionId }),
    destroy: () => {
      void stop({ immediate: true });
      closeStream();
      for (const id of errorTimers.values()) timerApi.clearTimeout?.(id);
      errorTimers.clear();
    },
  };
}

function createDefaultTransport() {
  const invoke = globalThis.window?.__TAURI__?.core?.invoke;
  const listen = globalThis.window?.__TAURI__?.event?.listen;
  if (typeof invoke === "function" && typeof listen === "function") {
    return {
      keepSubscribed: true,
      status: (locale) => invoke("stt_status", { locale: locale || null }),
      start: (locale) => invoke("stt_start", { locale: locale || null }),
      stop: (sessionId, immediate) => invoke("stt_stop", { sessionId: sessionId ?? null, immediate: Boolean(immediate) }),
      subscribe: async (onEvent) => {
        const unlisten = await listen("stt-event", (ev) => onEvent(ev?.payload));
        return () => { try { unlisten(); } catch {} };
      },
    };
  }
  return {
    keepSubscribed: false,
    status: async (locale) => {
      const r = await fetch(`/api/stt/status${locale ? `?locale=${encodeURIComponent(locale)}` : ""}`);
      if (!r.ok) throw new Error(await r.text());
      return r.json();
    },
    start: async (locale) => {
      const r = await fetch("/api/stt/start", {
        method: "POST", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ locale: locale || null }),
      });
      if (!r.ok) throw new Error(await r.text());
      return r.json();
    },
    stop: async (sessionId, immediate) => {
      await fetch("/api/stt/stop", {
        method: "POST", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ session_id: sessionId ?? null, immediate: Boolean(immediate) }),
      });
    },
    subscribe: async (onEvent) => {
      if (typeof globalThis.EventSource !== "function") return () => {};
      const es = new EventSource("/api/stt/stream");
      es.onmessage = (msg) => { try { onEvent(JSON.parse(msg.data)); } catch {} };
      await new Promise((resolve) => {
        const done = () => { clearTimeout(t); resolve(); };
        const t = setTimeout(done, 400);
        es.onopen = done; es.onerror = done;
      });
      return () => { try { es.close(); } catch {} };
    },
  };
}

function initDesktopComposerStt() {
  if (typeof document === "undefined") return;
  const composers = [
    { key: "dm", form: document.getElementById("textForm"), input: document.getElementById("textInput"), button: document.getElementById("chatMicBtn"), errorEl: document.getElementById("chatSttError") },
    { key: "backchannel", form: document.getElementById("bcForm"), input: document.getElementById("bcInput"), button: document.getElementById("bcMicBtn"), errorEl: document.getElementById("bcSttError") },
  ].filter((c) => c.button && c.input);
  if (!composers.length) return;

  const ctrl = createComposerSttController({ transport: createDefaultTransport(), composers });
  document.getElementById("ttsChip")?.addEventListener("click", () => void ctrl.stop({ immediate: true }), { capture: true });
  globalThis.window?.addEventListener("pagehide", () => ctrl.destroy());
  void ctrl.probeSupport();
}

if (typeof document !== "undefined") {
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", initDesktopComposerStt, { once: true });
  else initDesktopComposerStt();
}
