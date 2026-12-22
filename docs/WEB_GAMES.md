# Browser games

AGE runs browser games in its own window. Open the game folder and press **Play**. The game restarts when its files change, so you can watch an agent work. **Open in browser** shows the same running copy in your default browser.

## Format

A game is a folder of static files with no build step.

- `age.game.json` names it: `{"name": "First Light", "kind": "web", "entry": "index.html"}`. A root `index.html` also works when there is no `package.json`, `project.godot` or `.uproject`.
- Use relative paths. AGE serves the folder from an address such as `http://127.0.0.1:PORT/TOKEN/index.html`.
- Keep libraries such as three.js inside the folder, with their licences.
- Target WebGL 2. AGE uses WebKit on Linux and macOS.
- WebKit limits games to about 30 fps while Linux is in power-saver mode, and until the player first clicks or types in the game. If a game lowers its quality when it runs slowly, it should undo a step that does not raise the frame rate.
- For Build view, expose `window.AGE_GAME = { scene, camera, renderer, player, pause(), resume(), restart(), state() }` and give scene objects readable names. Load three.js through an import map named `three`, or add `THREE` to `AGE_GAME`. `player`, `restart()` and `state()` are optional.

Games that need a build (a `package.json` with Vite, for example) do not run yet unless `age.game.json` points at built files.

## Build view

Press **Build** while a game runs. The game pauses and you can fly around its world. Click an object to select it, choose a part from the names below the view, describe the change and send it. The active agent session receives your words, the object's scene path, position and size, and edits the game's files. AGE then restarts the game in the same view.

| Input | Action |
|---|---|
| Drag, scroll | Look around, move in and out |
| WASD or arrows, E, Q, Shift | Fly, up, down, faster |
| T, F, Esc | From above, move closer to the selection, clear it |

Build view draws the scene directly, so a game's own effects such as bloom are missing there. Moving objects by hand is not supported.

The view comes from [gameBridge.js](../desktop/src/age/gameBridge.js), which AGE adds only to its own copy of the page. **Open in browser** loads the game as written. Test it with `AGE_CHROMIUM=$(command -v chromium) node tests/browser/age-build.mjs <First Light folder> <output dir>` from `desktop`.

## Safety

The server ([web_game.rs](../desktop/src-tauri/src/web_game.rs)) listens on loopback only and uses a random address per folder. It never serves hidden files such as `.env` or `.git`, or links leading outside the folder. The game has its own origin and cannot call AGE. Its content policy blocks other local services, including Studio, but allows HTTPS, so a game can still contact the internet. Play games you trust.

Browser storage is tied to the address, which changes when AGE restarts, so saved progress does not carry over yet.

## Plan

One small package at a time. Check the agent's remaining usage between packages.

| Step | Package | Status |
|---|---|---|
| 1 | Play view in AGE, and one starter game | Done, 2026-12-22 |
| 2 | Build view: fly around, select an object, send it to the agent | Done, 2026-12-22 |
| 3 | New game: create a folder from the starter | Next |
| 4 | Share by link | Planned, needs an owner decision on hosting |
