#!/bin/sh
set -eu
cd "$(dirname "$0")"
unset DATABASE_URL SESSION_SECRET RUNNER_SHARED_SECRET GITHUB_CLIENT_SECRET
npm ci --ignore-scripts --no-audit --no-fund
npm run build
CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 cargo build --locked -p makria-age --features tauri/custom-protocol -j 6
