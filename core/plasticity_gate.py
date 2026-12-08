"""Travel / out-of-distribution (OOD) plasticity gate controlling weight updates."""

from __future__ import annotations

import json
import logging
from datetime import datetime, timedelta
from typing import Callable, Optional

from db import EpisodicDB
from schemas import utc_now

logger = logging.getLogger(__name__)

DEFAULT_OOD_KEYWORDS: frozenset[str] = frozenset(
    {
        "travel",
        "traveling",
        "travelling",
        "flight",
        "airport",
        "hotel",
        "vacation",
        "trip",
        "jetlag",
        "jet lag",
        "sick",
        "ill",
        "fever",
        "flu",
        "cold",
        "migraine",
        "hospital",
        "injured",
        "injury",
    }
)


def get_local_utc_offset_minutes() -> int:
    """Return the system's current local timezone UTC offset in whole minutes."""
    offset = datetime.now().astimezone().utcoffset()
    if offset is None:
        return 0
    return int(offset.total_seconds() // 60)


class PlasticityGate:
    """Freezes weight updates on manual lock, travel/illness user notes, or timezone shifts."""

    def __init__(
        self,
        *,
        note_lookback_hours: int = 24,
        ood_keywords: Optional[frozenset[str]] = None,
        tz_offset_provider: Callable[[], int] = get_local_utc_offset_minutes,
    ) -> None:
        self.manual_lock: bool = False
        self.note_lookback_hours = note_lookback_hours
        self.ood_keywords = ood_keywords or DEFAULT_OOD_KEYWORDS
        self._tz_offset_provider = tz_offset_provider
        self.baseline_tz_offset_min: int = self._tz_offset_provider()

    def freeze(self) -> None:
        """Manually lock plasticity (e.g., via Telegram `/freeze`)."""
        self.manual_lock = True
        logger.info("Plasticity gate manually FROZEN.")

    def unfreeze(self, *, reset_timezone_baseline: bool = True) -> None:
        """Release manual lock and optionally accept the current timezone as baseline."""
        self.manual_lock = False
        if reset_timezone_baseline:
            self.baseline_tz_offset_min = self._tz_offset_provider()
        logger.info(
            "Plasticity gate UNFROZEN (baseline_tz_offset_min=%d).",
            self.baseline_tz_offset_min,
        )

    def _has_timezone_changed(self) -> bool:
        current = self._tz_offset_provider()
        return current != self.baseline_tz_offset_min

    def contains_ood_keyword(self, text: str) -> Optional[str]:
        """Return matching OOD/travel/sick keyword if present in `text`, else None."""
        lowered = text.lower()
        for kw in sorted(self.ood_keywords):
            if kw in lowered:
                return kw
        return None

    async def status(self, db: Optional[EpisodicDB] = None) -> dict[str, object]:
        """Evaluate all freeze conditions and return structured status details."""
        reasons: list[str] = []

        if self.manual_lock:
            reasons.append("manual_freeze")

        tz_changed = self._has_timezone_changed()
        if tz_changed:
            reasons.append(
                f"timezone_changed({self.baseline_tz_offset_min}m->{self._tz_offset_provider()}m)"
            )

        matched_keyword: Optional[str] = None
        if db is not None:
            since = utc_now() - timedelta(hours=self.note_lookback_hours)
            notes = await db.get_recent_events(event_type="user_note", since=since, limit=25)
            for note in reversed(notes):
                text = note.payload_json
                try:
                    parsed = json.loads(note.payload_json)
                    if isinstance(parsed, dict):
                        text = str(parsed.get("text", note.payload_json))
                except json.JSONDecodeError:
                    pass
                kw = self.contains_ood_keyword(text)
                if kw is not None:
                    matched_keyword = kw
                    reasons.append(f"user_note_keyword:{kw}")
                    break

        return {
            "locked": bool(reasons),
            "manual_lock": self.manual_lock,
            "timezone_changed": tz_changed,
            "note_keyword": matched_keyword,
            "reasons": reasons,
        }

    async def is_locked(self, db: Optional[EpisodicDB] = None) -> bool:
        """Return True if any plasticity freeze condition is currently active."""
        info = await self.status(db=db)
        return bool(info["locked"])
