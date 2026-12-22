# Architecture Decision Records

Format: ID · Title · Status (Proposed | Accepted | Superseded) · Context → Decision → Consequences.
**Proposed** decisions need the project owner's approval before they are treated as binding.

---

### ADR-001 · Modular monolith + single agent worker
**Status:** Proposed (low risk, reversible)
**Context:** 3–5 users, small team, need to move fast and keep boundaries clear.
**Decision:** One Next.js service (UI, API, agent gateway, webhooks, event dispatcher), one Python worker service, one Postgres. No microservices or message brokers.
**Consequences:** Simple ops; module boundaries are enforced in code (folders + contracts), not by the network. The worker can be scaled horizontally later.

### ADR-002 · PostgreSQL (not Convex) as system of record
**Status:** Superseded by ADR-012/013 (Postgres kept, accessed via SQLx)
**Context:** Data is relational and governance-heavy (immutable versions, approvals, dependency graphs, transactional event log). A Python worker must participate. Realtime needs are modest.
**Decision:** PostgreSQL 16+, Drizzle ORM owned by the TS app, LISTEN/NOTIFY + SSE for live updates, Postgres-table job queue, FTS now and `pgvector` later.
**Alternatives:** Convex (better realtime DX; weaker relational guarantees for our model; source-available licence; logic in TS functions).
**Consequences:** More code for live updates; no vendor lock-in; one database for everything.

### ADR-003 · Own bounded tool-use loop in Python behind a provider interface
**Status:** Superseded by ADR-012/013 (loop now in Rust; free models)
**Context:** Need per-tool-call authorization, budgets, human-in-the-loop pauses, full logging, pluggable providers. Coordination is DB state, not agent conversation.
**Decision:** Custom executor with a `ModelProvider` interface; first adapter uses the official Anthropic SDK (default model `claude-opus-5-5`, configurable per agent). No LangGraph/CrewAI/AutoGen.
**Consequences:** We own ~a few hundred lines of loop code; full control. Adding a provider means writing an adapter. Hosted agent runtimes can be added later as executors.

### ADR-004 · Container/VM hosting (not serverless) for the Studio
**Status:** Superseded by ADR-013
**Decision:** Docker Compose locally; one small VM/container host for the team (Caddy TLS, Studio, worker, Postgres or managed PG).
**Consequences:** SSE + LISTEN and Docker-based sandboxes work. We handle basic ops (backups, updates).

### ADR-005 · Better Auth with GitHub OAuth; project authorization in our own tables
**Status:** Superseded by ADR-012
**Decision:** GitHub is the only sign-in method in MVP. Roles and permissions are project-defined in our schema, built on a fixed permission vocabulary.
**Consequences:** Every member needs a GitHub account (also required for the game repo). Email/password can be added later.

### ADR-006 · Godot 4.7.x, GDScript only, web export as the Studio's playable target
**Status:** Superseded by ADR-014
**Context:** Godot 4 C# projects can't be exported to the web in official releases. Web builds are required for in-Studio play.
**Decision:** GDScript; Compatibility renderer; single-threaded web export; gdUnit4 + gdtoolkit for checks.
**Consequences:** No C#; renderer feature limits on the web; simpler agent tooling.

### ADR-007 · Per-run Docker sandbox with no network; worker holds all credentials
**Status:** Proposed
**Decision:** Each repo-capable run gets a fresh container (non-root, `--network none`, resource limits). The worker does git and model calls outside the container. Commands are allowlisted and parameterised.
**Consequences:** Strong default against exfiltration. Agents can't install packages or browse the web inside the sandbox (acceptable). gVisor is the planned hardening.

### ADR-008 · Two repositories: `makria-studio` and `makria-game`
**Status:** Proposed — **owner approval needed** (GitHub org/repo creation)
**Decision:** Platform monorepo (pnpm + uv) separate from the Godot game repo; connected via a GitHub App.
**Consequences:** Clean separation; the game repo stays a normal Godot project anyone can open.

### ADR-009 · Design knowledge canonical in the Studio DB; code/assets canonical in Git
**Status:** Proposed
**Decision:** Typed, versioned artifacts with links live in Postgres. Approved docs may optionally be exported to `makria-game/design/`.
**Consequences:** Rich relationships and approval workflow; docs aren't edited via PRs.

### ADR-010 · All agent deliverables are human-reviewed proposals in MVP
**Status:** Proposed — **owner approval needed** (product direction)
**Decision:** Agents create only `proposed` artifact versions and PRs. Approval requires a human other than the agent; protected changes also require someone other than the agent's owner. Runs are owner-triggered in MVP.
**Consequences:** Maximum control and traceability; some friction. Autonomy is relaxed per type in Phase 4 with budgets.

### ADR-012 · All-Rust platform (supersedes the TS/Python parts of ADR-001, ADR-003, ADR-005)
**Status:** Accepted — owner direction 2026-12-19 ("build it in Rust")
**Decision:** The Studio is Axum + Tokio + SQLx (backend) and Leptos (frontend, WASM, SSR). The agent worker is Rust (Tokio). Auth uses the `oauth2` + `tower-sessions` crates with GitHub. Shared types live in a `contracts` crate used by every component. The architecture shape from ADR-001 is unchanged: one web service, one worker, one Postgres.
**Consequences:** One language and toolchain; compile-time type sharing replaces JSON-Schema codegen. No official Anthropic Rust SDK exists, so provider adapters use plain HTTP (an OpenAI-compatible client covers Ollama and most free providers).

### ADR-013 · Zero-cost stack (supersedes ADR-004's paid hosting; amends ADR-003's model defaults)
**Status:** Accepted — owner direction 2026-12-19
**Decision:** Host on the team's own machine and expose it with Cloudflare Tunnel (free). Use GitHub Free for repos and CI. Models: local Ollama plus free cloud API tiers behind a fallback router. Postgres runs locally. Podman rootless for sandboxes. Paid services are optional plug-ins only.
**Consequences:** $0 running cost. Agent capacity follows free quotas and local hardware, so the router, caching and lean context assembly become core features. See FREE_WORKSTATION.md.

### ADR-014 · Bevy (Rust) as the game engine (supersedes ADR-006)
**Status:** Superseded by ADR-015
**Decision:** Bevy 0.20, 3D, code-first. Assets come from Blender as glTF. Web builds use wasm32 + wasm-bindgen, with WebGL2 by default. Game logic lives in engine-independent modules with unit tests (`cargo test`), plus `clippy`/`rustfmt` checks for agent PRs.
**Consequences:** No visual scene editor yet (Bevy's editor is in development). Blender, code and an in-game inspector cover this. Code-first fits AI agents well: everything is reviewable text.

### ADR-015 · Godot 4.7.x (GDScript) is the game engine the Studio supports (supersedes ADR-014)
**Status:** Accepted — owner approval 2026-12-19
**Context:** Owner asked for an engine recommendation. Compared Godot, Unreal, Bevy and Unity.
**Decision:** Godot 4.7.x: free (MIT), visual editor for designers, plain-text scenes and scripts that agents can read and Git can diff, web export playable inside the Studio, runs on any PC. Game code uses GDScript; Rust via godot-rust is optional later. Unreal was rejected: its binary assets defeat agent editing and Git review, and it has no web export.
**Consequences:** The Studio is Rust; the game is Godot. The game repo uses gdUnit4 + gdtoolkit checks and headless export in CI.

### ADR-016 · Agents run on local coding-agent harnesses with subscription logins — no AI API keys (amends ADR-003/012/013)
**Status:** Accepted — owner direction 2026-12-19 ("use the harness under the hood")
**Context:** The team has no AI API keys, but members have coding-agent tools installed and signed in (Claude Code, Codex CLI).
**Decision:** A **Makria Runner** (Rust daemon) runs on each member's own machine. It receives that member's agent runs from the Studio, prepares an isolated git worktree, and launches the member's harness headlessly (`claude -p --output-format stream-json`, `codex exec --json`). It normalises the event stream into `contracts::RunEvent`s and streams them back. Project knowledge and studio actions reach the harness through a **Makria MCP server** that checks a run-scoped token server-side. Each member uses only their own login (personal agent = personal subscription).
**Verified:** headless Claude Code ran with `apiKeySource: none` (subscription login) and emitted `system/init`, `assistant`, `rate_limit_event` and `result` events.
**Consequences:** $0 API spend. Capacity follows each member's subscription limits, so the runner reads rate-limit events and can switch to another installed harness. The Studio no longer stores model keys. Run isolation comes from git worktrees + the harness's own sandbox modes, with Podman as hardening.

### ADR-017 · Studio UI: server-rendered Axum + Askama templates + htmx (amends ADR-012)
**Status:** Accepted
**Decision:** Server-rendered HTML in Rust (Askama), with htmx (vendored static JS) and SSE for live updates. Leptos stays an option for rich islands later.
**Consequences:** No WASM toolchain needed for the Studio; fast compiles; still all-Rust.

### ADR-011 · Resequence phases: thin game integration before rich multi-agent coordination
**Status:** Proposed — **owner approval needed** (changes the brief's phase order)
**Context:** MVP requires GitHub integration and a playable prototype (Phase 5 items), while Phase 4 coordination is only partly MVP. The riskiest unknown is "can an agent make a useful, reviewable Godot change end-to-end?"
**Decision:** Build a walking skeleton in Sprint 1 that touches every layer (task → agent run → PR → CI web build → playable in the Studio). Do Phase 5's core before Phase 4's advanced coordination. Phase 4's minimal pieces (events, inbox, typed messages) stay in MVP.
**Consequences:** De-risks the hardest integration early. Phase numbering in the brief becomes a capability grouping, not a strict order.

## ADR-018 — MonoCode desktop pilot (2026-12-19)

Use the pinned React/Tauri edition of MonoCode as a desktop shell. Keep Axum, PostgreSQL, the runner and MCP server in Rust. This is a scoped exception to the Rust-only UI preference. Maintain a small patch and original integration sources in desktop/ rather than importing the entire upstream tree. The web UI remains available. The pilot connects to the local Studio without sharing credentials with MonoCode sessions.

## ADR-019 — Desktop only (2026-12-19)

The owner confirmed the desktop is the sole product interface. Supersedes ADR-018's second-window design. Remove the Askama/htmx frontend. Render the team workspace inside the same desktop shell as coding sessions. Restrict the Rust bridge to the main window and a fixed loopback API. The development profile is local and does not establish secure team authentication.

## ADR-020 — AGE desktop fork (2026-12-19)

Supersedes the patch workflow in ADR-018 and ADR-019. Maintain the editor directly in desktop/. Integrate selected T3 Code and Codex components where they support the game workflow. Keep the local API, data volume and desktop storage identity. See [source ledger](../desktop/UPSTREAM.md).

## ADR-021 — Combined agent and game workspace

Use the existing session model for the game layout. Keep code editing optional and offer an external IDE handoff. Preview real checkout images and label the welcome illustration. Start engines separately after explicit confirmation. Live engine transport requires separate validation.

## ADR-022 — Agent-first desktop and shared design tokens

Supersedes the welcome illustration in ADR-021. Open the preview panel only when the user requests assets or selects a scene. Keep review and external IDE access in the toolbar. Follow MonoCode appearance settings and T3 Code control tokens as documented in the [desktop conventions](../desktop/README.md#design-conventions).

## ADR-023 — One desktop workspace

Replace the Game and Game desk tabs with a single project sidebar. Reuse the center panel for shared project pages, local previews and Git review. Keep the conversation mounted beside the panel and restore the previous preview when a team page closes. Shared document reviews and local Git changes remain distinct actions. Selecting a checkout does not implicitly share its contents with a team.

## ADR-024 — Project repository links

Keep the local Git root in desktop storage scoped to the project and member. Store only an optional GitHub owner/name on the shared project. Require an admin and explicit confirmation to share or clear it from AGE. Use a compare-and-set update with an activity event. A local Git project needs no GitHub account.

## ADR-025 — Branch sync and shared Studio access

Use Git for versioned game files and one Studio database for project metadata. Restrict automatic checkout creation to an explicitly approved GitHub owner and local profile. Automatic publishing requires session approval for a specific repository and branch. Refuse non-fast-forward histories. Use optional SSH loopback forwarding for trusted development devices.

### Desktop sign-in through the browser
**Status:** Accepted for package A1, 2026-12-22
**Decision:** AGE signs in with GitHub through the system browser and a loopback redirect bound to a verifier. Sessions are stored in PostgreSQL so sign-out revokes them. Development aliases remain for loopback only.
**Consequences:** Existing sessions sign in again once after migration 0002. Each authenticated request reads one session row. A team host needs its own GitHub OAuth app.

### Isolated repository runs
**Status:** Accepted for package E1, 2026-12-22
**Decision:** Repository work uses a worktree in a runner-owned mirror inside bubblewrap, followed by a check of every path. Only the member's local file maps repositories and chooses checks. The model never receives the run token.
**Consequences:** Failed checks block submission and approval. Approval records a decision and merges nothing. Unfinished work stays on disk until the member discards it. Repository runs need Linux.

### Personal runner keys and recorded context
**Status:** Accepted for package D1, 2026-12-22
**Decision:** Each member creates a key that claims only their own runs. Studio assembles the task context and records every source with its version. Agent settings are immutable versions, and a run keeps the version it was queued with.
**Consequences:** `RUNNER_SHARED_SECRET` is only for a trusted single workstation. Each task has at most one unfinished run and at most five attempts per chain.

### People control what agents start
**Status:** Accepted for package D2, 2026-12-22
**Decision:** Agents ask for work with structured requests, and the asked agent's owner decides. Subscriptions run from the project's event log with a saved position. A run starts by itself only when everything its task depends on is done, and only for agents whose owner turned it on.
**Consequences:** Messages never start work. Agents stop writing on a task after 10 messages without a person. Work based on an outdated version is refused and has to be redone from the current one.

### Integration through members' own accounts
**Status:** Accepted for package E2, 2026-12-22
**Decision:** Studio decides who may publish or merge an approved change and records it. The work happens on members' computers with their own `gh` sign-in. The person who merges is never the agent's owner, and their computer compares the pull request with what was reviewed.
**Consequences:** Studio needs no GitHub App or token. Merging needs the check runs named in the integrator's local file. Studio trusts the integrator's runner to report checks, so the target branch should also be protected on GitHub.
