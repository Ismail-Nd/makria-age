#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
bin=desktop/target/debug/makria-age
[ -x "$bin" ] || { echo "Run desktop/build.sh first." >&2; exit 1; }
mkdir -p .local
if [ -n "${AGE_STUDIO_SSH:-}" ]; then
    export MAKRIA_DESKTOP_PORT=${MAKRIA_DESKTOP_PORT:-18181}
fi
port=${MAKRIA_DESKTOP_PORT:-8181}
case "$port" in ''|*[!0-9]*) echo "Expected a numeric port" >&2; exit 1;; esac
ready() {
    curl -fsS --noproxy '*' --max-time 2 "http://127.0.0.1:$port/api/v1/ready" 2>/dev/null | grep -q '"service":"makria-studio"'
}
if [ -n "${AGE_STUDIO_SSH:-}" ]; then
    # Use an existing, trusted SSH account. Keep both ends bound to loopback.
    remote_port=${AGE_STUDIO_REMOTE_PORT:-8181}
    case "$remote_port" in ''|*[!0-9]*) echo "Invalid remote Studio port" >&2; exit 1;; esac
    case "$AGE_STUDIO_SSH" in -*|*[!a-zA-Z0-9_@.-]*) echo "Use a trusted SSH config alias or user@host" >&2; exit 1;; esac
    if ready; then
        echo "Studio port already in use. Choose a free MAKRIA_DESKTOP_PORT." >&2
        exit 1
    fi
    ssh -N -T -S none -o BatchMode=yes -o StrictHostKeyChecking=yes \
        -o ExitOnForwardFailure=yes -o ConnectTimeout=8 -o ServerAliveInterval=15 \
        -o ServerAliveCountMax=3 -o ForwardAgent=no -o ForwardX11=no \
        -L "127.0.0.1:$port:127.0.0.1:$remote_port" "$AGE_STUDIO_SSH" &
    tunnel=$!
    trap 'kill "$tunnel" 2>/dev/null || true; wait "$tunnel" 2>/dev/null || true' EXIT
    i=0
    until ready; do
        i=$((i+1))
        if [ "$i" -ge 15 ] || ! kill -0 "$tunnel" 2>/dev/null; then
            echo "Team Studio unavailable. Check the SSH alias, host key, forwarding and server." >&2
            exit 1
        fi
        sleep 1
    done
elif ! ready; then
    [ -f .env ] && [ -x target/debug/studio ] || { echo "Configure Studio and build it first." >&2; exit 1; }
    infra/postgres.sh >/dev/null
    (
        set -a
        . ./.env
        BIND_ADDR="127.0.0.1:$port"
        STUDIO_URL="http://$BIND_ADDR"
        exec target/debug/studio
    ) >.local/studio.log 2>&1 &
    server=$!
    trap 'kill -INT "$server" 2>/dev/null || true' EXIT
    i=0
    until ready; do
        i=$((i+1))
        if [ "$i" -ge 20 ] || ! kill -0 "$server" 2>/dev/null; then
            echo "Studio startup failed. See .local/studio.log" >&2
            exit 1
        fi
        sleep 1
    done
fi
unset DATABASE_URL SESSION_SECRET RUNNER_SHARED_SECRET GITHUB_CLIENT_SECRET
"$bin"
