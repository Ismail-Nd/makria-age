# Technical Research Report — Phase 0

Date: 2026-12-19 · Legend: **[FACT]** verified · **[ASSUMPTION]** · **[REC]** recommendation

The goal of this research was to reach decisions, not to survey everything. Each section ends with a recommendation. Decisions that require the project owner are collected in DECISIONS.md (status `Proposed`).

---

## 1. Backend & data: Convex vs PostgreSQL

| Criterion | Convex | PostgreSQL (+ Drizzle, self-run or managed) |
|---|---|---|
| Realtime | Excellent, built-in reactive queries | Needs a layer: LISTEN/NOTIFY + SSE (simple at our scale) or managed realtime |
| Relational modelling (tasks↔artifacts↔versions↔events↔runs) | Document model with indexes; joins in code | Native: FKs, constraints, transactions, recursive queries for dependency graphs |
| Python agent worker access | Official Python client exists [FACT]; business logic lives in TS functions | Any language; we can still funnel writes through one API |
| Search / retrieval | Built-in text + vector search | Postgres FTS built-in; `pgvector` when needed |
| Job queue | Scheduled functions / workpool component | `SELECT … FOR UPDATE SKIP LOCKED` on a runs table — no extra infra |
| Licence / lock-in | Self-hostable backend under FSL-Apache-2.0 (source-available, converts to Apache 2.0 later) [FACT]; Convex's own docs say self-hosting "is not for everyone" | Fully open, every host supports it |
| Cost | Free tier; paid plans per developer seat (verify on pricing page) | Free locally; ~$0–25/mo managed (Neon/Supabase) or on the same VPS |
| Developer experience | Very fast to build CRUD + realtime UIs | More boilerplate; well-known |
| Audit/event log | Possible | Natural: append-only table written in same transaction (transactional outbox) |

**Analysis.** Convex's strongest advantage — realtime reactivity — matters less than usual here: the team is 3–5 people and "live updates in < 2 s" is enough. Our core data is strongly relational and governance-heavy (immutable versions, approval constraints, an event log that must commit atomically with each change, dependency graphs). Postgres gives us those guarantees natively, keeps the Python worker first-class, and avoids lock-in.

**[REC] PostgreSQL 16+ with Drizzle ORM (schema owned by the TypeScript app), SSE for live updates backed by LISTEN/NOTIFY, and a Postgres-table job queue. Add `pgvector` only when retrieval needs it.** → ADR-002 (needs owner approval: it changes a stated preference between two options).

## 2. Frontend

- **[REC] Next.js (App Router) + TypeScript + Tailwind + shadcn/ui (Radix primitives) + TanStack Query** for client caching of SSE-invalidated data. This matches the stated preference; no reason to deviate.
- **Deployment constraint [FACT]:** long-lived SSE connections and Postgres LISTEN don't fit serverless functions. Run Next.js as a **long-running Node server in a container**, not on serverless hosting (or move realtime to a managed provider later).

## 3. Authentication

| Option | Notes |
|---|---|
| Better Auth | TS-native, self-hosted, Drizzle adapter, GitHub OAuth, organization plugin. No per-user fees. |
| Auth.js (NextAuth) | Mature, simpler, fewer built-ins for orgs/roles. |
| Clerk | Fastest to integrate, hosted, paid beyond free tier, external dependency for user data. |
| Supabase Auth | Good if using Supabase as the database host. |

**[REC] Better Auth with GitHub as the only sign-in provider in MVP.** Every member needs GitHub anyway for the game repo; it also lets us map Studio users ↔ GitHub identities for PR attribution. Project roles/permissions are **our own tables**, not the auth library's. → ADR-005.

## 4. Game engine: Godot

Facts gathered:
- **[FACT]** Current stable line is Godot **4.7.x** (CI images list `4.7.2-stable`); 4.8 docs exist.
- **[FACT]** **C# projects cannot be exported to the web in official Godot 4 releases.** The official C# docs still say to use Godot 3 for C# on web. Work is in progress (prototype / open PR) but not shipped.
- **[FACT]** Headless CLI export works in CI: `godot --headless --export-release "Web" build/web/index.html`, with export templates installed. Community Docker images (`barichello/godot-ci`) and actions (`firebelley/godot-export`) exist.
- **[FACT]** Unit testing: **gdUnit4** (has an official GitHub Action) and **GUT** both run headless.
- **[FACT]** Godot 4.3+ supports single-threaded web exports, avoiding the `SharedArrayBuffer` / cross-origin-isolation (COOP/COEP) header requirement that otherwise complicates embedding builds in another site.
- **[FACT]** Godot web builds can talk to the embedding page through `JavaScriptBridge` → enables future Studio↔game messages (annotations, telemetry).
- Web export needs the Compatibility (WebGL 2) renderer. WebGPU/Forward+ on web is not production-ready (verify per release).

Implications:
- **[REC] GDScript only** for game code (ADR-006). Also benefits agents: GDScript is text-only, has no compile step, and works with `gdlint`/`gdformat` (gdtoolkit) for automated checks.
- **[REC] Godot 4.7.x pinned**, Compatibility renderer, single-threaded web export.
- **[REC] gdUnit4** for tests (GitHub Action available); headless scene smoke test ("boot main scene for N frames, assert no errors") as a cheap universal check for agent PRs.
- Agents should avoid hand-editing `.tscn`/`.tres` beyond simple changes. These files are text, but they have structural invariants (resource IDs, UIDs). [REC] For scene changes, agents prefer building nodes from scripts, or making small, validated edits followed by a headless load check.

## 5. Agent orchestration & execution model

### Options considered

| Option | Fit |
|---|---|
| **Own thin loop + provider adapters (Python)** | Full control over permission checks *per tool call*, human-in-the-loop pauses, budgets, logging, and pluggable providers. ~Few hundred lines. |
| LangGraph | Powerful graph orchestration, checkpointing; heavy abstraction, steep debugging, ties us to its state model. Overkill for bounded single-agent runs. |
| Pydantic AI / similar typed agent libs | Nice typed tools + multi-provider; acceptable alternative to own adapters. Adds a dependency in our most critical path. |
| CrewAI / AutoGen-style multi-agent frameworks | Optimised for agents *conversing freely* — the opposite of our controlled, typed, human-gated coordination. Reject. |
| Anthropic Managed Agents (hosted loop + hosted sandbox) | Removes harness/sandbox ops; but single-provider, beta, and session billing on top of tokens. Conflicts with the "pluggable providers" requirement as the *core* runtime. Could be added later as one executor option. |
| Claude Agent SDK / other coding agents as "executors" inside the sandbox | Batteries-included coding agent; strong for code tasks. Single-provider. Keep as a future pluggable executor for code tasks. |

**Key architectural insight:** our coordination is not "agents talking". It is **a durable state machine in the database** (tasks, runs, events, inbox items, reviews). The LLM loop is only the inside of one run. So we do not need a multi-agent framework. We need:
1. a **run executor** (bounded tool-use loop), and
2. a **coordination layer** (events → subscriptions → inbox → human-gated runs), which is ordinary backend code.

**[REC] Python 3.12 agent worker with our own bounded tool-use loop behind a `ModelProvider` interface.** First adapter: the official Anthropic SDK. Executors are pluggable so a "coding-agent executor" can be added later. → ADR-003.

### Model choice & cost (pricing cached 2026-11, verify before budgeting)

| Model | $/M input | $/M output | Use |
|---|---|---|---|
| Claude Opus 5.5 | 4.00 | 20.00 | Default for code and spec tasks |
| Claude Sonnet 5.5 | 2.00 | 10.00 | Cheaper option per agent |
| Claude Haiku 5.5 | 0.10 | 0.50 | Summaries, classification (e.g. "is this change relevant to agent X?") |

Rough per-run estimates (Opus 5.5, prompt caching on):
- Spec/document task: ~30k input + 5k output ≈ **$0.20–0.30**.
- Code task with 15–30 tool turns: ≈ **$0.75–3.00** depending on context size and caching.
- Team of 5, ~5 runs/person/day ≈ **$10–60/day**. This is why per-run and per-day budget caps are MVP requirements, not extras.

## 6. Shared memory / project knowledge

Approaches evaluated: (a) long chat history (rejected by brief), (b) vector-RAG over everything, (c) **structured artifact graph + targeted retrieval**, (d) agent "memory files".

**[REC] (c) with a small amount of (d):**
- Knowledge = **typed artifacts with immutable versions and explicit links** (task → implements → mechanic spec → references → character).
- Retrieval for a run = deterministic **context assembly**: the task, its linked artifacts (approved versions), their 1-hop neighbours, the agent's own recent runs on the task, plus agent-initiated `search_knowledge` (Postgres FTS) and `read_artifact` tools. The model pulls more context on demand; we don't stuff it all in.
- Change propagation = graph traversal on links when an approved version changes → `dependency.changed` events to owners of linked open tasks and subscribed agents.
- Agent personal memory = a per-agent "working notes" artifact the agent can update (visible to its owner).
- Vector search (`pgvector`) is deferred until FTS + links measurably miss things.

## 7. GitHub integration

- **[FACT]** A **GitHub App** gives short-lived (1 h) installation tokens scoped to selected repos and permissions, has its own bot identity, and receives webhooks. This is better than personal access tokens or OAuth tokens for automation.
- **[FACT]** GitHub prevents PR authors from approving their own PRs. Branch protection / rulesets can require N approvals and passing checks.
- **[REC]** One GitHub App ("Makria Studio") installed on the game repo with permissions: contents R/W, pull requests R/W, checks R, actions R, metadata R. Agent commits are authored by the App with a `Co-authored-by:` trailer for the owning human. Ruleset on `main`: PR required, 1 approving review from a human, CI green, no force-push. Webhooks: `pull_request`, `pull_request_review`, `check_suite`, `workflow_run`, `push`.
- Builds: GitHub Actions on the game repo runs tests and the web export, then uploads an artifact; the Studio receives `workflow_run` and fetches the artifact into its own storage. GitHub Actions is free for public repos and has free minutes for private repos (verify current quota).

## 8. Isolation of agent execution

| Option | Isolation | Ops cost |
|---|---|---|
| Run tools in worker process | None — unacceptable | — |
| **Docker container per run** (non-root, no network, resource limits, read-only rootfs + workspace volume) | Good for trusted team, MVP | Low |
| gVisor (`runsc`) runtime for those containers | Stronger kernel isolation | Low-medium, drop-in |
| Firecracker microVMs / E2B / Daytona / Modal sandboxes | Strongest / managed | Medium or paid |

**[REC] Docker container per run with networking disabled.** The worker (outside the container) performs git clone/push using a short-lived App token and makes all model calls. The container only receives `exec` commands for allowlisted tools (Godot headless, gdlint, tests, file ops). The container never sees API keys or GitHub tokens. gVisor is the hardening step; managed sandboxes are the scale step. → ADR-007.

## 9. Realtime & events

- **[REC] Transactional outbox:** each mutation inserts a row into `events` in the same transaction. A dispatcher (in the Node server) (1) fans out via `pg_notify` → SSE to browsers, and (2) evaluates subscriptions → inserts inbox items for agents. No Kafka/Redis/NATS needed at this scale. The event table doubles as the audit log.
- Phase 6 multiplayer playtesting needs a real-time game server. [REC] Use Godot's own high-level multiplayer over WebSocket (web clients cannot use ENet/UDP), with a headless Godot server container. This is separate from Studio realtime.

## 10. Repository & tooling

- **[REC] Two repositories** (the brief says "separate but connected"):
  - `makria-studio` — pnpm monorepo: `apps/studio` (Next.js), `services/agent-worker` (Python, uv), `packages/contracts` (JSON Schema/Zod → generated TS + Pydantic types), `infra/` (compose, sandbox image), `docs/`.
  - `makria-game` — Godot project, CI workflows, `design/` export folder (optional).
- Tooling: pnpm, Turborepo (optional), Biome or ESLint+Prettier, Vitest + Playwright; Python: uv, ruff, mypy/pyright, pytest.

## 11. Security & infrastructure requirements (summary)

See SECURITY.md. Highlights: encrypted secrets (AES-256-GCM, master key from env/KMS); permission checks centralised in the Studio API (the worker holds only a per-run scoped token); sandbox with no network; GitHub App least privilege; prompt-injection defence (repo/docs content is untrusted data, tools are permission-gated, no secret is reachable from the model's context); audit log; budgets.

## 12. Sources

- Godot C# web export status: [Godot forum](https://forum.godotengine.org/t/is-there-an-update-on-exporting-c-projects-to-web/128821), [godot-proposals #13076](https://github.com/godotengine/godot-proposals/discussions/13076), [Godot C# basics (4.8 docs)](https://docs.godotengine.org/en/4.8/tutorials/scripting/c_sharp/c_sharp_basics.html), [GodotCon web .NET prototype](https://godotengine.org/article/live-from-godotcon-boston-web-dotnet-prototype/)
- Godot CI: [godot-ci](https://github.com/marketplace/actions/godot-ci), [firebelley/godot-export](https://github.com/firebelley/godot-export), [gdUnit4-action](https://github.com/MikeSchulze/gdUnit4-action), [gdUnit4 CI docs](https://mikeschulze.github.io/gdUnit4/faq/ci)
- Convex: [Self-hosting docs](https://docs.convex.dev/self-hosting.md), [Pricing](https://www.convex.dev/pricing), [Open source](https://convex.dev/open-source)
- Model pricing: Anthropic model table as cached 2026-11-03 (verify on the Anthropic pricing page before committing budgets).
