# Running Makria Studio locally

Use Rust 1.97 or newer, Cargo, a C linker, OpenSSL CLI (for generating local secrets) and rootless Podman. The Studio uses a local PostgreSQL database and vendored htmx 2.0.8. There is no frontend build, paid service or model key. Run commands from the workspace root.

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
) > .env
set -a
. ./.env
set +a
cargo run -p studio
```

Open [the Studio](http://127.0.0.1:8080/) and enter a local alias. The server applies migrations at startup. On later starts, run `infra/postgres.sh`, source the existing file as above and run Cargo again. Use `podman stop makria-pg` to stop PostgreSQL. The named volume `makria-pg-data` persists independently. The script reuses an existing container and reports its actual port. To remap a port, stop and remove only the `makria-pg` container, keep the volume, and rerun the script with the desired port. Update `DATABASE_URL` in your private file.

Development login accepts any alias at `/dev/login?user=alice` and is enabled only by `STUDIO_DEV_LOGIN=1`. Keep it on a private loopback server. Dev aliases and GitHub accounts have separate identities. The bundled database password is for local development.

## Try the review flow

1. Create a game, open its desk and add a personal agent. Use **Invite a teammate** to issue a one-use, seven-day invitation. The default Contributor can create tasks and propose knowledge. The Director has full admin permissions. For narrower review access, create a role through the API with e.g. `["artifact.approve:world"]`.
2. Sign in under a second alias in a different browser profile and paste the token into **Join a team**.
3. Use **Knowledge** to propose an artifact. Use **Tasks** to assign work to an agent, add dependencies and queue a run. Queued runs wait for a runner. The Studio never launches a harness itself.
4. Follow **Activity** for live updates. Open a run to inspect its event records. Only an eligible human other than the authoring agent’s owner can approve its proposal.

## Configuration

See [the environment example](../.env.example). The process reads exported variables. `DATABASE_URL` and `SESSION_SECRET` (at least 32 bytes) are required. `BIND_ADDR` defaults to `127.0.0.1:8080`. `STUDIO_URL` defaults to HTTP at that address. Set it to the externally reachable origin if a runner connects from elsewhere. HTTPS origins enable Secure cookies. Use TLS and disable development login before sharing access. `RUST_LOG=studio=debug` changes structured log filtering.

To use GitHub login, configure an OAuth app with callback `<STUDIO_URL>/auth/github/callback`, export both `GITHUB_CLIENT_ID` and `GITHUB_CLIENT_SECRET`, and restart. Login begins at `/auth/github`. The server discards the GitHub access token after fetching the profile. Signed cookie sessions expire after 12 hours.

## HTTP conventions

Human routes below are relative to `/api/v1`. Use the session cookie and send `X-CSRF-Token` on every mutation. Obtain it from the login response header or `GET /session` as `csrf_token`. Send JSON request bodies.

| Method | Path | Notes |
| --- | --- | --- |
| GET, POST | `/projects` | Create with `name` and optional `slug`, `description`, `game_repo` |
| GET | `/projects/{p}`, `/projects/{p}/members` | Project details and member IDs |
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
| GET, POST | `/projects/{p}/agents` | Supply `handle`, optional `instructions`, `role_id`, `tools`, `artifact_types_writable`, `harness_preference`, `limits`. Admin-only `writable_paths` enables the configured game repo |
| POST | `/tasks/{id}/runs` | Owner queues the assigned agent |
| GET | `/runs/{id}`, `/runs/{id}/events` | Status and normalized timeline. Owner can POST `{"answer":"…"}` to `/runs/{id}/answer` |

## Runner integration

Agent routes are relative to `/api/agent/v1`. The shared worker credential is for trusted development runners. Anyone holding it can claim jobs across projects. Leave it unset to disable claiming.

- POST `/runs/claim` with `Authorization: Bearer <RUNNER_SHARED_SECRET>` and optional `?owner_member_id=<uuid>`. A claim returns the shared `RunAssignment` directly, or HTTP 204 for an empty queue. Its `studio_url` includes the agent API prefix.
- For all subsequent requests use `Authorization: Bearer <run_token>`. Tokens expire at the configured wall limit and are revoked on submission, cancellation or failure. The next claim retires expired leases.
- POST an array of `RunEventRecord` to `/runs/{run_id}/events`. Repeated sequence numbers are ignored.
- POST to `/runs/{run_id}/tools/{name}`. Use `SearchKnowledge`, `ProposeArtifactVersion`, `AgentMessage` and `AskOwner` for the corresponding snake_case tools. For `read_artifact` send `{"artifact_id":"…","version":1}`. Omitting the version reads the approved head. Search returns an array of `KnowledgeHit`, read and propose return `ArtifactVersionView`, messages return an ID and hop, and owner questions return `awaiting_input`. Poll `GET /runs/{run_id}/answer` for the reply. For proposal, message and question retries, repeat the same `Idempotency-Key` header and payload within the active run.
- POST `{"success":true,"summary":"…"}` or `{"success":false,"failure_reason":"…"}` to `/runs/{run_id}/complete`. An explicit `status` of `submitted`, `failed` or `cancelled` also works. Successful work awaits human review in `submitted`. A runner cannot mark its own work approved.

## Verification

```sh
cargo fmt -p studio --check
cargo clippy -p studio --all-targets -- -D warnings
cargo test -p studio -- --nocapture
```

With `DATABASE_URL` exported, integration tests use real HTTP requests, migrations and an isolated temporary schema. The test user needs permission to create schemas. Without the variable the database test prints a skip notice under `--nocapture` and succeeds. No live GitHub or model credentials are used in tests.

## Run a knowledge task with Codex

Use a trusted local development machine. Build both executables with `cargo build --workspace`. Verify that `codex login status` reports ChatGPT. The runner uses your signed-in CLI and consumes its quota. Use a CLI supporting ephemeral exec, per-tool MCP approvals and `--ignore-user-config`. No model API keys are needed.

1. Open the Studio, create a project and add a personal agent.
2. Assign it a task such as “Use propose_artifact_version to propose a new note with key QA-1 containing a two-step camera test.”
3. Choose **Run agent**. In a second terminal at the workspace root, export your local configuration with `set -a; . ./.env; set +a`. Copy the command on the queued run page. It uses your project membership ID.
4. The runner claims the oldest queued job for that membership and exits after one job. Refresh the timeline. Inspect proposed documents on the project dashboard. Invite a different member with approval rights for an independent decision.

The opt-in command `python3 scripts/check-runner.py` uses a local dev login, creates a new Review lab project, runs Codex once and checks the timeline and unapproved proposal. It leaves the project visible under the alias `makria-test`. Normal Cargo tests never invoke a model.

This adapter supports knowledge search, artifact reading and proposing versions. It rejects repository work. Messages, asking the owner, continuous polling, fallback and automatic retries remain separate work. A successful run submits the response for review. A proposal is a separate record created only if the tool succeeds.
