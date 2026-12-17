#!/usr/bin/env python3
"""Local V-JEPA 2 Predictive World-Model Sidecar for Subcore Live Vision (MPS/CUDA/CPU, RAM-only)."""
from __future__ import annotations

import argparse, base64, gc, io, json, math, os, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import Any

DEFAULT_MODEL = os.environ.get("SUBCORE_VJEPA_MODEL", "facebook/vjepa2-vitl-fpc64-256")
DEFAULT_PORT, DEFAULT_MAX_FRAMES, DEFAULT_IDLE_UNLOAD_SEC = 8091, 8, 300


def build_causal_tubelet_masks(num_frames: int, tubelet_size: int = 2, grid_side: int = 16) -> tuple[list[int], list[int], int, int]:
    if tubelet_size < 1: raise ValueError("tubelet_size must be >= 1")
    num_tubelets = (num_frames - (num_frames % tubelet_size)) // tubelet_size
    if num_tubelets < 2: raise ValueError(f"Need at least {2 * tubelet_size} frames, got {num_frames}")
    ppt = grid_side * grid_side
    target_start = (num_tubelets - 1) * ppt
    return list(range(0, target_start)), list(range(target_start, num_tubelets * ppt)), num_tubelets, ppt

def format_spatial_quadrant(cx: float, cy: float) -> str:
    row = "upper" if cy < 1 / 3 else ("lower" if cy >= 2 / 3 else "middle")
    col = "left" if cx < 1 / 3 else ("right" if cx >= 2 / 3 else "center")
    return "center" if row == "middle" and col == "center" else (col if row == "middle" else (row if col == "center" else f"{row}-{col}"))

def summarize_patch_errors(patch_errors: list[float], grid_side: int = 16) -> dict[str, Any]:
    n = len(patch_errors)
    if n == 0: raise ValueError("patch_errors must be non-empty")
    mean_err = sum(patch_errors) / n
    top = sorted(enumerate(patch_errors), key=lambda kv: kv[1], reverse=True)[: max(1, int(round(n * 0.10)))]
    peak_err = sum(v for _, v in top) / len(top)
    cx, cy = 0.5, 0.5
    if n == grid_side * grid_side:
        w_sum = wx = wy = 0.0
        for idx, val in top[: min(5, len(top))]:
            w = max(val, 1e-6)
            wx += (((idx % grid_side) + 0.5) / grid_side) * w
            wy += (((idx // grid_side) + 0.5) / grid_side) * w
            w_sum += w
        if w_sum > 0: cx, cy = max(0.0, min(1.0, wx / w_sum)), max(0.0, min(1.0, wy / w_sum))
    return {
        "latent_surprise": round(0.6 * peak_err + 0.4 * mean_err, 6),
        "mean_latent_error": round(mean_err, 6), "peak_patch_error": round(peak_err, 6),
        "spatial_hotspot": format_spatial_quadrant(cx, cy), "hotspot_xy": [round(cx, 4), round(cy, 4)],
    }

class Vjepa2Engine:
    def __init__(self, model_id: str, device_pref: str = "auto", max_frames: int = DEFAULT_MAX_FRAMES, idle_unload_sec: int = DEFAULT_IDLE_UNLOAD_SEC) -> None:
        self.model_id, self.device_pref = model_id, device_pref
        self.max_frames, self.idle_unload_sec = max(4, max_frames - (max_frames % 2)), max(0, idle_unload_sec)
        self._lock = threading.Lock()
        self._model = self._processor = self._dtype = None
        self._device = "unloaded"
        self._tubelet_size, self._patch_size, self._crop_size = 2, 16, 256
        self._last_used_at, self._requests_served, self._last_latency_ms = 0.0, 0, None

    def _select_device(self, torch: Any) -> tuple[str, Any]:
        pref = (self.device_pref or "auto").strip().lower()
        if pref == "mps" or (pref == "auto" and getattr(torch.backends, "mps", None) and torch.backends.mps.is_available()): return "mps", torch.float16
        if pref == "cuda" or (pref == "auto" and torch.cuda.is_available()): return "cuda", torch.bfloat16
        return "cpu", torch.float32

    def _ensure_loaded_locked(self) -> tuple[Any, Any, Any]:
        import torch
        from transformers import AutoVideoProcessor, VJEPA2Model
        if self._model is not None and self._processor is not None: return torch, self._model, self._processor
        device, dtype = self._select_device(torch)
        t0 = time.perf_counter()
        processor = AutoVideoProcessor.from_pretrained(self.model_id)
        model = VJEPA2Model.from_pretrained(self.model_id, torch_dtype=dtype).to(device).eval()
        cfg = model.config
        self._tubelet_size, self._patch_size, self._crop_size = int(getattr(cfg, "tubelet_size", 2)), int(getattr(cfg, "patch_size", 16)), int(getattr(cfg, "crop_size", 256))
        self._model, self._processor, self._device, self._dtype, self._last_used_at = model, processor, device, dtype, time.monotonic()
        print(f"[vjepa_sidecar] Loaded {self.model_id} on {device} ({dtype}) in {int((time.perf_counter() - t0) * 1000)}ms", flush=True)
        return torch, model, processor

    def unload(self) -> bool:
        with self._lock:
            if self._model is None: return False
            self._model = self._processor = None; self._device = "unloaded"; gc.collect()
            try:
                import torch
                if getattr(torch.backends, "mps", None) and torch.backends.mps.is_available(): torch.mps.empty_cache()
                elif torch.cuda.is_available(): torch.cuda.empty_cache()
            except Exception: pass
            return True

    def maybe_unload_idle(self) -> None:
        if self.idle_unload_sec <= 0: return
        with self._lock: idle_for = (time.monotonic() - self._last_used_at) if self._model is not None else -1.0
        if idle_for >= self.idle_unload_sec: self.unload()

    def health(self) -> dict[str, Any]:
        with self._lock:
            return {"status": "ok", "engine": "vjepa2", "model": self.model_id, "device": self._device, "loaded": self._model is not None,
                    "tubelet_size": self._tubelet_size, "patch_size": self._patch_size, "crop_size": self._crop_size,
                    "requests_served": self._requests_served, "last_latency_ms": self._last_latency_ms}

    def predict_surprise(self, frames_b64: list[str]) -> dict[str, Any]:
        from PIL import Image
        import numpy as np
        if not isinstance(frames_b64, list) or len(frames_b64) < 4: raise ValueError("frames_b64 must contain at least 4 base64 JPEG frames")
        t0 = time.perf_counter()
        with self._lock:
            torch, model, processor = self._ensure_loaded_locked()
            import torch.nn.functional as F
            usable = min(len(frames_b64), self.max_frames)
            usable -= usable % self._tubelet_size
            if usable < 2 * self._tubelet_size: raise ValueError(f"Need at least {2 * self._tubelet_size} frames, got {len(frames_b64)}")
            frames = [np.asarray(Image.open(io.BytesIO(base64.b64decode(raw))).convert("RGB"), dtype=np.uint8) for raw in frames_b64[-usable:]]
            video_np = np.transpose(np.stack(frames, axis=0), (0, 3, 1, 2))  # (T, C, H, W)
            grid_side = max(1, self._crop_size // self._patch_size)
            ctx_idx, tgt_idx, num_tubelets, ppt = build_causal_tubelet_masks(usable, self._tubelet_size, grid_side)
            total_tokens, target_start = num_tubelets * ppt, (num_tubelets - 1) * ppt
            pixel_values = processor(video_np, return_tensors="pt")["pixel_values_videos"].to(device=self._device, dtype=self._dtype)
            ctx_mask, tgt_mask = [torch.tensor([ctx_idx], dtype=torch.long, device=self._device)], [torch.tensor([tgt_idx], dtype=torch.long, device=self._device)]
            with torch.no_grad():
                out = model(pixel_values_videos=pixel_values, context_mask=ctx_mask, target_mask=tgt_mask, skip_predictor=False)
                pred_out = getattr(out, "predictor_output", None)
                if pred_out is None: raise RuntimeError("VJEPA2Model did not return predictor_output")
                pred = getattr(pred_out, "target_hidden_state", None)
                pred = pred_out.last_hidden_state if pred is None else pred
                if pred.shape[1] > ppt: pred = pred[:, -ppt:, :]
                enc = getattr(out, "last_hidden_state", None)
                actual = enc[:, target_start:, :] if (enc is not None and enc.shape[1] == total_tokens) else model(pixel_values_videos=pixel_values, skip_predictor=True).last_hidden_state[:, target_start:, :]
                pred_n, actual_n = F.layer_norm(pred.float(), (pred.shape[-1],)), F.layer_norm(actual.float(), (actual.shape[-1],))
                patch_l1 = (pred_n - actual_n).abs().mean(dim=-1).squeeze(0)
                cos_dist = float((1.0 - F.cosine_similarity(pred_n, actual_n, dim=-1).squeeze(0)).clamp(0.0, 2.0).mean().item())
                patch_errors = [float(v) if math.isfinite(float(v)) else 0.0 for v in patch_l1.detach().cpu().tolist()]
            latency_ms = int((time.perf_counter() - t0) * 1000)
            self._last_used_at, self._requests_served, self._last_latency_ms = time.monotonic(), self._requests_served + 1, latency_ms
            return {"ok": True, "engine": "vjepa2", "model": self.model_id, "device": self._device,
                    "cosine_distance": round(cos_dist, 6), "clip_frames": usable, "num_tubelets": num_tubelets,
                    "inference_ms": latency_ms, **summarize_patch_errors(patch_errors, grid_side=grid_side)}


def make_handler(engine: Vjepa2Engine) -> type[BaseHTTPRequestHandler]:
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, format: str, *args: Any) -> None: pass
        def _json(self, code: int, payload: dict[str, Any]) -> None:
            body = json.dumps(payload).encode("utf-8")
            self.send_response(code); self.send_header("Content-Type", "application/json"); self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body)
        def do_GET(self) -> None:
            self._json(200, engine.health()) if self.path == "/health" else self._json(404, {"ok": False, "error": "not found"})
        def do_POST(self) -> None:
            if self.path == "/unload": return self._json(200, {"ok": True, "unloaded": engine.unload()})
            if self.path != "/predict-surprise": return self._json(404, {"ok": False, "error": "not found"})
            try:
                length = int(self.headers.get("Content-Length", "0"))
                if length < 0 or length > 32 * 1024 * 1024: raise ValueError("invalid Content-Length")
                payload = json.loads(self.rfile.read(length).decode("utf-8"))
                if not isinstance(payload, dict): raise ValueError("JSON body must be an object")
                self._json(200, engine.predict_surprise(payload.get("frames_b64") or []))
            except ValueError as exc: self._json(400, {"ok": False, "error": str(exc)})
            except Exception as exc: self._json(500, {"ok": False, "error": str(exc)})
    return Handler

def run_server(engine: Vjepa2Engine, port: int, preload: bool) -> None:
    if preload:
        with engine._lock: engine._ensure_loaded_locked()
    if engine.idle_unload_sec > 0:
        def _reap() -> None:
            while True: time.sleep(min(30, max(5, engine.idle_unload_sec // 4))); engine.maybe_unload_idle()
        threading.Thread(target=_reap, daemon=True).start()
    print(f"[vjepa_sidecar] V-JEPA 2 sidecar on http://127.0.0.1:{port} (model={engine.model_id}, idle_unload={engine.idle_unload_sec}s)", flush=True)
    ThreadingHTTPServer(("127.0.0.1", port), make_handler(engine)).serve_forever()

def run_self_test(model_id: str, device_pref: str, live_model: bool) -> None:
    import urllib.error, urllib.request
    ctx, tgt, num_t, ppt = build_causal_tubelet_masks(8, 2, 16)
    assert num_t == 4 and ppt == 256 and len(ctx) == 768 and len(tgt) == 256 and ctx[-1] == 767 and tgt[0] == 768 and build_causal_tubelet_masks(5, 2, 16)[2] == 2
    grid = [0.05] * 256
    for r in range(3):
        for c in range(3): grid[r * 16 + c] = 1.4
    summary = summarize_patch_errors(grid, 16)
    assert summary["spatial_hotspot"] == "upper-left" and summary["peak_patch_error"] > summary["mean_latent_error"] * 4.0 and format_spatial_quadrant(0.5, 0.5) == "center" and format_spatial_quadrant(0.85, 0.85) == "lower-right"
    srv = ThreadingHTTPServer(("127.0.0.1", 0), make_handler(Vjepa2Engine(model_id, device_pref, idle_unload_sec=0)))
    port = srv.server_address[1]
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{port}/health", timeout=3) as r: h = json.loads(r.read().decode("utf-8"))
        assert h["status"] == "ok" and h["engine"] == "vjepa2" and h["loaded"] is False
        with urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{port}/unload", data=b"{}", method="POST"), timeout=3) as r: assert json.loads(r.read().decode("utf-8")) == {"ok": True, "unloaded": False}
        try:
            urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{port}/predict-surprise", data=b'{"frames_b64":["a","b"]}', headers={"Content-Type": "application/json"}, method="POST"), timeout=3)
            raise AssertionError("Expected HTTP 400")
        except urllib.error.HTTPError as err: assert err.code == 400
    finally:
        srv.shutdown(); srv.server_close()
    print("[vjepa_sidecar] Self-test PASSED (causal tubelet masks + spatial hotspot math + HTTP contract)")
    if live_model:
        from PIL import Image, ImageDraw
        def _jpg(draw_obj: bool) -> str:
            img = Image.new("RGB", (256, 256), (36, 40, 48))
            if draw_obj: ImageDraw.Draw(img).ellipse((20, 20, 110, 110), fill=(235, 90, 60))
            buf = io.BytesIO(); img.save(buf, format="JPEG", quality=85); return base64.b64encode(buf.getvalue()).decode("ascii")
        eng = Vjepa2Engine(model_id, device_pref, idle_unload_sec=0)
        assert eng.predict_surprise([_jpg(False)] * 6 + [_jpg(True)] * 2)["latent_surprise"] > eng.predict_surprise([_jpg(False)] * 8)["latent_surprise"]
        eng.unload(); print("[vjepa_sidecar] Live V-JEPA 2 model self-test PASSED")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description="Local V-JEPA 2 sidecar for Subcore Live Vision")
    p.add_argument("--serve", type=int, default=0); p.add_argument("--model", default=DEFAULT_MODEL)
    p.add_argument("--device", default="auto", choices=["auto", "mps", "cuda", "cpu"])
    p.add_argument("--max-frames", type=int, default=DEFAULT_MAX_FRAMES)
    p.add_argument("--idle-unload-sec", type=int, default=DEFAULT_IDLE_UNLOAD_SEC)
    p.add_argument("--preload", action="store_true"); p.add_argument("--self-test", action="store_true"); p.add_argument("--live-model", action="store_true")
    args = p.parse_args()
    run_self_test(args.model, args.device, args.live_model) if args.self_test else run_server(Vjepa2Engine(args.model, args.device, args.max_frames, args.idle_unload_sec), args.serve or DEFAULT_PORT, args.preload)
