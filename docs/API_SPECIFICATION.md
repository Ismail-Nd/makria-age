# API Specification — Outline (Phase 0)

> For the implemented HTTP routes and runner protocol see [development setup](DEVELOPMENT_SETUP.md). The proposal below describes broader planned capabilities.

Status: **Outline**. Phase 1 produces the OpenAPI document and shared JSON Schemas in `packages/contracts`. TS (Zod) and Python (Pydantic) types are generated from those schemas, so there is one source of truth.

## Conventions
- JSON over HTTPS; `/api/v1` for browser clients (session cookie + CSRF protection), `/api/agent/v1` for agent workers (bearer tokens).
- Errors: `{ "error": { "code": "permission_denied", "message": "...", "details": {} } }`.
- Cursor pagination: `?cursor=&limit=`.
- Idempotency: `Idempotency-Key` header on all agent-gateway writes (workers retry).

## Studio API (`/api/v1`) — resources
| Area | Endpoints (indicative) |
|---|---|
| Projects | `POST /projects`, `GET /projects/:id`, `PATCH /projects/:id` |
| Members & roles | `GET/POST /projects/:id/roles`, `POST /projects/:id/invitations`, `POST /invitations/:token/accept`, `PATCH /members/:id/roles` |
| Agents | `POST /projects/:id/agents`, `GET/PATCH /agents/:id`, `POST /agents/:id/config-versions`, `GET /agents/:id/inbox` |
| Tasks | `GET/POST /projects/:id/tasks`, `PATCH /tasks/:id`, `POST /tasks/:id/dependencies`, `POST /tasks/:id/runs` |
| Runs | `GET /runs/:id`, `GET /runs/:id/steps`, `POST /runs/:id/cancel`, `POST /runs/:id/answer` |
| Knowledge | `GET/POST /projects/:id/artifacts`, `POST /artifacts/:id/versions`, `GET /artifacts/:id/versions/:v`, `GET /projects/:id/search?q=`, `POST /links` |
| Reviews | `GET /projects/:id/reviews?mine=1`, `POST /reviews/:id/decision` |
| Discussions | `GET/POST /comments?target_type=&target_id=` |
| Builds | `GET /projects/:id/builds`, `GET /builds/:id` |
| Live updates | `GET /projects/:id/stream` (SSE: `event: <type>` + id for resume via `Last-Event-ID`) |
| Webhooks | `POST /webhooks/github` (signature-verified) |

## Agent Gateway (`/api/agent/v1`)
| Endpoint | Auth | Purpose |
|---|---|---|
| `POST /runs/claim` | worker credential | Atomically claim the next queued run; returns run + run token (short TTL, scoped) |
| `POST /runs/:id/heartbeat` | run token | Renew lease; returns `cancel_requested` flag |
| `GET /runs/:id/context` | run token | Context bundle |
| `POST /runs/:id/steps` | run token | Append step logs (batched) |
| `POST /runs/:id/tools/:name` | run token | Execute a Gateway tool (search_knowledge, read_artifact, propose_artifact_version, post_message, add_comment, ask_owner); scope-checked |
| `POST /runs/:id/git-token` | run token | Mint a GitHub installation token limited to the game repo, contents+PR write (only if the run has repo tools) |
| `POST /runs/:id/deliverables` | run token | Register PR / artifact proposals |
| `POST /runs/:id/complete` | run token | Final status + usage totals |

## Event envelope (shared contract)
```json
{ "id": 1042, "type": "artifact.updated", "project_id": "…",
  "actor": { "type": "agent", "id": "…" },
  "entity": { "type": "artifact", "id": "…" },
  "payload": { "from_version": 4, "to_version": 5, "status": "approved" },
  "occurred_at": "2026-12-19T10:00:00Z" }
```

## Agent message contract
```json
{ "type": "request_info | notify_dependency | request_review | handoff | answer",
  "to_agent": "handle", "refs": [{ "type": "artifact", "id": "…", "version": 5 }],
  "body": "markdown, ≤ 4k chars", "in_reply_to": null }
```

### Desktop readiness
GET /api/v1/ready is unauthenticated. A healthy database returns HTTP 200 with `{"service":"makria-studio","protocol":1}`. Database failure or a one-second timeout returns HTTP 503. This is a compatibility check only, never an authentication mechanism.

### Desktop snapshot

Authenticated GET /api/v1/projects/{id}/desk returns the caller's project membership and permissions, task dependencies, agents, members, roles, document versions, up to 50 recent runs and 60 recent events. It omits worker credentials and run token hashes. The server no longer serves browser pages. All changes still go through the existing permission-checked mutation routes.

## AGE native game launch

The main Tauri window calls `play_game` with `cwd` and `manifest` after confirmation. The second argument is relative to the checkout. Success means the process spawned. An unavailable engine or an invalid project returns an error. This is a local desktop operation.

## Implemented repository binding

The authenticated desk snapshot carries game_repo. PATCH /api/v1/projects/{p}/repository accepts expected and game_repo, each a nullable GitHub owner/name. Admin permission and CSRF are required. Returns game_repo on success. A changed identifier emits project.repository_changed. See [setup](DEVELOPMENT_SETUP.md).

GET /api/v1/ready also reports `sign_in`, with `github` and `dev` flags. GET /auth/github accepts an optional desktop `port` and SHA-256 `challenge`. The callback then redirects to `http://127.0.0.1:<port>/age` with that challenge as `state` and either `code` or `error`. POST /auth/desktop/token exchanges `code` and `verifier` for a session. PATCH /api/v1/projects/{p}/members/{m} replaces `role_ids`. It requires project.admin and the currently shown roles as `expected`, returns 409 if those changed or no administrator would remain, and emits member.roles_changed.
