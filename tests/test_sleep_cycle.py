"""Integration tests for the nightly Sleep & Dream Cycle (`cortex/sleep_cycle.py`)."""

from __future__ import annotations

import json
from datetime import timedelta

import pytest

from config import Settings
from core.plasticity_gate import PlasticityGate
from core.predictive_model import PredictiveCore
from cortex.sleep_cycle import SleepCycleRunner
from db import EpisodicDB
from schemas import StateVector, TelemetryTick, utc_now


@pytest.mark.asyncio
async def test_sleep_cycle_generates_dreams_lora_jsonl_and_marks_processed(tmp_path):
    settings = Settings(
        mock_hardware=True,
        mock_mlx=True,
        db_path=tmp_path / "sleep.db",
        dreams_path=tmp_path / "dreams.md",
        gru_weights_path=tmp_path / "subcortical_gru.pt",
        lora_train_dir=tmp_path / "lora_train",
        lora_adapter_dir=tmp_path / "adapters",
    )

    async with EpisodicDB(settings.db_path) as db:
        now = utc_now()
        # Seed today's ticks and historical ticks
        for i in range(6):
            await db.insert_telemetry_tick(
                TelemetryTick(
                    timestamp=now - timedelta(hours=1, minutes=6 - i),
                    source="composite",
                    hr_bpm=60.0 + i,
                    hrv_ms=70.0,
                    stress_score=25.0,
                    sleep_score=84.0,
                    wiz_power_on=True,
                    wiz_brightness=180,
                    wiz_color_temp=3200,
                    mac_idle_sec=10.0,
                    mac_app_category="coding",
                )
            )
            await db.insert_telemetry_tick(
                TelemetryTick(
                    timestamp=now - timedelta(days=2, minutes=6 - i),
                    source="composite",
                    hr_bpm=58.0 + i,
                    hrv_ms=74.0,
                    stress_score=22.0,
                    sleep_score=86.0,
                    wiz_power_on=True,
                    wiz_brightness=160,
                    wiz_color_temp=3000,
                    mac_idle_sec=12.0,
                    mac_app_category="reading",
                )
            )

        await db.insert_state_snapshot(
            StateVector(familiarity=0.82, energy=0.79, surprise=0.18, friction=0.21)
        )
        await db.insert_episodic_event(
            "workout_completed",
            {"workout_id": "run-99", "summary": "10K Tempo Run in 44m"},
        )
        await db.insert_episodic_event(
            "hrv_deviation",
            {"current_hrv_ms": 50.0, "rolling_7d_mean_ms": 72.0, "drop_pct": 30.6},
        )

        core = PredictiveCore(weights_path=settings.gru_weights_path, device="cpu")
        gate = PlasticityGate()
        runner = SleepCycleRunner(settings, db, core, gate)

        summary = await runner.run_sleep_cycle()
        assert summary["events_processed"] == 2
        assert summary["plasticity_locked"] is False
        assert summary["gru_replay"]["updated"] is True
        assert summary["lora_result"]["status"] == "mock_updated"

        # Verify dreams.md content
        dreams_text = settings.dreams_path.read_text(encoding="utf-8")
        assert "Subcortical Dream Log" in dreams_text
        assert "10K Tempo Run" in dreams_text
        assert "Counterfactual" in dreams_text

        # Verify train.jsonl and valid.jsonl chat format + <state> prefix
        train_path = settings.lora_train_dir / "train.jsonl"
        valid_path = settings.lora_train_dir / "valid.jsonl"
        assert train_path.exists()
        assert valid_path.exists()

        train_rows = [json.loads(line) for line in train_path.read_text(encoding="utf-8").splitlines() if line]
        valid_rows = [json.loads(line) for line in valid_path.read_text(encoding="utf-8").splitlines() if line]
        assert len(train_rows) >= 1
        assert len(valid_rows) >= 1
        assert "<state>" in train_rows[0]["messages"][1]["content"]

        # Verify adapter metadata & GRU weights exist
        assert (settings.lora_adapter_dir / "adapter_config.json").exists()
        assert settings.gru_weights_path.exists()

        # Verify events are now marked processed_in_sleep=1
        assert await db.get_unprocessed_events() == []


@pytest.mark.asyncio
async def test_sleep_cycle_respects_plasticity_lock(tmp_path):
    settings = Settings(
        mock_hardware=True,
        mock_mlx=True,
        db_path=tmp_path / "locked.db",
        dreams_path=tmp_path / "dreams.md",
        gru_weights_path=tmp_path / "subcortical_gru.pt",
        lora_train_dir=tmp_path / "lora_train",
        lora_adapter_dir=tmp_path / "adapters",
    )
    async with EpisodicDB(settings.db_path) as db:
        await db.insert_episodic_event("user_note", {"text": "Traveling for conference"})
        core = PredictiveCore(weights_path=settings.gru_weights_path, device="cpu")
        gate = PlasticityGate()
        runner = SleepCycleRunner(settings, db, core, gate)

        summary = await runner.run_sleep_cycle()
        assert summary["plasticity_locked"] is True
        assert summary["gru_replay"]["updated"] is False
        assert summary["lora_result"]["status"] == "skipped_plasticity_locked"
