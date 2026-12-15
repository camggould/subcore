import test from "node:test";
import assert from "node:assert/strict";
import { mergeDictationTranscript, formatSttErrorMessage, createComposerSttController } from "./composer-stt.js";

function makeEl(hidden = false) {
  const listeners = new Map();
  const el = {
    value: "", hidden: false, textContent: "", title: "", selectionStart: 0, selectionEnd: 0,
    attrs: {}, classes: new Set(hidden ? ["hidden"] : []), inputEvents: 0, focused: false,
    classList: {
      add(...cs) { for (const c of cs) el.classes.add(c); },
      remove(...cs) { for (const c of cs) el.classes.delete(c); },
      toggle(c, f) { if (f ?? !el.classes.has(c)) el.classes.add(c); else el.classes.delete(c); },
      contains(c) { return el.classes.has(c); },
    },
    setAttribute(k, v) { el.attrs[k] = String(v); },
    getAttribute(k) { return el.attrs[k]; },
    setSelectionRange(a, b) { el.selectionStart = a; el.selectionEnd = b; },
    focus() { el.focused = true; },
    addEventListener(type, fn) { (listeners.get(type) || listeners.set(type, []).get(type)).push(fn); },
    dispatchEvent(ev) {
      if (ev.type === "input") el.inputEvents += 1;
      for (const fn of listeners.get(ev.type) || []) fn(ev);
      return true;
    },
  };
  return el;
}

const makeTarget = (key) => ({ key, form: makeEl(), input: makeEl(), button: makeEl(), errorEl: makeEl(true) });
const noopTimers = { setTimeout: () => 1, clearTimeout: () => {} };

function makeTransport({ supported = true } = {}) {
  let nextId = 1, subscriber = null;
  const stops = [];
  return {
    keepSubscribed: true, stops,
    emit: (ev) => subscriber?.(ev),
    status: async () => ({ supported, on_device_available: supported, locale: "en-US", mic_permission: "authorized", speech_permission: "authorized" }),
    start: async () => ({ session_id: nextId++ }),
    stop: async (sessionId, immediate) => { stops.push({ sessionId, immediate }); },
    subscribe: async (fn) => { subscriber = fn; return () => { subscriber = null; }; },
  };
}

test("mergeDictationTranscript splices cleanly into empty, trailing, and mid-sentence drafts", () => {
  assert.deepEqual(mergeDictationTranscript("", "hello world", ""), { value: "hello world", caret: 11 });
  assert.deepEqual(mergeDictationTranscript("Hey", "check the build", ""), { value: "Hey check the build", caret: 19 });
  assert.deepEqual(mergeDictationTranscript("Hey ", "check the build", ""), { value: "Hey check the build", caret: 19 });
  assert.deepEqual(mergeDictationTranscript("Run", "fast", "now"), { value: "Run fast now", caret: 8 });
  assert.deepEqual(mergeDictationTranscript("Wait", ", actually", "nevermind"), { value: "Wait, actually nevermind", caret: 14 });
});

test("streams partial and final transcripts into composer and ignores stale sessions", async () => {
  const dm = makeTarget("dm");
  dm.input.value = "Draft:"; dm.input.selectionStart = 6; dm.input.selectionEnd = 6;
  const transport = makeTransport();
  const ctrl = createComposerSttController({ transport, composers: [dm], timerApi: noopTimers });

  await ctrl.start("dm");
  assert.equal(dm.button.getAttribute("aria-pressed"), "true");
  transport.emit({ type: "partial", session_id: 1, text: "testing" });
  assert.equal(dm.input.value, "Draft: testing");
  assert.equal(dm.input.inputEvents, 1);

  transport.emit({ type: "partial", session_id: 99, text: "stale session" });
  assert.equal(dm.input.value, "Draft: testing");

  transport.emit({ type: "final", session_id: 1, text: "testing live speech." });
  assert.equal(dm.input.value, "Draft: testing live speech.");
  transport.emit({ type: "stopped", session_id: 1 });
  assert.equal(dm.button.getAttribute("aria-pressed"), "false");
  assert.equal(ctrl.getState().activeSessionId, 0);
});

test("form submit cancels active dictation immediately so trailing partials cannot repopulate input", async () => {
  const dm = makeTarget("dm");
  const transport = makeTransport();
  const ctrl = createComposerSttController({ transport, composers: [dm], timerApi: noopTimers });

  await ctrl.start("dm");
  transport.emit({ type: "partial", session_id: 1, text: "send this now" });
  dm.form.dispatchEvent({ type: "submit" });
  dm.input.value = "";
  transport.emit({ type: "partial", session_id: 1, text: "send this now ghost" });

  assert.equal(dm.input.value, "");
  assert.equal(dm.button.getAttribute("aria-pressed"), "false");
  assert.deepEqual(transport.stops, [{ sessionId: 1, immediate: true }]);
});

test("handles errors gracefully, replays fast start events, and hides mic buttons when unsupported", async () => {
  const dm = makeTarget("dm"), bc = makeTarget("backchannel");
  const transport = makeTransport();
  const ctrl = createComposerSttController({ transport, composers: [dm, bc], timerApi: noopTimers });

  await ctrl.start("dm");
  transport.emit({ type: "error", session_id: 1, code: "on_device_unavailable", message: "missing" });
  assert.equal(dm.button.getAttribute("aria-pressed"), "false");
  assert.equal(dm.errorEl.textContent, formatSttErrorMessage("on_device_unavailable"));
  assert.equal(dm.errorEl.classList.contains("hidden"), false);

  let sub = null;
  const fastCtrl = createComposerSttController({
    transport: {
      keepSubscribed: true, status: async () => ({ supported: true }), stop: async () => {},
      subscribe: async (fn) => { sub = fn; return () => {}; },
      start: async () => { sub?.({ type: "error", session_id: 5, code: "microphone_denied", message: "denied" }); return { session_id: 5 }; },
    },
    composers: [dm], timerApi: noopTimers,
  });
  await fastCtrl.start("dm");
  assert.equal(dm.button.getAttribute("aria-pressed"), "false");
  assert.equal(dm.errorEl.textContent, formatSttErrorMessage("microphone_denied"));

  const unsupCtrl = createComposerSttController({ transport: makeTransport({ supported: false }), composers: [bc], timerApi: noopTimers });
  await unsupCtrl.probeSupport();
  assert.equal(bc.button.hidden, true);
});
