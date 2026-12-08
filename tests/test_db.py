"""Unit tests for the async SQLite Episodic Buffer (`db.py`)."""

from __future__ import annotations

from datetime import timedelta

import pytest

from db import EpisodicDB
from schemas import StateVector, TelemetryTick, utc_now


@pytest.mark.asyncio
async def test_telemetry_and_rolling_hrv(tmp_path):
    db_file = tmp_path / "test.db"
    now = utc_now()

    async with EpisodicDB(db_file) as db:
        # Insert 3 ticks within last 7 days + 1 older tick outside 7-day window
        await db.insert_telemetry_tick(
            TelemetryTick(timestamp=now - timedelta(days=10), source="coros", hrv_ms=30.0)
        )
        await db.insert_telemetry_tick(
            TelemetryTick(
                timestamp=now - timedelta(days=2),
                source="coros",
                hrv_ms=60.0,
                last_workout_id="w-100",
            )
        )
        await db.insert_telemetry_tick(
            TelemetryTick(
                timestamp=now - timedelta(days=1),
                source="coros",
                hrv_ms=80.0,
                last_workout_id="w-101",
            )
        )

        recent = await db.get_recent_telemetry_ticks(limit=10)
        assert len(recent) == 3
        assert recent[-1].last_workout_id == "w-101"

        mean_7d = await db.get_rolling_hrv_mean(days=7, reference_time=now)
        assert mean_7d == pytest.approx(70.0)

        last_wid = await db.get_last_known_workout_id()
        assert last_wid == "w-101"


@pytest.mark.asyncio
async def test_episodic_events_and_sleep_marking(tmp_path):
    async with EpisodicDB(tmp_path / "events.db") as db:
        ev1 = await db.insert_episodic_event("workout_completed", {"workout_id": "run-1"})
        ev2 = await db.insert_episodic_event("user_note", {"text": "feeling great"})

        unprocessed = await db.get_unprocessed_events()
        assert [e.id for e in unprocessed] == [ev1.id, ev2.id]
        assert all(not e.processed_in_sleep for e in unprocessed)

        updated = await db.mark_events_processed([ev1.id])
        assert updated == 1

        remaining = await db.get_unprocessed_events()
        assert [e.id for e in remaining] == [ev2.id]


@pytest.mark.asyncio
async def test_state_snapshots_and_oauth_tokens(tmp_path):
    async with EpisodicDB(tmp_path / "state.db") as db:
        assert await db.get_latest_state() is None

        s1 = StateVector(familiarity=0.8, energy=0.7, surprise=0.2, friction=0.1)
        s2 = StateVector(
            familiarity=0.6, energy=0.5, surprise=0.4, friction=0.3, plasticity_locked=True
        )
        await db.insert_state_snapshot(s1)
        await db.insert_state_snapshot(s2)

        latest = await db.get_latest_state()
        assert latest is not None
        assert latest.surprise == pytest.approx(0.4)
        assert latest.plasticity_locked is True

        expires = utc_now() + timedelta(days=30)
        await db.upsert_oauth_token("coros", "access-1", "refresh-1", expires)
        tok = await db.get_oauth_token("coros")
        assert tok is not None
        assert tok.access_token == "access-1"
        assert tok.refresh_token == "refresh-1"

        # Rotate access token while preserving refresh token if omitted
        await db.upsert_oauth_token("coros", "access-2", None, expires)
        tok2 = await db.get_oauth_token("coros")
        assert tok2 is not None
        assert tok2.access_token == "access-2"
        assert tok2.refresh_token == "refresh-1"
