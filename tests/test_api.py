"""Integration tests for the FastAPI edge server, PWA UI, Telegram commands, and FaceTime WS."""

from __future__ import annotations

import base64

import pytest
from fastapi.testclient import TestClient

from config import Settings
from core.plasticity_gate import PlasticityGate
from core.predictive_model import PredictiveCore
from cortex.facetime_server import create_app
from cortex.notifier_bot import TelegramNotifierBot
from cortex.sleep_cycle import SleepCycleRunner
from db import EpisodicDB
from schemas import StateVector
from sensors.wiz_local import WizLocalController


@pytest.mark.asyncio
async def test_rest_and_websocket_endpoints(tmp_path):
    settings = Settings(
        mock_hardware=True,
        mock_mlx=True,
        db_path=tmp_path / "api.db",
        dreams_path=tmp_path / "dreams.md",
        gru_weights_path=tmp_path / "gru.pt",
        lora_train_dir=tmp_path / "lora_train",
        lora_adapter_dir=tmp_path / "adapters",
    )
    settings.dreams_path.write_text("# Subcortical Dream Log\n- Dream entry\n", encoding="utf-8")

    async with EpisodicDB(settings.db_path) as db:
        await db.insert_state_snapshot(
            StateVector(familiarity=0.88, energy=0.74, surprise=0.12, friction=0.19)
        )
        wiz = WizLocalController(settings)
        gate = PlasticityGate()
        core = PredictiveCore(weights_path=settings.gru_weights_path, device="cpu")
        sleep_runner = SleepCycleRunner(settings, db, core, gate)
        app = create_app(settings, db, wiz, sleep_runner, gate)

        with TestClient(app) as client:
            # GET /health
            r_health = client.get("/health")
            assert r_health.status_code == 200
            assert r_health.json()["status"] == "ok"

            # GET /state
            r_state = client.get("/state")
            assert r_state.status_code == 200
            st = r_state.json()
            assert st["familiarity"] == pytest.approx(0.88)
            assert st["energy"] == pytest.approx(0.74)

            # GET /dreams
            r_dreams = client.get("/dreams")
            assert r_dreams.status_code == 200
            assert "Dream entry" in r_dreams.json()["content"]

            # POST /wiz/scene
            r_wiz = client.post("/wiz/scene", json={"brightness": 150, "colortemp": 2900})
            assert r_wiz.status_code == 200
            assert r_wiz.json()["status"] == "ok"
            assert r_wiz.json()["brightness"] == 150

            # GET / serves mobile Safari PWA
            r_index = client.get("/")
            assert r_index.status_code == 200
            assert "getUserMedia" in r_index.text
            assert "/ws/facetime" in r_index.text

            # WS /ws/facetime
            with client.websocket_connect("/ws/facetime") as ws:
                init_msg = ws.receive_json()
                assert init_msg["type"] == "state"
                assert init_msg["state"]["familiarity"] == pytest.approx(0.88)

                fake_jpeg = base64.b64encode(b"\xff\xd8\xff\xd9").decode("ascii")
                ws.send_json({"type": "frame", "data": f"data:image/jpeg;base64,{fake_jpeg}"})
                ack = ws.receive_json()
                assert ack["type"] == "frame_ack"
                assert ack["frame_count"] == 1

                ws.send_json({"type": "message", "text": "How am I looking today?"})
                chunks: list[str] = []
                done_msg = None
                while True:
                    msg = ws.receive_json()
                    if msg["type"] == "reply_chunk":
                        chunks.append(msg["delta"])
                    elif msg["type"] == "reply_done":
                        done_msg = msg
                        break
                assert done_msg is not None
                assert done_msg["frame_used"] is True
                assert "<state>" in done_msg["text"]
                assert "".join(chunks) == done_msg["text"]


@pytest.mark.asyncio
async def test_telegram_commands(tmp_path):
    settings = Settings(
        mock_hardware=True,
        mock_mlx=True,
        db_path=tmp_path / "bot.db",
        dreams_path=tmp_path / "dreams.md",
        gru_weights_path=tmp_path / "gru.pt",
        lora_train_dir=tmp_path / "lora_train",
        lora_adapter_dir=tmp_path / "adapters",
    )
    async with EpisodicDB(settings.db_path) as db:
        await db.insert_state_snapshot(
            StateVector(familiarity=0.80, energy=0.70, surprise=0.20, friction=0.25)
        )
        core = PredictiveCore(weights_path=settings.gru_weights_path, device="cpu")
        gate = PlasticityGate()
        sleep_runner = SleepCycleRunner(settings, db, core, gate)
        bot = TelegramNotifierBot(settings, db, gate, sleep_runner)

        status_reply = await bot.handle_command("/status")
        assert "Familiarity: 0.80" in status_reply

        freeze_reply = await bot.handle_command("/freeze")
        assert "FROZEN" in freeze_reply
        assert gate.manual_lock is True

        unfreeze_reply = await bot.handle_command("/unfreeze")
        assert "UNFROZEN" in unfreeze_reply
        assert gate.manual_lock is False

        note_reply = await bot.handle_command("/note Taking a flight tomorrow")
        assert "flight" in note_reply

        dream_reply = await bot.handle_command("/dream")
        assert "Sleep & Dream cycle finished" in dream_reply
