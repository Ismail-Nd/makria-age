#!/bin/sh
# Rebuild the pinned MonoCode checkout without changing the Studio workspace.
set -eu
root=$(CDPATH='' cd "$(dirname "$0")/.." && pwd)
src="$root/.local/monocode"
pin=09d04436babb39ad72198cdf22f735067027fc04
patch="$root/desktop/monocode.patch"
unset DATABASE_URL SESSION_SECRET RUNNER_SHARED_SECRET GITHUB_CLIENT_SECRET
if [ ! -d "$src/.git" ]; then
    mkdir -p "$root/.local"
    git init "$src"
    git -C "$src" remote add origin https://github.com/hardbeat920/monocode.git
    git -C "$src" fetch --depth 1 origin "$pin"
    git -C "$src" checkout --detach FETCH_HEAD
fi
cd "$src"
[ "$(git rev-parse HEAD)" = "$pin" ] || { echo "Unexpected MonoCode revision" >&2; exit 1; }
if git apply --check --reverse "$patch" 2>/dev/null; then
    echo "Makria patch already applied"
else
    git apply --check "$patch"
    git apply "$patch"
fi
cp "$root/desktop/makria.rs" src-tauri/src/
cp "$root/desktop/MakriaStudio.tsx" src/app/shell/
if [ "${1:-}" = --prepare ]; then exit 0; fi
npm ci --ignore-scripts --no-audit --no-fund
npm run build
CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 cargo build --locked -p monocode --features tauri/custom-protocol -j 6
