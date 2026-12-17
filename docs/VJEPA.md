# Local V-JEPA 2 Live Vision World Model

Subcore supports Meta's open-weight **V-JEPA 2** (`facebook/vjepa2-vitl-fpc64-256`) as an optional, local Tier-2 predictive world model for live camera calls (`POST /api/vision/live-frame`).

## Architecture
- **FaceTime Live Video Calls (iOS & Desktop/Web)**: Both iOS `LiveVisionCallView` and the desktop Video Call bar (`web/js/facetime-call.js`) stream volatile 256×256 center-square frames to `POST /api/vision/live-frame` and attach `include_live_frame: true` (plus recent V-JEPA 2 spatial hotspot hints) to spoken turns. Hanging up, switching tabs, or disabling video immediately calls `DELETE /api/vision/live-frame` to zero RAM.
- **On-Demand Vision Snapshots (`GET/POST /api/vision/live-snapshot`)**: Tap the snapshot button during a FaceTime call (iOS or Desktop) to inspect the current frame on demand while preserving Ambient Vision glances (`GET/POST /api/vision/glance`).
- **Causal future-tubelet prediction (`scripts/vjepa_sidecar.py`)**: Once >= 4 frames are buffered, Subcore sends an even-length clip (`4..8` frames) to the local sidecar. Past tubelets form `context_mask` and the newest tubelet forms `target_mask`; V-JEPA 2 predicts target patch latents and scores per-patch LayerNorm L1 error + localized spatial hotspot (`upper-left`..`lower-right`).
- **Ego-motion compensation & honest fallback (`src-tauri/src/sensors/vjepa.rs`)**: Latent error is scaled by the 32-byte iOS IMU penalty before z-score gating (`z > 3.5`, 4s cooldown). When disabled or unreachable, Subcore falls back cleanly to `luma_heuristic` with circuit-breaker backoff and isolated z-score baselines, reporting `surprise_backend` honestly.
- **~0W idle**: Disabled by default; lazy-loads on first clip and auto-unloads after 5m idle (`--idle-unload-sec 300`).

## Quick Start
```bash
python3 -m venv ./data/vjepa-venv
./data/vjepa-venv/bin/pip install torch transformers pillow numpy

# Offline math & mask self-test (no weights downloaded)
./data/vjepa-venv/bin/python scripts/vjepa_sidecar.py --self-test

# Optional: verify real V-JEPA 2 weights on synthetic clips
./data/vjepa-venv/bin/python scripts/vjepa_sidecar.py --self-test --live-model

# Run local sidecar on 127.0.0.1:8091
./data/vjepa-venv/bin/python scripts/vjepa_sidecar.py --serve 8091
```

Enable via `subcore.config.json` (`"vjepa_enabled": true, "vjepa_url": "http://127.0.0.1:8091"`) or env vars (`SUBCORE_VJEPA_ENABLED=true SUBCORE_VJEPA_URL=http://127.0.0.1:8091`), then check live status:

```bash
curl http://127.0.0.1:8080/api/vision/vjepa/status
```
