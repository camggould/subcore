"""Unified asyncio runner for the Subcortical Agent (sensors + core + bot + sleep + FastAPI)."""

from __future__ import annotations

import asyncio
import logging
import signal
from typing import Optional

import uvicorn

from config import Settings, get_settings
from core.plasticity_gate import PlasticityGate
from core.predictive_model import PredictiveCore
from cortex.facetime_server import create_app
from cortex.notifier_bot import TelegramNotifierBot
from cortex.sleep_cycle import SleepCycleRunner
from db import EpisodicDB
from schemas import EpisodicEvent, StateVector, TelemetryTick, utc_now
from sensors.coros_mcp_poller import CorosMCPPoller
from sensors.mac_telemetry import MacTelemetrySensor
from sensors.wiz_local import WizLocalController

logger = logging.getLogger(__name__)


class SubcorticalAgent:
    """Coordinates sensory polling, predictive core updates, Telegram alerts, sleep cycle, and API."""

    def __init__(self, settings: Optional[Settings] = None) -> None:
        self.settings = settings or get_settings()
        self.db = EpisodicDB(self.settings.db_path)
        self.coros = CorosMCPPoller(self.settings, self.db)
        self.wiz = WizLocalController(self.settings)
        self.mac = MacTelemetrySensor(self.settings)
        self.predictive_core = PredictiveCore(
            weights_path=self.settings.gru_weights_path,
            ema_alpha=self.settings.ema_alpha,
        )
        self.plasticity_gate = PlasticityGate()
        self.sleep_runner = SleepCycleRunner(
            self.settings, self.db, self.predictive_core, self.plasticity_gate
        )
        self.bot = TelegramNotifierBot(
            self.settings, self.db, self.plasticity_gate, self.sleep_runner
        )
        self.app = create_app(
            settings=self.settings,
            db=self.db,
            wiz_controller=self.wiz,
            sleep_runner=self.sleep_runner,
            plasticity_gate=self.plasticity_gate,
        )
        self._last_coros_tick: Optional[TelemetryTick] = None
        self._high_surprise_streak: int = 0

    async def start(self) -> None:
        """Initialize SQLite store."""
        await self.db.initialize()

    async def shutdown(self) -> None:
        """Persist GRU weights and close open clients cleanly."""
        try:
            self.predictive_core.save_weights()
        except Exception as exc:
            logger.warning("Failed to save GRU weights on shutdown: %s", exc)
        await self.coros.close()
        await self.bot.close()
        await self.db.close()

    async def run_composite_tick(
        self,
        *,
        force_coros: bool = False,
        force_mock_workout: bool = False,
    ) -> tuple[TelemetryTick, StateVector, list[EpisodicEvent]]:
        """Sample all sensors, merge into a composite tick, update GRU state, and emit alerts."""
        emitted_events: list[EpisodicEvent] = []

        # 1. Gather sensor readings concurrently and fault-tolerantly
        wiz_task = asyncio.create_task(self.wiz.read_state())
        mac_task = asyncio.create_task(self.mac.sample())

        coros_tick: Optional[TelemetryTick] = self._last_coros_tick
        if force_coros or force_mock_workout or self.coros.is_due():
            try:
                polled_tick, coros_events = await self.coros.poll(
                    force_new_workout=force_mock_workout
                )
                if polled_tick is not None:
                    coros_tick = polled_tick
                    self._last_coros_tick = polled_tick
                emitted_events.extend(coros_events)
            except Exception as exc:
                logger.warning("Unexpected COROS poll error: %s", exc)

        try:
            wiz_tick = await wiz_task
        except Exception as exc:
            logger.warning("Unexpected WiZ poll error: %s", exc)
            wiz_tick = TelemetryTick(source="wiz")

        try:
            mac_tick = await mac_task
        except Exception as exc:
            logger.warning("Unexpected macOS telemetry error: %s", exc)
            mac_tick = TelemetryTick(source="mac")

        composite = TelemetryTick(
            timestamp=utc_now(),
            source="composite",
            hr_bpm=coros_tick.hr_bpm if coros_tick else None,
            hrv_ms=coros_tick.hrv_ms if coros_tick else None,
            stress_score=coros_tick.stress_score if coros_tick else None,
            sleep_score=coros_tick.sleep_score if coros_tick else None,
            last_workout_id=coros_tick.last_workout_id if coros_tick else None,
            last_workout_summary=coros_tick.last_workout_summary if coros_tick else None,
            wiz_power_on=wiz_tick.wiz_power_on,
            wiz_brightness=wiz_tick.wiz_brightness,
            wiz_color_temp=wiz_tick.wiz_color_temp,
            mac_idle_sec=mac_tick.mac_idle_sec,
            mac_app_category=mac_tick.mac_app_category,
        )

        # 2. Persist telemetry tick
        await self.db.insert_telemetry_tick(composite)

        # 3. Evaluate plasticity gate & step predictive GRU core
        plasticity_locked = await self.plasticity_gate.is_locked(self.db)
        state = self.predictive_core.step(composite, plasticity_locked=plasticity_locked)
        await self.db.insert_state_snapshot(state)

        # 4. Track sustained high surprise
        if state.surprise >= self.settings.surprise_alert_threshold:
            self._high_surprise_streak += 1
            if self._high_surprise_streak == self.settings.surprise_alert_streak:
                surprise_event = await self.db.insert_episodic_event(
                    event_type="high_surprise",
                    payload={
                        "surprise": state.surprise,
                        "streak": self._high_surprise_streak,
                        "plasticity_locked": plasticity_locked,
                    },
                    timestamp=state.timestamp,
                )
                emitted_events.append(surprise_event)
        else:
            self._high_surprise_streak = 0

        # 5. Send proactive Telegram notifications for any new episodic events
        for ev in emitted_events:
            await self.bot.notify_event(ev, state=state)

        return composite, state, emitted_events

    async def sensor_loop(self, stop_event: asyncio.Event) -> None:
        """Periodic sensory + predictive core loop."""
        while not stop_event.is_set():
            try:
                _, state, _ = await self.run_composite_tick()
                logger.info(
                    "Composite tick processed: familiarity=%.2f energy=%.2f surprise=%.2f friction=%.2f locked=%s",
                    state.familiarity,
                    state.energy,
                    state.surprise,
                    state.friction,
                    state.plasticity_locked,
                )
            except asyncio.CancelledError:
                raise
            except Exception as exc:
                logger.warning("Sensor loop iteration failed (continuing): %s", exc)

            try:
                await asyncio.wait_for(stop_event.wait(), timeout=self.settings.tick_interval_sec)
            except asyncio.TimeoutError:
                continue

    async def run_forever(self) -> None:
        """Start all subsystems concurrently and shut down cleanly on SIGINT/SIGTERM."""
        await self.start()
        stop_event = asyncio.Event()

        uvicorn_config = uvicorn.Config(
            app=self.app,
            host=self.settings.api_host,
            port=self.settings.api_port,
            log_level=self.settings.log_level.lower(),
            access_log=False,
        )
        server = uvicorn.Server(uvicorn_config)

        def _trigger_shutdown() -> None:
            logger.info("Shutdown signal received; stopping Subcortical Agent...")
            stop_event.set()
            server.should_exit = True

        loop = asyncio.get_running_loop()
        for sig in (signal.SIGINT, signal.SIGTERM):
            try:
                loop.add_signal_handler(sig, _trigger_shutdown)
            except NotImplementedError:
                pass

        tasks = [
            asyncio.create_task(self.sensor_loop(stop_event), name="sensor_loop"),
            asyncio.create_task(self.bot.poll_loop(stop_event), name="telegram_bot"),
            asyncio.create_task(self.sleep_runner.scheduler_loop(stop_event), name="sleep_scheduler"),
            asyncio.create_task(server.serve(), name="fastapi_server"),
        ]

        try:
            done, pending = await asyncio.wait(tasks, return_when=asyncio.FIRST_COMPLETED)
            stop_event.set()
            server.should_exit = True
            for task in pending:
                task.cancel()
            await asyncio.gather(*pending, return_exceptions=True)
            for task in done:
                exc = task.exception()
                if exc is not None and not isinstance(exc, asyncio.CancelledError):
                    logger.warning("Task %s exited with error: %s", task.get_name(), exc)
        finally:
            await self.shutdown()


def main() -> None:
    settings = get_settings()
    logging.basicConfig(
        level=getattr(logging, settings.log_level.upper(), logging.INFO),
        format="%(asctime)s %(levelname)s %(name)s: %(message)s",
    )
    agent = SubcorticalAgent(settings)
    asyncio.run(agent.run_forever())


if __name__ == "__main__":
    main()
