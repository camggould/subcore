"""Application configuration loaded from environment variables and optional .env file."""

from __future__ import annotations

from pathlib import Path
from pydantic import Field
from pydantic_settings import BaseSettings, SettingsConfigDict


class Settings(BaseSettings):
    """Runtime settings for the Subcortical Agent.

    All secrets and hardware targets are supplied via environment variables or a
    local, untracked `.env` file.
    """

    model_config = SettingsConfigDict(
        env_file=".env",
        env_file_encoding="utf-8",
        extra="ignore",
        case_sensitive=False,
    )

    # --- Runtime & Mock Flags ---
    mock_hardware: bool = Field(default=True, description="Simulate COROS, WiZ, and macOS sensors")
    mock_mlx: bool = Field(default=True, description="Use deterministic mock MLX models instead of loading weights")
    db_path: Path = Field(default=Path("./data/subcortical.db"))
    dreams_path: Path = Field(default=Path("./data/dreams.md"))
    gru_weights_path: Path = Field(default=Path("./data/subcortical_gru.pt"))
    lora_train_dir: Path = Field(default=Path("./data/lora_train"))
    api_host: str = Field(default="0.0.0.0")
    api_port: int = Field(default=8080, ge=1, le=65535)
    tick_interval_sec: float = Field(default=60.0, gt=0.0)
    log_level: str = Field(default="INFO")

    # --- COROS MCP (OAuth 2.0) ---
    coros_mcp_url: str = Field(default="https://mcp.coros.com/mcp")
    coros_client_id: str = Field(default="")
    coros_client_secret: str = Field(default="")
    coros_redirect_uri: str = Field(default="http://localhost:8765/callback")
    coros_poll_interval_min: int = Field(default=15, ge=1)

    # --- WiZ Local Lights (UDP 38899) ---
    wiz_bulb_ips: str = Field(default="")

    # --- Telegram Proactive Bot ---
    telegram_bot_token: str = Field(default="")
    telegram_chat_id: str = Field(default="")

    # --- Apple MLX Models (M5 MacBook Pro) ---
    companion_model_id: str = Field(default="mlx-community/Qwen2.5-3B-Instruct-4bit")
    teacher_model_id: str = Field(default="mlx-community/Qwen2.5-14B-Instruct-4bit")
    vlm_model_id: str = Field(default="mlx-community/Qwen2.5-VL-7B-Instruct-4bit")
    lora_adapter_dir: Path = Field(default=Path("./data/adapters"))
    sleep_cycle_hour: int = Field(default=3, ge=0, le=23)

    # --- Predictive Core Tuning ---
    ema_alpha: float = Field(default=0.15, gt=0.0, le=1.0)
    surprise_alert_threshold: float = Field(default=0.70, ge=0.0, le=1.0)
    surprise_alert_streak: int = Field(default=3, ge=1)

    @property
    def wiz_bulb_ip_list(self) -> list[str]:
        """Return parsed list of non-empty WiZ bulb IP addresses."""
        return [ip.strip() for ip in self.wiz_bulb_ips.split(",") if ip.strip()]

    @property
    def telegram_configured(self) -> bool:
        """Return True when both Telegram bot token and chat ID are configured."""
        return bool(self.telegram_bot_token.strip() and self.telegram_chat_id.strip())


def get_settings() -> Settings:
    """Instantiate fresh Settings from the current environment / `.env`."""
    return Settings()
