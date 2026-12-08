"""Async Telegram bot for proactive check-ins and user intent commands."""

from __future__ import annotations

import asyncio
import json
import logging
from typing import Any, Optional

import httpx

from config import Settings
from core.plasticity_gate import PlasticityGate
from cortex.sleep_cycle import SleepCycleRunner
from db import EpisodicDB
from schemas import EpisodicEvent, StateVector

logger = logging.getLogger(__name__)


class TelegramNotifierBot:
    """Fault-tolerant async Telegram client supporting proactive alerts and slash commands."""

    TELEGRAM_API_BASE = "https://api.telegram.org"

    def __init__(
        self,
        settings: Settings,
        db: EpisodicDB,
        plasticity_gate: PlasticityGate,
        sleep_runner: SleepCycleRunner,
        http_client: Optional[httpx.AsyncClient] = None,
    ) -> None:
        self.settings = settings
        self.db = db
        self.plasticity_gate = plasticity_gate
        self.sleep_runner = sleep_runner
        self._http_client = http_client
        self._owns_client = http_client is None
        self._update_offset: int = 0
        self.sent_messages: list[str] = []

    async def _get_client(self) -> httpx.AsyncClient:
        if self._http_client is None:
            self._http_client = httpx.AsyncClient(timeout=35.0)
        return self._http_client

    async def close(self) -> None:
        if self._owns_client and self._http_client is not None:
            await self._http_client.aclose()
            self._http_client = None

    @property
    def _api_prefix(self) -> str:
        return f"{self.TELEGRAM_API_BASE}/bot{self.settings.telegram_bot_token}"

    async def send_message(self, text: str, chat_id: Optional[str] = None) -> bool:
        """Send a Telegram message, or log locally in mock/unconfigured mode."""
        self.sent_messages.append(text)
        target_chat = chat_id or self.settings.telegram_chat_id

        if self.settings.mock_hardware or not self.settings.telegram_configured:
            logger.info("[Telegram mock/unconfigured] %s", text)
            return False

        try:
            client = await self._get_client()
            resp = await client.post(
                f"{self._api_prefix}/sendMessage",
                json={"chat_id": target_chat, "text": text},
            )
            resp.raise_for_status()
            return True
        except Exception as exc:
            logger.warning("Failed to send Telegram message (non-fatal): %s", exc)
            return False

    @staticmethod
    def format_event_message(event: EpisodicEvent, state: Optional[StateVector] = None) -> str:
        """Format a concise proactive Telegram check-in for an EpisodicEvent."""
        try:
            payload: dict[str, Any] = json.loads(event.payload_json)
        except json.JSONDecodeError:
            payload = {"raw": event.payload_json}

        state_suffix = ""
        if state is not None:
            state_suffix = (
                f"\nState: energy={state.energy:.2f}, familiarity={state.familiarity:.2f}, "
                f"surprise={state.surprise:.2f}"
            )

        if event.event_type == "workout_completed":
            summary = payload.get("summary", "Workout completed")
            return f"Workout logged: {summary}. How are your legs feeling?{state_suffix}"
        if event.event_type == "hrv_deviation":
            curr = payload.get("current_hrv_ms", "?")
            mean = payload.get("rolling_7d_mean_ms", "?")
            drop = payload.get("drop_pct", "?")
            return (
                f"HRV alert: {curr} ms vs 7d mean {mean} ms (-{drop}%). "
                f"Consider pacing intensity today or logging context with /note.{state_suffix}"
            )
        if event.event_type == "high_surprise":
            surprise = payload.get("surprise", "?")
            return (
                f"Sustained high surprise ({surprise}) detected relative to your baseline rhythm. "
                f"Use /freeze if traveling or /note <context> to annotate.{state_suffix}"
            )
        return f"Event ({event.event_type}): {event.payload_json}{state_suffix}"

    async def notify_event(
        self, event: EpisodicEvent, state: Optional[StateVector] = None
    ) -> bool:
        """Send a proactive notification for workout, HRV deviation, or high surprise events."""
        if event.event_type not in {"workout_completed", "hrv_deviation", "high_surprise"}:
            return False
        msg = self.format_event_message(event, state=state)
        return await self.send_message(msg)

    async def handle_command(self, text: str) -> str:
        """Handle `/status`, `/note <text>`, `/freeze`, `/unfreeze`, `/dream`, and `/help`."""
        raw = text.strip()
        if not raw:
            return "Empty command. Try /status, /note <text>, /freeze, /unfreeze, or /dream."

        parts = raw.split(maxsplit=1)
        cmd = parts[0].split("@")[0].lower()
        arg = parts[1].strip() if len(parts) > 1 else ""

        if cmd == "/status":
            state = await self.db.get_latest_state()
            gate = await self.plasticity_gate.status(self.db)
            if state is None:
                return (
                    f"No telemetry ticks processed yet. "
                    f"Plasticity locked={gate['locked']} reasons={gate['reasons']}"
                )
            return (
                f"Subcortical Status:\n"
                f"- Familiarity: {state.familiarity:.2f}\n"
                f"- Energy: {state.energy:.2f}\n"
                f"- Surprise: {state.surprise:.2f}\n"
                f"- Friction: {state.friction:.2f}\n"
                f"- Plasticity locked: {gate['locked']} ({', '.join(gate['reasons']) or 'unlocked'})"
            )

        if cmd == "/note":
            if not arg:
                return "Usage: /note <your note text>"
            await self.db.insert_episodic_event(
                event_type="user_note",
                payload={"text": arg},
            )
            matched_kw = self.plasticity_gate.contains_ood_keyword(arg)
            if matched_kw:
                return (
                    f"Note saved. Detected travel/OOD keyword '{matched_kw}' — "
                    f"plasticity updates are paused while this note is active."
                )
            return "Note saved to the episodic buffer."

        if cmd == "/freeze":
            self.plasticity_gate.freeze()
            return "Plasticity gate FROZEN. Weight updates are paused until /unfreeze."

        if cmd == "/unfreeze":
            self.plasticity_gate.unfreeze()
            return "Plasticity gate UNFROZEN. Normal adaptation resumed."

        if cmd == "/dream":
            result = await self.sleep_runner.run_sleep_cycle()
            return (
                f"Sleep & Dream cycle finished:\n"
                f"- Events processed: {result['events_processed']}\n"
                f"- Plasticity locked: {result['plasticity_locked']}\n"
                f"- LoRA status: {result['lora_result'].get('status')}\n"
                f"- GRU replay updated: {result['gru_replay'].get('updated')}"
            )

        if cmd in {"/help", "/start"}:
            return (
                "Available commands:\n"
                "/status — Current subcortical StateVector & plasticity lock\n"
                "/note <text> — Save context to episodic memory\n"
                "/freeze — Pause model weight updates\n"
                "/unfreeze — Resume model weight updates\n"
                "/dream — Run nightly sleep & dream cycle now"
            )

        return f"Unknown command '{cmd}'. Send /help for available commands."

    async def poll_loop(self, stop_event: asyncio.Event) -> None:
        """Fault-tolerant Telegram long-polling loop."""
        if self.settings.mock_hardware or not self.settings.telegram_configured:
            logger.info(
                "Telegram long-polling disabled (mock_hardware=%s, configured=%s).",
                self.settings.mock_hardware,
                self.settings.telegram_configured,
            )
            await stop_event.wait()
            return

        while not stop_event.is_set():
            try:
                client = await self._get_client()
                resp = await client.get(
                    f"{self._api_prefix}/getUpdates",
                    params={"offset": self._update_offset, "timeout": 20},
                )
                resp.raise_for_status()
                body = resp.json()
                for update in body.get("result", []):
                    update_id = int(update["update_id"])
                    self._update_offset = max(self._update_offset, update_id + 1)
                    message = update.get("message") or {}
                    chat_id = str(message.get("chat", {}).get("id", ""))
                    text = message.get("text", "")
                    if not text:
                        continue
                    # Only respond to configured chat when TELEGRAM_CHAT_ID is set
                    if self.settings.telegram_chat_id and chat_id != str(
                        self.settings.telegram_chat_id
                    ):
                        continue
                    reply = await self.handle_command(text)
                    await self.send_message(reply, chat_id=chat_id)
            except asyncio.CancelledError:
                raise
            except Exception as exc:
                logger.warning("Telegram poll error (retrying in 5s): %s", exc)
                try:
                    await asyncio.wait_for(stop_event.wait(), timeout=5.0)
                except asyncio.TimeoutError:
                    continue
