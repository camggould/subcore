"""Local WiZ smart bulb reader and actuator over UDP port 38899 (pywizlight)."""

from __future__ import annotations

import asyncio
import logging
from typing import Any, Optional

from config import Settings
from schemas import TelemetryTick, utc_now

logger = logging.getLogger(__name__)


class WizLocalController:
    """Fault-tolerant reader and scene controller for local WiZ bulbs on UDP 38899."""

    UDP_TIMEOUT_SEC = 2.0

    def __init__(self, settings: Settings) -> None:
        self.settings = settings
        # Simulated bulb state used when MOCK_HARDWARE=true
        self._mock_state: dict[str, Any] = {
            "power_on": True,
            "brightness": 180,
            "colortemp": 3200,
        }

    async def read_state(self) -> TelemetryTick:
        """Read current WiZ bulb state; silently returns empty fields when unreachable."""
        if self.settings.mock_hardware:
            return TelemetryTick(
                timestamp=utc_now(),
                source="wiz",
                wiz_power_on=bool(self._mock_state["power_on"]),
                wiz_brightness=int(self._mock_state["brightness"]),
                wiz_color_temp=int(self._mock_state["colortemp"]),
            )

        ips = self.settings.wiz_bulb_ip_list
        if not ips:
            logger.debug("No WIZ_BULB_IPS configured; skipping live WiZ poll.")
            return TelemetryTick(timestamp=utc_now(), source="wiz")

        try:
            from pywizlight import wizlight  # Lazy import to avoid unnecessary socket setup
        except Exception as exc:
            logger.warning("pywizlight import failed: %s", exc)
            return TelemetryTick(timestamp=utc_now(), source="wiz")

        power_states: list[bool] = []
        brightness_vals: list[int] = []
        colortemp_vals: list[int] = []

        for ip in ips:
            bulb = None
            try:
                bulb = wizlight(ip)
                state = await asyncio.wait_for(bulb.updateState(), timeout=self.UDP_TIMEOUT_SEC)
                if state is not None:
                    is_on = state.get_state()
                    if is_on is not None:
                        power_states.append(bool(is_on))
                    brightness = state.get_brightness()
                    if brightness is not None:
                        brightness_vals.append(max(0, min(255, int(brightness))))
                    colortemp = state.get_colortemp()
                    if colortemp is not None:
                        colortemp_vals.append(max(2200, min(6500, int(colortemp))))
            except (asyncio.TimeoutError, OSError, Exception) as exc:
                logger.warning("WiZ bulb %s unreachable (likely away from home Wi-Fi): %s", ip, exc)
            finally:
                if bulb is not None:
                    try:
                        await bulb.async_close()
                    except Exception:
                        pass

        return TelemetryTick(
            timestamp=utc_now(),
            source="wiz",
            wiz_power_on=any(power_states) if power_states else None,
            wiz_brightness=(
                round(sum(brightness_vals) / len(brightness_vals)) if brightness_vals else None
            ),
            wiz_color_temp=(
                round(sum(colortemp_vals) / len(colortemp_vals)) if colortemp_vals else None
            ),
        )

    async def set_ambient_scene(
        self,
        brightness: int,
        colortemp: int,
        bulb_ips: Optional[list[str]] = None,
    ) -> dict[str, Any]:
        """Set brightness (10-255) and color temperature (2200-6500K) on target WiZ bulbs."""
        clamped_brightness = max(10, min(255, int(brightness)))
        clamped_colortemp = max(2200, min(6500, int(colortemp)))
        targets = bulb_ips if bulb_ips is not None else self.settings.wiz_bulb_ip_list

        if self.settings.mock_hardware:
            self._mock_state.update(
                {
                    "power_on": True,
                    "brightness": clamped_brightness,
                    "colortemp": clamped_colortemp,
                }
            )
            return {
                "status": "ok",
                "mock": True,
                "brightness": clamped_brightness,
                "colortemp": clamped_colortemp,
                "updated_bulbs": targets or ["mock-wiz-bulb"],
                "failed_bulbs": [],
            }

        if not targets:
            logger.warning("set_ambient_scene called with no WiZ bulb IPs configured.")
            return {
                "status": "skipped",
                "mock": False,
                "brightness": clamped_brightness,
                "colortemp": clamped_colortemp,
                "updated_bulbs": [],
                "failed_bulbs": [],
            }

        try:
            from pywizlight import PilotBuilder, wizlight
        except Exception as exc:
            logger.warning("pywizlight import failed during set_ambient_scene: %s", exc)
            return {
                "status": "error",
                "mock": False,
                "brightness": clamped_brightness,
                "colortemp": clamped_colortemp,
                "updated_bulbs": [],
                "failed_bulbs": targets,
            }

        updated: list[str] = []
        failed: list[str] = []
        pilot = PilotBuilder(brightness=clamped_brightness, colortemp=clamped_colortemp)

        for ip in targets:
            bulb = None
            try:
                bulb = wizlight(ip)
                await asyncio.wait_for(bulb.turn_on(pilot), timeout=self.UDP_TIMEOUT_SEC)
                updated.append(ip)
            except (asyncio.TimeoutError, OSError, Exception) as exc:
                logger.warning("Failed to set WiZ scene on bulb %s: %s", ip, exc)
                failed.append(ip)
            finally:
                if bulb is not None:
                    try:
                        await bulb.async_close()
                    except Exception:
                        pass

        return {
            "status": "ok" if updated else "unreachable",
            "mock": False,
            "brightness": clamped_brightness,
            "colortemp": clamped_colortemp,
            "updated_bulbs": updated,
            "failed_bulbs": failed,
        }
