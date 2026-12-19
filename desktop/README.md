# AGE — Agentic Game Environment by Makria Labs

AGE is a desktop environment for collaborative game development. A new local session opens the Game workspace. The agent session fills the workspace until you open Assets, select a scene or review changes. Use the code icon to access developer tools. Choose **Game desk** or press **Ctrl+Shift+K** to open your team's projects. Sign in with a local development alias. AGE keeps its sessions mounted while you work with the team.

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

- Choose **Open game folder**. The session rail shows local scene files and connected team members. Choose **Assets** to open the preview panel. The asset strip shows project images, with screenshots and captures first. Select a thumbnail to preview it. Scene selection displays file information only. Use Refresh after changing project assets.
- **Review changes** displays a read-only Git diff for the current checkout, including staged and unstaged changes. It includes edits by any contributor. Closing the review restores the image selection. Team document approvals remain in Game desk.
- Select the arrow beside **Open in IDE** to save an installed editor for this profile. Open in IDE passes the active checkout directory, including a session worktree when applicable.
- **Play** becomes available for a detected project.godot or .uproject. Choose the manifest in the status bar when there are several. Confirm only for a trusted project. AGE starts a separate process using godot4, godot or UnrealEditor on the desktop search path. Set AGE_GODOT or AGE_UNREAL to an absolute editor executable outside the checkout in the launching environment to override discovery. A successful spawn does not verify that the game loaded. There is no live viewport stream in this build.
- Sign into the Game desk, select the destination project and return to Game. Use your installed, signed-in coding harness. A new profile prefers Codex when available. Saved provider and project choices take precedence. Once the active session has a plan, members with task creation rights can select **Plan to task**.
- Review the destination and edit the title, brief and assignment before **Save**. Cancel discards the draft. Only the saved task goes to the shared API. An editor folder and a team project are still selected independently.
- The local runner remains responsible for queued jobs. Windows packaging, production identity and live engine control remain pending.

## Design conventions

Use MonoCode’s appearance variables for surfaces, text, selection and user accents. Use [shared tokens](src/age/tokens.css) for T3 Code control spacing, radii, typography and action colors. Keep palette values out of component styles. Check both themes and preserve saved appearance preferences. Keep previews closed on startup and available on demand.

## Source ownership

Change the tracked source in this directory directly. The build does not fetch or patch an upstream checkout. The Tauri entry point loads Workspace, which owns GameStage and GameDesk and sends plan selections to the shared task form. Sessions and CSRF tokens stay in the Rust bridge. See [UPSTREAM.md](UPSTREAM.md) for licensing and source revisions.

Run `npm test` and `cargo test --locked -p age-plan` from this directory. For the live bridge tests with an existing makria-test profile and project on a running API, use `cargo test --locked -p makria-age --lib makria:: -- --include-ignored`.
