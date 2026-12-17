// Native ES module: Desktop/Web FaceTime live camera feed + on-demand Vision Snapshot.
const FRAME_DIM = 256;
let videoStream = null, frameTimer = null, uploadInFlight = false, snapshotInFlight = false;
let prevLumaGrid = null, lastSentAt = 0, activeCallbacks = {};

const apiUrl = (path) => (typeof globalThis.resolveHubAssetUrl === "function" ? globalThis.resolveHubAssetUrl(path) : path);
const selectedVoice = () => document.getElementById("voiceModelSelect")?.value || undefined;
const reportStatus = (msg) => {
  if (activeCallbacks.onStatus) activeCallbacks.onStatus(msg);
  else { const el = document.getElementById("voiceStatusLine"); if (el) el.textContent = msg; }
};

/** Downsample RGBA buffer into an 8x8 normalized luminance grid (parity with iOS). */
export function computeLumaGrid8x8FromRgba(rgba, width, height) {
  const grid = new Array(64).fill(0);
  if (!rgba || width <= 0 || height <= 0) return grid;
  const cw = Math.max(1, Math.floor(width / 8)), ch = Math.max(1, Math.floor(height / 8));
  const sx = Math.max(1, Math.floor(cw / 4)), sy = Math.max(1, Math.floor(ch / 4));
  for (let gy = 0; gy < 8; gy++) {
    for (let gx = 0; gx < 8; gx++) {
      let sum = 0, count = 0;
      for (let y = gy * ch; y < Math.min(height, (gy + 1) * ch); y += sy) {
        for (let x = gx * cw; x < Math.min(width, (gx + 1) * cw); x += sx) {
          const i = (y * width + x) * 4;
          sum += (0.299 * rgba[i] + 0.587 * rgba[i + 1] + 0.114 * rgba[i + 2]) / 255;
          count++;
        }
      }
      grid[gy * 8 + gx] = count > 0 ? sum / count : 0;
    }
  }
  return grid;
}

export const isFaceTimeVideoActive = () => Boolean(videoStream);

function setVideoControlsVisible(active) {
  document.getElementById("faceTimePreviewWrap")?.classList.toggle("hidden", !active);
  document.getElementById("btnVoiceSnapshot")?.classList.toggle("hidden", !active);
  const camBtn = document.getElementById("btnVoiceCamera");
  if (camBtn) { camBtn.setAttribute("aria-pressed", active ? "true" : "false"); camBtn.classList.toggle("text-sky-300", active); }
}

function captureSquareFrame(videoEl) {
  if (!videoEl || videoEl.readyState < 2 || !videoEl.videoWidth || !videoEl.videoHeight) return null;
  const canvas = document.createElement("canvas");
  canvas.width = FRAME_DIM; canvas.height = FRAME_DIM;
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) return null;
  const side = Math.min(videoEl.videoWidth, videoEl.videoHeight);
  ctx.drawImage(videoEl, (videoEl.videoWidth - side) * 0.5, (videoEl.videoHeight - side) * 0.5, side, side, 0, 0, FRAME_DIM, FRAME_DIM);
  const lumaGrid = computeLumaGrid8x8FromRgba(ctx.getImageData(0, 0, FRAME_DIM, FRAME_DIM).data, FRAME_DIM, FRAME_DIM);
  const dataUrl = canvas.toDataURL("image/jpeg", 0.75), comma = dataUrl.indexOf(",");
  return comma < 0 ? null : { jpegBase64: dataUrl.slice(comma + 1), lumaGrid };
}

async function tickLiveFrame() {
  if (!videoStream || uploadInFlight || document.hidden) return;
  const frame = captureSquareFrame(document.getElementById("faceTimeVideo"));
  if (!frame) return;
  let maxDelta = 0;
  if (prevLumaGrid?.length === frame.lumaGrid.length) {
    for (let i = 0; i < frame.lumaGrid.length; i++) maxDelta = Math.max(maxDelta, Math.abs(frame.lumaGrid[i] - prevLumaGrid[i]));
  }
  prevLumaGrid = frame.lumaGrid;
  const now = performance.now();
  if (now - lastSentAt < (maxDelta > 0.06 ? 250 : 500)) return;
  lastSentAt = now; uploadInFlight = true;
  try {
    const res = await fetch(apiUrl("/api/vision/live-frame"), {
      method: "POST", headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ jpeg_base64: frame.jpegBase64, luma_grid: frame.lumaGrid, tier1_score: maxDelta, panning: false, thermal_mode: "4hz", voice: selectedVoice() }),
    });
    if (res.ok && videoStream) {
      const data = await res.json();
      if (data?.triggered && data?.audio_base64) activeCallbacks.onReaction?.(data, { force: false });
    }
  } catch {} finally { uploadInFlight = false; }
}

export async function startFaceTimeVideo(callbacks = {}) {
  activeCallbacks = callbacks || {};
  if (videoStream) return true;
  if (!navigator.mediaDevices?.getUserMedia) { reportStatus("Camera unavailable in this browser"); return false; }
  try {
    videoStream = await navigator.mediaDevices.getUserMedia({ video: { facingMode: "user", width: { ideal: 640 }, height: { ideal: 480 } }, audio: false });
    const videoEl = document.getElementById("faceTimeVideo");
    if (videoEl) { videoEl.srcObject = videoStream; await videoEl.play().catch(() => {}); }
    prevLumaGrid = null; lastSentAt = 0; setVideoControlsVisible(true);
    frameTimer = setInterval(tickLiveFrame, 250);
    return true;
  } catch {
    videoStream = null; setVideoControlsVisible(false);
    reportStatus("Camera permission declined — staying on voice");
    return false;
  }
}

export function stopFaceTimeVideo() {
  if (frameTimer) { clearInterval(frameTimer); frameTimer = null; }
  const hadStream = Boolean(videoStream);
  if (videoStream) { try { videoStream.getTracks().forEach((t) => t.stop()); } catch {} videoStream = null; }
  prevLumaGrid = null; uploadInFlight = false;
  const videoEl = document.getElementById("faceTimeVideo");
  if (videoEl) videoEl.srcObject = null;
  setVideoControlsVisible(false);
  if (hadStream) fetch(apiUrl("/api/vision/live-frame"), { method: "DELETE", keepalive: true }).catch(() => {});
}

export async function captureFaceTimeSnapshot(callbacks = {}) {
  if (!videoStream || snapshotInFlight) return null;
  snapshotInFlight = true;
  const btn = document.getElementById("btnVoiceSnapshot"), wrap = document.getElementById("faceTimePreviewWrap");
  if (btn) btn.disabled = true;
  wrap?.classList.add("ring-2", "ring-white/80");
  setTimeout(() => wrap?.classList.remove("ring-2", "ring-white/80"), 220);
  try {
    const frame = captureSquareFrame(document.getElementById("faceTimeVideo"));
    const res = await fetch(apiUrl("/api/vision/live-snapshot"), {
      method: "POST", headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ jpeg_base64: frame?.jpegBase64 || undefined, voice: selectedVoice() }),
    });
    if (!res.ok) return null;
    const data = await res.json();
    (callbacks.onReaction || activeCallbacks.onReaction)?.(data, { force: true });
    return data;
  } catch { return null; } finally { snapshotInFlight = false; if (btn) btn.disabled = false; }
}

if (typeof document !== "undefined") {
  document.addEventListener("visibilitychange", () => { if (document.hidden && videoStream) stopFaceTimeVideo(); });
  window.addEventListener("pagehide", () => { if (videoStream) stopFaceTimeVideo(); });
}
