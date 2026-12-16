// 100% Local Continuous Hands-Free Voice Mode + Reactive Plasma Orb
let voiceSessionActive = false;
let voiceModePhase = "idle"; // "idle" | "listening" | "thinking" | "speaking" | "paused"
let voiceLevel = 0.08;
let voiceActive = false;
let voiceSent = false;
let voiceAudioCtx = null;
let voiceStream = null;
let voicePcmChunks = [];
let voiceRec = null;
let voiceSilenceTimer = null;
let voiceOrbRaf = null;
let voiceBlobUrl = null;
const voicePlayer = new Audio();
voicePlayer.playsInline = true;
const isIOSWebKit = /iPad|iPhone|iPod/.test(navigator.userAgent);
const SILENT_WAV_URI = "data:audio/wav;base64,UklGRigAAABXQVZFZm10IBIAAAABAAEARKwAAIhYAQACABAAAABkYXRhAgAAAAEA";

function setVoicePhase(phase, statusText) {
  voiceModePhase = phase;
  const titleEl = document.getElementById("voiceStateTitle");
  const statusEl = document.getElementById("voiceStatusLine");
  const labels = {
    listening: "Listening",
    thinking: "Thinking",
    speaking: "Speaking",
    paused: "Paused",
    idle: "Voice",
  };
  if (titleEl) titleEl.textContent = labels[phase] || "Voice";
  if (statusText && statusEl) statusEl.textContent = statusText;
}

function drawVoiceOrbFrame(ts) {
  if (!voiceSessionActive) {
    voiceOrbRaf = null;
    return;
  }
  const c = document.getElementById("voiceOrbCanvas");
  if (c) {
    const ctx = c.getContext("2d");
    const w = c.width, h = c.height;
    const cx = w * 0.5, cy = h * 0.5;
    const t = ts * 0.001;
    ctx.clearRect(0, 0, w, h);

    // Phase-driven color palette + dynamic energy
    let hue = 196;
    let energy = Math.min(1, voiceLevel * 2.6 + 0.14);
    if (voiceModePhase === "thinking") {
      hue = 266 + Math.sin(t * 2.2) * 18;
      energy = 0.52 + 0.18 * Math.sin(t * 4.5);
    } else if (voiceModePhase === "speaking") {
      hue = 342 + Math.sin(t * 3.1) * 24;
      energy = 0.48 + 0.34 * Math.abs(Math.sin(t * 7.2) * Math.cos(t * 3.7));
    } else if (voiceModePhase === "paused") {
      hue = 220;
      energy = 0.08;
    } else {
      hue = 186 + Math.sin(t * 1.4) * 16;
    }

    ctx.save();
    ctx.globalCompositeOperation = "lighter";

    // Outer ambient halo
    const outerR = w * (0.36 + energy * 0.12);
    const halo = ctx.createRadialGradient(cx, cy, 4, cx, cy, outerR);
    halo.addColorStop(0, `hsla(${hue}, 96%, 68%, 0.55)`);
    halo.addColorStop(0.55, `hsla(${(hue + 28) % 360}, 92%, 58%, 0.24)`);
    halo.addColorStop(1, "rgba(0,0,0,0)");
    ctx.fillStyle = halo;
    ctx.beginPath();
    ctx.arc(cx, cy, outerR, 0, Math.PI * 2);
    ctx.fill();

    // 3 harmonic plasma ribbons orbiting core
    for (let k = 0; k < 3; k++) {
      ctx.beginPath();
      const baseR = w * (0.21 + k * 0.055 + energy * 0.05);
      const steps = 48;
      for (let i = 0; i <= steps; i++) {
        const a = (i / steps) * Math.PI * 2;
        const wobble = Math.sin(a * (3 + k) + t * (2.6 + k * 1.1) * (voiceModePhase === "thinking" ? 1.8 : 1))
          * (3.5 + energy * 9.5);
        const r = baseR + wobble;
        const px = cx + Math.cos(a) * r;
        const py = cy + Math.sin(a) * r;
        if (i === 0) ctx.moveTo(px, py);
        else ctx.lineTo(px, py);
      }
      ctx.closePath();
      ctx.strokeStyle = `hsla(${(hue + k * 20) % 360}, 95%, ${72 - k * 6}%, ${0.65 - k * 0.16})`;
      ctx.lineWidth = 2.0 - k * 0.4;
      ctx.stroke();
    }

    // Bright liquid center nucleus
    const coreR = w * (0.14 + energy * 0.06);
    const core = ctx.createRadialGradient(cx - 3, cy - 3, 1, cx, cy, coreR);
    core.addColorStop(0, "rgba(255,255,255,0.92)");
    core.addColorStop(0.45, `hsla(${hue}, 96%, 72%, 0.78)`);
    core.addColorStop(1, "rgba(0,0,0,0)");
    ctx.fillStyle = core;
    ctx.beginPath();
    ctx.arc(cx, cy, coreR, 0, Math.PI * 2);
    ctx.fill();
    ctx.restore();
  }
  voiceOrbRaf = requestAnimationFrame(drawVoiceOrbFrame);
}

function unlockVoiceAudio() {
  try {
    voicePlayer.src = SILENT_WAV_URI;
    voicePlayer.volume = 0.01;
    const p = voicePlayer.play();
    if (p && p.then) {
      p.then(() => {
        voicePlayer.pause();
        voicePlayer.volume = 1.0;
      }).catch(() => {
        voicePlayer.volume = 1.0;
      });
    }
  } catch {}
}

function stopVoiceCaptureResources() {
  if (voiceSilenceTimer) {
    clearTimeout(voiceSilenceTimer);
    voiceSilenceTimer = null;
  }
  voiceActive = false;
  try { voiceRec?.stop(); } catch {}
  try { voiceStream?.getTracks().forEach((t) => t.stop()); } catch {}
  try { voiceAudioCtx?.close(); } catch {}
  voiceRec = null;
  voiceStream = null;
  voiceAudioCtx = null;
  voiceLevel = 0.06;
}

async function beginVoiceListenTurn() {
  if (!voiceSessionActive) return;
  const SR = window.SpeechRecognition || window.webkitSpeechRecognition;
  if (!SR) {
    setVoicePhase("paused", "SpeechRecognition unavailable here — tap the orb to type a voice turn.");
    return;
  }
  stopVoiceCaptureResources();
  voiceActive = true;
  voiceSent = false;
  voicePcmChunks = [];
  setVoicePhase("listening", "Listening… speak naturally");

  if (!isIOSWebKit && navigator.mediaDevices?.getUserMedia) {
    try {
      voiceStream = await navigator.mediaDevices.getUserMedia({ audio: true });
      voiceAudioCtx = new (window.AudioContext || window.webkitAudioContext)();
      const src = voiceAudioCtx.createMediaStreamSource(voiceStream);
      const proc = voiceAudioCtx.createScriptProcessor(4096, 1, 1);
      proc.onaudioprocess = (e) => {
        if (!voiceActive) return;
        const ch = e.inputBuffer.getChannelData(0);
        voicePcmChunks.push(new Float32Array(ch));
        let sum = 0;
        for (let i = 0; i < ch.length; i += 8) sum += ch[i] * ch[i];
        const rms = Math.sqrt(sum / (ch.length / 8));
        voiceLevel = voiceLevel * 0.6 + Math.min(1, rms * 4.5) * 0.4;
      };
      src.connect(proc);
      proc.connect(voiceAudioCtx.destination);
    } catch {}
  }

  let finalTranscript = "";
  voiceRec = new SR();
  voiceRec.lang = "en-US";
  voiceRec.continuous = true;
  voiceRec.interimResults = true;
  voiceRec.onresult = (ev) => {
    let txt = "";
    for (let i = 0; i < ev.results.length; i++) txt += ev.results[i][0].transcript;
    finalTranscript = txt.trim();
    const statusEl = document.getElementById("voiceStatusLine");
    if (statusEl && finalTranscript) statusEl.textContent = `"${finalTranscript}"`;
    // Hands-free VAD auto-commit: send automatically ~1.35s after user stops speaking
    if (voiceSilenceTimer) clearTimeout(voiceSilenceTimer);
    if (finalTranscript.length > 0) {
      voiceSilenceTimer = setTimeout(() => {
        if (voiceActive && !voiceSent && finalTranscript.trim()) {
          stopVoiceCaptureAndSend(finalTranscript);
        }
      }, 1350);
    }
  };
  voiceRec.onend = () => {
    if (!voiceSessionActive) return;
    if (!voiceSent && finalTranscript.trim()) {
      stopVoiceCaptureAndSend(finalTranscript);
    } else if (!voiceSent && voiceModePhase === "listening") {
      // Browser stopped recognition on silence — quietly keep session alive
      setTimeout(() => {
        if (voiceSessionActive && voiceModePhase === "listening") beginVoiceListenTurn();
      }, 250);
    }
  };
  voiceRec.onerror = (ev) => {
    if (!voiceSessionActive) return;
    if (ev?.error === "no-speech" && !finalTranscript.trim()) {
      return;
    }
    if (finalTranscript.trim()) {
      stopVoiceCaptureAndSend(finalTranscript);
    } else {
      setVoicePhase("paused", `Mic (${ev?.error || "error"}) — tap orb to resume`);
    }
  };
  try {
    voiceRec.start();
  } catch {
    setVoicePhase("paused", "Tap orb to start listening");
  }
}

function startContinuousVoiceSession() {
  voiceSessionActive = true;
  ttsChip.setAttribute("aria-pressed", "true");
  document.getElementById("localVoiceBar")?.classList.remove("hidden");
  unlockVoiceAudio();
  if (!voiceOrbRaf) voiceOrbRaf = requestAnimationFrame(drawVoiceOrbFrame);
  beginVoiceListenTurn();
}

function endContinuousVoiceSession() {
  voiceSessionActive = false;
  import("./js/voice-stream.js").then((m) => m.cancelActiveVoiceStream()).catch(() => {});
  import("./facetime-call.js").then((m) => m.stopFaceTimeVideo()).catch(() => {});
  stopVoiceCaptureResources();
  try { voicePlayer.pause(); } catch {}
  setVoicePhase("idle", "Voice session ended");
  document.getElementById("localVoiceBar")?.classList.add("hidden");
  ttsChip.setAttribute("aria-pressed", "false");
}

async function playFaceTimeReaction(resp, { force = false } = {}) {
  if (!voiceSessionActive || !resp) return;
  if (!force && (voiceModePhase === "speaking" || voiceModePhase === "thinking")) return;
  const statusEl = document.getElementById("voiceStatusLine");
  if (resp.reply_text && statusEl) statusEl.textContent = resp.reply_text;
  if (!resp.audio_base64) { if (force && voiceSessionActive) setTimeout(() => beginVoiceListenTurn(), 220); return; }
  stopVoiceCaptureResources();
  setVoicePhase("speaking");
  try {
    const { base64AudioToBlobUrl } = await import("./voice-stream.js");
    if (voiceBlobUrl?.startsWith("blob:")) URL.revokeObjectURL(voiceBlobUrl);
    voiceBlobUrl = base64AudioToBlobUrl(resp.audio_base64, resp.audio_mime || "audio/wav");
    document.getElementById("btnVoiceReplay")?.classList.remove("hidden");
    voicePlayer.src = voiceBlobUrl; voicePlayer.volume = 1.0; voicePlayer.currentTime = 0;
    const resume = () => { if (voiceSessionActive) setTimeout(() => beginVoiceListenTurn(), 220); };
    voicePlayer.onended = resume; voicePlayer.onerror = resume;
    await voicePlayer.play();
  } catch { if (voiceSessionActive) setVoicePhase("paused"); }
}

document.getElementById("btnVoiceReplay")?.addEventListener("click", () => {
  if (!voiceBlobUrl) return;
  voicePlayer.src = voiceBlobUrl;
  voicePlayer.volume = 1.0;
  voicePlayer.currentTime = 0;
  voicePlayer.play().catch(() => {});
});

function encodePcm16Base64(chunks, srcRate) {
  let total = 0;
  for (const c of chunks) total += c.length;
  if (total < 1600) return null;
  const merged = new Float32Array(total);
  let off = 0;
  for (const c of chunks) {
    merged.set(c, off);
    off += c.length;
  }
  const ratio = srcRate / 16000;
  const outLen = Math.floor(merged.length / ratio);
  const buf = new ArrayBuffer(outLen * 2);
  const view = new DataView(buf);
  for (let i = 0; i < outLen; i++) {
    const s = Math.max(-1, Math.min(1, merged[Math.floor(i * ratio)] || 0));
    view.setInt16(i * 2, s < 0 ? s * 0x8000 : s * 0x7fff, true);
  }
  let bin = "";
  const bytes = new Uint8Array(buf);
  for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
  return btoa(bin);
}

async function stopVoiceCaptureAndSend(transcript) {
  if (voiceSent) return;
  voiceSent = true;
  const srcRate = voiceAudioCtx ? voiceAudioCtx.sampleRate : 16000;
  stopVoiceCaptureResources();
  const pcmB64 = encodePcm16Base64(voicePcmChunks, srcRate);
  voicePcmChunks = [];
  const statusEl = document.getElementById("voiceStatusLine");
  const speakerEl = document.getElementById("voiceSpeakerLine");
  const cleanTx = (transcript || "").trim();
  if (!cleanTx) {
    if (voiceSessionActive) setTimeout(() => beginVoiceListenTurn(), 250);
    return;
  }
  setVoicePhase("thinking", `"${cleanTx}"`);
  try {
    const voiceSel = document.getElementById("voiceModelSelect");
    const selectedVoice = voiceSel ? voiceSel.value : "am_michael";
    const includeLiveFrame = await import("./facetime-call.js").then((m) => m.isFaceTimeVideoActive()).catch(() => false);
    const payload = {
      transcript: cleanTx,
      pcm16_base64: pcmB64,
      sample_rate: 16000,
      voice: selectedVoice,
      include_live_frame: includeLiveFrame,
    };
    const { runStreamingVoiceTurn } = await import("./js/voice-stream.js");
    const replayBtn = document.getElementById("btnVoiceReplay");
    const reqAgentId = typeof activeAgentId === "string" ? activeAgentId : null;
    await runStreamingVoiceTurn({
      payload,
      player: voicePlayer,
      isSessionActive: () => voiceSessionActive && (!reqAgentId || activeAgentId === reqAgentId),
      onSpeaker: (speaker) => {
        if (!speakerEl || (reqAgentId && activeAgentId !== reqAgentId)) return;
        const tag = speaker.is_novel ? "New voice" : `${Math.round(speaker.similarity * 100)}% match`;
        speakerEl.textContent = `${speaker.label} (${tag})`;
      },
      onHandoff: (ev) => {
        if (statusEl && ev?.bridge_text && (!reqAgentId || activeAgentId === reqAgentId)) statusEl.textContent = ev.bridge_text;
      },
      onChunkText: (text) => {
        if (statusEl && (!reqAgentId || activeAgentId === reqAgentId)) statusEl.textContent = text;
      },
      onStartSpeaking: (firstUrl) => {
        if (reqAgentId && activeAgentId !== reqAgentId) return;
        voiceBlobUrl = firstUrl;
        if (replayBtn) replayBtn.classList.remove("hidden");
        setVoicePhase("speaking");
      },
      onDone: (done) => {
        if (statusEl && done.reply_text && (!reqAgentId || activeAgentId === reqAgentId)) statusEl.textContent = done.reply_text;
      },
      onPlaybackFinished: (lastUrl) => {
        if (reqAgentId && activeAgentId !== reqAgentId) return;
        if (lastUrl) voiceBlobUrl = lastUrl;
        if (voiceSessionActive) setTimeout(() => beginVoiceListenTurn(), 220);
      },
      onAutoplayBlocked: (url) => {
        if (reqAgentId && activeAgentId !== reqAgentId) return;
        voiceBlobUrl = url;
        if (replayBtn) replayBtn.classList.remove("hidden");
        if (statusEl) statusEl.textContent = `Tap Replay to hear — ${statusEl.textContent}`;
        if (voiceSessionActive) setVoicePhase("paused");
      },
    });
    if (!reqAgentId || activeAgentId === reqAgentId) refreshSnapshot();
  } catch (err) {
    if (err?.name !== "AbortError") {
      setVoicePhase("paused", `Voice error: ${err}`);
    }
  }
}

document.getElementById("btnVoiceClose")?.addEventListener("click", () => {
  endContinuousVoiceSession();
});

document.getElementById("btnVoiceCamera")?.addEventListener("click", async () => {
  const ft = await import("./facetime-call.js").catch(() => null);
  if (!ft) return;
  if (ft.isFaceTimeVideoActive()) ft.stopFaceTimeVideo();
  else await ft.startFaceTimeVideo({ onReaction: playFaceTimeReaction, onStatus: (msg) => setVoicePhase(voiceModePhase, msg) });
});

document.getElementById("btnVoiceSnapshot")?.addEventListener("click", async () => {
  const ft = await import("./facetime-call.js").catch(() => null);
  if (!ft) return;
  setVoicePhase("thinking", "Taking vision snapshot…");
  const resp = await ft.captureFaceTimeSnapshot({ onReaction: playFaceTimeReaction });
  if (!resp && voiceSessionActive) setVoicePhase("listening", "Snapshot unavailable — listening");
});

document.getElementById("btnVoiceHold")?.addEventListener("click", () => {
  unlockVoiceAudio();
  const SR = window.SpeechRecognition || window.webkitSpeechRecognition;
  if (!SR) {
    voiceSent = false;
    const typed = window.prompt("Type a voice turn:");
    if (typed) stopVoiceCaptureAndSend(typed);
    return;
  }
  if (voiceModePhase === "speaking" || voiceModePhase === "thinking") {
    import("./js/voice-stream.js").then((m) => m.cancelActiveVoiceStream()).catch(() => {});
    try { voicePlayer.pause(); } catch {}
    beginVoiceListenTurn();
  } else if (voiceModePhase === "listening") {
    stopVoiceCaptureResources();
    setVoicePhase("paused", "Paused — tap the orb to resume");
  } else {
    beginVoiceListenTurn();
  }
});

let lastAutonomicEnabled = false;
let lastWorldFetchAt = 0;
let allBskyPosts = [];
let bskyVisibleCount = 6;
let bskyHandleCache = "";

function renderBlueskyFeedList() {
  const listEl = document.getElementById("hubBskyRecentList");
  const moreBtn = document.getElementById("btnLoadMoreBsky");
  if (!listEl) return;
  if (allBskyPosts.length === 0) {
    setHtmlIfChanged(listEl, `<div class="py-4 text-[12px] text-[#7a7a85]">No recent Bluesky posts yet.</div>`);
    moreBtn?.classList.add("hidden");
    return;
  }
  const shown = allBskyPosts.slice(0, bskyVisibleCount);
  setHtmlIfChanged(listEl, shown.map((p) => {
    const rkey = (p.uri || "").split("/").pop();
    const postUrl = rkey ? `https://bsky.app/profile/${bskyHandleCache}/post/${rkey}` : `https://bsky.app/profile/${bskyHandleCache}`;
    const ago = formatRelativeTime(p.created_at);
    const replyBit = p.reply_to_handle
      ? `<div class="text-[11px] text-sky-300/80">Replying to @${escapeHtml(p.reply_to_handle)}</div>`
      : "";
    return `
      <div class="py-3.5 flex gap-3">
        <div class="shrink-0 pt-0.5">${renderAgentAvatarHtml({ id: activeAgentId, name: currentAgentName, avatar_url: currentAgentAvatarUrl, accent: "#38bdf8" }, "w-8 h-8", "text-[11px]", "border border-white/[0.1]")}</div>
        <div class="flex-1 min-w-0 space-y-1">
          <div class="flex items-center justify-between gap-2">
            <div class="flex items-baseline gap-1.5 min-w-0">
              <span class="text-[13px] font-semibold text-[#f4f6fa] truncate">${escapeHtml(currentAgentName)}</span>
              <span class="text-[11.5px] text-[#7a7a85] truncate">@${escapeHtml(bskyHandleCache)}</span>
            </div>
            <span class="text-[11px] text-[#7a7a85] shrink-0">${ago || ""}</span>
          </div>
          ${replyBit}
          <div class="text-[13px] text-[#e4e8f0] leading-relaxed whitespace-pre-wrap break-words">${escapeHtml(p.text)}</div>
          <div class="pt-1 flex items-center justify-end">
            <a href="${escapeHtml(postUrl)}" target="_blank" rel="noopener noreferrer" class="text-[11px] text-sky-400 hover:text-sky-300 hover:underline">Open on Bluesky ↗</a>
          </div>
        </div>
      </div>`;
  }).join(""));
  moreBtn?.classList.toggle("hidden", bskyVisibleCount >= allBskyPosts.length);
}

document.getElementById("btnLoadMoreBsky")?.addEventListener("click", () => {
  bskyVisibleCount += 6;
  renderBlueskyFeedList();
});

let visionCamerasLoaded = false;
let cachedVisionState = null;

const openSensesModal = () => {
  document.getElementById("sensesSettingsModal")?.classList.remove("hidden");
  ensureVisionCamerasLoaded();
};
const closeSensesModal = () => document.getElementById("sensesSettingsModal")?.classList.add("hidden");
document.getElementById("btnOpenSensesSettings")?.addEventListener("click", openSensesModal);
document.getElementById("btnOpenSensesSettings2")?.addEventListener("click", openSensesModal);
document.getElementById("sensesModalCloseBtn")?.addEventListener("click", closeSensesModal);
document.getElementById("sensesSettingsModal")?.addEventListener("click", (e) => {
  if (e.target.id === "sensesSettingsModal") closeSensesModal();
});

function renderVisionCard(v) {
  if (!v) return;
  cachedVisionState = v;
  const toggle = document.getElementById("toggleAmbientVision");
  const label = document.getElementById("visionToggleLabel");
  const status = document.getElementById("visionStatusText");
  const readout = document.getElementById("visionSceneReadout");
  const body = document.getElementById("visionControlsBody");
  const camSel = document.getElementById("visionCameraSelect");
  const ivSel = document.getElementById("visionIntervalSelect");
  const llmToggle = document.getElementById("toggleVisionLlmFrames");
  const badge = document.getElementById("visionIconBadge");

  if (toggle) toggle.checked = !!v.enabled;
  if (label) label.textContent = v.enabled ? "On" : "Off";
  if (body) body.classList.toggle("hidden", !v.enabled);
  document.getElementById("btnVisionGlanceNow")?.classList.toggle("hidden", !v.enabled);
  if (badge) {
    badge.className = v.enabled
      ? "w-8 h-8 rounded-xl bg-cyan-500/18 border border-cyan-400/35 text-cyan-300 flex items-center justify-center shrink-0"
      : "w-8 h-8 rounded-xl bg-white/[0.05] border border-white/[0.09] text-[#7a7e8c] flex items-center justify-center shrink-0";
  }
  if (llmToggle) llmToggle.checked = v.allow_llm_glances !== false;
  if (ivSel && v.interval_sec != null) {
    const ivStr = String(v.interval_sec);
    if ([...ivSel.options].some((o) => o.value === ivStr)) ivSel.value = ivStr;
  }
  if (camSel && v.device_index != null) {
    const idxStr = String(v.device_index);
    if ([...camSel.options].some((o) => o.value === idxStr)) camSel.value = idxStr;
  }
  if (status) {
    if (!v.enabled) {
      status.textContent = "Off";
    } else {
      const iv = Number(v.interval_sec ?? 300);
      const cadence = iv === 0 ? "On-demand" : `Every ${Math.max(1, Math.round(iv / 60))}m`;
      const ago = v.last_glance_at ? formatRelativeTime(v.last_glance_at) : "";
      status.textContent = ago ? `${cadence} · ${ago}` : cadence;
    }
  }
  const lightFill = document.getElementById("visionLightFill");
  const visGlow = document.getElementById("visionAmbientGlow");
  if (lightFill) {
    if (!v.enabled) {
      lightFill.style.width = "12%";
      lightFill.style.opacity = "0.22";
    } else {
      const lumaPct = v.last_luma != null ? Math.max(10, Math.min(100, Math.round(v.last_luma * 100))) : 45;
      const warm = v.last_warmth != null ? Number(v.last_warmth) : 0.5;
      lightFill.style.width = `${lumaPct}%`;
      lightFill.style.opacity = "0.92";
      lightFill.style.background = warm > 0.55
        ? "linear-gradient(90deg, #f59e0b, #fde68a)"
        : warm < 0.4
          ? "linear-gradient(90deg, #6366f1, #38bdf8)"
          : "linear-gradient(90deg, #38bdf8, #fbbf24)";
    }
  }
  if (visGlow) visGlow.style.opacity = v.enabled ? "0.42" : "0.12";
  if (readout) {
    if (!v.enabled) {
      readout.textContent = "Camera off";
    } else if (v.last_error) {
      readout.innerHTML = `<span class="text-amber-300">Camera unavailable</span>`;
    } else if (v.last_scene_cue) {
      const br = v.last_luma != null ? ` · ${Math.round(v.last_luma * 100)}%` : "";
      readout.textContent = `${v.last_scene_cue.charAt(0).toUpperCase()}${v.last_scene_cue.slice(1)}${br}`;
    } else {
      readout.textContent = "Ready to glance";
    }
  }
}

async function ensureVisionCamerasLoaded() {
  if (visionCamerasLoaded) return;
  visionCamerasLoaded = true;
  const camSel = document.getElementById("visionCameraSelect");
  if (!camSel) return;
  try {
    const cams = await fetch(resolveHubAssetUrl("/api/vision/cameras")).then((r) => r.ok ? r.json() : []);
    if (Array.isArray(cams) && cams.length) {
      camSel.innerHTML = cams
        .map((c) => `<option value="${escapeHtml(c.index)}">${escapeHtml(c.name)}</option>`)
        .join("");
      if (cachedVisionState?.device_index != null) {
        camSel.value = String(cachedVisionState.device_index);
      }
    }
  } catch (_) {}
}

async function saveVisionSettings(patch) {
  const base = cachedVisionState || { enabled: false, device_index: "0", allow_llm_glances: true, interval_sec: 300 };
  const body = {
    enabled: patch.enabled !== undefined ? patch.enabled : !!base.enabled,
    device_index: patch.device_index !== undefined ? patch.device_index : String(base.device_index ?? "0"),
    allow_llm_glances: patch.allow_llm_glances !== undefined ? patch.allow_llm_glances : (base.allow_llm_glances !== false),
    interval_sec: patch.interval_sec !== undefined ? Number(patch.interval_sec) : Number(base.interval_sec ?? 300),
  };
  try {
    const r = await fetch(resolveHubAssetUrl("/api/vision/toggle"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
    if (r.ok) renderVisionCard(await r.json());
  } catch (_) {}
}

document.getElementById("toggleAmbientVision")?.addEventListener("change", (e) => {
  saveVisionSettings({ enabled: !!e.target.checked });
});
document.getElementById("toggleVisionLlmFrames")?.addEventListener("change", (e) => {
  saveVisionSettings({ allow_llm_glances: !!e.target.checked });
});
document.getElementById("visionCameraSelect")?.addEventListener("change", (e) => {
  saveVisionSettings({ device_index: e.target.value });
});
document.getElementById("visionIntervalSelect")?.addEventListener("change", (e) => {
  saveVisionSettings({ interval_sec: Number(e.target.value) });
});
document.getElementById("btnVisionGlanceNow")?.addEventListener("click", async (e) => {
  const btn = e.currentTarget;
  btn.disabled = true;
  btn.textContent = "Glancing…";
  try {
    await fetch(resolveHubAssetUrl("/api/vision/glance"), { method: "POST" });
    const v = await fetch(resolveHubAssetUrl("/api/vision")).then((r) => r.ok ? r.json() : null);
    if (v) renderVisionCard(v);
  } catch (_) {}
  btn.disabled = false;
  btn.textContent = "Glance";
});

async function refreshWorldSenses(force = false) {
  const now = Date.now();
  if (!force && now - lastWorldFetchAt < 12000) return;
  lastWorldFetchAt = now;
  try {
    const stRange = window.__screenTimeRange || "today";
    const [bsky, auto, st, vis] = await Promise.all([
      fetch(resolveHubAssetUrl("/api/bluesky")).then((r) => r.ok ? r.json() : null).catch(() => null),
      fetch(resolveHubAssetUrl("/api/autonomic")).then((r) => r.ok ? r.json() : null).catch(() => null),
      fetch(resolveHubAssetUrl(`/api/screen-time?range=${encodeURIComponent(stRange)}`)).then((r) => r.ok ? r.json() : null).catch(() => null),
      fetch(resolveHubAssetUrl("/api/vision")).then((r) => r.ok ? r.json() : null).catch(() => null),
    ]);
    if (vis) {
      renderVisionCard(vis);
      ensureVisionCamerasLoaded();
    }
    if (bsky) {
      const link = document.getElementById("bskyHandleLink");
      const meta = document.getElementById("bskyMeta");
      const handle = (bsky.handle || "").replace(/^@/, "");
      bskyHandleCache = handle;
      if (link) {
        link.textContent = bsky.configured && handle ? `@${handle}` : "Not connected";
        if (bsky.profile_url) link.href = bsky.profile_url;
      }
      if (meta) {
        meta.textContent = bsky.configured && handle ? `@${handle}` : "Not connected";
      }
      const wdHandle = document.getElementById("worldDashBskyHandle");
      if (wdHandle) {
        wdHandle.textContent = bsky.configured && handle ? `@${handle}` : "Not connected";
      }
      const statsHtml = [
        { label: "Posts", val: bsky.posts_total || 0 },
        { label: "Replies", val: bsky.replies_total || 0 },
        { label: "Likes", val: bsky.likes_given_total || 0 },
        { label: "Following", val: bsky.follows_total || 0 },
      ].map((c) => `
        <div class="px-1">
          <div class="text-[14px] font-semibold text-[#eef2f8] tabular">${c.val}</div>
          <div class="text-[10.5px] text-[#7a7e8c] mt-0.5">${c.label}</div>
        </div>
      `).join("");
      const statsGrid = document.getElementById("hubBskyStatsGrid");
      if (statsGrid) setHtmlIfChanged(statsGrid, statsHtml);
      const wdStats = document.getElementById("worldDashBskyStats");
      if (wdStats) setHtmlIfChanged(wdStats, statsHtml);
      const recent = bsky.recent_posts || [];
      allBskyPosts = recent;
      const lastTimeEl = document.getElementById("hubBskyLastTime");
      if (lastTimeEl) {
        const ago = recent.length > 0 ? formatRelativeTime(recent[0].created_at) : "";
        lastTimeEl.textContent = !bsky.configured
          ? "Not connected"
          : (ago ? `Latest ${ago}` : "Connected");
      }
      const prevEl = document.getElementById("hubBskyPreview");
      const wdPrevEl = document.getElementById("worldDashBskyPreview");
      const previewMarkup = recent.length > 0
        ? `${recent[0].reply_to_handle ? `<div class="text-[10.5px] text-sky-300/80 mb-1">Replying to @${escapeHtml(recent[0].reply_to_handle)}</div>` : ""}<div class="line-clamp-2">${escapeHtml(recent[0].text)}</div>`
        : (bsky.configured ? "No recent posts yet." : "Connect Bluesky in Connections to see feed activity.");
      if (prevEl) setHtmlIfChanged(prevEl, previewMarkup);
      if (wdPrevEl) setHtmlIfChanged(wdPrevEl, previewMarkup);
      renderBlueskyFeedList();
    }
    if (auto) {
      lastAutonomicEnabled = !!auto.enabled;
      const btn = document.getElementById("btnToggleAutonomic");
      const meta = document.getElementById("autonomicMeta");
      if (btn) {
        btn.textContent = auto.enabled ? "On" : "Off";
        btn.className = auto.enabled
          ? "text-[11.5px] px-3.5 py-1.5 rounded-full bg-emerald-500/20 border border-emerald-400/40 text-emerald-300 cursor-pointer shrink-0"
          : "text-[11.5px] px-3.5 py-1.5 rounded-full bg-[#1b1b24] border border-white/[0.08] text-[#9a9aa3] cursor-pointer shrink-0";
      }
      if (meta) {
        meta.textContent = auto.last_reflex_summary
          ? `${auto.reflexes_fired_total} reflexes — ${auto.last_reflex_summary}`
          : `${auto.reflexes_fired_total} reflexes, ${auto.overrides_learned} overrides learned`;
      }
    }
    if (st) renderScreenTimeCard(st);
  } catch (_) {}
}

function renderScreenTimeCard(st) {
  const totalEl = document.getElementById("screenTimeTotal");
  const subEl = document.getElementById("screenTimeSubtitle");
  const secEl = document.getElementById("screenTimeSecondary");
  const deltaEl = document.getElementById("screenTimeDelta");
  const barEl = document.getElementById("screenTimeStackedBar");
  const hourlyEl = document.getElementById("screenTimeHourlyBars");
  const axisEl = document.getElementById("screenTimeAxisLabels");
  const catsEl = document.getElementById("screenTimeCategories");
  const fmtMin = (m) => {
    const tm = Math.round(m || 0);
    if (tm >= 60) {
      const h = Math.floor(tm / 60);
      const rm = tm % 60;
      return rm > 0 ? `${h}h ${rm}m` : `${h}h`;
    }
    if (m >= 1) return `${tm}m`;
    if (m > 0) return `${Math.max(1, Math.round(m * 60))}s`;
    return "0m";
  };
  const range = st.range || "today";
  const isMultiDay = range === "7d" || range === "30d";
  if (subEl) {
    subEl.textContent = isMultiDay
      ? `${st.range_label || "Last 7 days"} daily average`
      : (st.range_label || "Today");
  }
  if (totalEl) {
    const headline = isMultiDay ? (st.daily_average_minutes ?? st.total_active_minutes ?? 0) : (st.total_active_minutes || 0);
    totalEl.textContent = fmtMin(headline);
    totalEl.title = `${st.total_actions || 0} actions`;
  }
  if (secEl) {
    secEl.textContent = isMultiDay
      ? `Total ${fmtMin(st.total_active_minutes || 0)}`
      : `${st.total_actions || 0} actions`;
  }
  if (deltaEl) {
    if (typeof st.delta_pct === "number") {
      const absPct = Math.round(Math.abs(st.delta_pct));
      const targetMap = { today: "yesterday", "24h": "prior 24h", "7d": "prior week", "30d": "prior 30d" };
      const target = targetMap[range] || "prior period";
      if (absPct < 3) {
        deltaEl.textContent = `Even vs ${target}`;
        deltaEl.className = "text-[11px] font-medium text-[#8a8a96]";
      } else {
        const down = st.delta_pct < 0;
        deltaEl.textContent = `${down ? "↓" : "↑"} ${absPct}% vs ${target}`;
        deltaEl.className = down
          ? "text-[11px] font-medium text-emerald-400"
          : "text-[11px] font-medium text-sky-400";
      }
    } else {
      deltaEl.textContent = "";
    }
  }
  const catColorById = {};
  for (const c of st.categories || []) catColorById[c.id] = c.color || "#38bdf8";
  const stSig = JSON.stringify({
    range,
    cats: (st.categories || []).map((c) => [c.id, Math.round(c.minutes || 0), c.actions]),
    buckets: ((st.buckets && st.buckets.length) ? st.buckets : (st.hourly || [])).map((b) => [b.label || b.hour, Math.round(b.minutes || 0), b.events]),
    axis: st.axis_labels || [],
  });
  if (barEl && !isSameDomSig(barEl, `stbar:${stSig}`)) {
    barEl.innerHTML = "";
    for (const c of st.categories || []) {
      if ((c.share_pct || 0) <= 0.4) continue;
      const seg = document.createElement("div");
      seg.style.width = `${Math.max(2, c.share_pct)}%`;
      seg.style.background = c.color || "#38bdf8";
      seg.title = `${c.label}: ${fmtMin(c.minutes)} (${c.share_pct.toFixed(0)}%)`;
      barEl.appendChild(seg);
    }
  }
  if (hourlyEl && !isSameDomSig(hourlyEl, `sthr:${stSig}`)) {
    hourlyEl.innerHTML = "";
    const buckets = (st.buckets && st.buckets.length) ? st.buckets : (st.hourly || []);
    const rawMax = Math.max(0, ...buckets.map((b) => b.minutes || 0));
    const maxVal = isMultiDay ? Math.max(30, rawMax * 1.1) : Math.max(15, Math.min(60, Math.max(rawMax * 1.1, 30)));
    hourlyEl.style.gap = buckets.length <= 10 ? "8px" : "3px";
    for (const b of buckets) {
      const col = document.createElement("div");
      col.className = "flex-1 h-full flex flex-col justify-end";
      const bar = document.createElement("div");
      const pct = b.minutes > 0 ? Math.max(8, Math.min(100, Math.round((b.minutes / maxVal) * 100))) : 4;
      bar.className = `w-full overflow-hidden flex flex-col-reverse ${buckets.length <= 10 ? "rounded-t-[5px]" : "rounded-t-[3px]"} transition-all`;
      bar.style.height = `${pct}%`;
      if (b.minutes > 0 && b.slices && b.slices.length) {
        for (const sl of b.slices) {
          const sEl = document.createElement("div");
          sEl.style.flexGrow = String(Math.max(0.01, sl.minutes));
          sEl.style.background = sl.color || "#38bdf8";
          bar.appendChild(sEl);
        }
      } else {
        bar.style.background = b.minutes > 0
          ? (catColorById[b.top_category] || "#38bdf8")
          : (b.is_future ? "var(--sc-bar-future, rgba(255,255,255,0.03))" : "var(--sc-bar-empty, rgba(255,255,255,0.07))");
      }
      const lbl = b.label || `${String(b.hour || 0).padStart(2, "0")}:00`;
      bar.title = `${lbl} — ${fmtMin(b.minutes || 0)} (${b.events || 0} actions)`;
      col.appendChild(bar);
      hourlyEl.appendChild(col);
    }
  }
  if (axisEl && st.axis_labels && st.axis_labels.length) {
    setHtmlIfChanged(axisEl, st.axis_labels
      .map((l) => `<span class="${range === "7d" ? "flex-1 text-center" : ""}">${escapeHtml(l)}</span>`)
      .join(""));
  }
  if (catsEl && !isSameDomSig(catsEl, `stcats:${stSig}`)) {
    catsEl.innerHTML = "";
    const shown = (st.categories || []).slice(0, 6);
    if (shown.length === 0) {
      catsEl.innerHTML = `<div class="text-[11.5px] text-[#7a7a85]">Quiet during ${(st.range_label || "this window").toLowerCase()}</div>`;
    } else {
      for (const c of shown) {
        const row = document.createElement("div");
        row.className = "flex items-center justify-between gap-2 text-[12px]";
        row.innerHTML = `
          <span class="flex items-center gap-2 min-w-0 text-[#e4e4e7]">
            <span class="w-2.5 h-2.5 rounded-full shrink-0" style="background:${c.color}"></span>
            <span class="truncate">${escapeHtml(c.label)}</span>
          </span>
          <span class="flex items-center gap-2.5 tabular shrink-0">
            <span class="text-[#d4d6e0] font-medium">${fmtMin(c.minutes)}</span>
            <span class="text-[#6e7280] text-[11px]">${c.actions}</span>
          </span>
        `;
        catsEl.appendChild(row);
      }
    }
  }
}

document.getElementById("screenTimeRangeTabs")?.querySelectorAll("[data-st-range]").forEach((btn) => {
  btn.addEventListener("click", async () => {
    const range = btn.dataset.stRange || "today";
    window.__screenTimeRange = range;
    document.getElementById("screenTimeRangeTabs")?.querySelectorAll("[data-st-range]").forEach((b) => {
      const active = b.dataset.stRange === range;
      b.className = active
        ? "px-2 py-1 rounded-md text-[11px] font-medium bg-white/[0.14] text-white cursor-pointer"
        : "px-2 py-1 rounded-md text-[11px] font-medium text-[#8a8a96] hover:text-white cursor-pointer";
    });
    try {
      const r = await fetch(resolveHubAssetUrl(`/api/screen-time?range=${encodeURIComponent(range)}`));
      if (r.ok) renderScreenTimeCard(await r.json());
    } catch {}
  });
});

document.getElementById("btnBskyPulse")?.addEventListener("click", async () => {
  const btn = document.getElementById("btnBskyPulse");
  if (btn) btn.textContent = "…";
  try {
    await fetch(resolveHubAssetUrl("/api/bluesky/pulse"), { method: "POST" });
    await refreshWorldSenses(true);
    await refreshSnapshot();
  } catch (_) {}
  if (btn) btn.textContent = "Pulse";
});

document.getElementById("btnToggleAutonomic")?.addEventListener("click", async () => {
  await fetch(resolveHubAssetUrl("/api/autonomic/toggle"), {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ enabled: !lastAutonomicEnabled }),
  });
  await refreshWorldSenses(true);
});

// ---- Shared Lightweight Techno-Sci-Fi Canvas Animator (active tab only!) ----
let ambientLastFrame = 0;
function drawAmbientCanvases(now) {
  requestAnimationFrame(drawAmbientCanvases);
  if (document.hidden || now - ambientLastFrame < 33) return; // ~30fps cap
  ambientLastFrame = now;
  const t = now * 0.001;
  const isLight = document.documentElement.dataset.theme === "light";

  if (activeHubTab === "overview") {
    // 1. Full-Bleed Harmonized Resonance & Endocrine Chemical Tide Field
    const ec = document.getElementById("energyAuraCanvas");
    if (ec) {
      const ctx = ec.getContext("2d");
      const w = ec.width, h = ec.height;
      ctx.clearRect(0, 0, w, h);
      const warmth = Math.max(0, Math.min(1, liveVisualState.warmth ?? 0.55));
      const itch = Math.max(0, Math.min(1, liveVisualState.itch ?? 0.1));
      const bored = Math.max(0, Math.min(1, liveVisualState.boredom ?? 0.1));
      const energy = Math.max(0.15, Math.min(1, liveVisualState.energy ?? 0.78));
      const sat = Math.max(0, Math.min(1, liveVisualState.socialSat ?? 0.3));
      const endo = liveVisualState.endocrine || {};
      const drive = endo.drive ?? 0.34;
      const strain = endo.strain ?? 0.14;
      const bonding = endo.bonding ?? 0.42;
      const quiet = endo.quiet ?? 0.14;
      const agit = endo.agitation ?? 0.0;
      const arousal = endo.arousal ?? 0.36;

      // Chemical tide shifts primary hue organically:
      // agitation/rage -> crimson-ember (4°), bonding/warmth -> amber-rose (28°),
      // drive/electric -> cyan (196°), nocturnal quiet/melancholy -> deep indigo (242°)
      let baseHue = warmth * 34 + (1 - warmth) * (186 + bored * 95);
      if (agit >= 0.28) {
        baseHue = 4 + (1 - agit) * 18;
      } else if (quiet >= 0.48) {
        baseHue = 238 + quiet * 16;
      } else if (drive >= 0.56) {
        baseHue = 194;
      } else if (bonding >= 0.58) {
        baseHue = 338 * 0.35 + 32 * 0.65;
      }
      const speedScale = (0.50 + (1 - sat * 0.38) * (0.42 + itch * 0.7 + bored * 0.5 + arousal * 0.8 + agit * 1.15)) * (1 - quiet * 0.38);

      ctx.save();
      ctx.globalCompositeOperation = isLight ? "source-over" : "lighter";

      // Full-card atmospheric wash driven by live chemical tide
      const g1 = ctx.createRadialGradient(w * (0.34 + 0.08 * Math.sin(t * 0.3)), h * 0.42, 14, w * 0.42, h * 0.44, w * 0.72);
      const washL1 = isLight ? 60 : (agit > 0.3 ? 52 : 56);
      const washA1 = isLight ? (0.12 + Math.max(warmth, agit, drive) * 0.14) : (0.20 + Math.max(warmth, agit, drive) * 0.20);
      g1.addColorStop(0, `hsla(${baseHue.toFixed(1)}, 88%, ${washL1}%, ${washA1.toFixed(3)})`);
      g1.addColorStop(0.55, `hsla(${((baseHue + (agit > 0.25 ? 16 : 28)) % 360).toFixed(1)}, 82%, ${isLight ? 56 : 44}%, ${(isLight ? 0.05 + energy * 0.05 : 0.08 + energy * 0.08).toFixed(3)})`);
      g1.addColorStop(1, "rgba(0,0,0,0)");
      ctx.fillStyle = g1;
      ctx.fillRect(0, 0, w, h);

      if (itch > 0.08 || bored > 0.08 || strain > 0.25 || bonding > 0.48) {
        const secHue = agit > 0.25 ? 352 : (bonding > 0.52 ? 330 : (itch >= bored ? 196 : 265));
        const secStrength = Math.max(itch, bored, strain, bonding * 0.6);
        const g2 = ctx.createRadialGradient(w * 0.76, h * 0.48, 8, w * 0.76, h * 0.48, w * 0.50);
        g2.addColorStop(0, `hsla(${secHue}, 86%, ${isLight ? 58 : 60}%, ${(isLight ? 0.06 + secStrength * 0.14 : 0.09 + secStrength * 0.22).toFixed(3)})`);
        g2.addColorStop(1, "rgba(0,0,0,0)");
        ctx.fillStyle = g2;
        ctx.fillRect(0, 0, w, h);
      }

      // Multi-hormone harmonic silk ribbons (smooth silk when calm/warm, sharp tension overtones when agitated!)
      const ribbons = [
        { freq: 2.5 + agit * 1.4, speed: 0.75 * speedScale, amp: 24 * (0.45 + Math.max(warmth, bonding) * 0.60), hue: agit > 0.3 ? 6 : (34 + (1 - warmth) * 145), a: 0.32 + Math.max(warmth, agit) * 0.42, lw: 2.2, yOff: 0.48, jitter: agit * 5.5 },
        { freq: 4.2 + drive * 1.6, speed: -0.95 * speedScale, amp: 18 * (0.28 + Math.max(itch, drive) * 0.90), hue: 196, a: 0.18 + Math.max(itch, drive * 0.75) * 0.52, lw: 1.6, yOff: 0.44, jitter: agit * 3.0 },
        { freq: 3.2, speed: 0.55 * speedScale, amp: 19 * (0.24 + Math.max(bored, quiet, strain) * 0.85), hue: agit > 0.25 ? 350 : (quiet > 0.40 ? 242 : 326), a: 0.16 + Math.max(bored, quiet, strain, bonding * 0.5) * 0.48, lw: 1.35, yOff: 0.52, jitter: agit * 4.0 },
      ];
      for (const rb of ribbons) {
        ctx.beginPath();
        for (let i = 0; i <= 92; i++) {
          const u = i / 92;
          const env = Math.pow(Math.sin(u * Math.PI), 0.8);
          const tension = rb.jitter > 0.2 ? Math.sin(u * 29 + t * 8.5) * rb.jitter * env : 0;
          const y = h * rb.yOff + Math.sin(u * rb.freq * Math.PI + t * rb.speed) * rb.amp * env + tension;
          if (i === 0) ctx.moveTo(u * w, y); else ctx.lineTo(u * w, y);
        }
        ctx.strokeStyle = isLight
          ? `hsla(${rb.hue.toFixed(1)}, 84%, 44%, ${Math.min(0.82, rb.a * 1.05).toFixed(3)})`
          : `hsla(${rb.hue.toFixed(1)}, 95%, 68%, ${Math.min(0.88, rb.a).toFixed(3)})`;
        ctx.lineWidth = rb.lw;
        ctx.shadowColor = isLight
          ? `hsla(${rb.hue.toFixed(1)}, 88%, 52%, 0.35)`
          : `hsla(${rb.hue.toFixed(1)}, 100%, 62%, 0.65)`;
        ctx.shadowBlur = isLight ? 8 : 14;
        ctx.stroke();
      }
      ctx.restore();
    }

    // 2. The Mind Field: Endocrine Weather Atmosphere + Real Evolving Pattern Fabric
    const bc = document.getElementById("brainConstellationCanvas");
    if (bc) {
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      const rect = bc.getBoundingClientRect();
      const cssW = Math.max(100, Math.round(rect.width || 420));
      const cssH = Math.max(100, Math.round(rect.height || 320));
      if (bc.width !== Math.round(cssW * dpr) || bc.height !== Math.round(cssH * dpr)) {
        bc.width = Math.round(cssW * dpr);
        bc.height = Math.round(cssH * dpr);
      }
      const ctx = bc.getContext("2d");
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, cssW, cssH);

      const fab = liveVisualState.fabric;
      const endo = fab?.endocrine || {};
      const energyFactor = Math.max(0.25, Math.min(1.2, (fab?.energy ?? liveVisualState.energy ?? 0.7) * 1.15));
      const drive = endo.drive ?? 0.35;
      const strain = endo.strain ?? 0.05;
      const bonding = endo.bonding ?? 0.45;
      const quiet = endo.quiet ?? 0.15;

      // Layer A: Subtle Editorial Obsidian Atmosphere (restrained source-over washes, never harsh additive clipping)
      ctx.save();
      ctx.globalCompositeOperation = "source-over";
      const weatherOrbs = [
        { x: cssW * (0.30 + 0.05 * Math.sin(t * 0.18 * energyFactor)), y: cssH * (0.44 + 0.04 * Math.cos(t * 0.15)), r: cssW * 0.44, color: `rgba(217, 152, 74, ${(0.03 + bonding * 0.065).toFixed(3)})` },
        { x: cssW * (0.70 + 0.05 * Math.cos(t * 0.22 * energyFactor)), y: cssH * (0.48 + 0.05 * Math.sin(t * 0.19)), r: cssW * 0.42, color: `rgba(74, 168, 224, ${(0.03 + drive * 0.065).toFixed(3)})` },
        { x: cssW * (0.50 + 0.04 * Math.sin(t * 0.28)), y: cssH * (0.58 + 0.04 * Math.cos(t * 0.24)), r: cssW * 0.36, color: strain > 0.25 ? `rgba(224, 108, 132, ${(strain * 0.09).toFixed(3)})` : `rgba(118, 122, 206, ${(0.025 + quiet * 0.055).toFixed(3)})` },
      ];
      for (const orb of weatherOrbs) {
        const g = ctx.createRadialGradient(orb.x, orb.y, 4, orb.x, orb.y, orb.r);
        g.addColorStop(0, orb.color);
        g.addColorStop(1, "rgba(0,0,0,0)");
        ctx.fillStyle = g;
        ctx.beginPath();
        ctx.arc(orb.x, orb.y, orb.r, 0, Math.PI * 2);
        ctx.fill();
      }

      // Layer B: Real Evolving PatternCell Topology with Auto-Zoom Camera & Decluttered Filaments
      const fabCells = Array.isArray(fab?.cells) && fab.cells.length > 0 ? fab.cells : null;
      if (fabCells) {
        const padX = 20;
        const padTop = 64;
        const padBot = 140;
        const usableW = Math.max(80, cssW - padX * 2);
        const usableH = Math.max(96, cssH - padTop - padBot);

        // Auto-zoom camera: fit exact live bounding box of all nodes so they fill right up to the edges
        let rawMinX = Infinity, rawMaxX = -Infinity, rawMinY = Infinity, rawMaxY = -Infinity;
        for (const c of fabCells) {
          const cx = c.x ?? 0.5;
          const cy = c.y ?? 0.5;
          if (cx < rawMinX) rawMinX = cx;
          if (cx > rawMaxX) rawMaxX = cx;
          if (cy < rawMinY) rawMinY = cy;
          if (cy > rawMaxY) rawMaxY = cy;
        }
        const tgtSpanX = Math.max(0.02, rawMaxX - rawMinX);
        const tgtSpanY = Math.max(0.02, rawMaxY - rawMinY);
        const tgtMinX = rawMinX - tgtSpanX * 0.03;
        const tgtMaxX = rawMaxX + tgtSpanX * 0.03;
        const tgtMinY = rawMinY - tgtSpanY * 0.03;
        const tgtMaxY = rawMaxY + tgtSpanY * 0.03;

        if (!liveVisualState.mindCam) {
          liveVisualState.mindCam = { minX: tgtMinX, maxX: tgtMaxX, minY: tgtMinY, maxY: tgtMaxY };
        } else {
          const cam = liveVisualState.mindCam;
          const k = 0.08;
          cam.minX += (tgtMinX - cam.minX) * k;
          cam.maxX += (tgtMaxX - cam.maxX) * k;
          cam.minY += (tgtMinY - cam.minY) * k;
          cam.maxY += (tgtMaxY - cam.maxY) * k;
        }
        const cam = liveVisualState.mindCam;
        const spanX = Math.max(0.02, cam.maxX - cam.minX);
        const spanY = Math.max(0.02, cam.maxY - cam.minY);

        // Gentle rank blend (28%) decompresses skewed sub-clusters while keeping true neighborhood topology
        const rankX = new Map();
        const rankY = new Map();
        if (fabCells.length > 1) {
          const byX = [...fabCells].sort((a, b) => (a.x ?? 0.5) - (b.x ?? 0.5));
          const byY = [...fabCells].sort((a, b) => (a.y ?? 0.5) - (b.y ?? 0.5));
          const denom = fabCells.length - 1;
          byX.forEach((c, idx) => rankX.set(c.id, idx / denom));
          byY.forEach((c, idx) => rankY.set(c.id, idx / denom));
        }

        const posById = new Map();
        const projected = [];
        for (const c of fabCells) {
          const linX = Math.max(0, Math.min(1, ((c.x ?? 0.5) - cam.minX) / spanX));
          const linY = Math.max(0, Math.min(1, ((c.y ?? 0.5) - cam.minY) / spanY));
          const nx = fabCells.length > 2 ? linX * 0.72 + (rankX.get(c.id) ?? linX) * 0.28 : linX;
          const ny = fabCells.length > 2 ? linY * 0.72 + (rankY.get(c.id) ?? linY) * 0.28 : linY;
          const driftX = Math.sin(t * (0.26 + (c.activation || 0) * 0.32) * energyFactor + c.id * 1.7) * (1.2 + (c.activation || 0) * 1.5);
          const driftY = Math.cos(t * (0.22 + (c.activation || 0) * 0.28) * energyFactor + c.id * 2.3) * (1.1 + (c.activation || 0) * 1.4);
          const px = Math.max(padX - 6, Math.min(cssW - padX + 6, padX + nx * usableW + driftX));
          const py = Math.max(padTop - 4, Math.min(cssH - padBot + 4, padTop + ny * usableH + driftY));
          posById.set(c.id, { x: px, y: py, cell: c });
          projected.push({ x: px, y: py, cell: c });
        }
        liveVisualState.fabricProjected = projected;

        // Thin Hebbian edges to top 2 strongest links per node (capped at ~110) so the field stays crisp & airy
        const rawEdges = Array.isArray(fab.edges) ? fab.edges : [];
        const sortedEdges = [...rawEdges].sort((a, b) => (b.weight || 0) - (a.weight || 0));
        const deg = new Map();
        const fabEdges = [];
        for (const e of sortedEdges) {
          const da = deg.get(e.source) || 0;
          const db = deg.get(e.target) || 0;
          if (da < 2 || db < 2) {
            fabEdges.push(e);
            deg.set(e.source, da + 1);
            deg.set(e.target, db + 1);
            if (fabEdges.length >= 110) break;
          }
        }
        for (const e of fabEdges) {
          const a = posById.get(e.source);
          const b = posById.get(e.target);
          if (!a || !b) continue;
          const liveBoost = Math.max(a.cell.activation || 0, b.cell.activation || 0);
          const alpha = isLight
            ? Math.min(0.42, 0.10 + (e.weight || 0.2) * 0.16 + liveBoost * 0.16)
            : Math.min(0.26, 0.04 + (e.weight || 0.2) * 0.11 + liveBoost * 0.14);
          ctx.strokeStyle = isLight
            ? (liveBoost > 0.35
                ? `rgba(2, 132, 199, ${alpha.toFixed(3)})`
                : `rgba(71, 85, 118, ${alpha.toFixed(3)})`)
            : (liveBoost > 0.35
                ? `rgba(176, 206, 245, ${alpha.toFixed(3)})`
                : `rgba(148, 163, 198, ${alpha.toFixed(3)})`);
          ctx.lineWidth = (isLight ? 0.7 : 0.55) + (e.weight || 0.2) * 0.65;
          ctx.beginPath();
          ctx.moveTo(a.x, a.y);
          ctx.lineTo(b.x, b.y);
          ctx.stroke();
        }

        // Subtle traveling synaptic spark
        if (fabEdges.length > 0 && Math.random() < 0.045 * energyFactor && liveVisualState.brainPulses.length < 8) {
          const edge = fabEdges[Math.floor(Math.random() * fabEdges.length)];
          const rev = Math.random() > 0.5;
          liveVisualState.brainPulses.push({
            fromId: rev ? edge.target : edge.source,
            toId: rev ? edge.source : edge.target,
            t: 0,
            speed: (0.011 + Math.random() * 0.008) * energyFactor,
            color: "#7dd3fc",
          });
        }

        // PatternCell Nodes (harmonious muted Subcore palette — zero blown-out neon!)
        for (const p of projected) {
          const c = p.cell;
          const act = c.activation || 0;
          const vit = c.vitality || 0.5;
          const mye = c.myelination || 0.1;
          const adapt = c.adaptation || 0;
          const val = c.valence || 0;

          let baseColor = isLight ? "#64748b" : "#8b98b2";
          if (c.kind === "person") baseColor = isLight ? "#0284c7" : "#60b8e8";
          else if (c.kind === "bridge") baseColor = isLight ? "#7c3aed" : "#b593e8";
          else if (c.kind === "skill") baseColor = isLight ? "#059669" : "#52c49c";
          else if (c.kind === "intention") baseColor = isLight ? "#d97706" : "#e6b45c";
          else if (val >= 0.22) baseColor = isLight ? "#d97706" : "#dfa154";
          else if (val <= -0.22) baseColor = isLight ? "#e11d48" : "#df7a8e";
          else baseColor = isLight ? "#4f46e5" : "#8d96d6";

          const dimFactor = Math.max(0.32, 1 - adapt * 0.58);
          const coreR = (1.7 + vit * 1.4 + mye * 1.5 + act * 1.6);

          // Restrained soft glow only on actively firing or strongly myelinated nodes
          if (act > 0.18 || mye > 0.55) {
            const auraR = coreR * (2.6 + act * 2.2);
            const auraAlpha = Math.min(0.22, (0.04 + act * 0.16) * dimFactor);
            const aHex = Math.round(auraAlpha * 255).toString(16).padStart(2, "0");
            const gr = ctx.createRadialGradient(p.x, p.y, 0.5, p.x, p.y, auraR);
            gr.addColorStop(0, `${baseColor}${aHex}`);
            gr.addColorStop(1, "rgba(0,0,0,0)");
            ctx.fillStyle = gr;
            ctx.beginPath();
            ctx.arc(p.x, p.y, auraR, 0, Math.PI * 2);
            ctx.fill();
          }

          // Subtle thin halo for armed intentions or open multi-day tension
          if ((c.motor && c.motor.armed) || (c.tension || 0) >= 0.40) {
            const ringCol = (c.tension || 0) >= 0.40 ? (isLight ? "#d97706" : "#e6b45c") : baseColor;
            ctx.strokeStyle = `${ringCol}66`;
            ctx.lineWidth = 1.0;
            ctx.beginPath();
            ctx.arc(p.x, p.y, coreR + 3.2, 0, Math.PI * 2);
            ctx.stroke();
          }

          ctx.globalAlpha = isLight
            ? Math.min(0.96, (0.52 + vit * 0.28 + act * 0.26) * dimFactor)
            : Math.min(0.92, (0.32 + vit * 0.34 + act * 0.32) * dimFactor);
          ctx.fillStyle = baseColor;
          ctx.beginPath();
          ctx.arc(p.x, p.y, coreR, 0, Math.PI * 2);
          ctx.fill();
          ctx.globalAlpha = 1;
        }

        // Forward Horizon Arc: delicate dashed pull toward top unresolved tension attractor
        if (fab.day_horizon && fab.day_horizon.anchor_cell_id != null) {
          const anc = posById.get(fab.day_horizon.anchor_cell_id);
          if (anc) {
            const sx = cssW * 0.5;
            const sy = padTop + usableH * 0.5;
            const mx = (sx + anc.x) * 0.5 + (anc.y - sy) * 0.22;
            const my = (sy + anc.y) * 0.5 - (anc.x - sx) * 0.22;
            ctx.save();
            ctx.setLineDash([4, 6]);
            ctx.lineDashOffset = -t * 10;
            ctx.strokeStyle = isLight ? "rgba(217, 119, 6, 0.55)" : "rgba(230, 180, 92, 0.42)";
            ctx.lineWidth = 1.15;
            ctx.beginPath();
            ctx.moveTo(sx, sy);
            ctx.quadraticCurveTo(mx, my, anc.x, anc.y);
            ctx.stroke();
            ctx.restore();
          }
        }

        // Soft traveling pulses along real Hebbian edges
        for (let i = liveVisualState.brainPulses.length - 1; i >= 0; i--) {
          const pulse = liveVisualState.brainPulses[i];
          pulse.t += pulse.speed;
          if (pulse.t >= 1) {
            liveVisualState.brainPulses.splice(i, 1);
            continue;
          }
          const na = posById.get(pulse.fromId);
          const nb = posById.get(pulse.toId);
          if (!na || !nb) {
            liveVisualState.brainPulses.splice(i, 1);
            continue;
          }
          const px = na.x + (nb.x - na.x) * pulse.t;
          const py = na.y + (nb.y - na.y) * pulse.t;
          const gr = ctx.createRadialGradient(px, py, 0.3, px, py, 5.5);
          gr.addColorStop(0, isLight ? "rgba(2, 132, 199, 0.92)" : "rgba(224, 242, 254, 0.85)");
          gr.addColorStop(0.5, isLight ? "rgba(56, 189, 248, 0.42)" : "rgba(125, 211, 252, 0.35)");
          gr.addColorStop(1, "rgba(0,0,0,0)");
          ctx.fillStyle = gr;
          ctx.beginPath();
          ctx.arc(px, py, 5.5, 0, Math.PI * 2);
          ctx.fill();
        }
      }
      ctx.restore();
    }
  } else if (activeHubTab === "inner") {
    // 3. Obsessions Aurora Canvas
    const ac = document.getElementById("obsessionsAuroraCanvas");
    if (ac) {
      const ctx = ac.getContext("2d");
      const w = ac.width, h = ac.height;
      ctx.clearRect(0, 0, w, h);
      ctx.save();
      ctx.globalCompositeOperation = isLight ? "source-over" : "lighter";
      const orbs = [
        { x: w * (0.25 + 0.14 * Math.sin(t * 0.32)), y: h * (0.3 + 0.12 * Math.cos(t * 0.28)), r: w * 0.42, c: isLight ? "rgba(139, 92, 246, 0.14)" : "rgba(139, 92, 246, 0.28)" },
        { x: w * (0.76 + 0.12 * Math.cos(t * 0.25)), y: h * (0.65 + 0.15 * Math.sin(t * 0.36)), r: w * 0.38, c: isLight ? "rgba(14, 165, 233, 0.11)" : "rgba(56, 189, 248, 0.20)" },
        { x: w * (0.5 + 0.18 * Math.sin(t * 0.19 + 1.4)), y: h * 0.45, r: w * 0.32, c: isLight ? "rgba(217, 70, 239, 0.09)" : "rgba(232, 121, 249, 0.16)" },
      ];
      for (const o of orbs) {
        const g = ctx.createRadialGradient(o.x, o.y, 4, o.x, o.y, o.r);
        g.addColorStop(0, o.c);
        g.addColorStop(1, "rgba(0,0,0,0)");
        ctx.fillStyle = g;
        ctx.fillRect(0, 0, w, h);
      }
      ctx.restore();
    }

    // 4. Power & Arousal Oscilloscope Canvas
    const pc = document.getElementById("powerScopeCanvas");
    if (pc) {
      const ctx = pc.getContext("2d");
      const w = pc.width, h = pc.height;
      ctx.clearRect(0, 0, w, h);
      // Grid lines
      ctx.strokeStyle = isLight ? "rgba(15, 23, 42, 0.06)" : "rgba(255,255,255,0.04)";
      ctx.lineWidth = 1;
      for (let y = 25; y < h; y += 25) {
        ctx.beginPath(); ctx.moveTo(0, y); ctx.lineTo(w, y); ctx.stroke();
      }
      // Live arousal carrier wave
      ctx.beginPath();
      for (let i = 0; i <= 90; i++) {
        const u = i / 90;
        const histIdx = Math.min(liveVisualState.powerHistory.length - 1, Math.floor(u * liveVisualState.powerHistory.length));
        const base = liveVisualState.powerHistory[histIdx] || 0.35;
        const ripple = Math.sin(u * 14 - t * (1.8 + liveVisualState.arousal * 3)) * 0.08 * liveVisualState.arousal;
        const y = h - (0.18 + Math.min(0.75, base * 0.65 + ripple)) * h;
        if (i === 0) ctx.moveTo(u * w, y); else ctx.lineTo(u * w, y);
      }
      ctx.strokeStyle = isLight ? "#0891b2" : "#22d3ee";
      ctx.lineWidth = 1.9;
      ctx.shadowColor = isLight ? "rgba(8, 145, 178, 0.35)" : "rgba(34, 211, 238, 0.7)";
      ctx.shadowBlur = isLight ? 6 : 10;
      ctx.stroke();
      ctx.shadowBlur = 0;
    }
  } else if (activeHubTab === "home") {
    // 5. Vibe Hero Animated Harmonic Waveform Canvas (borderless Flow Studio aesthetic)
    const vc = document.getElementById("vibeHeroCanvas");
    if (vc) {
      const ctx = vc.getContext("2d");
      const w = vc.width, h = vc.height;
      const vm = VIBE_META[liveVisualState.vibeMode] || VIBE_META["Clear"];
      const hue = (vm.hue + Math.sin(t * 0.35) * 14 + 360) % 360;
      ctx.clearRect(0, 0, w, h);
      ctx.save();
      ctx.globalCompositeOperation = isLight ? "source-over" : "lighter";
      const bloom = ctx.createRadialGradient(w * 0.5, h * 0.52, 8, w * 0.5, h * 0.52, w * 0.52);
      bloom.addColorStop(0, `hsla(${hue}, 88%, ${isLight ? 58 : 60}%, ${isLight ? 0.16 : 0.28})`);
      bloom.addColorStop(0.5, `hsla(${(hue + 24) % 360}, 84%, ${isLight ? 54 : 48}%, ${isLight ? 0.07 : 0.12})`);
      bloom.addColorStop(1, "rgba(0,0,0,0)");
      ctx.fillStyle = bloom;
      ctx.fillRect(0, 0, w, h);

      // Particle ribbon mesh
      const cols = 64, rows = 8;
      for (let r = 0; r < rows; r++) {
        const rn = r / (rows - 1);
        const cw = 1 - Math.abs(rn - 0.5) * 1.6;
        for (let c = 0; c < cols; c++) {
          const xn = c / (cols - 1);
          const env = Math.pow(Math.sin(xn * Math.PI), 1.4);
          const y = h * 0.52
            + Math.sin(xn * vm.freq * 2.2 - t * 1.3 + rn * 1.1) * (h * 0.27 * vm.amp) * env
            + (rn - 0.5) * 26 * Math.cos(xn * 4.5 + t * 0.7) * env;
          ctx.fillStyle = isLight
            ? `hsla(${hue}, 82%, ${42 + cw * 12}%, ${(0.14 + 0.42 * env * cw).toFixed(3)})`
            : `hsla(${hue}, 94%, ${56 + cw * 24}%, ${(0.12 + 0.5 * env * cw).toFixed(3)})`;
          ctx.beginPath();
          ctx.arc(xn * w, y, 1.1 + 1.2 * env, 0, Math.PI * 2);
          ctx.fill();
        }
      }
      // Glowing harmonic spine
      for (const lw of [{ w: 2.3, l: isLight ? 42 : 78, a: 0.9, ph: 0 }, { w: 1.4, l: isLight ? 50 : 64, a: 0.45, ph: 1.2 }]) {
        ctx.beginPath();
        for (let i = 0; i <= 90; i++) {
          const xn = i / 90;
          const env = Math.pow(Math.sin(xn * Math.PI), 1.45);
          const y = h * 0.52 + Math.sin(xn * vm.freq * 2.1 - t * 1.35 + lw.ph) * (h * 0.27 * vm.amp) * env;
          if (i === 0) ctx.moveTo(xn * w, y); else ctx.lineTo(xn * w, y);
        }
        ctx.strokeStyle = `hsla(${hue}, ${isLight ? 86 : 98}%, ${lw.l}%, ${lw.a})`;
        ctx.lineWidth = lw.w;
        ctx.shadowColor = `hsla(${hue}, 90%, ${isLight ? 52 : 64}%, ${isLight ? 0.35 : 0.85})`;
        ctx.shadowBlur = isLight ? 8 : 16;
        ctx.stroke();
      }
      ctx.restore();
    }

    // 6. Live ECG Heart-Rate Trace Canvas
    const ecg = document.getElementById("ecgPulseCanvas");
    if (ecg) {
      const ctx = ecg.getContext("2d");
      const w = ecg.width, h = ecg.height;
      ctx.clearRect(0, 0, w, h);
      const bps = Math.max(0.7, Math.min(2.6, (liveVisualState.hrBpm || 68) / 60));
      ctx.beginPath();
      for (let i = 0; i <= 120; i++) {
        const u = i / 120;
        const phase = ((u * 2.2 - t * bps) % 1 + 1) % 1;
        let amp = 0;
        if (phase > 0.14 && phase < 0.22) amp = Math.sin(((phase - 0.14) / 0.08) * Math.PI) * 0.18;
        else if (phase >= 0.26 && phase < 0.29) amp = -0.22;
        else if (phase >= 0.29 && phase < 0.33) amp = 0.95;
        else if (phase >= 0.33 && phase < 0.36) amp = -0.35;
        else if (phase >= 0.44 && phase < 0.58) amp = Math.sin(((phase - 0.44) / 0.14) * Math.PI) * 0.28;
        const y = h * 0.58 - amp * (h * 0.45);
        if (i === 0) ctx.moveTo(u * w, y); else ctx.lineTo(u * w, y);
      }
      ctx.strokeStyle = isLight ? "#e11d48" : "#fb7185";
      ctx.lineWidth = 2;
      ctx.shadowColor = isLight ? "rgba(225, 29, 72, 0.35)" : "rgba(251, 113, 133, 0.75)";
      ctx.shadowBlur = isLight ? 5 : 9;
      ctx.stroke();
      ctx.shadowBlur = 0;
    }
  }
}
requestAnimationFrame(drawAmbientCanvases);
