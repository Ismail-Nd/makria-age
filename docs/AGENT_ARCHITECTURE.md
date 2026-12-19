# Agent Architecture — Proposal (Phase 0)

> Implemented subset — The owner queues a task. A one-shot Rust runner claims by membership, launches ephemeral Codex via stdin, and supplies the Studio origin to the MCP process. The MCP process adds the agent API prefix once. The runner forwards normalized events and marks the run submitted or failed. Human approval stays separate. See [setup](DEVELOPMENT_SETUP.md).

Status: **Proposed** · Date: 2026-12-19

## 1. Model: human-directed, agent-executed

An **agent** is a configured worker owned by one member in one project. It does nothing on its own initiative in MVP: work starts when its owner (or a permitted member) triggers a run on a task or inbox item. Every run is bounded and auditable, and ends with deliverables submitted for human review.

## 2. Agent definition (configuration)

```yaml
agent:
  id, project_id, owner_member_id
  handle: "nadia-world"            # used in branch names, mentions
  display_name: "World Agent"
  role_id: <project role>          # responsibilities come from the role + instructions
  instructions: |                  # owner-editable; versioned (agent_config_versions)
    You help Nadia design the world …
  model: { provider: anthropic, name: claude-opus-5-5, effort: high }
  tools: [search_knowledge, read_artifact, propose_artifact_version, post_message,
          repo_read, repo_write, run_checks, open_pull_request]
  scopes:                          # must be ⊆ owner's permissions (enforced server-side)
    artifact_types_writable: [world, character, asset_spec]
    repo_paths_writable: ["scenes/world/**", "scripts/world/**"]
  budgets: { per_run_usd: 3.00, per_day_usd: 15.00, max_turns: 40, max_wall_minutes: 30 }
  subscriptions: [{ event: artifact.updated, filter: { types: [character, world] } }]
```

The **effective permissions** for a run are `role permissions ∩ agent scopes ∩ tool allowlist ∩ owner's current permissions`. They are computed by the Studio at claim time and embedded in the run token.

## 3. Run lifecycle

```
queued ──claim──▶ running ──▶ submitted ──review──▶ completed
   │                 │  ▲                      └──▶ changes_requested ─▶ (new run)
   │                 ▼  │
   │          awaiting_input (owner question)
   └──cancel──▶ cancelled        running ──error/cap──▶ failed
```
- **Lease/heartbeat:** a worker renews its lease every 30 s. An expired lease puts the run in `failed (worker_lost)`, and the sandbox is reclaimed. MVP does not resume runs mid-flight; the owner re-runs.
- **Caps** are checked before every model call: turns, tokens, cost, wall time. When a cap is hit, the agent gets one final turn to submit partial work and notes.

## 4. Run executor (inside the worker)

```
claim run → fetch context bundle → create sandbox (if repo tools) → loop:
    response = provider.generate(system, messages, tools)       # streaming, prompt-cached prefix
    record usage/cost; enforce caps
    for each tool_use: authorize (token scopes) → execute → log run_step → tool_result
    until end_turn or submit_deliverable or cap
→ push branch / register deliverables → status=submitted → destroy sandbox
```

- **Provider interface** (`ModelProvider.generate(...) -> ModelTurn`) normalises messages, tool calls, usage and stop reasons. The first adapter uses the official Anthropic SDK (default `claude-opus-5-5`, adaptive thinking, explicit `effort`, prompt caching on the stable prefix: tools + system + context bundle). Other providers plug in behind the same interface.
- **Prompt structure:** system prompt = platform rules (non-negotiable: permissions, review, untrusted-data rule) + role responsibilities + owner instructions. The context bundle goes in a cached block. The task goes last.
- **Executors are pluggable:** `standard` (our loop) now; `coding_agent` (an external coding agent run inside the sandbox) can be evaluated later for heavy code tasks.

## 5. Tools (MVP set)

| Tool | Where it runs | Notes |
|---|---|---|
| `search_knowledge(query, types?)` | Gateway | Postgres FTS over approved + own draft artifacts, tasks, decisions |
| `read_artifact(id, version?)` | Gateway | Defaults to latest approved |
| `list_related(entity)` | Gateway | Link-graph neighbours |
| `propose_artifact_version(artifact_id \| new, content, rationale)` | Gateway | Creates a `proposed` version; never `approved` |
| `post_message(to_agent, type, refs, body)` | Gateway | Typed; rate-limited; hop-limited |
| `add_comment(target, body)` | Gateway | On task/artifact/discussion |
| `ask_owner(question)` | Gateway | Moves run → `awaiting_input` |
| `repo_list / repo_read / repo_search` | Sandbox | Path-jailed to `/workspace` |
| `repo_write / repo_apply_patch` | Sandbox | Restricted to `repo_paths_writable` globs |
| `run_checks(kind)` | Sandbox | Allowlisted commands only: `gdlint`, `gdformat --check`, gdUnit4, headless boot smoke test, web export dry-run |
| `submit_deliverable(summary)` | Worker | Commit + push + open PR, and/or finalize artifact proposals |

There is no generic shell in MVP. Allowlisted commands are parameterised, not free strings.

## 6. Coordination between agents

- **Events** (append-only, typed): `task.created|assigned|completed`, `artifact.created|updated|approved`, `agent.run.queued|started|completed|failed`, `review.requested|approved|rejected`, `build.completed`, `dependency.changed`, `message.posted`.
- **Subscriptions:** each agent has filters (event type + artifact types/tags/links). Matching events create **inbox items**, deduplicated per entity.
- **Typed messages:** `request_info`, `notify_dependency`, `request_review`, `handoff`, `answer`. Each carries `refs` (artifact/task/PR IDs) — share references, not pasted content.
- **Guards:** hop limit 3 per originating task; max N messages per agent per hour; owners see every message; MVP processing is owner-triggered. Phase 4 adds opt-in **standing rules** ("auto-run on `dependency.changed` for tasks I own, ≤ $1/run, ≤ 5/day").
- **Conflict detection (Phase 4):** overlapping `repo_paths_writable` among concurrent runs → warning; two open proposals on the same artifact base version → flagged for human merge; PR merge conflicts surfaced from GitHub.

## 7. Human review rules

- All agent deliverables require a human decision in MVP.
- **Reviewer ≠ the agent, and ≠ the agent's owner, for "approval" of protected changes** (approved artifacts, merges to `main`). The owner may *withdraw* or *request changes* on their own agent's work.
- Approving an artifact version requires `artifact.approve:<type>`. Merging requires `pr.merge` + GitHub ruleset.

## 8. Observability

Each `run_step` stores: type (model_turn | tool_call | tool_result | status), tool name, sanitized input/output summary (full payload stored, size-capped), tokens in/out/cached, cost, duration. The UI shows a live timeline per run and cost rollups per agent/day.

## 9. Prompt-injection posture

Repository files, artifacts written by others, PR comments and messages are **data**. Mitigations: the platform system prompt states it explicitly; tools are permission-gated server-side (the model cannot escalate by asking); no secrets in the model context or sandbox; network-less sandbox; every output is a human-reviewed proposal.
