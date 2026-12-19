# AGE source ledger

AGE is an independent Makria Labs project. Upstream authors have no affiliation with or responsibility for this build. Internal identifiers used by existing clients, persistence, credentials and wire protocols remain compatible.

| Source | Integrated code | Terms |
|---|---|---|
| [MonoCode 0.16.0](https://github.com/hardbeat920/monocode/tree/09d04436babb39ad72198cdf22f735067027fc04) | Desktop React editor, Rust Tauri core, terminal, sessions, harnesses, host, shared mobile link crate and portable PTY. AGE changes the workspace, startup, branding, native bridge, settings, updates and plan workflow. | [MIT](LICENSE) and [upstream notices](NOTICE) |
| [T3 Code](https://github.com/pingdotgg/t3code/tree/ceac7e8b3d4b29384ee13721b9859e75102186a1) | packages/shared/src/proposedPlanText.ts in [src/age/t3](src/age/t3). Uses ES2020 indexing in place of Array.at. [AGE tokens](src/age/tokens.css) adapt control geometry, label sizes, primary and status colors from apps/web/src/index.css to MonoCode’s appearance variables. | [MIT](src/age/t3/LICENSE) |
| [OpenAI Codex](https://github.com/openai/codex/tree/8aedba0c4f5e0f52abb8e49388d9cc8b1f84ec1e) | Rust proposed plan, tagged line and stream text modules from codex-rs/utils/stream-parser in [age-plan](crates/age-plan). Tests use standard assertions. Generated v2 TurnPlan types from codex-rs/app-server-protocol are in [src/age/codex](src/age/codex). | [Apache-2.0](crates/age-plan/LICENSE) and [NOTICE](crates/age-plan/NOTICE) |

The imported desktop tree excludes the separate GPUI client, phone app and upstream publication pipelines. AGE uses the installed Codex process for inference. Upstream checkouts are reference material only. Future upstream changes should be reviewed and ported by component.
