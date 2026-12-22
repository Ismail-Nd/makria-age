# Play a Godot project on Linux

## Install the editor

For Linux x86_64, download the standard editor and checksums from the
[official Godot releases](https://github.com/godotengine/godot/releases).
The following Bash example uses 4.8 stable. It needs curl, unzip and
sha512sum. It leaves an existing `godot4` link or executable alone.

```bash
(
  set -eu
  version=4.8-stable
  file="Godot_v${version}_linux.x86_64"
  base="https://github.com/godotengine/godot/releases/download/$version"
  mkdir -p "$HOME/.local/opt/godot/$version" "$HOME/.local/bin"
  cd "$HOME/.local/opt/godot/$version"
  curl -fsSLO "$base/SHA512-SUMS.txt"
  curl -fsSLO "$base/$file.zip"
  grep -F " $file.zip" SHA512-SUMS.txt | sha512sum -c -
  unzip -n "$file.zip"
  rm "$file.zip"
  ln -sT "$PWD/$file" "$HOME/.local/bin/godot4"
  "$HOME/.local/bin/godot4" --version
)
```

No export templates are needed for Play.

## Run a game

Open the game folder in AGE. Select the desired `project.godot` if there
are several projects, then press **Play**. AGE launches the game's main
scene in a separate window with the manifest directory as both the working
directory and the argument to `--path`.

AGE uses `AGE_GODOT` if set. Otherwise it looks up `godot4`, then `godot`,
using the login shell PATH when available, the inherited PATH, and common
locations including `$HOME/.local/bin`. The executable must have an absolute
path and resolve outside the opened folder, even through symlinks.

## Troubleshooting

- **Play is disabled** — open a folder containing a saved `project.godot`.
- **Engine unavailable** — check `~/.local/bin/godot4 --version` and the
  launcher’s HOME. An invalid `AGE_GODOT` blocks fallback. Unset it or set it
  to an absolute executable path in the environment that starts AGE, then
  restart AGE.
- **The game closes immediately** — in the manifest directory, run
  `~/.local/bin/godot4 --headless --editor --import --path .` followed by
  `~/.local/bin/godot4 --path .` to see errors. Check the main scene in Godot.
