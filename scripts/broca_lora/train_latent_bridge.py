#!/usr/bin/env python3
"""Train Subcore's `BrainToBrocaProjector` (78-D numeric brain state -> K=8 continuous
latent soft-prompt vectors injected directly into Gemma 3's `input_embeddings`).

ZERO English mood/stance stage directions in the prompt: the 12B Gemma 3 + Mote LoRA
remains completely frozen while ONLY the ~12M-param continuous latent bridge trains on
real (brain_state_78d, bare_chat_history -> Mote's real reply) pairs from `subcortical.db`.

At the end, runs an automated Zero-Prompt Steering Proof: sends the EXACT SAME bare user
prompt under two opposite numeric brain vectors (Charged/Embrace vs Strained/PushBack)
and prints both outputs + next-token logit divergence!
"""

from __future__ import annotations

import argparse
from datetime import datetime
import json
import math
from pathlib import Path
import random
import sqlite3
import time
from typing import List, Tuple

import mlx.core as mx
import mlx.nn as nn
import mlx.optimizers as optim
from mlx_lm import load
import numpy as np

from export_dataset import clean_text, is_good_mote_reply, parse_iso
from latent_bridge import (
    BRAIN_STATE_DIM,
    BrainToBrocaProjector,
    WernickeProjector,
    build_brain_state_vec,
    extract_pooled_hidden,
    get_hidden_size,
    save_projector,
)


def infer_historical_brain_state(
    mode: str | None,
    user_text: str,
    reply_text: str,
    affect_u: dict,
    fabric_vec64: List[float],
) -> np.ndarray:
    """Reconstruct the historical 78-D brain state for each real Mote turn from mode,
    Wernicke social-subtext affect, and reply dynamics (pushback vs warmth vs brevity).
    """
    m = (mode or "Clear").lower()
    r_low = reply_text.lower()
    words = len(reply_text.split())

    energy = 0.72
    drive, strain, bonding, quiet = 0.50, 0.14, 0.45, 0.25
    tension = 0.28
    if "locked in" in m:
        drive, quiet, energy = 0.78, 0.20, 0.78
    elif "excitement" in m:
        drive, bonding, energy = 0.90, 0.65, 0.88
    elif "worn thin" in m or "recovery" in m:
        energy, strain, quiet = 0.22, 0.58, 0.72
    elif "studio" in m:
        drive, tension, energy = 0.82, 0.60, 0.70

    # Infer authentic stance from both incoming critique & Mote's actual response behavior
    push_cues = (
        "nah", "no,", "nope", "hard pass", "not buying", "wrong", "disagree",
        "stop ", "don't ", "fair shot", "actually backwards", "chill", "guilty",
    )
    warm_cues = ("love", "sick", "hell yeah", "awesome", "glad", "good call", "locked in", "down")
    hes_cues = ("maybe", "mixed", "not sure", "depends", "tired", "later", "low battery")

    is_push = any(c in r_low for c in push_cues) or affect_u["critique_intensity"] >= 0.48
    is_warm = any(c in r_low for c in warm_cues) or affect_u["warmth"] >= 0.48
    is_hes = any(c in r_low for c in hes_cues) or energy <= 0.30

    if is_push and not is_warm:
        stance = "push_back"
        strain = min(1.0, strain + 0.35)
        dominance = 0.55
    elif is_hes and words <= 24:
        stance = "hesitate"
        quiet = min(1.0, quiet + 0.25)
        dominance = 0.05
    elif is_warm:
        stance = "embrace"
        bonding = min(1.0, bonding + 0.25)
        drive = min(1.0, drive + 0.18)
        dominance = 0.25
    else:
        stance = "neutral"
        dominance = 0.15

    affect = [
        float(np.clip(affect_u["valence"], -1.0, 1.0)),
        float(np.clip(affect_u["arousal"], 0.0, 1.0)),
        dominance,
    ]
    return build_brain_state_vec(
        endocrine=[drive, strain, bonding, quiet],
        affect=affect,
        stance=stance,
        energy=energy,
        tension=tension,
        fabric_vec=fabric_vec64,
    )


def format_bare_chat(tokenizer, user_turns: List[dict], reply: str) -> Tuple[List[int], int]:
    """Tokenize bare user/assistant turns with ZERO English mood/stance system prompt!
    Returns `(full_token_ids, reply_start_index)`.
    """
    prompt_text = tokenizer.apply_chat_template(
        user_turns, tokenize=False, add_generation_prompt=True
    )
    full_text = tokenizer.apply_chat_template(
        user_turns + [{"role": "assistant", "content": reply}],
        tokenize=False,
        add_generation_prompt=False,
    )
    prompt_ids = tokenizer.encode(prompt_text)
    full_ids = tokenizer.encode(full_text)
    return full_ids, len(prompt_ids)


def generate_with_latent_prefix(
    model,
    tokenizer,
    projector: BrainToBrocaProjector,
    brain_vec: np.ndarray,
    turns: List[dict],
    max_tokens: int = 90,
    temperature: float = 0.72,
) -> Tuple[str, mx.array]:
    """Run autoregressive generation steered purely by the 78-D continuous brain vector."""
    lm = getattr(model, "language_model", model)
    prompt_text = tokenizer.apply_chat_template(
        turns, tokenize=False, add_generation_prompt=True
    )
    prompt_ids = tokenizer.encode(prompt_text)
    tok_ids = mx.array([prompt_ids], dtype=mx.int32)
    tok_emb = lm.model.embed_tokens(tok_ids)
    prefix = projector(mx.array(brain_vec[None, :]), target_dtype=tok_emb.dtype)
    combined = mx.concatenate([tok_emb[:, :1, :], prefix, tok_emb[:, 1:, :]], axis=1)

    cache = lm.make_cache()
    logits = lm(None, cache=cache, input_embeddings=combined)
    first_logits = logits[0, -1, :].astype(mx.float32)
    mx.eval(first_logits)

    eos_ids = {tokenizer.eos_token_id}
    for tok_str in ("<end_of_turn>", "<eos>"):
        tid = tokenizer.convert_tokens_to_ids(tok_str)
        if isinstance(tid, int) and tid >= 0:
            eos_ids.add(tid)

    out_ids: List[int] = []
    cur_logits = first_logits
    for _ in range(max_tokens):
        if temperature <= 0.05:
            next_id = int(mx.argmax(cur_logits).item())
        else:
            # Top-p / temperature sampling
            scaled = cur_logits / temperature
            next_id = int(mx.random.categorical(scaled).item())
        if next_id in eos_ids:
            break
        out_ids.append(next_id)
        next_x = mx.array([[next_id]], dtype=mx.int32)
        next_logits = lm(next_x, cache=cache)
        cur_logits = next_logits[0, -1, :].astype(mx.float32)
        mx.eval(cur_logits)

    return tokenizer.decode(out_ids).strip(), first_logits


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--db", default="data/subcortical.db")
    ap.add_argument("--model", default="mlx-community/gemma-3-12b-it-4bit")
    ap.add_argument("--adapter", default="data/broca_lora/adapters")
    ap.add_argument("--out", default="data/broca_lora/latent_bridge.safetensors")
    ap.add_argument("--steps", type=int, default=160)
    ap.add_argument("--lr", type=float, default=3e-4)
    ap.add_argument("--max-examples", type=int, default=220)
    args = ap.parse_args()

    print(f"[latent-bridge] Loading {args.model} + LoRA ({args.adapter})...")
    model, tokenizer = load(args.model, adapter_path=args.adapter)
    model.freeze()
    lm = getattr(model, "language_model", model)
    hidden_size = get_hidden_size(model)
    print(f"[latent-bridge] Model hidden_size={hidden_size}. Initializing Wernicke projector...")

    wernicke = WernickeProjector(hidden_size=hidden_size)
    wernicke.init_affect_prototypes(lambda t: extract_pooled_hidden(model, tokenizer, t, max_tokens=64))

    # Extract clean historical turns + encode real Wernicke hidden states
    conn = sqlite3.connect(args.db)
    rows = conn.execute(
        "SELECT id, timestamp, role, mode, content FROM chat_messages ORDER BY id ASC"
    ).fetchall()
    conn.close()

    raw_samples = []
    for i, (msg_id, ts_str, role, mode, content) in enumerate(rows):
        if role != "assistant" or not is_good_mote_reply(msg_id, mode, content, 1252):
            continue
        a_dt = parse_iso(ts_str or "")
        history = []
        last_u_dt = None
        for j in range(max(0, i - 4), i):
            _, h_ts, h_role, h_mode, h_content = rows[j]
            if h_role not in ("user", "assistant") or (h_mode or "").lower() == "bluesky":
                continue
            if "[[action_card:" in (h_content or "") or "[[bsky_post:" in (h_content or ""):
                continue
            hc = clean_text(h_content)
            if not hc or len(hc) > 480:
                continue
            if h_role == "user":
                last_u_dt = parse_iso(h_ts or "")
            history.append({"role": h_role, "content": hc})
        while history and history[-1]["role"] != "user":
            history.pop()
        if not history:
            continue
        if a_dt and last_u_dt and not (-5 <= (a_dt - last_u_dt).total_seconds() <= 240):
            continue
        # Strict alternation starting with user
        merged = []
        for t in history[-3:]:
            if merged and merged[-1]["role"] == t["role"]:
                merged[-1]["content"] += "\n" + t["content"]
            else:
                merged.append(t)
        if not merged or merged[-1]["role"] != "user":
            continue
        if merged[0]["role"] == "assistant":
            merged = merged[1:]
        if not merged:
            continue
        raw_samples.append((mode, merged, clean_text(content)))

    random.Random(42).shuffle(raw_samples)
    raw_samples = raw_samples[: args.max_examples]
    print(f"[latent-bridge] Encoding {len(raw_samples)} turns through Wernicke hidden states...")

    t0 = time.time()
    dataset: List[Tuple[np.ndarray, List[int], int]] = []
    for idx, (mode, turns, reply) in enumerate(raw_samples):
        u_last = turns[-1]["content"]
        pooled = extract_pooled_hidden(model, tokenizer, u_last, max_tokens=128)
        vec64 = wernicke.project_64(pooled)
        aff = wernicke.score_affect(pooled)
        brain_vec = infer_historical_brain_state(mode, u_last, reply, aff, vec64)
        full_ids, reply_start = format_bare_chat(tokenizer, turns, reply)
        if len(full_ids) <= reply_start + 3 or len(full_ids) > 420:
            continue
        dataset.append((brain_vec, full_ids, reply_start))
        if (idx + 1) % 50 == 0:
            print(f"  encoded {idx + 1}/{len(raw_samples)} ({time.time() - t0:.1f}s)")

    print(f"[latent-bridge] Built {len(dataset)} latent-conditioned training examples in {time.time() - t0:.1f}s.")

    projector = BrainToBrocaProjector(hidden_size=hidden_size)
    optimizer = optim.AdamW(learning_rate=args.lr, weight_decay=0.01)

    def loss_fn(proj: BrainToBrocaProjector, b_vec: mx.array, ids: mx.array, reply_start: int):
        tok_emb = lm.model.embed_tokens(ids[:, :-1])
        prefix = proj(b_vec, target_dtype=tok_emb.dtype)  # [1, K, D]
        k = prefix.shape[1]
        combined = mx.concatenate([tok_emb[:, :1, :], prefix, tok_emb[:, 1:, :]], axis=1)
        logits = lm(None, input_embeddings=combined)  # [1, K + T - 1, V]
        # Align logits predicting reply tokens [reply_start .. T-1]
        # Position (k + reply_start - 1) predicts token `ids[reply_start]`
        pred_logits = logits[:, k + reply_start - 1 :, :].astype(mx.float32)
        targets = ids[:, reply_start:]
        ce = nn.losses.cross_entropy(pred_logits, targets, reduction="mean")
        return ce

    loss_and_grad = nn.value_and_grad(projector, loss_fn)
    rng = random.Random(7)
    train_t0 = time.time()
    running = 0.0
    print(f"[latent-bridge] Training BrainToBrocaProjector for {args.steps} steps (base+LoRA frozen)...")
    for step in range(1, args.steps + 1):
        bv, full_ids, r_start = rng.choice(dataset)
        b_arr = mx.array(bv[None, :], dtype=mx.float32)
        id_arr = mx.array([full_ids], dtype=mx.int32)
        loss, grads = loss_and_grad(projector, b_arr, id_arr, r_start)
        optimizer.update(projector, grads)
        mx.eval(projector.parameters(), optimizer.state, loss)
        running += float(loss.item())
        if step % 20 == 0 or step == 1:
            avg = running / (1 if step == 1 else 20)
            running = 0.0
            print(
                f"  step {step:3d}/{args.steps} | loss={avg:.3f} | "
                f"out_scale={float(projector.out_scale.item()):.4f} | {time.time() - train_t0:.1f}s"
            )

    out_path = Path(args.out)
    save_projector(projector, out_path)
    print(f"[latent-bridge] Saved BrainToBrocaProjector -> {out_path}")

    # =========================================================================
    # ZERO-PROMPT STEERING PROOF:
    # Identical bare prompt, ZERO system instructions — flip ONLY the 78-D vector!
    # =========================================================================
    print("\n=== ZERO-PROMPT LATENT STEERING PROOF (Identical Input, Zero System Prompt) ===")
    probe_turns = [{"role": "user", "content": "hey what do you think we should do tonight?"}]
    probe_h = extract_pooled_hidden(model, tokenizer, probe_turns[0]["content"])
    probe_64 = wernicke.project_64(probe_h)

    state_charged = build_brain_state_vec(
        endocrine=[0.95, 0.05, 0.80, 0.10],
        affect=[0.80, 0.85, 0.50],
        stance="embrace",
        energy=0.95,
        tension=0.75,
        fabric_vec=probe_64,
    )
    state_strained = build_brain_state_vec(
        endocrine=[0.12, 0.92, 0.10, 0.85],
        affect=[-0.75, 0.35, 0.70],
        stance="push_back",
        energy=0.12,
        tension=0.10,
        fabric_vec=probe_64,
    )
    mx.random.seed(42)
    out_a, logits_a = generate_with_latent_prefix(
        model, tokenizer, projector, state_charged, probe_turns, max_tokens=70, temperature=0.65
    )
    mx.random.seed(42)
    out_b, logits_b = generate_with_latent_prefix(
        model, tokenizer, projector, state_strained, probe_turns, max_tokens=70, temperature=0.65
    )
    # Compute symmetric KL divergence on next-token distributions
    pa = mx.softmax(logits_a)
    pb = mx.softmax(logits_b)
    kl_ab = float(mx.sum(pa * (mx.log(pa + 1e-8) - mx.log(pb + 1e-8))).item())
    kl_ba = float(mx.sum(pb * (mx.log(pb + 1e-8) - mx.log(pa + 1e-8))).item())
    print(f"[State A: Charged + Embrace]  {out_a}")
    print(f"[State B: Strained + PushBack] {out_b}")
    print(f"[Latent Steering Shift] Next-token symmetric KL = {0.5 * (kl_ab + kl_ba):.4f} nats")


if __name__ == "__main__":
    main()
