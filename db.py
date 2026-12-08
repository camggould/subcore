"""Async SQLite Episodic Buffer and OAuth token store."""

from __future__ import annotations

import json
from datetime import datetime, timedelta, timezone
from pathlib import Path
from typing import Any, Optional

import aiosqlite

from schemas import (
    EpisodicEvent,
    EpisodicEventType,
    OAuthTokenRecord,
    StateVector,
    TelemetryTick,
    format_utc_iso,
    utc_now,
)

SCHEMA_SQL = """
CREATE TABLE IF NOT EXISTS telemetry_ticks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    timestamp TEXT NOT NULL,
    payload_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS episodic_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    timestamp TEXT NOT NULL,
    event_type TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    processed_in_sleep INTEGER DEFAULT 0
);

CREATE TABLE IF NOT EXISTS state_snapshots (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    timestamp TEXT NOT NULL,
    payload_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS oauth_tokens (
    provider TEXT PRIMARY KEY,
    access_token TEXT NOT NULL,
    refresh_token TEXT,
    expires_at TEXT,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_telemetry_ticks_ts ON telemetry_ticks(timestamp);
CREATE INDEX IF NOT EXISTS idx_episodic_events_processed ON episodic_events(processed_in_sleep, timestamp);
CREATE INDEX IF NOT EXISTS idx_state_snapshots_ts ON state_snapshots(timestamp);
"""


def _parse_iso(ts: Optional[str]) -> Optional[datetime]:
    if not ts:
        return None
    normalized = ts.replace("Z", "+00:00")
    dt = datetime.fromisoformat(normalized)
    if dt.tzinfo is None:
        return dt.replace(tzinfo=timezone.utc)
    return dt.astimezone(timezone.utc)


class EpisodicDB:
    """Single-file async SQLite store for telemetry, state snapshots, events, and tokens."""

    def __init__(self, db_path: Path | str) -> None:
        self.db_path = Path(db_path)
        self._conn: Optional[aiosqlite.Connection] = None

    async def initialize(self) -> None:
        """Open SQLite connection (creating parent folders) and ensure schema exists."""
        self.db_path.parent.mkdir(parents=True, exist_ok=True)
        self._conn = await aiosqlite.connect(self.db_path)
        self._conn.row_factory = aiosqlite.Row
        await self._conn.execute("PRAGMA journal_mode=WAL;")
        await self._conn.execute("PRAGMA foreign_keys=ON;")
        await self._conn.executescript(SCHEMA_SQL)
        await self._conn.commit()

    async def close(self) -> None:
        """Close the SQLite connection cleanly."""
        if self._conn is not None:
            await self._conn.close()
            self._conn = None

    async def __aenter__(self) -> EpisodicDB:
        await self.initialize()
        return self

    async def __aexit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        await self.close()

    @property
    def conn(self) -> aiosqlite.Connection:
        if self._conn is None:
            raise RuntimeError("EpisodicDB is not initialized. Call `await db.initialize()` first.")
        return self._conn

    # ------------------------------------------------------------------
    # Telemetry Ticks
    # ------------------------------------------------------------------

    async def insert_telemetry_tick(self, tick: TelemetryTick) -> int:
        ts = format_utc_iso(tick.timestamp)
        payload = tick.model_dump_json()
        cursor = await self.conn.execute(
            "INSERT INTO telemetry_ticks (timestamp, payload_json) VALUES (?, ?)",
            (ts, payload),
        )
        await self.conn.commit()
        return int(cursor.lastrowid)

    async def get_recent_telemetry_ticks(self, limit: int = 100) -> list[TelemetryTick]:
        cursor = await self.conn.execute(
            "SELECT payload_json FROM telemetry_ticks ORDER BY id DESC LIMIT ?",
            (limit,),
        )
        rows = await cursor.fetchall()
        ticks = [TelemetryTick.model_validate_json(row["payload_json"]) for row in reversed(rows)]
        return ticks

    async def get_telemetry_ticks_since(self, since: datetime) -> list[TelemetryTick]:
        since_iso = format_utc_iso(since)
        cursor = await self.conn.execute(
            "SELECT payload_json FROM telemetry_ticks WHERE timestamp >= ? ORDER BY id ASC",
            (since_iso,),
        )
        rows = await cursor.fetchall()
        return [TelemetryTick.model_validate_json(row["payload_json"]) for row in rows]

    async def get_historical_telemetry_ticks(
        self, before: datetime, limit: int = 500
    ) -> list[TelemetryTick]:
        before_iso = format_utc_iso(before)
        cursor = await self.conn.execute(
            "SELECT payload_json FROM telemetry_ticks WHERE timestamp < ? ORDER BY id DESC LIMIT ?",
            (before_iso, limit),
        )
        rows = await cursor.fetchall()
        return [TelemetryTick.model_validate_json(row["payload_json"]) for row in reversed(rows)]

    async def get_rolling_hrv_mean(
        self, days: int = 7, reference_time: Optional[datetime] = None
    ) -> Optional[float]:
        """Compute rolling mean HRV (ms) across the last `days` days."""
        ref = reference_time or utc_now()
        since = ref - timedelta(days=days)
        ticks = await self.get_telemetry_ticks_since(since)
        values = [t.hrv_ms for t in ticks if t.hrv_ms is not None]
        if not values:
            return None
        return sum(values) / len(values)

    async def get_last_known_workout_id(self) -> Optional[str]:
        """Return the most recent non-null `last_workout_id` seen in telemetry."""
        cursor = await self.conn.execute(
            "SELECT payload_json FROM telemetry_ticks ORDER BY id DESC LIMIT 200"
        )
        rows = await cursor.fetchall()
        for row in rows:
            tick = TelemetryTick.model_validate_json(row["payload_json"])
            if tick.last_workout_id:
                return tick.last_workout_id
        return None

    # ------------------------------------------------------------------
    # Episodic Events
    # ------------------------------------------------------------------

    async def insert_episodic_event(
        self,
        event_type: EpisodicEventType,
        payload: dict[str, Any] | str,
        timestamp: Optional[datetime] = None,
        processed_in_sleep: bool = False,
    ) -> EpisodicEvent:
        ts_dt = timestamp or utc_now()
        ts = format_utc_iso(ts_dt)
        payload_json = payload if isinstance(payload, str) else json.dumps(payload, sort_keys=True)
        cursor = await self.conn.execute(
            """
            INSERT INTO episodic_events (timestamp, event_type, payload_json, processed_in_sleep)
            VALUES (?, ?, ?, ?)
            """,
            (ts, event_type, payload_json, int(processed_in_sleep)),
        )
        await self.conn.commit()
        return EpisodicEvent(
            id=int(cursor.lastrowid),
            timestamp=ts_dt,
            event_type=event_type,
            payload_json=payload_json,
            processed_in_sleep=processed_in_sleep,
        )

    async def get_unprocessed_events(self) -> list[EpisodicEvent]:
        cursor = await self.conn.execute(
            """
            SELECT id, timestamp, event_type, payload_json, processed_in_sleep
            FROM episodic_events
            WHERE processed_in_sleep = 0
            ORDER BY id ASC
            """
        )
        rows = await cursor.fetchall()
        return [
            EpisodicEvent(
                id=row["id"],
                timestamp=_parse_iso(row["timestamp"]) or utc_now(),
                event_type=row["event_type"],
                payload_json=row["payload_json"],
                processed_in_sleep=bool(row["processed_in_sleep"]),
            )
            for row in rows
        ]

    async def get_recent_events(
        self,
        event_type: Optional[EpisodicEventType] = None,
        since: Optional[datetime] = None,
        limit: int = 50,
    ) -> list[EpisodicEvent]:
        clauses: list[str] = []
        params: list[Any] = []
        if event_type is not None:
            clauses.append("event_type = ?")
            params.append(event_type)
        if since is not None:
            clauses.append("timestamp >= ?")
            params.append(format_utc_iso(since))

        where_sql = f"WHERE {' AND '.join(clauses)}" if clauses else ""
        params.append(limit)
        cursor = await self.conn.execute(
            f"""
            SELECT id, timestamp, event_type, payload_json, processed_in_sleep
            FROM episodic_events
            {where_sql}
            ORDER BY id DESC
            LIMIT ?
            """,
            tuple(params),
        )
        rows = await cursor.fetchall()
        return [
            EpisodicEvent(
                id=row["id"],
                timestamp=_parse_iso(row["timestamp"]) or utc_now(),
                event_type=row["event_type"],
                payload_json=row["payload_json"],
                processed_in_sleep=bool(row["processed_in_sleep"]),
            )
            for row in reversed(rows)
        ]

    async def mark_events_processed(self, event_ids: list[int]) -> int:
        if not event_ids:
            return 0
        placeholders = ",".join("?" for _ in event_ids)
        cursor = await self.conn.execute(
            f"UPDATE episodic_events SET processed_in_sleep = 1 WHERE id IN ({placeholders})",
            tuple(event_ids),
        )
        await self.conn.commit()
        return cursor.rowcount

    # ------------------------------------------------------------------
    # State Snapshots
    # ------------------------------------------------------------------

    async def insert_state_snapshot(self, state: StateVector) -> int:
        ts = format_utc_iso(state.timestamp)
        payload = state.model_dump_json()
        cursor = await self.conn.execute(
            "INSERT INTO state_snapshots (timestamp, payload_json) VALUES (?, ?)",
            (ts, payload),
        )
        await self.conn.commit()
        return int(cursor.lastrowid)

    async def get_latest_state(self) -> Optional[StateVector]:
        cursor = await self.conn.execute(
            "SELECT payload_json FROM state_snapshots ORDER BY id DESC LIMIT 1"
        )
        row = await cursor.fetchone()
        if row is None:
            return None
        return StateVector.model_validate_json(row["payload_json"])

    # ------------------------------------------------------------------
    # OAuth Tokens
    # ------------------------------------------------------------------

    async def upsert_oauth_token(
        self,
        provider: str,
        access_token: str,
        refresh_token: Optional[str] = None,
        expires_at: Optional[datetime] = None,
    ) -> OAuthTokenRecord:
        now = utc_now()
        expires_str = format_utc_iso(expires_at) if expires_at is not None else None
        updated_str = format_utc_iso(now)
        await self.conn.execute(
            """
            INSERT INTO oauth_tokens (provider, access_token, refresh_token, expires_at, updated_at)
            VALUES (?, ?, ?, ?, ?)
            ON CONFLICT(provider) DO UPDATE SET
                access_token = excluded.access_token,
                refresh_token = COALESCE(excluded.refresh_token, oauth_tokens.refresh_token),
                expires_at = excluded.expires_at,
                updated_at = excluded.updated_at
            """,
            (provider, access_token, refresh_token, expires_str, updated_str),
        )
        await self.conn.commit()
        return OAuthTokenRecord(
            provider=provider,
            access_token=access_token,
            refresh_token=refresh_token,
            expires_at=expires_at,
            updated_at=now,
        )

    async def get_oauth_token(self, provider: str) -> Optional[OAuthTokenRecord]:
        cursor = await self.conn.execute(
            """
            SELECT provider, access_token, refresh_token, expires_at, updated_at
            FROM oauth_tokens
            WHERE provider = ?
            """,
            (provider,),
        )
        row = await cursor.fetchone()
        if row is None:
            return None
        return OAuthTokenRecord(
            provider=row["provider"],
            access_token=row["access_token"],
            refresh_token=row["refresh_token"],
            expires_at=_parse_iso(row["expires_at"]),
            updated_at=_parse_iso(row["updated_at"]) or utc_now(),
        )
