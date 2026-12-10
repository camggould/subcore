#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
VENV="$ROOT_DIR/data/broca_lora/.venv"
DATA_DIR="$ROOT_DIR/data/broca_lora/dataset"
ADAPTER_DIR="$ROOT_DIR/data/broca_lora/adapters"
MODEL="${BROCA_BASE_MODEL:-mlx-community/gemma-3-12b-it-4bit}"
ITERS="${BROCA_LORA_ITERS:-200}"
BATCH="${BROCA_LORA_BATCH:-4}"
LR="${BROCA_LORA_LR:-8e-5}"
LAYERS="${BROCA_LORA_LAYERS:-32}"

echo "[broca-lora] Exporting latest clean Mote voice dataset..."
"$VENV/bin/python" "$ROOT_DIR/scripts/broca_lora/export_dataset.py" \
  --db "$ROOT_DIR/data/subcortical.db" \
  --out "$DATA_DIR" \
  --skip-range "${BROCA_SKIP_RANGE:-1253:1309}"

mkdir -p "$ADAPTER_DIR"
echo "[broca-lora] Fine-tuning rank-8 LoRA on $MODEL ($ITERS iters, batch $BATCH, layers $LAYERS, lr $LR, mask-prompt)..."
"$VENV/bin/python" -m mlx_lm lora \
  --model "$MODEL" \
  --train \
  --mask-prompt \
  --data "$DATA_DIR" \
  --adapter-path "$ADAPTER_DIR" \
  --iters "$ITERS" \
  --batch-size "$BATCH" \
  --num-layers "$LAYERS" \
  --learning-rate "$LR" \
  --steps-per-report 25 \
  --steps-per-eval 50 \
  --val-batches 8 \
  --max-seq-length 768 \
  --grad-checkpoint

echo "[broca-lora] Done! Adapter saved to $ADAPTER_DIR"
