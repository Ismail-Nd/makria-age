# AGE — Agentic Game Environment by Makria Labs

AGE is a desktop environment for collaborative game development. The sidebar holds shared project pages, agent sessions and scenes. Choose **Overview** to sign in with GitHub or a local development alias and create, join or switch projects. **Ctrl+Shift+K** toggles the last project panel. Closing a panel returns to the previous preview or conversation. The code icon opens developer tools.

## Build on Linux

Follow [local setup](../docs/DEVELOPMENT_SETUP.md) to prepare PostgreSQL and the private environment file. Install Git, Node, npm, curl, Rust and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/). Run these commands from the repository root.

```sh
cargo build --workspace
desktop/build.sh
desktop/install-launcher.sh
desktop/start.sh
```

The Linux menu entry launches the current checkout. Reinstall it after moving the project. AGE retains the pilot's application identifier so existing sessions and settings stay available. The script reuses the local API or starts it on loopback. The default port is 8181. Set MAKRIA_DESKTOP_PORT to match an existing server if needed. Development profiles belong to the connected Studio service. No browser interface or model API key is required.

## Link a game repository

1. In **Overview**, sign in and select or create a shared project.
2. Under **Game repository**, choose **Choose folder** and select an existing Git checkout root, or choose **Link current folder**. AGE checks the folder with Git and remembers it on this device per project and member. Returning to the project restores its folder. **Unlink folder** forgets the mapping and leaves the files in place.
3. A project admin can optionally share the GitHub owner/name from a recognized HTTPS or SSH origin after confirmation. When a team repository is set, choose a checkout with that origin. Each teammate supplies their own folder. **Remove team link** clears the shared identifier while preserving local folders.
4. If you switch folders, use **Check repository** and **Open linked folder** to return. AGE hides Plan to task for a mismatched linked project. Local-only Git checkouts work without GitHub. Linking does not clone, push, or upload the checkout.

## Sync a game across devices

Each device needs Git access to the same GitHub repository. Set up your Git credentials independently on each device. Install Git LFS if your game uses it. Your team admin can share the origin in **Overview → Game repository**.

1. On a new device, select the shared project. Choose **Clone repository** and pick a parent folder. HTTPS is the default. Select **Use SSH** for Git SSH access. AGE verifies the origin, saves the checkout and opens it. Existing destinations are left alone. Use **Choose folder** for an existing clone.
2. To automate future clones, check the owner-specific option before cloning. AGE remembers the parent folder and protocol for this local profile and GitHub owner. Opening another matching project without a linked checkout triggers a clone. **Stop auto-cloning** clears that preference. Unlinking a folder also clears its owner preference.
3. Create and review commits using your IDE or developer tools. **Get updates** receives fast-forward changes. **Push commits** requests confirmation and can publish a new branch. The Git server controls write access and branch protections.
4. **Enable auto-sync** approves the current branch for this session. AGE immediately checks the remote, then checks every minute while active. It receives fast-forwards and pushes committed changes. Enable on each device using the same branch. Switching projects or leaving the linked checkout clears the approval. **Stop auto-sync** stops future checks. A Git operation already underway may finish.
5. Sync waits during agent work. Commit or stash dirty files before trying again. Resolve diverged branches in your IDE. AGE never automatically stages, commits, force-pushes or resolves conflicts. Use a feature branch and required reviews for important changes.

### Use one Studio service on two Linux devices

Git moves game commits. A shared Studio service keeps tasks, member lists, reviews and project links together. Keep the host service running on loopback. On a second device with AGE built and an existing trusted SSH config alias for that host, run the following from the repository root.

```sh
AGE_STUDIO_SSH=studio-host desktop/start.sh
```

Replace `studio-host` with your alias. This requires a verified host key, noninteractive SSH authentication and permission to forward to the host’s loopback Studio port. The launcher forwards local port 18181 to the host’s port 8181. To sign in with GitHub through the tunnel, set `MAKRIA_DESKTOP_PORT` to the port in the host’s `STUDIO_URL`. Override them with `MAKRIA_DESKTOP_PORT` and `AGE_STUDIO_REMOTE_PORT`. It closes the tunnel on exit and stops if the remote service cannot be reached. Restart the launcher to reconnect after tunnel failure.

Sign in with your own alias and join the project by invitation. The desktop refreshes visible project data every 15 seconds outside dialogs and mutations. This uses the host database. It does not merge separate databases, credentials, private chat histories or uncommitted files. Development aliases are impersonable. Use this mode only on trusted devices with trusted collaborators.

## Working with a game

- Choose **Open game folder**. The sidebar lists local scene files. Open **Team & agents** for member roles, personal agents and runs. Choose **Assets** to open the preview panel. The asset strip shows project images, with screenshots and captures first. Select a thumbnail to preview it. Scene selection displays file information only. Use Refresh after changing project assets.
- **Review changes** displays a read-only Git diff for the current checkout, including staged and unstaged changes. It includes edits by any contributor. Closing the review restores the image selection. Choose **Reviews** in the sidebar for shared document approvals.
- Select the arrow beside **Open in IDE** to save an installed editor for this profile. Open in IDE passes the active checkout directory, including a session worktree when applicable.
- **Play** runs [browser games](../docs/WEB_GAMES.md) inside AGE. It also becomes available for a detected project.godot or .uproject, which open in their engine after you confirm. Choose the manifest in the status bar when there are several. Confirm only for a trusted project. AGE starts a separate process using godot4, godot or UnrealEditor on the desktop search path. Set AGE_GODOT or AGE_UNREAL to an absolute editor executable outside the checkout in the launching environment to override discovery. A successful spawn does not verify that the game loaded. There is no live viewport stream in this build.
- Select the destination project in **Overview**. Use your installed, signed-in coding harness. A new profile prefers Codex when available. Saved provider and project choices take precedence. Once the active session has a plan, members with task creation rights can select **Plan to task**.
- Review the destination and edit the title, brief and assignment before **Save**. Cancel discards the draft. Only the saved task goes to the shared API. Check the project name before sharing.
- The local runner remains responsible for queued jobs. Windows packaging, production identity and live engine control remain pending.

## Design conventions

Use MonoCode’s appearance variables for surfaces, text, selection and user accents. Use [shared tokens](src/age/tokens.css) for T3 Code control spacing, radii, typography and action colors. Keep palette values out of component styles. Check both themes and preserve saved appearance preferences. Keep previews closed on startup and available on demand.

One blue drives the app: `--color-accent`, with `--age-primary` following it. A workspace theme or user accent recolors both. Use the shared `.age-button`, `.age-icon-button`, `.age-field`, `.age-badge` and `.age-section-label` classes from [controls.css](src/age/controls.css), MonoCode’s `SearchableSelect` for dropdowns and its `Modal` for dialogs. Feature stylesheets own layout only. [designTokens.test.ts](src/age/designTokens.test.ts) enforces this.

The launch intro lives in [src/features/launch](src/features/launch). It plays once per launch over the painted app, any key or click skips it, and M mutes it. Its sound is synthesized with Web Audio, so there are no audio files. Settings → General has switches for the animation and its sound. Film it with `AGE_CHROMIUM=$(command -v chromium) node tests/browser/age-launch-film.mjs <output dir> [light]` (needs ffmpeg).

Render every AGE screen over sample data, in both themes and two widths, with `node tests/browser/age-shots.mjs <output dir>`.

## Source ownership

Change the tracked source in this directory directly. The build does not fetch or patch an upstream checkout. The Tauri entry point loads Workspace, which owns GameStage and GameDesk and sends plan selections to the shared task form. Sessions and CSRF tokens stay in the Rust bridge. See [UPSTREAM.md](UPSTREAM.md) for licensing and source revisions.

Run `npm test` and `cargo test --locked -p age-plan` from this directory. For the live bridge tests with an existing makria-test profile and project on a running API, use `cargo test --locked -p makria-age --lib makria:: -- --include-ignored`.
