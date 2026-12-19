# AGE — Agentic Game Environment by Makria Labs

AGE is a desktop environment for collaborative game development. The editor starts directly. Choose **Game desk** or press **Ctrl+Shift+K** to open your team's projects. Sign in with a local development alias. The editor keeps its sessions mounted while you work with the team.

## Build on Linux

Follow [local setup](../docs/DEVELOPMENT_SETUP.md) to prepare PostgreSQL and the private environment file. Install Git, Node, npm, curl, Rust and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/). Run these commands from the repository root.

```sh
cargo build --workspace
desktop/build.sh
desktop/install-launcher.sh
desktop/start.sh
```

The Linux menu entry launches the current checkout. Reinstall it after moving the project. AGE retains the pilot's application identifier so existing sessions and settings stay available. The script reuses the local API or starts it on loopback. The default port is 8181. Set MAKRIA_DESKTOP_PORT to match an existing server if needed. Development profiles are private to this installation. No browser interface or model API key is required.

## Working with a game

- Open a project folder. The blank session offers up to three shortcuts to root-level Unreal or Godot manifests, Godot scenes and Markdown guides. These open text in the editor. Binary assets are excluded.
- Sign into the Game desk, select the destination project and return to the editor. Use your installed, signed-in coding harness. A new profile prefers Codex when available. Saved provider and project choices take precedence. Once the active session has a plan, members with task creation rights can select **Plan to task**.
- Review the destination and edit the title, brief and assignment before **Save**. Cancel discards the draft. Only the saved task goes to the shared API. An editor folder and a team project are still selected independently.
- The local runner remains responsible for queued jobs. Windows packaging, production identity and live engine control remain pending.

## Source ownership

Change the tracked source in this directory directly. The build does not fetch or patch an upstream checkout. The Tauri entry point loads the editor, which owns GameDesk and sends plan selections to the shared task form. Sessions and CSRF tokens stay in the Rust bridge. See [UPSTREAM.md](UPSTREAM.md) for licensing and source revisions.

Run `npm test` and `cargo test --locked -p age-plan` from this directory. For the live bridge tests with an existing makria-test profile and project on a running API, use `cargo test --locked -p makria-age --lib makria:: -- --include-ignored`.
