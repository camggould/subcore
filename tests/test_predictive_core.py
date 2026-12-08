"""Unit tests for the PyTorch GRU PredictiveCore and PlasticityGate."""

from __future__ import annotations

from datetime import timedelta

import pytest
import torch

from core.plasticity_gate import PlasticityGate
from core.predictive_model import PredictiveCore, SubcorticalGRU, tick_to_features
from db import EpisodicDB
from schemas import TelemetryTick, utc_now


def _make_tick(
    *,
    offset_min: int = 0,
    hr_bpm: float = 60.0,
    hrv_ms: float = 70.0,
    stress: float = 25.0,
    sleep: float = 85.0,
    wiz_on: bool = True,
    wiz_bri: int = 180,
    wiz_ct: int = 3200,
    idle_sec: float = 15.0,
    category: str = "coding",
) -> TelemetryTick:
    return TelemetryTick(
        timestamp=utc_now() + timedelta(minutes=offset_min),
        source="composite",
        hr_bpm=hr_bpm,
        hrv_ms=hrv_ms,
        stress_score=stress,
        sleep_score=sleep,
        wiz_power_on=wiz_on,
        wiz_brightness=wiz_bri,
        wiz_color_temp=wiz_ct,
        mac_idle_sec=idle_sec,
        mac_app_category=category,  # type: ignore[arg-type]
    )


def test_gru_architecture_and_feature_vector():
    model = SubcorticalGRU()
    params = model.parameter_count()
    assert 2000 <= params <= 4000

    vec = tick_to_features(_make_tick())
    assert vec.shape == (12,)
    assert vec.dtype == torch.float32
    assert torch.isfinite(vec).all()


def test_predictive_core_step_persistence_and_replay(tmp_path):
    weights_path = tmp_path / "subcortical_gru.pt"
    core = PredictiveCore(weights_path=weights_path, ema_alpha=0.15, device="cpu")

    # Steady routine sequence
    today_ticks = [_make_tick(offset_min=i) for i in range(12)]
    states = [core.step(t, plasticity_locked=False) for t in today_ticks]
    assert len(states) == 12
    for st in states:
        assert 0.0 <= st.familiarity <= 1.0
        assert 0.0 <= st.energy <= 1.0
        assert 0.0 <= st.surprise <= 1.0
        assert 0.0 <= st.friction <= 1.0

    # Abrupt OOD anomaly should increase raw MSE relative to steady tick
    normal_mse = core.last_raw_mse
    anomalous_tick = _make_tick(
        offset_min=13,
        hr_bpm=145.0,
        hrv_ms=22.0,
        stress=92.0,
        sleep=40.0,
        wiz_on=False,
        wiz_bri=0,
        wiz_ct=6500,
        idle_sec=3500.0,
        category="idle",
    )
    core.step(anomalous_tick, plasticity_locked=False)
    assert core.last_raw_mse > normal_mse

    # Nightly replay step mixes today + historical ticks and persists weights
    historical_ticks = [_make_tick(offset_min=-1500 + i) for i in range(20)]
    replay = core.nightly_replay_step(
        today_ticks=today_ticks,
        historical_ticks=historical_ticks,
        epochs=3,
        plasticity_locked=False,
        seed=42,
    )
    assert replay["updated"] is True
    assert replay["today_pairs"] == 11
    assert replay["historical_pairs"] == 5  # ~30% of total mixed dataset
    assert weights_path.exists()

    # Reload weights into a fresh PredictiveCore instance
    reloaded = PredictiveCore(weights_path=weights_path, ema_alpha=0.15, device="cpu")
    assert reloaded.ema_surprise == pytest.approx(core.ema_surprise)

    # Locked replay must skip updates
    skipped = reloaded.nightly_replay_step(
        today_ticks=today_ticks,
        historical_ticks=historical_ticks,
        plasticity_locked=True,
    )
    assert skipped["updated"] is False
    assert skipped["reason"] == "plasticity_locked"


@pytest.mark.asyncio
async def test_plasticity_gate_triggers(tmp_path):
    tz_offset = [-480]  # PST (-8h)
    gate = PlasticityGate(tz_offset_provider=lambda: tz_offset[0])

    async with EpisodicDB(tmp_path / "gate.db") as db:
        assert await gate.is_locked(db) is False

        # 1. Manual freeze / unfreeze
        gate.freeze()
        assert await gate.is_locked(db) is True
        gate.unfreeze()
        assert await gate.is_locked(db) is False

        # 2. Timezone shift triggers freeze
        tz_offset[0] = 60  # CET (+1h)
        st = await gate.status(db)
        assert st["locked"] is True
        assert st["timezone_changed"] is True

        # Reset timezone baseline
        gate.unfreeze(reset_timezone_baseline=True)
        assert await gate.is_locked(db) is False

        # 3. Travel / sick user note triggers freeze
        await db.insert_episodic_event("user_note", {"text": "Caught a flight to Tokyo, feeling jetlag"})
        st_note = await gate.status(db)
        assert st_note["locked"] is True
        assert st_note["note_keyword"] in {"flight", "jetlag"}
