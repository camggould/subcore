"""Unit tests for sensory modules (COROS MCP, WiZ UDP, privacy-safe macOS telemetry)."""

from __future__ import annotations

import json
from datetime import timedelta

import pytest

from config import Settings
from db import EpisodicDB
from schemas import TelemetryTick, utc_now
from sensors.coros_mcp_poller import CorosMCPPoller
from sensors.mac_telemetry import MacTelemetrySensor, classify_app, parse_hid_idle_seconds
from sensors.wiz_local import WizLocalController


@pytest.mark.asyncio
async def test_coros_mock_workout_and_hrv_deviation(tmp_path):
    settings = Settings(mock_hardware=True, db_path=tmp_path / "coros.db")
    async with EpisodicDB(settings.db_path) as db:
        # Seed baseline HRV ticks over recent days (~80 ms)
        now = utc_now()
        for d in range(1, 5):
            await db.insert_telemetry_tick(
                TelemetryTick(
                    timestamp=now - timedelta(days=d),
                    source="coros",
                    hrv_ms=80.0,
                    last_workout_id="coros-mock-run-0001",
                )
            )

        poller = CorosMCPPoller(settings, db)
        # First poll matches baseline workout ID and normal HRV -> no anomaly
        tick1, events1 = await poller.poll(force_new_workout=False, override_hrv_ms=75.0)
        assert tick1 is not None
        assert events1 == []

        # Second poll triggers both a new workout and a >15% HRV drop (60 vs 80 = -25%)
        tick2, events2 = await poller.poll(force_new_workout=True, override_hrv_ms=60.0)
        assert tick2 is not None
        event_types = {e.event_type for e in events2}
        assert "workout_completed" in event_types
        assert "hrv_deviation" in event_types

        hrv_ev = next(e for e in events2 if e.event_type == "hrv_deviation")
        payload = json.loads(hrv_ev.payload_json)
        assert payload["drop_pct"] > 15.0


@pytest.mark.asyncio
async def test_wiz_mock_and_fault_tolerant_live():
    # Mock mode reads and updates scene cleanly
    mock_settings = Settings(mock_hardware=True, wiz_bulb_ips="192.0.2.10")
    wiz_mock = WizLocalController(mock_settings)
    res = await wiz_mock.set_ambient_scene(brightness=120, colortemp=2700)
    assert res["status"] == "ok"
    assert res["mock"] is True

    tick = await wiz_mock.read_state()
    assert tick.wiz_power_on is True
    assert tick.wiz_brightness == 120
    assert tick.wiz_color_temp == 2700

    # Live mode against unreachable RFC5737 TEST-NET IP must never raise
    live_settings = Settings(mock_hardware=False, wiz_bulb_ips="192.0.2.99")
    wiz_live = WizLocalController(live_settings)
    wiz_live.UDP_TIMEOUT_SEC = 0.2
    tick_live = await wiz_live.read_state()
    assert tick_live.source == "wiz"
    assert tick_live.wiz_power_on is None


@pytest.mark.asyncio
async def test_mac_telemetry_privacy_and_categories():
    assert classify_app("Visual Studio Code", idle_sec=5.0) == "coding"
    assert classify_app("Slack", idle_sec=10.0) == "comms"
    assert classify_app("Safari", idle_sec=15.0) == "reading"
    assert classify_app("Spotify", idle_sec=20.0) == "media"
    assert classify_app("Visual Studio Code", idle_sec=400.0) == "idle"
    assert classify_app("UnknownCustomApp", idle_sec=2.0) == "other"

    sample_ioreg = '    | |   "HIDIdleTime" = 42500000000\n'
    assert parse_hid_idle_seconds(sample_ioreg) == pytest.approx(42.5)

    sensor = MacTelemetrySensor(Settings(mock_hardware=True))
    tick = await sensor.sample()
    assert tick.source == "mac"
    assert tick.mac_app_category in {"coding", "comms", "reading", "media", "idle", "other"}
    assert tick.mac_idle_sec is not None
