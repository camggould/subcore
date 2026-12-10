#!/usr/bin/env python3
"""Unified Subcore Latent Broca + Wernicke MLX Server (`http://127.0.0.1:11435`).

Drop-in replacement for `mlx_lm.server` that exposes:
1. `GET  /v1/models`           — health & active adapter/bridge metadata
2. `POST /v1/wernicke/encode`  — real neural hidden-state -> 64-D PatternFabric vector
                                 + social/affective subtext probe (roast/critique vs warmth)
3. `POST /v1/chat/completions` — OpenAI-compatible chat endpoint WITH optional `brain_state`
                                 (78-D continuous Subcore state vector). When `brain_state` is
                                 supplied and `latent_bridge.safetensors` is loaded, injects
                                 K=8 continuous BrainToBrocaProjector latent prefix embeddings
                                 DIRECTLY into Gemma 3's `input_embeddings` stream — ZERO
                                 English mood/stance stage directions!
"""

from __future__ import annotations

import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import threading
import time
from typing import Dict, List, Optional

import mlx.core as mx
from mlx_lm import load
import numpy as np

from latent_bridge import (
    BRAIN_STATE_DIM,
    BrainToBrocaProjector,
    WernickeProjector,
    build_brain_state_vec,
    extract_pooled_hidden,
    get_hidden_size,
    load_projector,
)


class LatentBrocaEngine:
    def __init__(self, model_name: str, adapter_path: Optional[str], bridge_path: Optional[str]):
        self.lock = threading.Lock()
        self.model_name = model_name
        print(f"[latent-broca] Loading {model_name} (adapter={adapter_path})...", flush=True)
        self.model, self.tokenizer = load(model_name, adapter_path=adapter_path)
        self.lm = getattr(self.model, "language_model", self.model)
        self.hidden_size = get_hidden_size(self.model)

        self.wernicke = WernickeProjector(hidden_size=self.hidden_size)
        self.wernicke.init_affect_prototypes(
            lambda t: extract_pooled_hidden(self.model, self.tokenizer, t, max_tokens=64)
        )

        self.projector: Optional[BrainToBrocaProjector] = None
        if bridge_path and Path(bridge_path).is_file():
            self.projector = load_projector(Path(bridge_path), self.hidden_size)
            print(
                f"[latent-broca] Loaded BrainToBrocaProjector ({bridge_path}) — "
                f"direct 78-D latent conditioning ACTIVE!",
                flush=True,
            )
        else:
            print("[latent-broca] No bridge weights found; running LoRA-only mode.", flush=True)

        self.eos_ids = {self.tokenizer.eos_token_id}
        for tok_str in ("<end_of_turn>", "<eos>"):
            tid = self.tokenizer.convert_tokens_to_ids(tok_str)
            if isinstance(tid, int) and tid >= 0:
                self.eos_ids.add(tid)

    def encode_wernicke(self, text: str) -> Dict:
        t0 = time.time()
        with self.lock:
            pooled = extract_pooled_hidden(self.model, self.tokenizer, text, max_tokens=192)
            vec64 = self.wernicke.project_64(pooled)
            affect = self.wernicke.score_affect(pooled)
        return {
            "vec64": vec64,
            "affect": affect,
            "latency_ms": int((time.time() - t0) * 1000),
        }

    def _sample_next(
        self,
        logits: mx.array,
        temperature: float,
        top_p: float,
        repetition_penalty: float,
        seen_ids: List[int],
    ) -> int:
        logits_np = np.asarray(logits.astype(mx.float32).tolist(), dtype=np.float32)
        if repetition_penalty > 1.0 and seen_ids:
            for tid in set(seen_ids[-48:]):
                if 0 <= tid < logits_np.shape[0]:
                    if logits_np[tid] > 0:
                        logits_np[tid] /= repetition_penalty
                    else:
                        logits_np[tid] *= repetition_penalty
        if temperature <= 0.05:
            return int(np.argmax(logits_np))
        scaled = logits_np / max(temperature, 1e-4)
        scaled -= np.max(scaled)
        probs = np.exp(scaled)
        probs /= np.sum(probs)
        if 0.0 < top_p < 1.0:
            order = np.argsort(probs)[::-1]
            cdf = np.cumsum(probs[order])
            keep = int(np.searchsorted(cdf, top_p)) + 1
            keep = max(1, min(keep, len(order)))
            top_idx = order[:keep]
            top_p_probs = probs[top_idx]
            top_p_probs /= np.sum(top_p_probs)
            return int(np.random.choice(top_idx, p=top_p_probs))
        return int(np.random.choice(len(probs), p=probs))

    def chat_complete(
        self,
        messages: List[Dict],
        brain_state: Optional[List[float]],
        temperature: float = 0.72,
        top_p: float = 0.92,
        repetition_penalty: float = 1.12,
        max_tokens: int = 320,
    ) -> Dict:
        t0 = time.time()
        # Clean strict alternation for Gemma chat template
        cleaned_msgs: List[Dict] = []
        sys_prefix = ""
        for m in messages:
            role = m.get("role", "user")
            content = (m.get("content") or "").strip()
            if not content:
                continue
            if role == "system":
                sys_prefix = (sys_prefix + "\n" + content).strip() if sys_prefix else content
                continue
            r = "assistant" if role == "assistant" else "user"
            if cleaned_msgs and cleaned_msgs[-1]["role"] == r:
                cleaned_msgs[-1]["content"] += "\n" + content
            else:
                if not cleaned_msgs and r == "assistant":
                    continue
                cleaned_msgs.append({"role": r, "content": content})
        if not cleaned_msgs:
            cleaned_msgs = [{"role": "user", "content": "hey"}]
        if sys_prefix:
            # Gemma 3 supports system messages cleanly in its chat template
            cleaned_msgs = [{"role": "system", "content": sys_prefix}] + cleaned_msgs

        used_latent = False
        with self.lock:
            prompt_text = self.tokenizer.apply_chat_template(
                cleaned_msgs, tokenize=False, add_generation_prompt=True
            )
            prompt_ids = self.tokenizer.encode(prompt_text)
            tok_ids = mx.array([prompt_ids], dtype=mx.int32)
            cache = self.lm.make_cache()

            if (
                brain_state is not None
                and len(brain_state) >= BRAIN_STATE_DIM
                and self.projector is not None
            ):
                bv = np.asarray(brain_state[:BRAIN_STATE_DIM], dtype=np.float32)
                tok_emb = self.lm.model.embed_tokens(tok_ids)
                prefix = self.projector(mx.array(bv[None, :]), target_dtype=tok_emb.dtype)
                combined = mx.concatenate([prefix, tok_emb], axis=1)
                logits = self.lm(None, cache=cache, input_embeddings=combined)
                used_latent = True
            else:
                logits = self.lm(tok_ids, cache=cache)

            cur_logits = logits[0, -1, :]
            mx.eval(cur_logits)

            out_ids: List[int] = []
            for _ in range(max_tokens):
                next_id = self._sample_next(
                    cur_logits, temperature, top_p, repetition_penalty, out_ids
                )
                if next_id in self.eos_ids:
                    break
                out_ids.append(next_id)
                nxt = mx.array([[next_id]], dtype=mx.int32)
                nxt_logits = self.lm(nxt, cache=cache)
                cur_logits = nxt_logits[0, -1, :]
                mx.eval(cur_logits)

            text = self.tokenizer.decode(out_ids).strip()

        return {
            "id": f"broca-{int(time.time() * 1000)}",
            "object": "chat.completion",
            "created": int(time.time()),
            "model": "latent-broca" if used_latent else "mote-lora",
            "latent_conditioned": used_latent,
            "latency_ms": int((time.time() - t0) * 1000),
            "choices": [
                {
                    "index": 0,
                    "message": {"role": "assistant", "content": text},
                    "finish_reason": "stop",
                }
            ],
        }


def make_handler(engine: LatentBrocaEngine):
    class Handler(BaseHTTPRequestHandler):
        def _send_json(self, code: int, payload: Dict):
            body = json.dumps(payload, ensure_ascii=False).encode("utf-8")
            self.send_response(code)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            if self.path.startswith("/v1/models") or self.path == "/health":
                self._send_json(
                    200,
                    {
                        "object": "list",
                        "latent_bridge_loaded": engine.projector is not None,
                        "data": [
                            {
                                "id": "default_model",
                                "object": "model",
                                "latent_bridge": engine.projector is not None,
                            }
                        ],
                    },
                )
            else:
                self._send_json(404, {"error": "not found"})

        def do_POST(self):
            try:
                length = int(self.headers.get("Content-Length", "0"))
                raw = self.rfile.read(length) if length > 0 else b"{}"
                body = json.loads(raw.decode("utf-8"))
            except Exception as e:
                self._send_json(400, {"error": f"invalid json: {e}"})
                return

            try:
                if self.path.startswith("/v1/wernicke/encode"):
                    text = str(body.get("text") or "")
                    self._send_json(200, engine.encode_wernicke(text))
                elif self.path.startswith("/v1/chat/completions"):
                    res = engine.chat_complete(
                        messages=body.get("messages") or [],
                        brain_state=body.get("brain_state"),
                        temperature=float(body.get("temperature", 0.72)),
                        top_p=float(body.get("top_p", 0.92)),
                        repetition_penalty=float(body.get("repetition_penalty", 1.12)),
                        max_tokens=int(body.get("max_tokens", 320)),
                    )
                    self._send_json(200, res)
                else:
                    self._send_json(404, {"error": "not found"})
            except Exception as e:
                self._send_json(500, {"error": str(e)})

        def log_message(self, fmt, *args):
            print(f"[latent-broca] {self.address_string()} - {fmt % args}", flush=True)

    return Handler


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--model", default="mlx-community/gemma-3-12b-it-4bit")
    ap.add_argument("--adapter", default="data/broca_lora/adapters")
    ap.add_argument("--bridge", default="data/broca_lora/latent_bridge.safetensors")
    ap.add_argument("--host", default="127.0.0.1")
    ap.add_argument("--port", type=int, default=11435)
    args = ap.parse_args()

    engine = LatentBrocaEngine(args.model, args.adapter, args.bridge)
    server = ThreadingHTTPServer((args.host, args.port), make_handler(engine))
    print(f"[latent-broca] Serving on http://{args.host}:{args.port}/v1", flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()
