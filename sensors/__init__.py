"""Sensory layer modules (COROS MCP, WiZ local UDP lights, privacy-safe macOS activity)."""

from sensors.coros_mcp_poller import CorosMCPPoller
from sensors.mac_telemetry import MacTelemetrySensor, classify_app
from sensors.wiz_local import WizLocalController

__all__ = [
    "CorosMCPPoller",
    "MacTelemetrySensor",
    "WizLocalController",
    "classify_app",
]
