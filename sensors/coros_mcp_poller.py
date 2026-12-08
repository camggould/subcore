"""COROS MCP OAuth 2.0 poller for biometrics (HR, HRV, stress, sleep, workouts)."""

from __future__ import annotations

import logging
import math
from datetime import datetime, timedelta
from typing import Any, Optional
from urllib.parse import urlparse

import httpx

from config import Settings
from db import EpisodicDB
from schemas import EpisodicEvent, OAuthTokenRecord, TelemetryTick, utc_now

logger = logging.getLogger(__name__)


class CorosMCPPoller:
    """Polls COROS MCP over OAuth 2.0 and emits workout / HRV anomaly events."""

    PROVIDER_NAME = "coros"
    HRV_DROP_THRESHOLD = 0.15  # 15% drop below 7-day rolling mean

    def __init__(
        self,
        settings: Settings,
        db: EpisodicDB,
        http_client: Optional[httpx.AsyncClient] = None,
    ) -> None:
        self.settings = settings
        self.db = db
        self._http_client = http_client
        self._owns_client = http_client is None
        self._last_workout_id: Optional[str] = None
        self._mock_poll_count: int = 0
        self._last_poll_at: Optional[datetime] = None

    async def _get_client(self) -> httpx.AsyncClient:
        if self._http_client is None:
            self._http_client = httpx.AsyncClient(timeout=15.0)
        return self._http_client

    async def close(self) -> None:
        if self._owns_client and self._http_client is not None:
            await self._http_client.aclose()
            self._http_client = None

    def is_due(self, now: Optional[datetime] = None) -> bool:
        """Return True if enough time has elapsed since the last COROS poll."""
        if self._last_poll_at is None:
            return True
        current = now or utc_now()
        return (current - self._last_poll_at) >= timedelta(
            minutes=self.settings.coros_poll_interval_min
        )

    async def _discover_token_endpoint(self, client: httpx.AsyncClient) -> Optional[str]:
        """Discover OAuth 2.0 token endpoint via MCP protected resource metadata."""
        parsed = urlparse(self.settings.coros_mcp_url)
        origin = f"{parsed.scheme}://{parsed.netloc}"

        candidates = [
            f"{origin}/.well-known/oauth-authorization-server",
            f"{origin}/.well-known/oauth-protected-resource",
        ]
        for url in candidates:
            try:
                resp = await client.get(url)
                if resp.status_code != 200:
                    continue
                meta = resp.json()
                if "token_endpoint" in meta:
                    return str(meta["token_endpoint"])
                auth_servers = meta.get("authorization_servers") or []
                if auth_servers:
                    as_meta_url = f"{str(auth_servers[0]).rstrip('/')}/.well-known/oauth-authorization-server"
                    as_resp = await client.get(as_meta_url)
                    if as_resp.status_code == 200 and "token_endpoint" in as_resp.json():
                        return str(as_resp.json()["token_endpoint"])
            except Exception as exc:
                logger.debug("COROS OAuth metadata lookup failed for %s: %s", url, exc)
        return f"{origin}/oauth/token"

    async def _refresh_access_token(self, record: OAuthTokenRecord) -> Optional[OAuthTokenRecord]:
        """Refresh expired OAuth 2.0 access token and persist rotated refresh token."""
        if not record.refresh_token:
            logger.warning("COROS access token expired and no refresh_token is stored.")
            return None

        client = await self._get_client()
        token_url = await self._discover_token_endpoint(client)
        if not token_url:
            logger.warning("Unable to determine COROS OAuth token endpoint.")
            return None

        form_data: dict[str, str] = {
            "grant_type": "refresh_token",
            "refresh_token": record.refresh_token,
        }
        if self.settings.coros_client_id:
            form_data["client_id"] = self.settings.coros_client_id
        if self.settings.coros_client_secret:
            form_data["client_secret"] = self.settings.coros_client_secret

        try:
            resp = await client.post(token_url, data=form_data)
            resp.raise_for_status()
            payload = resp.json()
            new_access = payload["access_token"]
            new_refresh = payload.get("refresh_token", record.refresh_token)
            expires_in = int(payload.get("expires_in", 30 * 86400))
            expires_at = utc_now() + timedelta(seconds=expires_in)
            updated = await self.db.upsert_oauth_token(
                provider=self.PROVIDER_NAME,
                access_token=new_access,
                refresh_token=new_refresh,
                expires_at=expires_at,
            )
            logger.info("Refreshed COROS OAuth token successfully (expires_at=%s).", expires_at.isoformat())
            return updated
        except Exception as exc:
            logger.warning("Failed to refresh COROS OAuth token: %s", exc)
            return None

    async def _get_valid_access_token(self) -> Optional[str]:
        record = await self.db.get_oauth_token(self.PROVIDER_NAME)
        if record is None:
            logger.warning(
                "No COROS OAuth token found in SQLite. Run `python scripts/coros_auth.py` to authorize."
            )
            return None

        now = utc_now()
        if record.expires_at is not None and record.expires_at <= now + timedelta(minutes=5):
            refreshed = await self._refresh_access_token(record)
            if refreshed is None:
                return None
            return refreshed.access_token
        return record.access_token

    async def _fetch_live_tick(self) -> Optional[TelemetryTick]:
        """Query COROS MCP endpoint via JSON-RPC over Streamable HTTP."""
        token = await self._get_valid_access_token()
        if not token:
            return None

        client = await self._get_client()
        headers = {
            "Authorization": f"Bearer {token}",
            "Content-Type": "application/json",
            "Accept": "application/json, text/event-stream",
        }
        rpc_payload = {
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "get_daily_summary",
                "arguments": {"include_latest_workout": True},
            },
        }
        try:
            resp = await client.post(self.settings.coros_mcp_url, headers=headers, json=rpc_payload)
            if resp.status_code == 401:
                record = await self.db.get_oauth_token(self.PROVIDER_NAME)
                if record is not None:
                    refreshed = await self._refresh_access_token(record)
                    if refreshed is not None:
                        headers["Authorization"] = f"Bearer {refreshed.access_token}"
                        resp = await client.post(
                            self.settings.coros_mcp_url, headers=headers, json=rpc_payload
                        )
            resp.raise_for_status()
            data = self._extract_mcp_payload(resp.json())
            return TelemetryTick(
                timestamp=utc_now(),
                source="coros",
                hr_bpm=data.get("hr_bpm"),
                hrv_ms=data.get("hrv_ms"),
                stress_score=data.get("stress_score"),
                sleep_score=data.get("sleep_score"),
                last_workout_id=data.get("last_workout_id"),
                last_workout_summary=data.get("last_workout_summary"),
            )
        except Exception as exc:
            logger.warning("COROS MCP poll failed (continuing gracefully): %s", exc)
            return None

    @staticmethod
    def _extract_mcp_payload(body: dict[str, Any]) -> dict[str, Any]:
        """Extract normalized biometric fields from a COROS MCP JSON-RPC response."""
        result = body.get("result", body)
        if isinstance(result, dict) and "structuredContent" in result:
            structured = result["structuredContent"]
            if isinstance(structured, dict):
                return structured
        if isinstance(result, dict):
            return result
        return {}

    def _generate_mock_tick(
        self,
        *,
        force_new_workout: bool = False,
        override_hrv_ms: Optional[float] = None,
    ) -> TelemetryTick:
        """Produce deterministic, realistic synthetic COROS biometrics."""
        self._mock_poll_count += 1
        phase = self._mock_poll_count * 0.45
        hr_bpm = round(58.0 + 6.0 * math.sin(phase), 1)
        hrv_ms = (
            override_hrv_ms
            if override_hrv_ms is not None
            else round(68.0 + 4.0 * math.cos(phase), 1)
        )
        stress_score = round(26.0 + 8.0 * (0.5 + 0.5 * math.sin(phase + 0.7)), 1)
        sleep_score = 84.0

        if force_new_workout:
            workout_num = self._mock_poll_count
            workout_id = f"coros-mock-run-{workout_num:04d}"
            workout_summary = (
                f"Outdoor Run #{workout_num}: 8.2 km in 41m 15s (avg HR 152 bpm, aerobic TE 3.4)"
            )
        else:
            workout_id = self._last_workout_id or "coros-mock-run-0001"
            workout_summary = "Easy Aerobic Run: 6.0 km in 31m 40s (avg HR 142 bpm)"

        return TelemetryTick(
            timestamp=utc_now(),
            source="coros",
            hr_bpm=hr_bpm,
            hrv_ms=hrv_ms,
            stress_score=stress_score,
            sleep_score=sleep_score,
            last_workout_id=workout_id,
            last_workout_summary=workout_summary,
        )

    async def evaluate_anomalies(self, tick: TelemetryTick) -> list[EpisodicEvent]:
        """Detect workout completion and >15% HRV drops relative to 7-day rolling mean."""
        emitted: list[EpisodicEvent] = []

        if self._last_workout_id is None:
            self._last_workout_id = await self.db.get_last_known_workout_id()

        # 1. Workout completion detection
        if tick.last_workout_id and self._last_workout_id is not None:
            if tick.last_workout_id != self._last_workout_id:
                event = await self.db.insert_episodic_event(
                    event_type="workout_completed",
                    payload={
                        "workout_id": tick.last_workout_id,
                        "previous_workout_id": self._last_workout_id,
                        "summary": tick.last_workout_summary or "Workout completed",
                        "hr_bpm": tick.hr_bpm,
                        "hrv_ms": tick.hrv_ms,
                    },
                    timestamp=tick.timestamp,
                )
                emitted.append(event)
                logger.info("Emitted workout_completed episodic event: %s", tick.last_workout_id)

        if tick.last_workout_id:
            self._last_workout_id = tick.last_workout_id

        # 2. HRV deviation (>15% below 7-day rolling mean)
        if tick.hrv_ms is not None:
            rolling_mean = await self.db.get_rolling_hrv_mean(
                days=7, reference_time=tick.timestamp
            )
            if rolling_mean is not None and rolling_mean > 0:
                drop_ratio = (rolling_mean - tick.hrv_ms) / rolling_mean
                if drop_ratio > self.HRV_DROP_THRESHOLD:
                    event = await self.db.insert_episodic_event(
                        event_type="hrv_deviation",
                        payload={
                            "current_hrv_ms": round(tick.hrv_ms, 2),
                            "rolling_7d_mean_ms": round(rolling_mean, 2),
                            "drop_pct": round(drop_ratio * 100.0, 2),
                        },
                        timestamp=tick.timestamp,
                    )
                    emitted.append(event)
                    logger.info(
                        "Emitted hrv_deviation episodic event: current=%.1fms vs 7d_mean=%.1fms (-%.1f%%)",
                        tick.hrv_ms,
                        rolling_mean,
                        drop_ratio * 100.0,
                    )

        return emitted

    async def poll(
        self,
        *,
        force_new_workout: bool = False,
        override_hrv_ms: Optional[float] = None,
    ) -> tuple[Optional[TelemetryTick], list[EpisodicEvent]]:
        """Poll COROS (or generate mock tick) and evaluate biometric episodic anomalies."""
        self._last_poll_at = utc_now()
        if self.settings.mock_hardware:
            tick = self._generate_mock_tick(
                force_new_workout=force_new_workout,
                override_hrv_ms=override_hrv_ms,
            )
        else:
            tick = await self._fetch_live_tick()
            if tick is None:
                return None, []

        events = await self.evaluate_anomalies(tick)
        return tick, events
