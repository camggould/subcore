#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
VENV="$ROOT_DIR/data/broca_lora/.venv"
DATA_DIR="$ROOT_DIR/data/broca_lora/dataset"
ADAPTER_DIR="$ROOT_DIR/data/broca_lora/adapters"
MODEL="${BROCA_BASE_MODEL:-mlx-community/gemma-3-12b-it-4bit}"
ITERS="${BROCA_LORA_ITERS:-180}"
BATCH="${BROCA_LORA_BATCH:-2}"
LR="${BROCA_LORA_LR:-1e-4}"

echo "[broca-lora] Exporting latest clean Mote voice dataset..."
"$VENV/bin/python" "$ROOT_DIR/scripts/broca_lora/export_dataset.py" \
  --db "$ROOT_DIR/data/subcortical.db" \
  --out "$DATA_DIR" \
  --max-id "${BROCA_MAX_ID:-1252}"

mkdir -p "$ADAPTER_DIR"
echo "[broca-lora] Fine-tuning rank-8 LoRA on $MODEL ($ITERS iters, batch $BATCH, lr $LR)..."
"$VENV/bin/python" -m mlx_lm lora \
  --model "$MODEL" \
  --train \
  --data "$DATA_DIR" \
  --adapter-path "$ADAPTER_DIR" \
  --iters "$ITERS" \
  --batch-size "$BATCH" \
  --num-layers 16 \
  --learning-rate "$LR" \
  --steps-per-report 20 \
  --steps-per-eval 60 \
  --val-batches 8 \
  --max-seq-length 768 \
  --grad-checkpoint

echo "[broca-lora] Done! Adapter saved to $ADAPTER_DIR"
