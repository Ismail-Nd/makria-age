# Makria Studio architecture

ADR-020 establishes AGE as the tracked editor fork. GameDesk provides project navigation and panel content to GameStage through WorkspacePanels. A single sidebar serves local sessions and team pages. The active session stays mounted and moves to the right when a panel opens. The center shares the active checkout with the native file, Git and IDE integrations. Advanced editor tools remain available on demand. The local Rust parser extracts tagged Codex plans and the editor reads structured progress events. T3 Code title extraction prepares the editable brief. Saving invokes the existing task API. No upstream UI or build-time patch layer is required.

The desktop window is the only user interface. The Tauri client renders the project desk and the coding workspace inside one shell. The React layer uses a Rust command with an allowlist of operations. The command holds the signed profile session in memory and talks to the loopback Axum API. The API owns PostgreSQL access, authorization and the event log. The runner and stdio MCP server are separate Rust executables. Studio pages, static file routes and the former secondary window were retired in ADR-019.

See [desktop architecture and setup](../desktop/README.md). The remaining Phase 0 material records the earlier proposal. ADR-019 takes precedence over web interface and stack references below.

## 1. Principles

1. **Modular monolith + one worker.** One web/API service, one agent worker service, one database. No microservices until a real need appears.
2. **One gate for permissions.** All domain reads and writes, including those made by agents, go through the Studio API, where authorization lives. The agent worker holds only a short-lived, run-scoped token.
3. **Database is the coordination fabric.** Tasks, runs, events, inbox items and reviews are durable rows. LLM loops are stateless workers acting on them.
4. **Agents never touch production state directly.** They produce *proposals*: artifact versions with status `proposed`, and PRs. Humans promote proposals.
5. **Code and assets live in Git; design knowledge lives in the Studio DB.** They link to each other.

## 2. Context diagram

```
                ┌──────────────────────────── Humans (browser) ───────────────────────────┐
                │                                                                          │
                ▼                                                                          │
┌──────────────────────────────────────────┐   SSE (live updates)                          │
│            STUDIO (Next.js, Node)        │──────────────────────────────────────────────┘
│  UI · REST API · Agent Gateway API       │
│  AuthZ · Event dispatcher · Webhooks     │◀──── GitHub webhooks (PRs, reviews, CI) ─────┐
└───────┬───────────────────────▲──────────┘                                              │
        │ SQL (Drizzle)         │ HTTPS (run-scoped token)                                 │
        ▼                       │                                                          │
┌──────────────────┐   ┌────────┴─────────────────────────┐   HTTPS   ┌──────────────────┐ │
│   PostgreSQL     │   │      AGENT WORKER (Python)       │──────────▶│ Model providers  │ │
│ domain · events  │   │  job claim · context assembly    │           │ (Anthropic, …)   │ │
│ queue · FTS      │   │  tool loop · budgets · git ops   │           └──────────────────┘ │
└──────────────────┘   └────────┬───────────────▲─────────┘                                │
                                │ docker exec   │ git clone/push (App token)               │
                                ▼               │                                          │
                       ┌──────────────────┐     │        ┌─────────────────────────────────┴┐
                       │ SANDBOX (per run)│     └───────▶│  GitHub: makria-game repo        │
                       │ no network       │              │  PRs · rulesets · Actions CI     │
                       │ Godot headless   │              │  (tests + web export artifacts)  │
                       └──────────────────┘              └───────────────┬──────────────────┘
                                                                         │ build artifact
                                                                         ▼
                                                              ┌──────────────────────┐
                                                              │ Object storage       │──▶ /play/<build> (iframe)
                                                              │ (local volume / S3)  │
                                                              └──────────────────────┘
```

## 3. Components

| Component | Tech | Responsibility |
|---|---|---|
| **Studio app** | Next.js (App Router), TS, Tailwind, shadcn/ui, TanStack Query | UI; REST API (`/api/v1`) for browser; **Agent Gateway** (`/api/agent/v1`) for the worker; authN/authZ; GitHub webhook receiver; event dispatcher (outbox → SSE + subscriptions); build ingestion. |
| **PostgreSQL** | PG 16+, Drizzle migrations | System of record; event log; run queue; full-text search. |
| **Agent worker** | Python 3.12, uv, Anthropic SDK (first adapter), docker SDK | Claims queued runs via the Gateway; assembles context; runs the bounded tool loop; enforces turn/token/cost caps; manages sandbox + git workspace; reports progress and deliverables. Horizontally scalable (N workers). |
| **Sandbox image** | Debian slim + Godot 4.7.x headless + export templates + gdtoolkit + gdUnit4 | Runs file ops, lint, tests and export checks for one run. No network. |
| **GitHub App** | GitHub | Short-lived repo tokens; webhook source; bot identity for agent PRs. |
| **Game repo CI** | GitHub Actions | gdUnit4 tests, headless boot smoke test, web export, artifact upload. |
| **Object storage** | Local volume (dev) → S3-compatible (R2/S3) | Stores web builds; served by the Studio with correct MIME types. |

## 4. Key flows

### 4.1 Agent executes a task
1. A human assigns task T to agent A and clicks **Run** → `POST /api/v1/tasks/T/runs`. The Studio checks permissions and budget, inserts `agent_runs(status=queued)`, and emits `agent.run.queued`.
2. A worker calls `POST /api/agent/v1/runs/claim` (worker credential) and receives the run plus a **run token** scoped to {project, agent, run, allowed tools}. The lease is renewed by heartbeat.
3. The worker requests `GET /runs/{id}/context`. The Studio assembles: agent instructions, role, task, linked approved artifacts + 1-hop links, recent related events, and agent notes.
4. Tool loop: each tool call is either a **Gateway call** (`search_knowledge`, `read_artifact`, `propose_artifact_version`, `post_message`, `comment`, which the Studio authorizes) or a **sandbox call** (`read_file`, `write_file`, `run_tests`, … executed via `docker exec`, path-jailed to `/workspace`). Every call is logged as a `run_step`.
5. Code deliverable: the worker commits in the workspace, pushes branch `agent/<handle>/<task-key>` with an App token, and opens a PR → `POST /runs/{id}/deliverables {type: pull_request}`.
6. Run → `submitted`. A `review.requested` event goes to eligible reviewers. CI runs; a `workflow_run` webhook registers the PR build.
7. A human approves and merges on GitHub (or via the Studio, which calls GitHub). Webhook → `review.approved`, `task.completed`.

### 4.2 Knowledge change propagation
Approve artifact version → `artifact.updated` → the dispatcher walks links (`implements`, `depends_on`, `references`) → finds open tasks and subscribed agents → emits `dependency.changed` and inserts `agent_inbox_items`. Owners see "Spec M-3 changed (v4→v5); your task T-12 depends on it". In MVP the owner decides whether to re-run.

### 4.3 Agent-to-agent request
Agent A calls `post_message(to_agent=B, type=request_info, refs=[artifact X], body)`. The Studio validates the type and refs and rate-limits per chain (hop limit = 3 per originating task). The message becomes an inbox item for B, and B's owner is notified. Processing creates a run for B (owner-triggered in MVP). Replies reference `in_reply_to`.

## 5. Deployment

- **Dev:** `docker compose up` → postgres, studio, worker (with access to the Docker socket on dev machines only), MinIO optional.
- **Team (MVP):** single VM/container host. Studio + Postgres (or managed PG) + worker + Caddy (TLS). The worker uses rootless Docker or a dedicated Docker host for sandboxes. Est. $10–40/mo plus AI usage. **Requires owner approval (paid infra).**
- **Scale path:** separate worker hosts; gVisor or managed sandboxes; managed Postgres; managed realtime if SSE fan-out becomes a bottleneck.

## 6. What we are deliberately not building (yet)

Microservices, message brokers (Kafka/NATS/Redis), Kubernetes, vector databases, a multi-agent conversation framework, a custom realtime server for the Studio, avatar spaces.

## 7. Open architecture questions for Phase 1
- Exact Agent Gateway tool surface and JSON schemas (`packages/contracts`).
- Lease/heartbeat timings and crash-recovery semantics for runs.
- Build serving: same-origin path vs separate domain (security of untrusted game JS → prefer separate origin, e.g. `play.<domain>`, sandboxed iframe).

## Repository selection

The desktop verifies a selected checkout root with local Git and reads origin without network access. Switching projects restores the verified folder through the existing editor selection handler. Background refresh leaves the active folder alone. Shared project metadata is separate from the local checkout.

## Synchronization

The active workspace schedules a one-minute branch check after approval. Rust checks the origin fetch and push URLs, branch, worktree and history before a fast-forward or a non-forced push. The desktop rescans game files after incoming updates. A second Linux installation can connect to the same Rust API over an SSH tunnel. The existing desk snapshot remains the source of project state.
