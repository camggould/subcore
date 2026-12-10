#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
VENV="$ROOT_DIR/data/broca_lora/.venv"
ADAPTER_DIR="$ROOT_DIR/data/broca_lora/adapters"
MODEL="${BROCA_BASE_MODEL:-mlx-community/gemma-3-12b-it-4bit}"
PORT="${BROCA_LORA_PORT:-11435}"

echo "[broca-lora] Serving $MODEL + adapter ($ADAPTER_DIR) on http://127.0.0.1:$PORT/v1"
exec "$VENV/bin/python" -m mlx_lm server \
  --model "$MODEL" \
  --adapter-path "$ADAPTER_DIR" \
  --host 127.0.0.1 \
  --port "$PORT"
