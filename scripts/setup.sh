#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

echo ""
echo "  Subcore — Quick Setup & Launch"
echo "  ──────────────────────────────"

# 1. Check Rust toolchain
if ! command -v cargo >/dev/null 2>&1; then
  echo "  [!] Rust / Cargo not found."
  echo "      Install it in one command:"
  echo "        curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"
  exit 1
fi
echo "  [ok] Rust toolchain: $(rustc --version)"

# 2. Create .env from template if missing
if [ ! -f .env ]; then
  cp .env.example .env
  echo "  [ok] Created .env from .env.example (defaults to simulated sensors)"
else
  echo "  [ok] Found existing .env"
fi

mkdir -p data

# 3. Probe optional local capabilities
check_opt() {
  local name="$1"
  local bin="$2"
  local hint="$3"
  if command -v "$bin" >/dev/null 2>&1; then
    echo "  [ok] $name detected"
  else
    echo "  [--] $name not found ($hint)"
  fi
}

check_opt "Antigravity CLI (agy)" agy "optional — or use OpenAI / Anthropic / OpenRouter / Ollama in onboarding"
check_opt "Docker / OrbStack" docker "optional — enables persistent Creative Studio sandbox"
check_opt "ffmpeg" ffmpeg "optional — enables opt-in Ambient Vision camera glances"
check_opt "Ollama" ollama "optional — local fallback LLM on http://127.0.0.1:11434/v1"

if [ "${1:-}" = "--check" ]; then
  echo ""
  echo "  Check complete. Run ./scripts/setup.sh to build and launch Subcore."
  exit 0
fi

echo ""
echo "  Building Subcore (first build compiles Rust dependencies once)..."
cargo build --manifest-path src-tauri/Cargo.toml

echo ""
echo "  Launching Subcore Mac Hub..."
echo "  Companion UI also available at: http://127.0.0.1:${API_PORT:-8080}"
echo "  First-run guided onboarding will open automatically."
echo ""
exec ./target/debug/subcore
