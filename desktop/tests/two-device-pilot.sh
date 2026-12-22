#!/bin/sh
# Rehearse the two-device pilot on one computer. Needs DATABASE_URL, psql, git and git-lfs.
# Uses its own database schema and temporary folders, and removes them afterwards.
set -eu
: "${DATABASE_URL:?Set DATABASE_URL to a local PostgreSQL database}"
command -v psql >/dev/null && git lfs version >/dev/null || { echo "Install psql and git-lfs first." >&2; exit 1; }
case "$DATABASE_URL" in *\?*) echo "Use a DATABASE_URL without options." >&2; exit 1;; esac
root=$(cd "$(dirname "$0")/../.." && pwd)
cargo build --locked --manifest-path "$root/Cargo.toml" -p studio
AGE_PILOT_STUDIO=${CARGO_TARGET_DIR:-$root/target}/debug/studio
schema=pilot_$$
psql -q "$DATABASE_URL" -c "CREATE SCHEMA $schema"
trap 'psql -q "$DATABASE_URL" -c "SET client_min_messages=warning" -c "DROP SCHEMA $schema CASCADE"' EXIT
export AGE_PILOT_STUDIO
DATABASE_URL="$DATABASE_URL?options=-csearch_path%3D$schema" \
    ${AGE_PILOT_TARGET:+env CARGO_TARGET_DIR="$AGE_PILOT_TARGET"} \
    cargo test --locked --manifest-path "$root/desktop/Cargo.toml" -p makria-age --lib -- \
    --ignored --exact pilot::two_device_pilot --nocapture
