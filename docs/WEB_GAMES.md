# Browser games

AGE runs browser games in its own window. Open the game folder and press **Play**. The game restarts when its files change, so you can watch an agent work. **Open in browser** shows the same running copy in your default browser.

## Format

A game is a folder of static files with no build step.

- `age.game.json` names it: `{"name": "First Light", "kind": "web", "entry": "index.html"}`. A root `index.html` also works when there is no `package.json`, `project.godot` or `.uproject`.
- Use relative paths. AGE serves the folder from an address such as `http://127.0.0.1:PORT/TOKEN/index.html`.
- Keep libraries such as three.js inside the folder, with their licences.
- Target WebGL 2. AGE uses WebKit on Linux and macOS.
- WebKit limits games to about 30 fps while Linux is in power-saver mode, and until the player first clicks or types in the game. If a game lowers its quality when it runs slowly, it should undo a step that does not raise the frame rate.
- Optional: expose `window.AGE_GAME = { scene, camera, renderer, player, pause(), resume(), restart(), state() }` and give scene objects readable names. The planned Build view will use them.

Games that need a build (a `package.json` with Vite, for example) do not run yet unless `age.game.json` points at built files.

## Safety

The server ([web_game.rs](../desktop/src-tauri/src/web_game.rs)) listens on loopback only and uses a random address per folder. It never serves hidden files such as `.env` or `.git`, or links leading outside the folder. The game has its own origin and cannot call AGE. Its content policy blocks other local services, including Studio, but allows HTTPS, so a game can still contact the internet. Play games you trust.

Browser storage is tied to the address, which changes when AGE restarts, so saved progress does not carry over yet.

## Plan

One small package at a time. Check the agent's remaining usage between packages.

| Step | Package | Status |
|---|---|---|
| 1 | Play view in AGE, and one starter game | Done, 2026-12-22 |
| 2 | Build view: fly around, select an object, send it to the agent | Next |
| 3 | New game: create a folder from the starter | Planned |
| 4 | Share by link | Planned, needs an owner decision on hosting |
