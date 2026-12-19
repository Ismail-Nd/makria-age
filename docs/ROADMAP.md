# Roadmap

**Continuing development?** Start with the [current agent handoff](AGENT_HANDOFF.md) for assignments, dependencies and acceptance checks. It supersedes earlier work queues.

> Sprint 1 checkpoint — Local Codex knowledge proposals verified through the Studio. Next up are independent review, member credentials and runner hardening before sharing with a team.

Date: 2026-12-19 · Assumes 2-week sprints and a part-time team of 3–5. Dates are set once the owner confirms team capacity.

## Guiding sequence
**Walking skeleton first, then widen.** Every sprint ends with something the team can actually use. The game is the platform's test case from Sprint 2 onward (≥ 30% of capacity goes to game content).

| Sprint | Brief phase(s) | Goal | Exit criteria |
|---|---|---|---|
| **S0** ✅ | Phase 0 | Discovery & docs | This document set; owner decisions collected |
| **S1** | Phase 1 + spikes of 3/5 | **Foundation + walking skeleton** | Repos created; `docker compose up` runs studio + PG + worker; GitHub sign-in; create project; schema v1 migrated; CI on both repos; Godot project exports to web in CI; **spike:** a hard-coded agent run reads a task, writes a draft artifact via the Gateway, logged in DB |
| **S2** | Phase 2 | **Studio core** | Invitations, roles, member profiles; tasks + dependencies; artifacts with versions/links/approval; comments; activity feed with live SSE updates; Vision + GDD seeded as approved artifacts |
| **S3** | Phase 3 | **Personal agents (knowledge work)** | Agent creation/config versions; run queue + leases; context assembly; Gateway tools (search/read/propose/comment/ask_owner); live run timeline; cost tracking & budgets; review queue for artifact proposals |
| **S4** | Phase 5 core | **Agents contribute to the game** | GitHub App; sandbox image; repo tools + run_checks; agent PRs with branch naming; webhook mirroring; CI web builds per PR and main, ingested and **playable in the Studio**; ruleset enforced |
| **S5** | Phase 4 (MVP slice) | **Coordination** | Event subscriptions → inbox; typed agent messages with hop/rate limits; `dependency.changed` propagation; conflict warnings (path overlap, stale base version) |
| **S6** | Hardening | **MVP release candidate** | Golden-path E2E test (Playwright + recorded agent fixtures); security acceptance checks; docs updated; internal 1-week team trial on the real game |
| S7+ | Phase 6 | **Shared game experience** | Build gallery & comparison; in-world annotations via JavaScriptBridge (scene/node/position linked to build + discussion); then multiplayer playtest server (Godot WebSocket) with presence |
| S9+ | Phase 7 | **Validation** | Structured team experiment; metrics from PRD §9; cost review; prioritized improvements |
| Later | Phase 4 advanced | Opt-in autonomous standing rules; semantic search (`pgvector`); additional providers; coding-agent executor; gVisor; AI asset generation (if approved) |

## Sprint 1 backlog (Rust studio, Godot game, harness-based agents — ADR-012/015/016/017)

Built by two parallel agents (Codex `gpt-6.3-astra` + Claude) on separate worktrees, against the shared `crates/contracts` crate.

**Track A — Studio server (Codex Astra)**
1. `crates/studio`: Axum server, config from env, SQLx Postgres pool + migrations v1 (identity, projects, members, roles, agents, tasks, artifacts/versions, entity_links, events, runs, run_events). Event rows are written in the same transaction as each change.
2. REST: projects, members/roles, tasks (+ dependencies), artifacts (+ versions, approve), events feed; SSE stream `/projects/:id/stream`.
3. Server-rendered UI (Askama + htmx): dashboard, tasks, knowledge, activity.
4. Auth: GitHub OAuth (`oauth2`), plus a dev-login used in tests.
5. `infra/`: Podman Postgres script; `.env.example`; `docs/DEVELOPMENT_SETUP.md`.
*AC: `cargo test` passes, including DB integration tests (skipped cleanly when no DB); tenant isolation tested.*

**Track B — Runner + MCP (Claude)**
1. `crates/runner`: harness adapters for Claude Code (`stream-json`) and Codex (`--json`) → `contracts::RunEvent`; git worktree workspaces; run lifecycle; rate-limit-aware harness choice.
2. `crates/mcp`: MCP server (stdio) exposing `search_knowledge`, `read_artifact`, `propose_artifact_version`, `post_message`, `ask_owner`, backed by a Studio HTTP client trait (mock in tests).
*AC: parsers tested against recorded fixtures; no live model calls in tests.*

**Integration (orchestrator):** merge both tracks, wire runner ↔ studio, run one real end-to-end agent run.

[Unreal feasibility test and workstation plan](ENGINE_PILOT.md) — pending Windows validation before a change of engine.

## Desktop-only update

The single-window desktop client replaces all Studio web UI work. The next desktop packages cover authenticated member profiles and running approved jobs from the task board. Keep the local workspace private until those controls are verified.

## AGE desktop milestone

The source fork and plan-to-task workflow are in place. Per-member checkout linking is available. Next, verify a task-to-editor handoff with separate team accounts. Require explicit confirmation when sharing local content.

## Unified desktop workspace

On-demand local image previews, full-width agent sessions, read-only Git review and IDE handoff are available. Next verify launch against an installed engine, verify two independent game checkouts on separate devices, and connect engine captures to the selected session.

## Device sync pilot

Clone and branch sync are implemented. Next validate protected branches, Git LFS and SSH reconnection on two physical machines. Production identity and Windows packaging remain pending.
