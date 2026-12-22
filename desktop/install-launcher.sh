#!/bin/sh
# User-local Linux launcher for the current checkout.
set -eu
root=$(CDPATH='' cd "$(dirname "$0")/.." && pwd)
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
mkdir -p "$apps"
entry="$apps/com.makrialabs.studio.pilot.desktop"
if [ -e "$entry" ] && ! grep -qx 'X-Makria-Launcher=true' "$entry"; then
    echo "A different desktop entry already uses $entry" >&2
    exit 1
fi
cat > "$entry" <<DESKTOP
[Desktop Entry]
Type=Application
Name=AGE — Makria Labs
Comment=Develop a shared game with your team and personal agents
Exec="$root/desktop/start.sh"
Icon=$root/desktop/public/age.svg
Terminal=false
StartupWMClass=makria-age
Categories=Development;IDE;
X-Makria-Launcher=true
DESKTOP
if command -v desktop-file-validate >/dev/null; then desktop-file-validate "$entry"; fi
