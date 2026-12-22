# Running AGE locally

Use Rust 1.97 or newer, Cargo, a C linker, OpenSSL CLI (for generating local secrets) and rootless Podman. The desktop client uses Tauri, React and a Rust bridge to the local Axum API and PostgreSQL. See [desktop prerequisites](../desktop/README.md) before building. Run commands from the workspace root.

## First start

On a fresh clone, create a private shell environment file once. The script starts PostgreSQL 17, waits for readiness and prints the connection string. Set `MAKRIA_PG_PORT=5433` before the first start if port 5432 is occupied.

```sh
export MAKRIA_PG_PORT=5432
umask 077
(
  set -e
  infra/postgres.sh
  echo "SESSION_SECRET=$(openssl rand -hex 32)"
  echo "RUNNER_SHARED_SECRET=$(openssl rand -hex 32)"
  echo STUDIO_DEV_LOGIN=1
  echo BIND_ADDR=127.0.0.1:8181
  echo STUDIO_URL=http://127.0.0.1:8181
) > .env
cargo build --workspace
desktop/build.sh
desktop/install-launcher.sh
desktop/start.sh
```

Select Overview in the project sidebar and enter a local alias. The server applies migrations at startup. On later starts, launch AGE from the application menu. Use `podman stop makria-pg` to stop PostgreSQL. The named volume `makria-pg-data` persists independently. The script reuses an existing container and reports its actual port. To remap a port, stop and remove only the `makria-pg` container, keep the volume, and rerun the script with the desired port. Update `DATABASE_URL` in your private file.

Development login accepts any alias at `/dev/login?user=alice` and is enabled only by `STUDIO_DEV_LOGIN=1`. Studio refuses to start with it unless `BIND_ADDR` and `STUDIO_URL` are both loopback. Dev aliases and GitHub accounts have separate identities. The bundled database password is for local development.

## Connect a checkout

See [repository setup](../desktop/README.md#link-a-game-repository). A shared GitHub identifier is optional. Test with a separate game repository and a second member who has their own checkout.

## Try the review flow

1. Create a game, open **Team & agents** and add a personal agent. Use **Invite teammate** to issue a one-use, seven-day invitation. The default Contributor can create tasks and propose knowledge. The Director has full admin permissions. For narrower review access, create a role through the API with e.g. `["artifact.approve:world"]`.
2. Sign out, enter a second alias and paste the token into **Join project**.
3. Use **Knowledge** to propose an artifact. Use **Tasks** to assign work to an agent, add dependencies and queue a run. Queued runs wait for a runner. The Studio never launches a harness itself.
4. Follow **Activity** for recent updates. Under **Team & agents**, open a run to inspect its event records. Only an eligible human other than the authoring agent’s owner can approve its proposal.

## Configuration

See [the environment example](../.env.example). The process reads exported variables. `DATABASE_URL` and `SESSION_SECRET` (at least 32 bytes) are required. `BIND_ADDR` defaults to `127.0.0.1:8080`. `STUDIO_URL` defaults to HTTP at that address. Set it to the externally reachable origin if a runner connects from elsewhere. HTTPS origins enable Secure cookies. Use TLS and disable development login before sharing access. `RUST_LOG=studio=debug` changes structured log filtering.

To offer **Sign in with GitHub** in AGE, create a GitHub OAuth app with callback `<STUDIO_URL>/auth/github/callback`, export `GITHUB_CLIENT_ID` and `GITHUB_CLIENT_SECRET`, and restart Studio. AGE opens your browser and receives the result on a loopback port. `STUDIO_URL` must be the exact address AGE uses. Write `127.0.0.1`, not `localhost`. A teammate on an SSH tunnel must use the host's port, so launch with `MAKRIA_DESKTOP_PORT=8181` instead of the tunnel's default 18181. The server discards the GitHub access token after reading the profile. Sessions expire after 12 hours and end immediately on sign-out. `GITHUB_WEB_URL` and `GITHUB_API_URL` exist for a local test provider and default to github.com.

## HTTP conventions

Human routes below are relative to `/api/v1`. Use the session cookie and send `X-CSRF-Token` on every mutation. Obtain it from the login response header or `GET /session` as `csrf_token`. Send JSON request bodies.

| Method | Path | Notes |
| --- | --- | --- |
| GET, POST | `/projects` | Create with `name` and optional `slug`, `description`, `game_repo` |
| GET | `/projects/{p}`, `/projects/{p}/members` | Project details and member IDs |
| PATCH | `/projects/{p}/repository` | Admin only. Supply both `expected` (current value) and `game_repo` (new value). Each is a GitHub owner/name or null. Stale values return 409. |
| GET, POST | `/projects/{p}/roles` | Supply `name`, `permissions` and optional `description`, `responsibilities` |
| GET, PATCH, DELETE | `/projects/{p}/roles/{role}` | Used roles cannot be deleted |
| POST | `/projects/{p}/invitations`, `/invitations/{token}/accept` | Create with `role_ids` array, then redeem once |
| GET, POST | `/projects/{p}/tasks` | Supply `title`, optional `assignee_agent_id` or `assignee_member_id` |
| GET, PATCH, DELETE | `/tasks/{id}` | Patch with status or assignment fields, use `{"unassign":true}` to clear. Tasks with run history cannot be deleted |
| POST, DELETE | `/tasks/{id}/dependencies` | POST `{"depends_on_task_id":"…"}` or DELETE with `/{dependency_id}` appended |
| GET, POST | `/projects/{p}/artifacts` | Supply `artifact_type`, `key`, `title` and optionally `content_md` |
| GET | `/artifacts/{id}`, `/projects/{p}/search?q=…` | Metadata and Postgres full-text search |
| GET, POST | `/artifacts/{id}/versions` | Supply `content_md`, optional `rationale`, `base_version`, `status` (draft or proposed) |
| GET | `/artifacts/{id}/versions/{number}` | POST to its `/propose`, `/approve` or `/reject` action |
| GET | `/projects/{p}/events?cursor=0&limit=50`, `/projects/{p}/stream` | Ascending `events` with `next_cursor`. SSE accepts `Last-Event-ID` or `?cursor=` |
| GET, POST | `/projects/{p}/agents` | Supply `handle`, optional `instructions`, `role_id`, `tools`, `artifact_types_writable`, `harness_preference`, `limits`, `subscriptions` (`task.ready`, `document.changed`). Admin-only `writable_paths` enables the configured game repo |
| GET, PATCH | `/agents/{id}` | Owner edits with `expected_version` and any of `instructions`, `tools`, `harness_preference`, `artifact_types_writable`, `limits`, `subscriptions`, `status`. Administrators can read |
| POST, DELETE | `/tasks/{id}/documents` | POST `{"artifact_id":"…"}` or DELETE with `/{artifact_id}` appended |
| GET, POST | `/tasks/{id}/comments` | The task's thread. POST `{"body":"…"}` |
| PATCH | `/tasks/{id}/discussion` | `{"closed":true}` stops agents from writing there |
| POST | `/dependency-requests/{id}/accept`, `/dependency-requests/{id}/decline` | The asked agent's owner accepts, with optional `task_id`. The asking agent's owner and administrators can also decline, with `reason` |
| POST | `/notices/{id}/dismiss` | Hide a notice about a changed document |
| POST | `/tasks/{id}/runs`, `/runs/{id}/retry` | Owner queues the assigned agent, or repeats a failed or cancelled run |
| GET | `/runs/{id}/context` | What the agent was given, opened, found and refused |
| POST, DELETE | `/projects/{p}/runner-key` | Create or remove your own runner key. The key is returned once |
| GET | `/runs/{id}`, `/runs/{id}/events` | Status and normalized timeline. Owner can POST `{"answer":"…"}`, optionally with the `question` it answers, to `/runs/{id}/answer` |

## Runner integration

Agent routes are relative to `/api/agent/v1`. A member’s runner key claims only that member’s runs. The shared worker credential is for trusted development runners. Anyone holding it can claim jobs across projects. Leave it unset to disable claiming.

- POST `/runs/claim` with a runner key or `RUNNER_SHARED_SECRET` as the bearer token and optional `?owner_member_id=<uuid>`. A claim returns the shared `RunAssignment` directly, or HTTP 204 for an empty queue. Its `studio_url` includes the agent API prefix.
- For all subsequent requests use `Authorization: Bearer <run_token>`. Tokens expire at the configured wall limit and are revoked on submission, cancellation or failure. Expired runs are retired every 15 seconds.
- POST an array of `RunEventRecord` to `/runs/{run_id}/events`. Repeated sequence numbers are ignored.
- POST to `/runs/{run_id}/tools/{name}`. Use `SearchKnowledge`, `ProposeArtifactVersion`, `AgentMessage` and `AskOwner` for the corresponding snake_case tools. For `read_artifact` send `{"artifact_id":"…","version":1}`. Omitting the version reads the approved head. Search returns an array of `KnowledgeHit`, read and propose return `ArtifactVersionView`, messages return an ID and hop, and owner questions return `awaiting_input`. Poll `GET /runs/{run_id}/answer` for the reply. For proposal, message and question retries, repeat the same `Idempotency-Key` header and payload within the active run.
- POST `{"success":true,"summary":"…"}` or `{"success":false,"failure_reason":"…"}` to `/runs/{run_id}/complete`. An explicit `status` of `submitted`, `failed` or `cancelled` also works. Successful work awaits human review in `submitted`. A runner cannot mark its own work approved.
- `GET /changes`, `GET /changes/{run_id}` and POST to its `/published`, `/checks` and `/merged` take an approved change to a merged pull request. They need a personal runner key. Use `makria-runner publish` and `makria-runner integrate`. See [E2](validation/E2.md).

## Verification

```sh
cargo fmt -p studio --check
cargo clippy -p studio --all-targets -- -D warnings
cargo test -p studio -- --nocapture
```

With `DATABASE_URL` exported, integration tests use real HTTP requests, migrations and an isolated temporary schema. The test user needs permission to create schemas. Without the variable the database test prints a skip notice under `--nocapture` and succeeds. No live GitHub or model credentials are used in tests.

## Run a knowledge task with Codex or Claude Code

Use a trusted local development machine. Build both executables with `cargo build --workspace`. Sign in to the harness first. For Codex, verify that `codex login status` reports ChatGPT. The runner uses your signed-in CLI and consumes its quota. Use a CLI supporting ephemeral exec, per-tool MCP approvals and `--ignore-user-config`. No model API keys are needed.

1. Open the Studio, create a project and add a personal agent.
2. Assign it a task such as “Use propose_artifact_version to propose a new note with key QA-1 containing a two-step camera test.”
3. Choose **Queue run**. Choose **Connect runner** under **Team & agents**, create a key and follow the two commands shown there.
4. The runner claims the oldest queued job for that membership and exits after one job. Refresh the timeline. Inspect proposed documents on the project dashboard. Invite a different member with approval rights for an independent decision.

The opt-in command `python3 scripts/check-runner.py` uses a local dev login, creates a new Review lab project, runs Codex once and checks the timeline and unapproved proposal. It leaves the project visible under the alias `makria-test`. Normal Cargo tests never invoke a model.

This adapter supports knowledge search, artifact reading and proposing versions. Repository work runs in an isolated worktree on Linux, see [runner setup](validation/E1.md#set-up-a-runner). Messages, asking the owner, continuous polling, fallback and automatic retries remain separate work. A successful run submits the response for review. A proposal is a separate record created only if the tool succeeds.

## Second device

Follow the [desktop sync guide](../desktop/README.md#sync-a-game-across-devices). Run scripts/check-studio-tunnel.sh on Linux with Studio listening on port 8181 to test loopback forwarding and cleanup. The test launches a temporary SSH server with ephemeral keys and no shell sessions.
