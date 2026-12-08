"""FastAPI edge server & WebSocket FaceTime pipeline for iPhone Safari PWA."""

from __future__ import annotations

import asyncio
import json
import logging
from pathlib import Path
from typing import Any, Optional

from fastapi import FastAPI, WebSocket, WebSocketDisconnect
from fastapi.responses import HTMLResponse

from config import Settings
from core.plasticity_gate import PlasticityGate
from cortex.sleep_cycle import SleepCycleRunner
from db import EpisodicDB
from schemas import StateVector, WizSceneRequest, format_utc_iso, utc_now
from sensors.wiz_local import WizLocalController

logger = logging.getLogger(__name__)

WEB_DIR = Path(__file__).resolve().parent.parent / "web"


class CompanionInferenceEngine:
    """Generates FaceTime replies enriched with live StateVector via MLX VLM/LLM or mock."""

    def __init__(self, settings: Settings) -> None:
        self.settings = settings
        self._vlm_bundle: Optional[tuple[Any, Any]] = None

    def _mock_reply(
        self,
        user_text: str,
        state: StateVector,
        *,
        has_frame: bool,
        frame_bytes: int,
        has_audio: bool,
    ) -> str:
        tone = "steady and focused"
        if state.energy < 0.45:
            tone = "gentle and low-friction"
        elif state.surprise > 0.65:
            tone = "curious and grounded"

        visual_note = f"I see your live camera frame (~{frame_bytes} bytes). " if has_frame else ""
        audio_note = "Got your voice clip. " if has_audio and not user_text else ""
        prompt_echo = user_text.strip() or "checking in live"
        return (
            f"{visual_note}{audio_note}"
            f"Keeping things {tone} ({state.to_prompt_tag()}): "
            f"heard \"{prompt_echo}\". Let me know if you want to adjust your lights or log a note."
        )

    def _mlx_reply(
        self,
        user_text: str,
        state: StateVector,
        *,
        frame_b64: Optional[str],
    ) -> str:
        """Lazily invoke `mlx-vlm` (with frame) or `mlx-lm` (text-only) on Apple Silicon."""
        conditioned_prompt = (
            f"{state.to_prompt_tag()}\n"
            f"User: {user_text or 'Describe what you notice and check in briefly.'}\n"
            "Companion:"
        )
        if frame_b64:
            try:
                from mlx_vlm import generate as vlm_generate
                from mlx_vlm import load as vlm_load

                if self._vlm_bundle is None:
                    self._vlm_bundle = vlm_load(self.settings.vlm_model_id)
                model, processor = self._vlm_bundle
                output = vlm_generate(
                    model,
                    processor,
                    conditioned_prompt,
                    image=f"data:image/jpeg;base64,{frame_b64}",
                    max_tokens=180,
                )
                return str(output).strip()
            except Exception as exc:
                logger.warning("mlx-vlm inference unavailable (%s); trying mlx-lm fallback.", exc)

        try:
            from mlx_lm import generate as lm_generate
            from mlx_lm import load as lm_load

            adapter_path = (
                str(self.settings.lora_adapter_dir)
                if (self.settings.lora_adapter_dir / "adapters.safetensors").exists()
                else None
            )
            model, tokenizer = lm_load(
                self.settings.companion_model_id,
                adapter_path=adapter_path,
            )
            output = lm_generate(model, tokenizer, prompt=conditioned_prompt, max_tokens=180)
            return str(output).strip()
        except Exception as exc:
            logger.warning("mlx-lm inference unavailable (%s); using deterministic fallback.", exc)
            return self._mock_reply(
                user_text,
                state,
                has_frame=bool(frame_b64),
                frame_bytes=len(frame_b64 or ""),
                has_audio=False,
            )

    async def respond(
        self,
        user_text: str,
        state: StateVector,
        *,
        frame_b64: Optional[str] = None,
        has_audio: bool = False,
    ) -> str:
        if self.settings.mock_mlx:
            return self._mock_reply(
                user_text,
                state,
                has_frame=bool(frame_b64),
                frame_bytes=len(frame_b64 or ""),
                has_audio=has_audio,
            )
        return await asyncio.to_thread(
            self._mlx_reply,
            user_text,
            state,
            frame_b64=frame_b64,
        )


def create_app(
    settings: Settings,
    db: EpisodicDB,
    wiz_controller: WizLocalController,
    sleep_runner: Optional[SleepCycleRunner] = None,
    plasticity_gate: Optional[PlasticityGate] = None,
) -> FastAPI:
    """Build the FastAPI application serving REST endpoints, PWA UI, and FaceTime WS."""
    app = FastAPI(title="Subcortical Agent Edge", version="0.1.0")
    inference = CompanionInferenceEngine(settings)

    async def _resolve_live_state() -> StateVector:
        locked = await plasticity_gate.is_locked(db) if plasticity_gate is not None else False
        latest = await db.get_latest_state()
        if latest is None:
            return StateVector(
                timestamp=utc_now(),
                familiarity=0.75,
                energy=0.75,
                surprise=0.25,
                friction=0.25,
                plasticity_locked=locked,
            )
        return latest.model_copy(update={"plasticity_locked": locked})

    @app.get("/health")
    async def health() -> dict[str, Any]:
        return {
            "status": "ok",
            "mock_hardware": settings.mock_hardware,
            "mock_mlx": settings.mock_mlx,
            "timestamp": format_utc_iso(utc_now()),
        }

    @app.get("/state")
    async def get_state() -> dict[str, Any]:
        state = await _resolve_live_state()
        return state.model_dump()

    @app.get("/dreams")
    async def get_dreams() -> dict[str, Any]:
        dreams_path = settings.dreams_path
        if dreams_path.exists():
            content = dreams_path.read_text(encoding="utf-8")
        else:
            content = ""
        return {
            "path": str(dreams_path),
            "exists": dreams_path.exists(),
            "content": content,
        }

    @app.post("/wiz/scene")
    async def set_wiz_scene(req: WizSceneRequest) -> dict[str, Any]:
        return await wiz_controller.set_ambient_scene(
            brightness=req.brightness,
            colortemp=req.colortemp,
            bulb_ips=req.bulb_ips,
        )

    @app.get("/", response_class=HTMLResponse)
    async def index() -> HTMLResponse:
        index_path = WEB_DIR / "index.html"
        if not index_path.exists():
            return HTMLResponse(
                "<html><body><h1>Subcortical Agent</h1><p>web/index.html not found.</p></body></html>",
                status_code=200,
            )
        return HTMLResponse(index_path.read_text(encoding="utf-8"), status_code=200)

    @app.websocket("/ws/facetime")
    async def facetime_ws(websocket: WebSocket) -> None:
        await websocket.accept()
        latest_frame_b64: Optional[str] = None
        frame_count = 0

        try:
            initial_state = await _resolve_live_state()
            await websocket.send_json(
                {
                    "type": "state",
                    "state": initial_state.model_dump(),
                }
            )

            while True:
                raw_msg = await websocket.receive_text()
                try:
                    payload = json.loads(raw_msg)
                except json.JSONDecodeError:
                    await websocket.send_json({"type": "error", "detail": "Invalid JSON payload"})
                    continue

                msg_type = payload.get("type")
                if msg_type == "frame":
                    data = payload.get("data", "")
                    if isinstance(data, str) and data:
                        # Strip optional data URL header
                        if "," in data and data.startswith("data:image"):
                            data = data.split(",", 1)[1]
                        latest_frame_b64 = data
                        frame_count += 1
                    state = await _resolve_live_state()
                    await websocket.send_json(
                        {
                            "type": "frame_ack",
                            "frame_count": frame_count,
                            "state": state.model_dump(),
                        }
                    )
                elif msg_type in {"message", "audio", "prompt"}:
                    user_text = str(payload.get("text", "") or "").strip()
                    audio_b64 = payload.get("audio_b64") or payload.get("audio")
                    state = await _resolve_live_state()
                    reply = await inference.respond(
                        user_text,
                        state,
                        frame_b64=latest_frame_b64,
                        has_audio=bool(audio_b64),
                    )
                    # Stream response in small word chunks followed by final message
                    words = reply.split(" ")
                    chunk_size = 8
                    for i in range(0, len(words), chunk_size):
                        chunk = " ".join(words[i : i + chunk_size])
                        if i + chunk_size < len(words):
                            chunk += " "
                        await websocket.send_json({"type": "reply_chunk", "delta": chunk})

                    await websocket.send_json(
                        {
                            "type": "reply_done",
                            "text": reply,
                            "state": state.model_dump(),
                            "frame_used": latest_frame_b64 is not None,
                        }
                    )
                elif msg_type == "ping":
                    state = await _resolve_live_state()
                    await websocket.send_json({"type": "pong", "state": state.model_dump()})
                else:
                    await websocket.send_json(
                        {"type": "error", "detail": f"Unsupported message type: {msg_type}"}
                    )
        except WebSocketDisconnect:
            logger.info("FaceTime WebSocket disconnected cleanly (frames=%d).", frame_count)
        except Exception as exc:
            logger.warning("FaceTime WebSocket error: %s", exc)

    app.state.sleep_runner = sleep_runner
    return app
