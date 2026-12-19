# Makria desktop pilot

The source of the desktop shell is [MonoCode 0.16.0](https://github.com/hardbeat920/monocode/tree/09d04436babb39ad72198cdf22f735067027fc04). Its MIT terms and provider notices are retained in LICENSE and NOTICE. The patch and two new source files live here. The generated checkout and build output live in the ignored .local directory. Edit the tracked files here because the preparation step copies them into the checkout.

## Local Linux workflow

Start with [Studio setup](../docs/DEVELOPMENT_SETUP.md) to create a private .env and local database. Install the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/), Git, Node, npm, curl and Rust. From the repository root run

```sh
cargo build --workspace
desktop/build.sh
desktop/start.sh
```

The launch script reuses a healthy local Studio or starts a dedicated loopback server for this session. It assumes the local Podman development database. The default port is 8181. Use MAKRIA_DESKTOP_PORT=8080 if the existing Studio is on 8080. The frontend is embedded in the debug executable. No Vite server is needed at runtime.

Choose **Makria Studio** in the sidebar and use a local development alias. The studio opens a dedicated window with navigation restricted to that loopback origin. External OAuth redirects are outside this pilot. The app ID is com.makrialabs.studio.pilot so existing MonoCode sessions remain separate. There is no new remote Tauri permission. Native MonoCode sessions and Studio runs remain independent. Only tasks run via the Makria runner receive the Studio permission and audit controls. Keep this development setup private.

## Checks

- Run the Studio tests with DATABASE_URL exported. The readiness test expects the exact service identity, then 503 on database failure.
- Run desktop/build.sh --prepare to verify and apply the pinned patch without building.
- MAKRIA_SMOKE_TEST=1 desktop/start.sh requests one click on the sidebar button at startup. Check for the Studio window load in stderr and the Studio page request in server logs. Close both windows when done.
- Release signing, full Makria branding, remote sign-in, Windows packaging and unified session management are separate milestones.
