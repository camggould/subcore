"""Privacy-safe macOS activity sensor (HID idle time + coarse frontmost app category).

Never reads or persists raw window titles, document names, URLs, or keystrokes.
"""

from __future__ import annotations

import asyncio
import logging
import platform
import re
from typing import Optional

from config import Settings
from schemas import MacAppCategory, TelemetryTick, utc_now

logger = logging.getLogger(__name__)

IDLE_THRESHOLD_SEC = 300.0

APP_CATEGORY_MAP: dict[str, MacAppCategory] = {
    # Coding & developer tools
    "xcode": "coding",
    "code": "coding",
    "visual studio code": "coding",
    "cursor": "coding",
    "pycharm": "coding",
    "intellij idea": "coding",
    "terminal": "coding",
    "iterm2": "coding",
    "warp": "coding",
    "ghostty": "coding",
    "zed": "coding",
    "alacritty": "coding",
    "kitty": "coding",
    "neovide": "coding",
    "sublime text": "coding",
    # Communications
    "slack": "comms",
    "messages": "comms",
    "mail": "comms",
    "discord": "comms",
    "telegram": "comms",
    "zoom.us": "comms",
    "zoom": "comms",
    "microsoft teams": "comms",
    "facetime": "comms",
    "signal": "comms",
    "whatsapp": "comms",
    # Reading & knowledge work
    "safari": "reading",
    "google chrome": "reading",
    "arc": "reading",
    "firefox": "reading",
    "preview": "reading",
    "books": "reading",
    "obsidian": "reading",
    "notion": "reading",
    "kindle": "reading",
    "zotero": "reading",
    "reeder": "reading",
    # Media & entertainment
    "spotify": "media",
    "music": "media",
    "tv": "media",
    "vlc": "media",
    "iina": "media",
    "quicktime player": "media",
    "podcasts": "media",
    "photos": "media",
}

_HID_IDLE_RE = re.compile(r'"HIDIdleTime"\s*=\s*(\d+)')


def classify_app(app_name: Optional[str], idle_sec: Optional[float] = None) -> MacAppCategory:
    """Map a frontmost macOS process name and idle duration into a coarse category."""
    if idle_sec is not None and idle_sec >= IDLE_THRESHOLD_SEC:
        return "idle"
    if not app_name:
        return "other"
    normalized = app_name.strip().lower()
    if normalized in APP_CATEGORY_MAP:
        return APP_CATEGORY_MAP[normalized]
    # Substring fallback for versioned names like "PyCharm CE"
    for key, category in APP_CATEGORY_MAP.items():
        if key in normalized:
            return category
    return "other"


def parse_hid_idle_seconds(ioreg_output: str) -> Optional[float]:
    """Extract HIDIdleTime (nanoseconds) from `ioreg -c IOHIDSystem` output as seconds."""
    match = _HID_IDLE_RE.search(ioreg_output)
    if not match:
        return None
    nanos = int(match.group(1))
    return round(nanos / 1_000_000_000.0, 2)


class MacTelemetrySensor:
    """Samples macOS HID idle time and coarse app category without logging sensitive data."""

    SUBPROCESS_TIMEOUT_SEC = 3.0
    _MOCK_SEQUENCE: list[tuple[float, MacAppCategory]] = [
        (12.0, "coding"),
        (25.0, "coding"),
        (8.0, "reading"),
        (45.0, "comms"),
        (360.0, "idle"),
    ]

    def __init__(self, settings: Settings) -> None:
        self.settings = settings
        self._mock_index = 0

    async def _run_command(self, *args: str) -> Optional[str]:
        try:
            proc = await asyncio.create_subprocess_exec(
                *args,
                stdout=asyncio.subprocess.PIPE,
                stderr=asyncio.subprocess.PIPE,
            )
            stdout, _ = await asyncio.wait_for(
                proc.communicate(), timeout=self.SUBPROCESS_TIMEOUT_SEC
            )
            if proc.returncode != 0:
                return None
            return stdout.decode("utf-8", errors="replace").strip()
        except (FileNotFoundError, asyncio.TimeoutError, OSError) as exc:
            logger.warning("macOS telemetry command %s failed: %s", args[0], exc)
            return None

    async def _read_idle_seconds(self) -> Optional[float]:
        out = await self._run_command("ioreg", "-c", "IOHIDSystem")
        if not out:
            return None
        return parse_hid_idle_seconds(out)

    async def _read_frontmost_app_name(self) -> Optional[str]:
        # Intentionally queries ONLY the application process name, never window titles.
        script = (
            'tell application "System Events" to get name of '
            "first application process whose frontmost is true"
        )
        return await self._run_command("osascript", "-e", script)

    async def sample(self) -> TelemetryTick:
        """Return a privacy-safe TelemetryTick containing idle duration and coarse category."""
        if self.settings.mock_hardware:
            idle_sec, category = self._MOCK_SEQUENCE[self._mock_index % len(self._MOCK_SEQUENCE)]
            self._mock_index += 1
            return TelemetryTick(
                timestamp=utc_now(),
                source="mac",
                mac_idle_sec=idle_sec,
                mac_app_category=category,
            )

        if platform.system() != "Darwin":
            logger.warning(
                "MacTelemetrySensor running on non-macOS host (%s) with MOCK_HARDWARE=false; returning empty tick.",
                platform.system(),
            )
            return TelemetryTick(timestamp=utc_now(), source="mac")

        idle_sec, raw_app_name = await asyncio.gather(
            self._read_idle_seconds(),
            self._read_frontmost_app_name(),
        )
        category = classify_app(raw_app_name, idle_sec=idle_sec)
        # raw_app_name is intentionally discarded here and never persisted.
        return TelemetryTick(
            timestamp=utc_now(),
            source="mac",
            mac_idle_sec=idle_sec,
            mac_app_category=category,
        )
