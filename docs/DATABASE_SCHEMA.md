# Database Schema — Draft Domain Model (Phase 0)

> The implemented schema is versioned in [migration 0001](../crates/studio/migrations/0001_studio.sql). The design below also covers future phases.

Status: **Draft**. Phase 1 turns this into Drizzle schema + migrations. PostgreSQL 16+. All tables have `id uuid pk`, `created_at`, and (where mutable) `updated_at`. Every project-scoped table carries `project_id` for authorization filtering.

## Identity & team
- `users` — managed by auth library (id, name, email, avatar, github_user_id, github_login)
- `projects` — name, slug, description, game_repo (owner/name), github_installation_id, settings jsonb
- `project_members` — project_id, user_id, status (active|removed), joined_at · unique(project_id,user_id)
- `roles` — project_id, name, description, responsibilities text, permissions text[] (from fixed vocabulary)
- `member_roles` — member_id, role_id
- `invitations` — project_id, token_hash, role_ids, expires_at, used_by, used_at

## Agents
- `agents` — project_id, owner_member_id, handle (unique per project), display_name, role_id, status (active|paused), current_config_version_id
- `agent_config_versions` — agent_id, version int, instructions, model jsonb, tools text[], scopes jsonb, budgets jsonb, subscriptions jsonb, created_by (append-only)
- `agent_runs` — project_id, agent_id, task_id?, inbox_item_id?, triggered_by_member_id, config_version_id, status, lease_owner, lease_expires_at, started_at, ended_at, failure_reason, tokens_in, tokens_out, tokens_cached, cost_usd numeric(10,4)
- `run_steps` — run_id, seq, kind, tool_name, input jsonb, output jsonb, tokens…, cost_usd, duration_ms
- `agent_inbox_items` — agent_id, source_event_id?, message_id?, status (new|seen|processing|done|dismissed), dedupe_key
- `agent_messages` — project_id, from_agent_id, to_agent_id, type, refs jsonb, body, in_reply_to?, chain_root_task_id, hop int
- `provider_credentials` — project_id, provider, ciphertext, key_version, created_by (never returned by API)

## Production
- `tasks` — project_id, key (e.g. MKR-42), title, description, acceptance_criteria, status (backlog|ready|in_progress|in_review|done|cancelled), assignee_member_id?, assignee_agent_id?, priority, created_by
- `task_dependencies` — task_id, depends_on_task_id · no cycles (checked in app via recursive CTE)
- `discussions` / `comments` — target_type (task|artifact|pr|build|run), target_id, author_member_id?, author_agent_id?, body

## Knowledge
- `artifacts` — project_id, type (vision|gdd_section|tdd_section|character|mechanic|world|level|asset_spec|adr|note), key, title, protected bool, current_approved_version_id?, owner_member_id
- `artifact_versions` — artifact_id, version int, status (draft|proposed|approved|rejected|superseded), content_md, structured jsonb, base_version_id, author_member_id?, author_agent_id?, run_id?, rationale, search tsvector (generated) · append-only
- `entity_links` — project_id, from_type, from_id, relation (implements|depends_on|references|supersedes|blocks), to_type, to_id

## Review & Git
- `deliverables` — run_id, type (artifact_version|pull_request), ref_id / pr_number, summary
- `reviews` — project_id, target_type, target_id, requested_from_member_id?, decision (pending|approved|changes_requested|rejected), reviewer_member_id, body, decided_at
- `pull_requests` — project_id, number, branch, head_sha, state, author (agent_id|member_id), task_id?, ci_status, mirrored from webhooks
- `builds` — project_id, commit_sha, pr_number?, branch, status, ci_run_id, storage_path, play_url, created_at

## Events
- `events` — id bigserial, project_id, type, actor_type (member|agent|system|github), actor_id, entity_type, entity_id, payload jsonb, occurred_at · append-only; written in the same transaction as the change; indexed (project_id, id) and (entity_type, entity_id)

## Integrity rules (enforced in DB where possible)
- `artifact_versions` and `events` are append-only (no UPDATE/DELETE grants for the app role except status transitions via controlled functions).
- Approval only via a service function that checks the reviewer is not the author agent's owner.
- `agent_runs` has at most one `running` run per agent (partial unique index) in MVP.
