#!/usr/bin/env python3
"""One-time CLI OAuth 2.0 helper to seed COROS MCP access & refresh tokens into SQLite."""

from __future__ import annotations

import argparse
import asyncio
import base64
import hashlib
import secrets
import sys
import webbrowser
from datetime import timedelta
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from threading import Event, Thread
from typing import Optional
from urllib.parse import parse_qs, urlencode, urlparse

import httpx

# Allow running directly via `python scripts/coros_auth.py`
REPO_ROOT = Path(__file__).resolve().parent.parent
if str(REPO_ROOT) not in sys.path:
    sys.path.insert(0, str(REPO_ROOT))

from config import get_settings  # noqa: E402
from db import EpisodicDB  # noqa: E402
from schemas import utc_now  # noqa: E402


def _generate_pkce_pair() -> tuple[str, str]:
    verifier = secrets.token_urlsafe(64)
    digest = hashlib.sha256(verifier.encode("ascii")).digest()
    challenge = base64.urlsafe_b64encode(digest).rstrip(b"=").decode("ascii")
    return verifier, challenge


async def discover_oauth_endpoints(
    client: httpx.AsyncClient, mcp_url: str
) -> tuple[str, str]:
    """Discover OAuth 2.0 authorization & token endpoints from COROS MCP well-known metadata."""
    parsed = urlparse(mcp_url)
    origin = f"{parsed.scheme}://{parsed.netloc}"

    for url in (
        f"{origin}/.well-known/oauth-authorization-server",
        f"{origin}/.well-known/oauth-protected-resource",
    ):
        try:
            resp = await client.get(url)
            if resp.status_code != 200:
                continue
            meta = resp.json()
            if "authorization_endpoint" in meta and "token_endpoint" in meta:
                return str(meta["authorization_endpoint"]), str(meta["token_endpoint"])
            servers = meta.get("authorization_servers") or []
            if servers:
                as_url = f"{str(servers[0]).rstrip('/')}/.well-known/oauth-authorization-server"
                as_resp = await client.get(as_url)
                if as_resp.status_code == 200:
                    as_meta = as_resp.json()
                    if "authorization_endpoint" in as_meta and "token_endpoint" in as_meta:
                        return str(as_meta["authorization_endpoint"]), str(as_meta["token_endpoint"])
        except Exception:
            continue

    return f"{origin}/oauth/authorize", f"{origin}/oauth/token"


def _wait_for_oauth_callback(
    redirect_uri: str, expected_state: str, timeout_sec: int = 180
) -> str:
    """Start a temporary localhost HTTP server and wait for the OAuth authorization code."""
    parsed = urlparse(redirect_uri)
    host = parsed.hostname or "127.0.0.1"
    port = parsed.port or 8765
    expected_path = parsed.path or "/callback"

    result: dict[str, Optional[str]] = {"code": None, "error": None}
    done_event = Event()

    class CallbackHandler(BaseHTTPRequestHandler):
        def log_message(self, format: str, *args: object) -> None:
            return  # Keep terminal output clean and avoid logging query parameters

        def do_GET(self) -> None:  # noqa: N802
            req_parsed = urlparse(self.path)
            if req_parsed.path != expected_path:
                self.send_response(404)
                self.end_headers()
                return

            params = parse_qs(req_parsed.query)
            state = (params.get("state") or [None])[0]
            error = (params.get("error") or [None])[0]
            code = (params.get("code") or [None])[0]

            if error:
                result["error"] = error
            elif state != expected_state:
                result["error"] = "state_mismatch"
            elif not code:
                result["error"] = "missing_code"
            else:
                result["code"] = code

            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.end_headers()
            if result["code"]:
                self.wfile.write(
                    b"<html><body><h2>COROS Authorization Complete</h2>"
                    b"<p>You may close this tab and return to your terminal.</p></body></html>"
                )
            else:
                self.wfile.write(
                    b"<html><body><h2>COROS Authorization Failed</h2>"
                    b"<p>Check your terminal for details.</p></body></html>"
                )
            done_event.set()

    server = HTTPServer((host, port), CallbackHandler)
    server.timeout = 1.0

    def _serve() -> None:
        while not done_event.is_set():
            server.handle_request()

    thread = Thread(target=_serve, daemon=True)
    thread.start()

    if not done_event.wait(timeout=timeout_sec):
        server.server_close()
        raise TimeoutError(f"Timed out after {timeout_sec}s waiting for OAuth callback on {redirect_uri}")

    server.server_close()
    if result["error"]:
        raise RuntimeError(f"COROS OAuth callback returned error: {result['error']}")
    assert result["code"] is not None
    return result["code"]


async def run_oauth_flow(args: argparse.Namespace) -> None:
    settings = get_settings()
    client_id = args.client_id or settings.coros_client_id
    client_secret = args.client_secret or settings.coros_client_secret
    redirect_uri = args.redirect_uri or settings.coros_redirect_uri
    mcp_url = args.mcp_url or settings.coros_mcp_url

    if not client_id:
        raise SystemExit(
            "COROS_CLIENT_ID is required. Set it in your local .env file or pass --client-id."
        )

    async with httpx.AsyncClient(timeout=20.0) as client:
        discovered_auth, discovered_token = await discover_oauth_endpoints(client, mcp_url)
        auth_url = args.auth_url or discovered_auth
        token_url = args.token_url or discovered_token

        verifier, challenge = _generate_pkce_pair()
        state = secrets.token_urlsafe(24)

        query = urlencode(
            {
                "response_type": "code",
                "client_id": client_id,
                "redirect_uri": redirect_uri,
                "scope": args.scope,
                "state": state,
                "code_challenge": challenge,
                "code_challenge_method": "S256",
            }
        )
        full_auth_url = f"{auth_url}?{query}"

        print("\nOpen this URL to authorize COROS MCP access:\n")
        print(f"  {full_auth_url}\n")
        if not args.no_browser:
            webbrowser.open(full_auth_url)

        print(f"Listening for OAuth callback on {redirect_uri} ...")
        code = await asyncio.to_thread(_wait_for_oauth_callback, redirect_uri, state, args.timeout)

        token_payload: dict[str, str] = {
            "grant_type": "authorization_code",
            "code": code,
            "redirect_uri": redirect_uri,
            "client_id": client_id,
            "code_verifier": verifier,
        }
        if client_secret:
            token_payload["client_secret"] = client_secret

        resp = await client.post(token_url, data=token_payload)
        resp.raise_for_status()
        tokens = resp.json()

        access_token = tokens["access_token"]
        refresh_token = tokens.get("refresh_token")
        expires_in = int(tokens.get("expires_in", 30 * 86400))
        expires_at = utc_now() + timedelta(seconds=expires_in)

    async with EpisodicDB(settings.db_path) as db:
        await db.upsert_oauth_token(
            provider="coros",
            access_token=access_token,
            refresh_token=refresh_token,
            expires_at=expires_at,
        )

    print(f"COROS OAuth tokens stored securely in {settings.db_path} (expires_at={expires_at.isoformat()}).")


def main() -> None:
    parser = argparse.ArgumentParser(description="Seed COROS MCP OAuth 2.0 tokens into SQLite.")
    parser.add_argument("--mcp-url", default=None, help="Override COROS_MCP_URL")
    parser.add_argument("--client-id", default=None, help="Override COROS_CLIENT_ID")
    parser.add_argument("--client-secret", default=None, help="Override COROS_CLIENT_SECRET")
    parser.add_argument("--redirect-uri", default=None, help="Override COROS_REDIRECT_URI")
    parser.add_argument("--auth-url", default=None, help="Explicit OAuth authorization endpoint")
    parser.add_argument("--token-url", default=None, help="Explicit OAuth token endpoint")
    parser.add_argument("--scope", default="read:biometrics read:workouts", help="OAuth scopes")
    parser.add_argument("--timeout", type=int, default=180, help="Callback timeout in seconds")
    parser.add_argument("--no-browser", action="store_true", help="Do not auto-open system browser")
    args = parser.parse_args()
    asyncio.run(run_oauth_flow(args))


if __name__ == "__main__":
    main()
