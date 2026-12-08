"""Pydantic v2 data contracts for telemetry, subcortical state, and episodic events."""

from __future__ import annotations

from datetime import datetime, timezone
from typing import Literal, Optional

from pydantic import BaseModel, Field, field_serializer


def utc_now() -> datetime:
    """Return timezone-aware current UTC datetime."""
    return datetime.now(timezone.utc)


def format_utc_iso(dt: datetime) -> str:
    """Serialize datetime to canonical UTC ISO-8601 with trailing Z."""
    if dt.tzinfo is None:
        dt = dt.replace(tzinfo=timezone.utc)
    else:
        dt = dt.astimezone(timezone.utc)
    return dt.isoformat().replace("+00:00", "Z")


TelemetrySource = Literal["coros", "wiz", "mac", "composite"]
MacAppCategory = Literal["coding", "comms", "reading", "media", "idle", "other"]
EpisodicEventType = Literal[
    "workout_completed",
    "hrv_deviation",
    "high_surprise",
    "user_note",
]


class TelemetryTick(BaseModel):
    """Single observation from one sensor or merged composite sensory frame."""

    timestamp: datetime = Field(default_factory=utc_now)
    source: TelemetrySource = "composite"

    # COROS biometrics
    hr_bpm: Optional[float] = Field(default=None, ge=25.0, le=240.0)
    hrv_ms: Optional[float] = Field(default=None, ge=1.0, le=300.0)
    stress_score: Optional[float] = Field(default=None, ge=0.0, le=100.0)
    sleep_score: Optional[float] = Field(default=None, ge=0.0, le=100.0)
    last_workout_id: Optional[str] = None
    last_workout_summary: Optional[str] = None

    # WiZ local lighting
    wiz_power_on: Optional[bool] = None
    wiz_brightness: Optional[int] = Field(default=None, ge=0, le=255)
    wiz_color_temp: Optional[int] = Field(default=None, ge=2200, le=6500)

    # Privacy-safe macOS activity
    mac_idle_sec: Optional[float] = Field(default=None, ge=0.0)
    mac_app_category: Optional[MacAppCategory] = None

    @field_serializer("timestamp")
    def _serialize_timestamp(self, value: datetime) -> str:
        return format_utc_iso(value)


class StateVector(BaseModel):
    """Subcortical internal state estimate produced by the predictive core."""

    timestamp: datetime = Field(default_factory=utc_now)
    familiarity: float = Field(ge=0.0, le=1.0)
    energy: float = Field(ge=0.0, le=1.0)
    surprise: float = Field(ge=0.0, le=1.0)
    friction: float = Field(ge=0.0, le=1.0)
    plasticity_locked: bool = False

    @field_serializer("timestamp")
    def _serialize_timestamp(self, value: datetime) -> str:
        return format_utc_iso(value)

    def to_prompt_tag(self) -> str:
        """Render compact `<state>...</state>` prefix for LLM/VLM conditioning."""
        return (
            "<state>"
            f"familiarity={self.familiarity:.2f}, "
            f"energy={self.energy:.2f}, "
            f"surprise={self.surprise:.2f}, "
            f"friction={self.friction:.2f}, "
            f"plasticity_locked={str(self.plasticity_locked).lower()}"
            "</state>"
        )


class EpisodicEvent(BaseModel):
    """Notable event stored in the Episodic Buffer for proactive alerts & sleep replay."""

    id: Optional[int] = None
    timestamp: datetime = Field(default_factory=utc_now)
    event_type: EpisodicEventType
    payload_json: str
    processed_in_sleep: bool = False

    @field_serializer("timestamp")
    def _serialize_timestamp(self, value: datetime) -> str:
        return format_utc_iso(value)


class OAuthTokenRecord(BaseModel):
    """Persisted OAuth 2.0 credential record for external providers (e.g., COROS)."""

    provider: str
    access_token: str
    refresh_token: Optional[str] = None
    expires_at: Optional[datetime] = None
    updated_at: datetime = Field(default_factory=utc_now)

    @field_serializer("expires_at")
    def _serialize_expires_at(self, value: Optional[datetime]) -> Optional[str]:
        return format_utc_iso(value) if value is not None else None

    @field_serializer("updated_at")
    def _serialize_updated_at(self, value: datetime) -> str:
        return format_utc_iso(value)


class WizSceneRequest(BaseModel):
    """HTTP payload for setting local WiZ ambient lighting."""

    brightness: int = Field(ge=10, le=255)
    colortemp: int = Field(ge=2200, le=6500)
    bulb_ips: Optional[list[str]] = None
