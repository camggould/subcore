#!/usr/bin/env bash
set -euo pipefail

# Generates and loads ~/Library/LaunchAgents/com.subcortical.agent.plist
# wrapping main.py with `/usr/bin/caffeinate -i` so idle sleep does not pause
# background telemetry & nightly consolidation while plugged in on macOS.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
LABEL="com.subcortical.agent"
PLIST_DIR="${HOME}/Library/LaunchAgents"
PLIST_PATH="${PLIST_DIR}/${LABEL}.plist"
LOG_DIR="${REPO_DIR}/logs"
VENV_PYTHON="${VENV_PYTHON:-${REPO_DIR}/.venv/bin/python}"
DRY_RUN=false

if [[ "${1:-}" == "--dry-run" ]]; then
  DRY_RUN=true
fi

if [[ ! -x "${VENV_PYTHON}" && "${DRY_RUN}" == "false" ]]; then
  echo "Warning: Virtualenv Python not found at ${VENV_PYTHON}. Create it with: python3 -m venv .venv" >&2
fi

mkdir -p "${LOG_DIR}"

PLIST_CONTENT=$(cat <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>${LABEL}</string>

    <key>ProgramArguments</key>
    <array>
        <string>/usr/bin/caffeinate</string>
        <string>-i</string>
        <string>${VENV_PYTHON}</string>
        <string>${REPO_DIR}/main.py</string>
    </array>

    <key>WorkingDirectory</key>
    <string>${REPO_DIR}</string>

    <key>RunAtLoad</key>
    <true/>

    <key>KeepAlive</key>
    <true/>

    <key>StandardOutPath</key>
    <string>${LOG_DIR}/subcortical.stdout.log</string>

    <key>StandardErrorPath</key>
    <string>${LOG_DIR}/subcortical.stderr.log</string>

    <key>EnvironmentVariables</key>
    <dict>
        <key>PYTHONUNBUFFERED</key>
        <string>1</string>
    </dict>
</dict>
</plist>
EOF
)

if [[ "${DRY_RUN}" == "true" ]]; then
  echo "${PLIST_CONTENT}"
  exit 0
fi

mkdir -p "${PLIST_DIR}"
printf "%s\n" "${PLIST_CONTENT}" > "${PLIST_PATH}"
echo "Wrote launchd plist to ${PLIST_PATH}"

if [[ "$(uname -s)" == "Darwin" ]]; then
  UID_NUM="$(id -u)"
  launchctl bootout "gui/${UID_NUM}" "${PLIST_PATH}" 2>/dev/null || true
  launchctl bootstrap "gui/${UID_NUM}" "${PLIST_PATH}"
  launchctl enable "gui/${UID_NUM}/${LABEL}" || true
  echo "Loaded ${LABEL} via launchctl."
else
  echo "Non-macOS host detected; plist written to ${PLIST_PATH} without invoking launchctl."
fi
