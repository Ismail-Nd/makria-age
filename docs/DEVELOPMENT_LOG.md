# Development Log

## 2026-12-19 — Phase 0: Product discovery & technical research

**Done**
- Restated the product and defined the MVP golden path (PRODUCT_REQUIREMENTS.md).
- Built the capability map, functional/non-functional requirements, ambiguities and assumptions.
- Researched backend (Convex vs Postgres), auth, Godot (version, C# web export, CI/testing), agent orchestration options, knowledge model, GitHub App integration, sandboxing, realtime (RESEARCH_REPORT.md).
- Drafted architecture, agent architecture, domain model, API outline, security model, risk register, ADR-001…011, roadmap with a detailed Sprint 1 backlog.

**Verified facts relied on**
- Godot 4 official releases cannot export C# projects to the web; the current stable line is 4.7.x.
- Godot headless export + gdUnit4 run in GitHub Actions (community actions/images exist).
- Convex is self-hostable under FSL-Apache-2.0 and has an official Python client.

**Not done / intentionally deferred**
- No code written (per Phase 0 instructions). No repositories, GitHub org, or paid infrastructure created.
- Pricing figures for models/hosting must be re-verified before budgeting.

**Decisions awaiting the project owner**
- D-1 Game concept (genre, 2D/3D, scope)
- D-2 Backend: PostgreSQL (recommended) vs Convex — ADR-002
- D-3 AI provider, key ownership (studio key vs BYOK), monthly AI budget, acceptance of provider data terms
- D-4 Hosting for team use and budget — ADR-004
- D-5 GitHub organization + creation of two repos + GitHub App — ADR-008
- D-6 GDScript-only — ADR-006
- D-7 Review policy: all agent output human-reviewed, owner-triggered runs — ADR-010
- D-8 Phase resequencing (walking skeleton; Phase 5 core before Phase 4 advanced) — ADR-011

**Next**
- On approval: Sprint 1 (see ROADMAP.md).

## 2026-12-19 — Owner direction: free + Rust; workstation verified

**Decisions (owner):** zero-cost setup; build in Rust; playable 3D game. Recorded as ADR-012 (all-Rust platform), ADR-013 (zero-cost stack), ADR-014 (Bevy engine). Superseded ADR-002/003/004/005/006.

**Done**
- Checked the workstation: Rust 1.100.1, Vulkan (Intel Iris Xe), Bevy native libs, Docker, Podman, PostgreSQL 18, Ollama, gh. See FREE_WORKSTATION.md.
- Built `game/` — "Shard Run", an original playable 3D prototype in Bevy 0.20.1 (movement, jump, collisions, collectibles, HUD, restart). Game rules live in `game/src/logic.rs` with unit tests.

**Remaining one-time setup:** `sudo pacman -S rust-wasm` + `cargo install wasm-bindgen-cli` for browser builds; free API keys for cloud models.
**Watch:** only ~13 GB free on /home.

## 2026-12-19 — Godot chosen; agents on subscription harnesses; prototype removed

- Owner approved **Godot** as the engine (ADR-015) and asked for **no AI APIs**: agents run on members' own signed-in harnesses (ADR-016). UI is server-rendered Axum + Askama + htmx (ADR-017).
- Spike verified: headless Claude Code runs on the subscription login (`apiKeySource: none`) and streams JSON events.
- ⚠️ This machine's Claude subscription showed **99% weekly utilisation** (resets 2026-12-21 21:00 CAT). Plan: Codex carries the larger track.
- Removed the `game/` Bevy prototype (owner-approved).
- Sprint 1 started: shared `crates/contracts`, then two parallel agent tracks (see ROADMAP).

## 2026-12-19 — Codex knowledge workflow

Merged Studio and recovered MCP work, implemented the one-shot Rust runner and added an owner-specific terminal command on queued runs. The first smoke test recorded a submitted response despite a denied MCP call. Restricted the adapter to three knowledge tools with explicit per-tool configuration and made failed calls fail the run. Two subsequent live runs created pending QA-1 notes. The last test checked the dashboard, owner command and timeline as well. No approvals were issued. The initial failed experiment remains in the development history.

29 Cargo tests passed against local PostgreSQL, including regression coverage for failed tools and commentary-only responses. Formatting and strict Clippy passed. Independent review, production worker authentication, repository isolation and Claude support remain open.

## 2026-12-19 — MonoCode pilot

Built the pinned upstream frontend and customized desktop shell on Linux. Tested the debug sidebar click against the local Studio. The native window loaded and the server logged a login page and assets with HTTP 200. The separate pilot app directory was created. All 30 Studio workspace tests passed with PostgreSQL. No installer or remote service was published.

## 2026-12-19 — Unreal discovery experiment

Added an opt-in Rust loopback discovery example. Two protocol tests and the synthetic HTTP exchange passed. Live Unreal and Blender remain untested. See ENGINE_PILOT.md for the workstation plan.

## 2026-12-19 — Makria desktop redesign

Replaced the separate HTML frontend and second desktop window with one Tauri interface. Added a project switcher, task editing, member and agent controls, version reviews, activity and run history. Reused the coding workspace in development mode. Added original Makria artwork and a Linux launcher. The Rust bridge tested read access with a live development profile. Automated tests cover protected project data, the absence of web pages, switching workspaces, preserving an editor draft and blocking approval of an owner's agent proposal. Local aliases and manual runner startup remain development limitations.

## 2026-12-19 — AGE

Imported the desktop source, removed build-time patches, moved the game desk into the editor and connected Codex plan parsing to T3 title extraction and the editable task form. Added game file shortcuts. Verified the Linux build, launch, parser and bridge with a local profile. Windows and live engine integration remain unverified.

## 2026-12-19 — B + C workspace

Integrated the agent pane and local game preview in AGE. Added Git review, preferred IDE selection, project discovery and an engine launcher. Verified desktop compilation, Linux launch, local profile access, path validation, argument construction and UI tests. Live engine testing remains pending.

## 2026-12-19 — Agent-first desktop

Restored MonoCode’s neutral defaults and applied shared theme tokens to the game workspace, review and team screens. Removed the startup artwork from the layout. Added tests for on-demand previews and component palette literals. The frontend and Tauri debug build succeeded, 118 focused tests passed and a fresh Linux profile opened with the full agent session visible. The native check covered the default dark theme. Live engine streaming remains pending.

## 2026-12-19 — Unified desktop workspace

Removed the Game and Game desk tabs. The shared project sidebar opens team pages alongside the existing agent session. Ctrl+Shift+K toggles the project panel. Checked TypeScript, the frontend build and Tauri debug build. All 119 focused tests passed, including draft preservation, panel switching, preview restoration and review permissions. Verified startup and the project sign-in panel in a 917-pixel-wide Linux window. Signed-in navigation used a mocked bridge in tests. Local folders and shared project selection remain independent.

## 2026-12-19 — Project repository linking

Added checkout selection, per-member restoration, optional team GitHub origin and audited admin updates. Tested the API against PostgreSQL, inspected a temporary Git checkout, verified project switching and origin mismatch handling with mocked native calls, and rebuilt the desktop. The owner will select the real game checkout in AGE. Multi-device use and remote reachability remain unverified.

## 2026-12-19 — Repository synchronization

Added clone-and-link, opt-in cloning by owner, one-minute branch sync and a Linux SSH launcher mode. Checked 127 UI tests, 6 focused native tests, TypeScript and the Tauri debug build. Two temporary Git checkouts exchanged commits against a local bare remote. Verified divergence, dirty files and origin mismatch behavior. An ephemeral SSH tunnel reached the local Studio readiness endpoint and closed on exit. No real GitHub push, external SSH host or physical second device was used.

## 2026-12-19 — Transfer checkpoint

Added the agent handoff with bounded assignments, baseline checks, branch return instructions and a progress ledger. The implementation baseline is 5aa22b9. The next independent packages are desktop authentication and Windows packaging. No game repository has been selected.

## 2026-12-22 — A1 desktop identity

Connected GitHub sign-in, revocable sign-out, invitation errors and member role changes to the desktop. Tested with PostgreSQL and a local stand-in for GitHub. A real GitHub OAuth app has not been used. See [A1 evidence](validation/A1.md).

## 2026-12-22 — C1a single-computer pilot

Added a repeatable pilot with two device processes, a real Studio and a temporary Git remote. It covers dirty files, simultaneous pushes, branch protection, LFS, credential changes and offline recovery. Two physical devices remain untested. See [C1a evidence](validation/C1a.md).

## 2026-12-22 — E1 isolated worktrees

Added sandboxed repository runs with approved paths, local checks and independent review. An independent review found a sandbox escape and three other serious defects, which are fixed and tested. No signed-in harness was used. See [E1 evidence](validation/E1.md).

## 2026-12-22 — D1 personal agents

Added agent settings, task documents, a record of what each run received, retries, runner keys and a Claude Code path for knowledge tasks. Two owners ran separate tasks at the same time through stand-ins for Codex and Claude Code. No signed-in model was used. See [D1 evidence](validation/D1.md).

## 2026-12-22 — D2 coordination

Added dependency requests, blocked tasks, event subscriptions, version checks, task discussions and answers to agent questions. One agent's request was accepted, delivered and picked up by the waiting agent with stand-ins for Codex and Claude Code. No signed-in model was used. See [D2 evidence](validation/D2.md).

## 2026-12-22 — E2 reviewed integration

Added revisions after a rejection, publishing and merging of approved changes, recorded checks, a trace on the Reviews page and project tools for repository runs. One task went from rejection to a merged pull request against a local stand-in for GitHub. GitHub itself was not contacted. See [E2 evidence](validation/E2.md).
