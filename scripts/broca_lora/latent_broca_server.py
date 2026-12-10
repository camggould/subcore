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
import mlx.nn as nn
import mlx.optimizers as optim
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
    save_projector,
)


class LatentBrocaEngine:
    def __init__(self, model_name: str, adapter_path: Optional[str], bridge_path: Optional[str]):
        self.lock = threading.Lock()
        self.model_name = model_name
        self.adapter_path = adapter_path
        self.bridge_path = bridge_path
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

    def encode_wernicke_batch(self, texts: List[str]) -> Dict:
        t0 = time.time()
        vecs: List[List[float]] = []
        with self.lock:
            for t in texts:
                pooled = extract_pooled_hidden(self.model, self.tokenizer, str(t), max_tokens=128)
                vecs.append(self.wernicke.project_64(pooled))
        return {
            "vecs": vecs,
            "count": len(vecs),
            "latency_ms": int((time.time() - t0) * 1000),
        }

    def sleep_consolidate(self, examples: List[Dict], steps: int = 8, lr: float = 8.0e-6) -> Dict:
        """Online Sleep-Time Neocortical Consolidation (Complementary Learning Systems):
        - Dopamine-gated replay: uses Wernicke neural affect on `next_user` (if present) to
          suppress turns the user rejected or corrected (never consolidates mistakes!)
        - 75% core anchor replay + 25% new lived turns, randomly shuffled
        - Gentle plasticity (`lr=8e-6`, `steps=8`, accum=4, grad clip `max_norm=0.5`)
        - Held-out ANCHOR validation gate: rolls back automatically if core voice loss rises > 3%
        """
        if not examples:
            return {"steps": 0, "mean_loss": 0.0, "status": "no_examples"}
        t0 = time.time()
        steps = max(2, min(int(steps), 16))
        lr = min(float(lr), 2.0e-5)

        import random as _rnd
        rng = _rnd.Random(int(time.time()))

        with self.lock:
            from mlx.utils import tree_flatten, tree_map

            # 1. Dopamine-gate incoming lived examples via Wernicke affect on user's reaction
            gated_new = []
            skipped_rejected = 0
            for ex in examples:
                next_u = (ex.get("next_user") or "").strip()
                if next_u:
                    h_next = extract_pooled_hidden(self.model, self.tokenizer, next_u, max_tokens=96)
                    aff = self.wernicke.score_affect(h_next)
                    if aff["critique_intensity"] >= 0.35 or aff["valence"] <= -0.15:
                        skipped_rejected += 1
                        continue
                gated_new.append(ex)

            if not gated_new:
                return {
                    "steps": 0,
                    "skipped_rejected": skipped_rejected,
                    "status": "all_turns_rejected_by_dopamine_gate",
                }

            # 2. Sample core anchor replay turns (75% anchors + held-out anchor eval slice)
            anchor_train = []
            anchor_eval = []
            anchor_file = Path("data/broca_lora/dataset/train.jsonl")
            valid_file = Path("data/broca_lora/dataset/valid.jsonl")
            if anchor_file.is_file():
                try:
                    lines = anchor_file.read_text(encoding="utf-8").splitlines()
                    sample_n = min(len(lines), max(24, len(gated_new) * 3))
                    for raw in rng.sample(lines, sample_n):
                        obj = json.loads(raw)
                        msgs = [m for m in obj.get("messages", []) if m.get("role") != "system"]
                        if len(msgs) >= 2 and msgs[-1].get("role") == "assistant":
                            anchor_train.append({"turns": msgs[:-1], "reply": msgs[-1]["content"]})
                except Exception:
                    pass
            if valid_file.is_file():
                try:
                    vlines = valid_file.read_text(encoding="utf-8").splitlines()
                    for raw in rng.sample(vlines, min(len(vlines), 10)):
                        obj = json.loads(raw)
                        msgs = [m for m in obj.get("messages", []) if m.get("role") != "system"]
                        if len(msgs) >= 2 and msgs[-1].get("role") == "assistant":
                            anchor_eval.append({"turns": msgs[:-1], "reply": msgs[-1]["content"]})
                except Exception:
                    pass

            def _prep(pool: List[Dict]):
                out = []
                for ex in pool:
                    turns = ex.get("turns") or []
                    reply = (ex.get("reply") or "").strip()
                    if not turns or not reply:
                        continue
                    cleaned_turns = []
                    for m in turns:
                        r = "assistant" if m.get("role") == "assistant" else "user"
                        c = (m.get("content") or "").strip()
                        if not c:
                            continue
                        if cleaned_turns and cleaned_turns[-1]["role"] == r:
                            cleaned_turns[-1]["content"] += "\n" + c
                        else:
                            if not cleaned_turns and r == "assistant":
                                continue
                            cleaned_turns.append({"role": r, "content": c})
                    if not cleaned_turns or cleaned_turns[-1]["role"] != "user":
                        continue
                    p_txt = self.tokenizer.apply_chat_template(
                        cleaned_turns, tokenize=False, add_generation_prompt=True
                    )
                    f_txt = self.tokenizer.apply_chat_template(
                        cleaned_turns + [{"role": "assistant", "content": reply}],
                        tokenize=False,
                        add_generation_prompt=False,
                    )
                    p_ids = self.tokenizer.encode(p_txt)
                    f_ids = self.tokenizer.encode(f_txt)
                    if len(f_ids) <= len(p_ids) + 1 or len(f_ids) > 380:
                        continue
                    bv_raw = ex.get("brain_state")
                    if bv_raw and len(bv_raw) >= BRAIN_STATE_DIM:
                        bv = np.asarray(bv_raw[:BRAIN_STATE_DIM], dtype=np.float32)
                    else:
                        h = extract_pooled_hidden(
                            self.model, self.tokenizer, cleaned_turns[-1]["content"], max_tokens=128
                        )
                        bv = build_brain_state_vec(fabric_vec=self.wernicke.project_64(h))
                    out.append((bv, f_ids, len(p_ids)))
                return out

            prepared_new = _prep(gated_new)
            prepared_anchors = _prep(anchor_train)
            eval_slice = _prep(anchor_eval) or prepared_anchors[:8] or prepared_new[:6]
            prepared = prepared_new + prepared_anchors
            rng.shuffle(prepared)

            if not prepared:
                return {"steps": 0, "mean_loss": 0.0, "status": "no_valid_pairs"}

            # Unfreeze ONLY LoRA parameters (base 4-bit weights stay frozen)
            self.model.freeze()
            for _, mod in self.model.named_modules():
                if hasattr(mod, "lora_a") and hasattr(mod, "lora_b"):
                    mod.unfreeze(keys=["lora_a", "lora_b"])

            class JointWrapper(nn.Module):
                def __init__(self, m, p):
                    super().__init__()
                    self.m = m
                    self.p = p

            joint = JointWrapper(self.model, self.projector)
            backup_weights = {k: mx.array(v) for k, v in tree_flatten(joint.trainable_parameters())}
            mx.eval(list(backup_weights.values()))

            def loss_fn(j: JointWrapper, b_arr: mx.array, ids: mx.array, r_start: int):
                lm = getattr(j.m, "language_model", j.m)
                tok_emb = lm.model.embed_tokens(ids[:, :-1])
                if j.p is not None:
                    prefix = j.p(b_arr, target_dtype=tok_emb.dtype)
                    k = prefix.shape[1]
                    combined = mx.concatenate([tok_emb[:, :1, :], prefix, tok_emb[:, 1:, :]], axis=1)
                    logits = lm(None, input_embeddings=combined)
                    pred = logits[:, k + r_start - 1 :, :].astype(mx.float32)
                else:
                    logits = lm(ids[:, :-1])
                    pred = logits[:, r_start - 1 :, :].astype(mx.float32)
                return nn.losses.cross_entropy(pred, ids[:, r_start:], reduction="mean")

            # Baseline held-out ANCHOR validation loss before updating
            before_losses = []
            for bv, f_ids, r_start in eval_slice:
                lv = loss_fn(
                    joint,
                    mx.array(bv[None, :], dtype=mx.float32),
                    mx.array([f_ids], dtype=mx.int32),
                    r_start,
                )
                mx.eval(lv)
                before_losses.append(float(lv.item()))
            before_avg = sum(before_losses) / max(1, len(before_losses))

            opt = optim.AdamW(learning_rate=lr, weight_decay=0.01)
            val_and_grad = nn.value_and_grad(joint, loss_fn)
            accum_n = 4
            step_losses = []
            idx_ptr = 0
            for _ in range(steps):
                acc_grads = None
                batch_l = 0.0
                for _ in range(accum_n):
                    bv, f_ids, r_start = prepared[idx_ptr % len(prepared)]
                    idx_ptr += 1
                    loss, grads = val_and_grad(
                        joint,
                        mx.array(bv[None, :], dtype=mx.float32),
                        mx.array([f_ids], dtype=mx.int32),
                        r_start,
                    )
                    batch_l += float(loss.item())
                    if acc_grads is None:
                        acc_grads = grads
                    else:
                        acc_grads = tree_map(lambda a, b: a + b, acc_grads, grads)
                acc_grads = tree_map(lambda g: g / float(accum_n), acc_grads)
                clipped_grads, _ = optim.clip_grad_norm(acc_grads, max_norm=0.5)
                opt.update(joint, clipped_grads)
                mx.eval(joint.parameters(), opt.state)
                step_losses.append(batch_l / accum_n)

            # Evaluate held-out ANCHOR validation loss after updating
            after_losses = []
            for bv, f_ids, r_start in eval_slice:
                lv = loss_fn(
                    joint,
                    mx.array(bv[None, :], dtype=mx.float32),
                    mx.array([f_ids], dtype=mx.int32),
                    r_start,
                )
                mx.eval(lv)
                after_losses.append(float(lv.item()))
            after_avg = sum(after_losses) / max(1, len(after_losses))

            if after_avg > before_avg * 1.03 or np.isnan(after_avg):
                joint.load_weights(list(backup_weights.items()), strict=False)
                mx.eval(joint.parameters())
                self.model.freeze()
                return {
                    "status": "rolled_back_anchor_drift",
                    "new_examples": len(prepared_new),
                    "anchor_examples": len(prepared_anchors),
                    "skipped_rejected": skipped_rejected,
                    "steps": steps,
                    "before_anchor_loss": round(before_avg, 4),
                    "after_anchor_loss": round(after_avg, 4),
                    "latency_ms": int((time.time() - t0) * 1000),
                }

            if self.adapter_path:
                lora_weights = {
                    k: v
                    for k, v in tree_flatten(self.model.trainable_parameters())
                }
                if lora_weights:
                    mx.save_safetensors(
                        str(Path(self.adapter_path) / "adapters.safetensors"),
                        lora_weights,
                    )
            if self.projector is not None and self.bridge_path:
                save_projector(self.projector, Path(self.bridge_path))
            self.model.freeze()

        return {
            "status": "consolidated",
            "new_examples": len(prepared_new),
            "anchor_examples": len(prepared_anchors),
            "skipped_rejected": skipped_rejected,
            "steps": steps,
            "before_anchor_loss": round(before_avg, 4),
            "after_anchor_loss": round(after_avg, 4),
            "mean_step_loss": round(sum(step_losses) / max(1, len(step_losses)), 4),
            "latency_ms": int((time.time() - t0) * 1000),
        }

    def _sample_next(
        self,
        logits: mx.array,
        temperature: float,
        top_p: float,
        repetition_penalty: float,
        seen_ids: List[int],
        suppress_eos: bool = False,
    ) -> int:
        logits_np = np.asarray(logits.astype(mx.float32).tolist(), dtype=np.float32)
        if suppress_eos:
            for eid in self.eos_ids:
                if 0 <= eid < logits_np.shape[0]:
                    logits_np[eid] = -1e9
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

            if self.projector is not None:
                if brain_state is not None and len(brain_state) >= BRAIN_STATE_DIM:
                    bv = np.asarray(brain_state[:BRAIN_STATE_DIM], dtype=np.float32)
                else:
                    last_u = next(
                        (m["content"] for m in reversed(cleaned_msgs) if m["role"] == "user"),
                        "hey",
                    )
                    pooled = extract_pooled_hidden(self.model, self.tokenizer, last_u, max_tokens=128)
                    bv = build_brain_state_vec(fabric_vec=self.wernicke.project_64(pooled))
                tok_emb = self.lm.model.embed_tokens(tok_ids)
                prefix = self.projector(mx.array(bv[None, :]), target_dtype=tok_emb.dtype)
                # Keep Gemma <bos> pinned at index 0 for attention-sink stability!
                combined = mx.concatenate([tok_emb[:, :1, :], prefix, tok_emb[:, 1:, :]], axis=1)
                logits = self.lm(None, cache=cache, input_embeddings=combined)
                used_latent = True
            else:
                logits = self.lm(tok_ids, cache=cache)

            cur_logits = logits[0, -1, :]
            mx.eval(cur_logits)

            out_ids: List[int] = []
            for step in range(max_tokens):
                next_id = self._sample_next(
                    cur_logits,
                    temperature,
                    top_p,
                    repetition_penalty,
                    out_ids,
                    suppress_eos=(step < 2),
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
                if self.path.startswith("/v1/wernicke/encode_batch"):
                    texts = body.get("texts") or []
                    self._send_json(200, engine.encode_wernicke_batch(texts))
                elif self.path.startswith("/v1/wernicke/encode"):
                    text = str(body.get("text") or "")
                    self._send_json(200, engine.encode_wernicke(text))
                elif self.path.startswith("/v1/sleep/consolidate"):
                    res = engine.sleep_consolidate(
                        examples=body.get("examples") or [],
                        steps=int(body.get("steps", 8)),
                        lr=float(body.get("lr", 8.0e-6)),
                    )
                    self._send_json(200, res)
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
