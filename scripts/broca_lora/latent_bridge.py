#!/usr/bin/env python3
"""Direct Latent Signal Bridge between Subcore's Living Core (78-D numeric brain state)
and a local MLX Language Decoder (Gemma 3 12B + Mote LoRA).

Eliminates English stage-direction prompting between Brain and Broca:
1. WernickeProjector: maps real decoder hidden states (d_model) -> Subcore's 64-D
   PatternFabric coordinate space + affect/critique scores (~25ms on M5 Pro).
2. BrainToBrocaProjector: maps Subcore's 78-D continuous state vector
   [endocrine(4), affect(3), stance(5), energy(1), tension(1), fabric_vec(64)]
   -> K=8 continuous latent soft-prompt vectors injected directly into the decoder's
   `input_embeddings` stream (zero English mood/stance prompt!).
"""

from __future__ import annotations

import math
from pathlib import Path
from typing import Dict, List, Optional, Tuple

import mlx.core as mx
import mlx.nn as nn
import numpy as np

BRAIN_STATE_DIM = 78  # 4 endocrine + 3 affect + 5 stance + 1 energy + 1 tension + 64 fabric
NUM_PREFIX_TOKENS = 8
FABRIC_DIM = 64

STANCE_ORDER = ("embrace", "neutral", "hesitate", "push_back", "stonewall")


def build_brain_state_vec(
    endocrine: Optional[List[float]] = None,
    affect: Optional[List[float]] = None,
    stance: str = "neutral",
    stance_probs: Optional[List[float]] = None,
    energy: float = 0.7,
    tension: float = 0.2,
    fabric_vec: Optional[List[float]] = None,
) -> np.ndarray:
    """Pack Subcore's internal signals into a normalized 78-D float32 vector."""
    v = np.zeros(BRAIN_STATE_DIM, dtype=np.float32)

    # [0..4]: endocrine [drive, strain, bonding, quiet] in [0, 1]
    if endocrine and len(endocrine) >= 4:
        v[0:4] = np.clip(np.asarray(endocrine[:4], dtype=np.float32), 0.0, 1.0)
    else:
        v[0:4] = np.array([0.45, 0.15, 0.45, 0.25], dtype=np.float32)

    # [4..7]: affect [valence, arousal, dominance] in [-1, 1]
    if affect and len(affect) >= 3:
        v[4:7] = np.clip(np.asarray(affect[:3], dtype=np.float32), -1.0, 1.0)
    else:
        v[4:7] = np.array([0.1, 0.4, 0.1], dtype=np.float32)

    # [7..12]: stance distribution [embrace, neutral, hesitate, push_back, stonewall]
    if stance_probs and len(stance_probs) >= 5:
        v[7:12] = np.clip(np.asarray(stance_probs[:5], dtype=np.float32), 0.0, 1.0)
    else:
        st = (stance or "neutral").strip().lower()
        idx = STANCE_ORDER.index(st) if st in STANCE_ORDER else 1
        v[7 + idx] = 1.0

    # [12]: metabolic energy [0, 1], [13]: unresolved Zeigarnik tension [0, 1]
    v[12] = float(np.clip(energy, 0.0, 1.0))
    v[13] = float(np.clip(tension, 0.0, 1.0))

    # [14..78]: 64-D PatternFabric active centroid (L2-normalized)
    if fabric_vec and len(fabric_vec) >= FABRIC_DIM:
        fv = np.asarray(fabric_vec[:FABRIC_DIM], dtype=np.float32)
        norm = float(np.linalg.norm(fv))
        if norm > 1e-6:
            v[14:78] = fv / norm
    return v


class BrainToBrocaProjector(nn.Module):
    """Lightweight continuous latent bridge: 78-D Subcore state -> K x hidden_size embeddings."""

    def __init__(
        self,
        brain_dim: int = BRAIN_STATE_DIM,
        num_prefix_tokens: int = NUM_PREFIX_TOKENS,
        hidden_size: int = 3840,
        bottleneck: int = 384,
        init_embed_std: float = 0.018,
    ):
        super().__init__()
        self.brain_dim = brain_dim
        self.num_prefix_tokens = num_prefix_tokens
        self.hidden_size = hidden_size
        self.norm_in = nn.LayerNorm(brain_dim)
        self.fc1 = nn.Linear(brain_dim, bottleneck)
        self.fc2 = nn.Linear(bottleneck, num_prefix_tokens * hidden_size)
        # Keep initial latent prefix tiny so pre-trained + LoRA weights start completely intact
        self.out_scale = mx.array([init_embed_std], dtype=mx.float32)

    def __call__(self, brain_vec: mx.array, target_dtype=mx.bfloat16) -> mx.array:
        # brain_vec: [B, 78] -> [B, K, hidden_size] in unscaled embed_tokens space
        x = self.norm_in(brain_vec.astype(mx.float32))
        h = nn.silu(self.fc1(x))
        raw = self.fc2(h)
        raw = raw.reshape(brain_vec.shape[0], self.num_prefix_tokens, self.hidden_size)
        # Unit-RMS per token scaled by learnable `out_scale` so it matches `embed_tokens` norm
        rms = mx.sqrt(mx.mean(raw * raw, axis=-1, keepdims=True) + 1e-6)
        out = (raw / rms) * self.out_scale
        return out.astype(target_dtype)


class WernickeProjector:
    """Deterministic orthonormal projection from decoder hidden space -> 64-D PatternFabric
    plus prototype-based social/affective perception (roast/critique vs warmth vs curiosity).
    """

    def __init__(self, hidden_size: int, seed: int = 20260402):
        self.hidden_size = hidden_size
        rng = np.random.default_rng(seed)
        # Orthonormal 64 x hidden_size Johnson-Lindenstrauss basis (preserves cosine geometry!)
        mat = rng.standard_normal((FABRIC_DIM, hidden_size)).astype(np.float32)
        q, _ = np.linalg.qr(mat.T)
        self.basis = mx.array(q.T[:FABRIC_DIM].astype(np.float32))  # [64, hidden_size]
        self.mean_hidden: Optional[mx.array] = None
        self.prototypes: Dict[str, np.ndarray] = {}

    def project_64(self, pooled_hidden: mx.array) -> List[float]:
        h = pooled_hidden.astype(mx.float32).reshape(-1)
        h_norm = h / (mx.linalg.norm(h) + 1e-6)
        if self.mean_hidden is not None:
            # Isotropic centering ("all-but-the-top" mean subtraction): removes decoder hidden
            # state cone anisotropy so unrelated sentences sit near cos=0 instead of cos=0.80!
            h_norm = h_norm - self.mean_hidden
            h_norm = h_norm / (mx.linalg.norm(h_norm) + 1e-6)
        v64 = self.basis @ h_norm
        v64 = v64 / (mx.linalg.norm(v64) + 1e-6)
        mx.eval(v64)
        return [round(float(x), 5) for x in v64.tolist()]

    def init_affect_prototypes(self, embed_fn) -> None:
        """Compute hidden-space direction anchors + isotropic centering mean once at startup."""
        neutral_bg = [
            "what time is it right now",
            "can you dim the bedroom lights a little",
            "put on some ambient electronic music",
            "how is the website layout looking today",
            "did you finish fixing that css bug",
            "what is your name and who are you",
            "just got home from work and cooking dinner",
            "that painting looks wild, love the colors",
            "honestly that idea feels a bit weak",
            "weather is cold and rainy outside tonight",
            "we should train a better neural model",
            "heading to sleep soon, catch you tomorrow",
        ]
        bg_vecs = []
        for s in neutral_bg:
            h = embed_fn(s)
            arr = np.asarray(h.astype(mx.float32).tolist(), dtype=np.float32).reshape(-1)
            n = float(np.linalg.norm(arr))
            if n > 1e-6:
                bg_vecs.append(arr / n)
        if bg_vecs:
            mean_v = np.mean(np.stack(bg_vecs, axis=0), axis=0).astype(np.float32)
            self.mean_hidden = mx.array(mean_v)

        anchors = {
            "critique_roast": (
                "you suck, your writing is terrible and sycophantic, stop being fake and boring, loser"
            ),
            "warm_praise": (
                "this is awesome, i love this, really proud of your work, thank you so much"
            ),
            "curious_explore": (
                "what do you think about this weird art idea, let's explore something new and strange"
            ),
            "urgent_tension": (
                "this is broken, it failed again, we need to fix this bug right now"
            ),
        }
        for name, text in anchors.items():
            h = embed_fn(text)
            arr = np.asarray(h.astype(mx.float32).tolist(), dtype=np.float32).reshape(-1)
            norm = float(np.linalg.norm(arr))
            if norm > 1e-6:
                self.prototypes[name] = arr / norm

    def score_affect(self, pooled_hidden: mx.array) -> Dict[str, float]:
        arr = np.asarray(pooled_hidden.astype(mx.float32).tolist(), dtype=np.float32).reshape(-1)
        norm = float(np.linalg.norm(arr))
        if norm < 1e-6 or not self.prototypes:
            return {
                "valence": 0.0,
                "arousal": 0.4,
                "critique_intensity": 0.0,
                "warmth": 0.0,
            }
        u = arr / norm
        c_crit = float(np.dot(u, self.prototypes["critique_roast"]))
        c_warm = float(np.dot(u, self.prototypes["warm_praise"]))
        c_cur = float(np.dot(u, self.prototypes["curious_explore"]))
        c_urg = float(np.dot(u, self.prototypes["urgent_tension"]))

        # Contrastive calibration (hidden states have high baseline cosine ~0.65-0.85,
        # so relative margins between poles carry the real social-subtext signal!)
        valence = float(np.clip((c_warm - c_crit) * 5.5, -1.0, 1.0))
        critique = float(np.clip((c_crit - c_warm + 0.02) * 5.0, 0.0, 1.0))
        warmth = float(np.clip((c_warm - c_crit + 0.02) * 5.0, 0.0, 1.0))
        arousal = float(np.clip(0.35 + max(critique, warmth, (c_urg - c_cur) * 3.0) * 0.55, 0.1, 1.0))
        return {
            "valence": round(valence, 4),
            "arousal": round(arousal, 4),
            "critique_intensity": round(critique, 4),
            "warmth": round(warmth, 4),
        }


def extract_pooled_hidden(model, tokenizer, text: str, max_tokens: int = 192) -> mx.array:
    """Fast single forward pass through the local decoder to get a semantic hidden vector."""
    ids = tokenizer.encode(text)[:max_tokens]
    if not ids:
        ids = [tokenizer.bos_token_id or 2]
    x = mx.array([ids], dtype=mx.int32)
    lm = getattr(model, "language_model", model)
    h = lm.model(x)  # [1, T, hidden_size]
    # Mean-pool over all non-BOS tokens (skip token 0 if len > 1)
    pooled = mx.mean(h[0, 1:, :], axis=0) if h.shape[1] > 1 else h[0, 0, :]
    mx.eval(pooled)
    return pooled


def get_hidden_size(model) -> int:
    lm = getattr(model, "language_model", model)
    return int(lm.model.args.hidden_size)


def save_projector(projector: BrainToBrocaProjector, path: Path) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    projector.save_weights(str(path))


def load_projector(path: Path, hidden_size: int) -> BrainToBrocaProjector:
    proj = BrainToBrocaProjector(hidden_size=hidden_size)
    proj.load_weights(str(path))
    mx.eval(proj.parameters())
    return proj
