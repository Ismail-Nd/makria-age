#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
bin=desktop/target/debug/makria-age
[ -x "$bin" ] || { echo "Run desktop/build.sh first." >&2; exit 1; }
mkdir -p .local
port=${MAKRIA_DESKTOP_PORT:-8181}
case "$port" in ''|*[!0-9]*) echo "Expected a numeric port" >&2; exit 1;; esac
ready() {
    curl -fsS --noproxy '*' --max-time 2 "http://127.0.0.1:$port/api/v1/ready" 2>/dev/null | grep -q '"service":"makria-studio"'
}
if ! ready; then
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
