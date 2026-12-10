#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
VENV="$ROOT_DIR/data/broca_lora/.venv"
ADAPTER_DIR="$ROOT_DIR/data/broca_lora/adapters"
BRIDGE_PATH="$ROOT_DIR/data/broca_lora/latent_bridge.safetensors"
MODEL="${BROCA_BASE_MODEL:-mlx-community/gemma-3-12b-it-4bit}"
PORT="${BROCA_LORA_PORT:-11435}"

echo "[latent-broca] Serving $MODEL + LoRA + Latent Bridge on http://127.0.0.1:$PORT/v1"
exec "$VENV/bin/python" "$ROOT_DIR/scripts/broca_lora/latent_broca_server.py" \
  --model "$MODEL" \
  --adapter "$ADAPTER_DIR" \
  --bridge "$BRIDGE_PATH" \
  --host 127.0.0.1 \
  --port "$PORT"
