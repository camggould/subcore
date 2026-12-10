#!/usr/bin/env python3
"""
Local Apple Silicon LoRA Distillation for Subcore (Phase 4).

Pulls your companion's highest-engagement conversational turns + myelinated PatternFabric
taste/grudge anchors from the running Mac Hub (`GET /api/export/lora-jsonl`),
writes an MLX-ready train/valid split into `data/lora_dataset/`, and optionally
runs `mlx_lm.lora` to distill that voice into a lightweight local 3B-9B adapter.

Usage:
  # 1. Export dataset only (zero external deps):
  python3 scripts/distill_lora.py --export-only

  # 2. Export + train local MLX LoRA on Apple Silicon:
  pip install mlx-lm
  python3 scripts/distill_lora.py --train --base-model mlx-community/Qwen2.5-3B-Instruct-4bit

  # 3. Serve your distilled local companion model for Subcore's cortical offloader:
  mlx_lm.server --model mlx-community/Qwen2.5-3B-Instruct-4bit --adapter-path data/lora_adapters/companion --port 8081
  # Then set in .env:
  #   SMALL_LLM_URL=http://127.0.0.1:8081/v1
  #   SMALL_LLM_MODEL=mlx-community/Qwen2.5-3B-Instruct-4bit
"""

import argparse
import pathlib
import shutil
import subprocess
import sys
import urllib.request


def pull_dataset(hub_url: str, out_dir: pathlib.Path) -> tuple[int, int]:
    endpoint = hub_url.rstrip("/") + "/api/export/lora-jsonl"
    print(f"Pulling distilled dataset from {endpoint} ...")
    with urllib.request.urlopen(endpoint, timeout=15) as resp:
        raw = resp.read().decode("utf-8")
    lines = [ln.strip() for ln in raw.splitlines() if ln.strip()]
    if len(lines) < 4:
        raise RuntimeError(f"Only {len(lines)} examples found — chat more with your companion before distilling.")

    out_dir.mkdir(parents=True, exist_ok=True)
    split = max(1, int(round(len(lines) * 0.90)))
    train_lines = lines[:split]
    valid_lines = lines[split:] or [lines[-1]]

    (out_dir / "train.jsonl").write_text("\n".join(train_lines) + "\n", encoding="utf-8")
    (out_dir / "valid.jsonl").write_text("\n".join(valid_lines) + "\n", encoding="utf-8")
    print(f"Wrote {len(train_lines)} train + {len(valid_lines)} valid examples to {out_dir}")
    return len(train_lines), len(valid_lines)


def run_mlx_lora(base_model: str, data_dir: pathlib.Path, adapter_dir: pathlib.Path, iters: int) -> None:
    if not shutil.which("mlx_lm.lora"):
        print("mlx_lm.lora not found in PATH. Install on Apple Silicon with: pip install mlx-lm", file=sys.stderr)
        sys.exit(2)
    adapter_dir.mkdir(parents=True, exist_ok=True)
    cmd = [
        "mlx_lm.lora",
        "--model", base_model,
        "--train",
        "--data", str(data_dir),
        "--adapter-path", str(adapter_dir),
        "--iters", str(iters),
        "--batch-size", "2",
        "--num-layers", "8",
    ]
    print("Running:", " ".join(cmd))
    subprocess.run(cmd, check=True)
    print(f"\nDone! Serve locally with:\n  mlx_lm.server --model {base_model} --adapter-path {adapter_dir} --port 8081")


def main() -> None:
    parser = argparse.ArgumentParser(description="Distill Subcore's PatternFabric + voice into a local MLX LoRA.")
    parser.add_argument("--hub", default="http://127.0.0.1:8080", help="Subcore Mac Hub base URL")
    parser.add_argument("--data-dir", default="data/lora_dataset", help="Output dataset directory")
    parser.add_argument("--adapter-dir", default="data/lora_adapters/companion", help="Output LoRA adapter directory")
    parser.add_argument("--base-model", default="mlx-community/Qwen2.5-3B-Instruct-4bit", help="Local MLX base model")
    parser.add_argument("--iters", type=int, default=200, help="LoRA fine-tuning iterations")
    parser.add_argument("--train", action="store_true", help="Run mlx_lm.lora immediately after export")
    parser.add_argument("--export-only", action="store_true", help="Only pull and split the JSONL dataset")
    args = parser.parse_args()

    data_dir = pathlib.Path(args.data_dir)
    pull_dataset(args.hub, data_dir)

    if args.train and not args.export_only:
        run_mlx_lora(args.base_model, data_dir, pathlib.Path(args.adapter_dir), args.iters)


if __name__ == "__main__":
    main()
