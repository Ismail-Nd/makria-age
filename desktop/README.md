# Makria Studio for Linux

Launch **Makria Studio** from your app menu or run `desktop/start.sh`. The Tauri app owns the full interface. Its production workspace opens by default. Sign in with a local development alias or open the code workspace directly. Use Ctrl+Shift+K to switch modes while preserving open sessions. The Studio and agent tools appear in one window. Local coding sessions still have their own context and do not automatically execute queued project tasks.

## Build

Follow [local setup](../docs/DEVELOPMENT_SETUP.md) for PostgreSQL and the private environment file. Install Git, Node, npm, curl, Rust, rsvg-convert and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/). Run these commands from the root.

```sh
cargo build --workspace
desktop/build.sh
desktop/install-launcher.sh
desktop/start.sh
```

The launcher points at the current checkout. Reinstall it after moving the project. The script reuses a compatible local API or starts the API on loopback for this session. The default port is 8181. Set MAKRIA_DESKTOP_PORT to match an existing server if needed. The API has no browser UI. The desktop client supports development profiles only. Keep the deployment private.

## Implementation

The shell builds from [MonoCode 0.16.0](https://github.com/hardbeat920/monocode/tree/09d04436babb39ad72198cdf22f735067027fc04). See LICENSE and NOTICE for attribution. The generated checkout lives in .local/monocode. Change the tracked sources here and run desktop/build.sh to rebuild. The build uses pilot.patch only to migrate the previous local checkout.

MakriaStudio.tsx owns the desktop workspace and mounts the coding editor on demand. The Rust command in makria.rs restricts requests to the main window and a set of loopback API operations. Session cookies and CSRF tokens stay in Rust. Workspace activity refreshes every 15 seconds while active. No API key is needed.

## Verification

From .local/monocode, run `npm test -- src/app/shell/MakriaStudio.test.ts` and `cargo test --locked -p monocode --lib makria::tests`. For an existing makria-test profile with a project on a running API, add the integration test with `cargo test --locked -p monocode --lib makria::live_desktop_session -- --ignored`. The test signs in, reads the project snapshot and signs out.

Windows packaging, production sign-in and automatic job execution are pending.
