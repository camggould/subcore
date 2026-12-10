#!/usr/bin/env bash
set -euo pipefail

# Bind ONE GitHub repository to Subcore's isolated sandbox (`subcore-playground`)
# using a dedicated write-enabled SSH Deploy Key restricted strictly to that single repo.
# Usage:
#   ./scripts/bind-sandbox-repo.sh owner/repo [https://your-app.vercel.app]

REPO="${1:-}"
VERCEL_URL="${2:-}"

if [[ -z "$REPO" || "$REPO" != */* ]]; then
  echo "Usage: $0 <owner/repo> [https://your-vercel-url]" >&2
  exit 1
fi

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
KEY_DIR="$ROOT_DIR/data/sandbox-ssh"
KEY_PATH="$KEY_DIR/id_ed25519"
PUB_PATH="$KEY_DIR/id_ed25519.pub"

mkdir -p "$KEY_DIR"
chmod 700 "$KEY_DIR"

if [[ ! -f "$KEY_PATH" ]]; then
  ssh-keygen -t ed25519 -N "" -C "subcore-sandbox-deploy-key" -f "$KEY_PATH"
  chmod 600 "$KEY_PATH"
fi

echo "Registering write-enabled deploy key strictly scoped to $REPO..."
gh repo deploy-key add "$PUB_PATH" --repo "$REPO" --title "subcore-sandbox-write" --allow-write || true

# Inject the repo-scoped key owned directly by sandbox (uid 1000, mode 600)
docker exec -i subcore-playground sh -lc "rm -f /home/sandbox/.ssh/id_ed25519 && umask 077 && cat > /home/sandbox/.ssh/id_ed25519 && chmod 600 /home/sandbox/.ssh/id_ed25519" < "$KEY_PATH"
docker exec subcore-playground git config --global core.sshCommand \
  "ssh -i /home/sandbox/.ssh/id_ed25519 -o IdentitiesOnly=yes -o StrictHostKeyChecking=accept-new"

# Clone into /workspace/site inside the sandbox if not already cloned
docker exec subcore-playground sh -lc "
  if [ ! -d /workspace/site/.git ]; then
    git clone git@github.com:${REPO}.git /workspace/site
  else
    cd /workspace/site && git remote set-url origin git@github.com:${REPO}.git
  fi
"

# Persist SANDBOX_GITHUB_REPO (+ optional SANDBOX_DEPLOY_URL) into gitignored .env
python3 - "$ROOT_DIR/.env" "$REPO" "$VERCEL_URL" <<'PY'
import sys, pathlib
env_path = pathlib.Path(sys.argv[1])
repo = sys.argv[2]
url = sys.argv[3]
lines = env_path.read_text().splitlines() if env_path.exists() else []
def set_kv(k, v):
    global lines
    lines = [l for l in lines if not l.startswith(k + "=")]
    if v:
        lines.append(f"{k}={v}")
set_kv("SANDBOX_GITHUB_REPO", repo)
if url:
    set_kv("SANDBOX_DEPLOY_URL", url)
env_path.write_text("\n".join(lines) + "\n")
PY

echo "Done! Bound $REPO -> /workspace/site inside subcore-playground."
echo "Restart Subcore hub (or save in Hub Settings) so your companion sees SANDBOX_GITHUB_REPO=$REPO in its context."
