"""Lightweight PyTorch GRU predictive core with EMA surprise and experience replay."""

from __future__ import annotations

import logging
import math
import random
from pathlib import Path
from typing import Any, Optional

import torch
import torch.nn as nn
import torch.nn.functional as F

from schemas import MacAppCategory, StateVector, TelemetryTick, utc_now

logger = logging.getLogger(__name__)

FEATURE_DIM = 12
HIDDEN_DIM = 24

_CATEGORY_WORK_ENCODING: dict[MacAppCategory, float] = {
    "coding": 1.0,
    "reading": 0.75,
    "comms": 0.50,
    "other": 0.35,
    "media": 0.20,
    "idle": 0.0,
}

_CATEGORY_FOCUS_ENCODING: dict[MacAppCategory, float] = {
    "coding": 1.0,
    "reading": 0.85,
    "other": 0.45,
    "comms": 0.30,
    "media": 0.15,
    "idle": 0.0,
}


def _clamp(value: float, low: float, high: float) -> float:
    return max(low, min(high, value))


def tick_to_features(tick: TelemetryTick) -> torch.Tensor:
    """Convert a TelemetryTick into a normalized 12-dim float32 feature vector."""
    ts = tick.timestamp
    hour_frac = ts.hour + ts.minute / 60.0 + ts.second / 3600.0
    angle = 2.0 * math.pi * (hour_frac / 24.0)

    sin_t = math.sin(angle)
    cos_t = math.cos(angle)

    hr_norm = _clamp((tick.hr_bpm - 65.0) / 40.0, -2.0, 2.0) if tick.hr_bpm is not None else 0.0
    hrv_norm = _clamp((tick.hrv_ms - 60.0) / 40.0, -2.0, 2.0) if tick.hrv_ms is not None else 0.0
    stress_norm = _clamp(tick.stress_score / 100.0, 0.0, 1.0) if tick.stress_score is not None else 0.35
    sleep_norm = _clamp(tick.sleep_score / 100.0, 0.0, 1.0) if tick.sleep_score is not None else 0.75

    wiz_on = 1.0 if tick.wiz_power_on else 0.0
    wiz_bri = _clamp(tick.wiz_brightness / 255.0, 0.0, 1.0) if tick.wiz_brightness is not None else 0.0
    wiz_ct = (
        _clamp((tick.wiz_color_temp - 2200.0) / (6500.0 - 2200.0), 0.0, 1.0)
        if tick.wiz_color_temp is not None
        else 0.5
    )

    idle_norm = _clamp((tick.mac_idle_sec or 0.0) / 3600.0, 0.0, 1.0)
    cat = tick.mac_app_category or "other"
    work_enc = _CATEGORY_WORK_ENCODING.get(cat, 0.35)
    focus_enc = _CATEGORY_FOCUS_ENCODING.get(cat, 0.45)

    return torch.tensor(
        [
            sin_t,
            cos_t,
            hr_norm,
            hrv_norm,
            stress_norm,
            sleep_norm,
            wiz_on,
            wiz_bri,
            wiz_ct,
            idle_norm,
            work_enc,
            focus_enc,
        ],
        dtype=torch.float32,
    )


class SubcorticalGRU(nn.Module):
    """Compact 1-layer GRU (~3,036 params) predicting the next 12-dim telemetry vector."""

    def __init__(self, input_dim: int = FEATURE_DIM, hidden_dim: int = HIDDEN_DIM) -> None:
        super().__init__()
        self.input_dim = input_dim
        self.hidden_dim = hidden_dim
        self.gru = nn.GRU(input_dim, hidden_dim, num_layers=1, batch_first=True)
        self.head = nn.Linear(hidden_dim, input_dim)

    def forward(
        self, x: torch.Tensor, hidden: Optional[torch.Tensor] = None
    ) -> tuple[torch.Tensor, torch.Tensor]:
        # x shape: (batch, seq_len, input_dim)
        out, next_hidden = self.gru(x, hidden)
        pred = self.head(out)
        return pred, next_hidden

    def parameter_count(self) -> int:
        return sum(p.numel() for p in self.parameters())


def _select_device(preferred: Optional[str] = None) -> torch.device:
    if preferred:
        return torch.device(preferred)
    if hasattr(torch.backends, "mps") and torch.backends.mps.is_available():
        return torch.device("mps")
    return torch.device("cpu")


class PredictiveCore:
    """Manages online prediction, EMA-smoothed surprise, persistence, and nightly replay."""

    def __init__(
        self,
        weights_path: Path | str = Path("./data/subcortical_gru.pt"),
        ema_alpha: float = 0.15,
        lr: float = 1e-3,
        weight_decay: float = 1e-4,
        device: Optional[str] = None,
    ) -> None:
        self.weights_path = Path(weights_path)
        self.ema_alpha = ema_alpha
        self.lr = lr
        self.weight_decay = weight_decay
        self.device = _select_device(device)

        self.model = SubcorticalGRU().to(self.device)
        self.optimizer = torch.optim.AdamW(
            self.model.parameters(), lr=self.lr, weight_decay=self.weight_decay
        )
        self._hidden: Optional[torch.Tensor] = None
        self._last_prediction: Optional[torch.Tensor] = None
        self.ema_surprise: float = 0.25
        self.last_raw_mse: float = 0.0

        self.load_weights()

    def load_weights(self) -> bool:
        """Load persisted GRU weights and EMA surprise if checkpoint exists."""
        if not self.weights_path.exists():
            return False
        try:
            ckpt = torch.load(self.weights_path, map_location=self.device, weights_only=True)
            self.model.load_state_dict(ckpt["model_state_dict"])
            self.ema_surprise = float(ckpt.get("ema_surprise", self.ema_surprise))
            logger.info("Loaded subcortical GRU weights from %s", self.weights_path)
            return True
        except Exception as exc:
            logger.warning("Could not load GRU weights from %s: %s", self.weights_path, exc)
            return False

    def save_weights(self) -> Path:
        """Atomically persist GRU weights and EMA state to disk."""
        self.weights_path.parent.mkdir(parents=True, exist_ok=True)
        tmp_path = self.weights_path.with_suffix(".pt.tmp")
        torch.save(
            {
                "model_state_dict": self.model.state_dict(),
                "ema_surprise": float(self.ema_surprise),
            },
            tmp_path,
        )
        tmp_path.replace(self.weights_path)
        return self.weights_path

    def step(self, tick: TelemetryTick, plasticity_locked: bool = False) -> StateVector:
        """Observe `tick`, compute EMA surprise against previous prediction, and predict next tick."""
        x_t = tick_to_features(tick).to(self.device)  # (12,)

        # 1. Evaluate previous prediction error -> EMA surprise
        if self._last_prediction is not None:
            mse_val = float(F.mse_loss(self._last_prediction.detach(), x_t).item())
            self.last_raw_mse = mse_val
            # Map non-negative MSE smoothly into [0, 1]
            inst_surprise = 1.0 - math.exp(-mse_val)
            self.ema_surprise = (
                self.ema_alpha * inst_surprise + (1.0 - self.ema_alpha) * self.ema_surprise
            )

            # Lightweight online adaptation step when plasticity is unlocked
            if not plasticity_locked and self._last_prediction.requires_grad:
                self.model.train()
                self.optimizer.zero_grad()
                loss = F.mse_loss(self._last_prediction, x_t)
                loss.backward()
                torch.nn.utils.clip_grad_norm_(self.model.parameters(), max_norm=1.0)
                self.optimizer.step()

        # 2. Predict x_{t+1} from x_t
        if plasticity_locked:
            self.model.eval()
            with torch.no_grad():
                pred_seq, next_hidden = self.model(x_t.view(1, 1, FEATURE_DIM), self._hidden)
                self._last_prediction = pred_seq.view(FEATURE_DIM).detach()
                self._hidden = next_hidden.detach()
        else:
            self.model.train()
            pred_seq, next_hidden = self.model(x_t.view(1, 1, FEATURE_DIM), self._hidden)
            self._last_prediction = pred_seq.view(FEATURE_DIM)
            self._hidden = next_hidden.detach()

        # 3. Synthesize bounded StateVector in [0, 1]
        surprise = _clamp(self.ema_surprise, 0.0, 1.0)
        familiarity = _clamp(1.0 - surprise, 0.0, 1.0)

        sleep_component = (tick.sleep_score / 100.0) if tick.sleep_score is not None else 0.72
        hrv_component = _clamp((tick.hrv_ms - 25.0) / 75.0, 0.0, 1.0) if tick.hrv_ms is not None else 0.65
        stress_component = (tick.stress_score / 100.0) if tick.stress_score is not None else 0.30

        energy = _clamp(
            0.45 * sleep_component + 0.35 * hrv_component + 0.20 * (1.0 - stress_component),
            0.0,
            1.0,
        )
        idle_friction = 0.15 if (tick.mac_app_category == "comms") else 0.0
        friction = _clamp(0.50 * stress_component + 0.35 * surprise + idle_friction, 0.0, 1.0)

        return StateVector(
            timestamp=tick.timestamp or utc_now(),
            familiarity=round(familiarity, 4),
            energy=round(energy, 4),
            surprise=round(surprise, 4),
            friction=round(friction, 4),
            plasticity_locked=plasticity_locked,
        )

    @staticmethod
    def _build_pairs(ticks: list[TelemetryTick]) -> list[tuple[torch.Tensor, torch.Tensor]]:
        if len(ticks) < 2:
            return []
        feats = [tick_to_features(t) for t in ticks]
        return [(feats[i], feats[i + 1]) for i in range(len(feats) - 1)]

    def nightly_replay_step(
        self,
        today_ticks: list[TelemetryTick],
        historical_ticks: list[TelemetryTick],
        *,
        epochs: int = 3,
        plasticity_locked: bool = False,
        seed: Optional[int] = None,
    ) -> dict[str, Any]:
        """Run offline experience replay mixing 70% today's ticks + 30% historical ticks with weight decay."""
        if plasticity_locked:
            logger.info("Skipping nightly_replay_step because plasticity is locked.")
            return {
                "updated": False,
                "reason": "plasticity_locked",
                "today_pairs": 0,
                "historical_pairs": 0,
                "loss_before": None,
                "loss_after": None,
            }

        today_pairs = self._build_pairs(today_ticks)
        hist_pairs = self._build_pairs(historical_ticks)

        if not today_pairs and not hist_pairs:
            return {
                "updated": False,
                "reason": "insufficient_ticks",
                "today_pairs": 0,
                "historical_pairs": 0,
                "loss_before": None,
                "loss_after": None,
            }

        rng = random.Random(seed)
        if today_pairs and hist_pairs:
            # Target 70% today / 30% historical ratio
            target_hist = max(1, round(len(today_pairs) * (0.30 / 0.70)))
            if len(hist_pairs) > target_hist:
                sampled_hist = rng.sample(hist_pairs, target_hist)
            else:
                sampled_hist = list(hist_pairs)
            dataset = list(today_pairs) + sampled_hist
        else:
            sampled_hist = list(hist_pairs)
            dataset = list(today_pairs) + sampled_hist

        xs = torch.stack([p[0] for p in dataset]).unsqueeze(1).to(self.device)  # (N, 1, 12)
        ys = torch.stack([p[1] for p in dataset]).unsqueeze(1).to(self.device)  # (N, 1, 12)

        replay_optimizer = torch.optim.AdamW(
            self.model.parameters(), lr=self.lr, weight_decay=self.weight_decay
        )

        self.model.eval()
        with torch.no_grad():
            init_pred, _ = self.model(xs)
            loss_before = float(F.mse_loss(init_pred, ys).item())

        self.model.train()
        loss_after = loss_before
        for _ in range(max(1, epochs)):
            perm = torch.randperm(xs.size(0), device=self.device)
            replay_optimizer.zero_grad()
            pred, _ = self.model(xs[perm])
            loss = F.mse_loss(pred, ys[perm])
            loss.backward()
            torch.nn.utils.clip_grad_norm_(self.model.parameters(), max_norm=1.0)
            replay_optimizer.step()
            loss_after = float(loss.item())

        self.save_weights()
        return {
            "updated": True,
            "reason": "ok",
            "today_pairs": len(today_pairs),
            "historical_pairs": len(sampled_hist),
            "loss_before": round(loss_before, 6),
            "loss_after": round(loss_after, 6),
        }
