# Product Requirements Document — Makria Game Studio

New local sessions open with the agent conversation filling the workspace. One sidebar exposes project overview, tasks, team and agents, knowledge, document reviews, activity, sessions and scenes. Shared pages, asset previews and Git review open beside the conversation on demand. Switching panels preserves unsent agent drafts. Users can preview a project image, review checkout changes without editing, and hand the checkout to an installed IDE. A launch requires a supported manifest and explicit confirmation. A member with task creation rights can review an agent plan, choose whether to share it and save an edited task in the selected game. Switching views preserves coding sessions. Existing local aliases remain development-only.

| | |
|---|---|
| Version | 0.1 (Phase 0 draft) |
| Date | 2026-12-19 |
| Status | **Draft — awaiting project-owner review** |
| Owner | Makria Labs |

Legend used throughout: **[FACT]** verified/established · **[ASSUMPTION]** believed true, needs confirmation · **[REC]** recommendation.

---

## 1. Product understanding (restated)

Makria Game Studio is a **production environment for a small team building one game**, where every human has a personal AI agent that works *for them*, inside the same shared project state.

It is two connected systems:

1. **The Studio** — a desktop-only application holding the team, roles, agents, tasks, shared knowledge (design docs, specs, decisions), discussions, reviews, activity, and the link to the game's repository and builds.
2. **The Game** — a real Godot project in its own Git repository, with its own CI, tests and playable builds. The Studio *operates on* the game; it does not contain it.

What makes it distinct from "project management + chatbot":

- **Agents are owned, scoped workers, not chat windows.** Each agent has an owner, a role, instructions, permissions, a budget and a history. It executes bounded tasks and produces *reviewable deliverables* (artifact versions, pull requests), never silent changes.
- **Shared intelligence is structured, not conversational.** The project's truth lives in versioned artifacts with types, status and relationships. Agents retrieve what's relevant to the task; they don't rely on long chat history.
- **Coordination is event-driven and controlled.** Agents learn about relevant changes through typed events and subscriptions, and talk to each other via typed messages that humans can see — not free-form agent-to-agent chatter.
- **Humans hold authority.** Approved direction can only change through human approval. Agents cannot approve their own significant work. Everything important is traceable.

**One-sentence definition:** *A studio where each team member directs a personal AI agent, and all humans and agents build one game together through shared, versioned project knowledge, controlled coordination, and human-reviewed contributions to a real Godot repository.*

## 2. Users and personas

| Persona | Needs | Typical agent use |
|---|---|---|
| Game Director / Product owner | Set and protect vision; approve direction; see overall progress | Draft GDD sections, summarise team progress, check consistency of proposals against vision |
| Technical Lead | Architecture, code quality, merge authority | Write TDD sections, review agent PRs, refactor plans |
| Gameplay / Game Developer | Implement mechanics in Godot | Implement scoped GDScript features in a sandbox, write tests, open PRs |
| World / Creative Designer | Levels, environments, look & feel, characters | Draft world/character specs, asset specs, level layout descriptions |
| AI Systems Engineer | Agent configuration, tooling, costs | Tune agent instructions/tools, analyse run logs |

[ASSUMPTION] Initial team = 3–5 people, most of whom can read code, some of whom are non-programmers. One person may hold several roles.

## 3. System capability map

```
MAKRIA GAME STUDIO
├── A. Identity & Team
│   ├── A1 Authentication (GitHub OAuth)
│   ├── A2 Project creation & settings
│   ├── A3 Invitations & membership
│   ├── A4 Configurable roles & responsibilities
│   └── A5 Permissions (role-based + agent scopes)
├── B. Production Management
│   ├── B1 Tasks (assign to human or agent; status; acceptance criteria)
│   ├── B2 Task dependencies & blocking
│   ├── B3 Discussions (threads on tasks/artifacts/PRs/builds)
│   └── B4 Activity feed & notifications
├── C. Shared Intelligence (Knowledge)
│   ├── C1 Typed artifacts (vision, GDD, TDD, character, mechanic, world, asset spec, ADR…)
│   ├── C2 Immutable versions & status (draft → proposed → approved → superseded)
│   ├── C3 Relationships (depends_on, references, implements, supersedes)
│   ├── C4 Retrieval for agents (structured links + full-text; semantic later)
│   └── C5 Change propagation (who is affected by a change)
├── D. Personal Agents
│   ├── D1 Agent identity, role, instructions, model choice
│   ├── D2 Tool & permission scopes
│   ├── D3 Execution runs (queued → running → awaiting_review → done/failed)
│   ├── D4 Run transcript, tool-call log, cost tracking, budgets
│   └── D5 Deliverables submitted for human review
├── E. Coordination
│   ├── E1 Event log (task.*, artifact.*, agent.*, review.*, build.*, dependency.*)
│   ├── E2 Subscriptions & per-agent inbox
│   ├── E3 Typed agent-to-agent messages (request, notice, handoff)
│   ├── E4 Dependency/conflict detection
│   └── E5 Loop/budget guards and human oversight
├── F. Review & Governance
│   ├── F1 Review requests (artifact versions, PRs)
│   ├── F2 Approve / request changes / reject
│   ├── F3 Protected artifacts ("approved direction")
│   └── F4 Audit trail
├── G. Game Integration
│   ├── G1 GitHub App connection to game repo
│   ├── G2 Isolated agent workspaces (container per run)
│   ├── G3 Branches & PRs by agents; PR status mirrored
│   ├── G4 CI: tests + headless web export
│   └── G5 Builds registered & playable in the Studio
└── H. Shared 3D Experience (progressive)
    ├── H1 Embedded playable build
    ├── H2 In-world annotations linked to build/scene/node
    ├── H3 Build comparison
    └── H4 Multiplayer playtest & presence
```

## 4. MVP definition

**MVP goal (from brief):** prove that a human and their personal agent can collaborate on the shared game.

**MVP success test ("the golden path"):** On a real project with ≥3 members:
1. A member creates a task ("Implement double-jump per mechanic spec M-3") and assigns it to their agent.
2. The agent retrieves the linked mechanic spec and relevant code, works in an isolated workspace, runs the game's tests, and opens a PR on the game repo.
3. CI produces a playable build of that PR for launch from the desktop studio.
4. Another human reviews the PR (the agent cannot), approves, and merges; the task closes; the activity feed shows the full chain.
5. A design-side agent, on a separate task, proposes an update to the mechanic spec; the gameplay agent's owner is notified that a spec their open task depends on changed.

### 4.1 In scope (MVP), with acceptance criteria

| # | Capability | Acceptance criteria |
|---|---|---|
| 1 | Project creation | Signed-in user can create a project with name/description; creator becomes owner. |
| 2 | Registration & invitation | Sign-in via GitHub OAuth. Owner generates an invite link (single-use, expiring); invitee joins with a role. *No outbound email in MVP.* |
| 3 | Profiles & roles | Roles are project-defined (name, description, responsibilities, permission set). A member can hold multiple roles. Seed templates provided, not hardcoded. |
| 4 | Agent creation | Each member can create exactly one personal agent per project (MVP constraint) with name, role, instructions. |
| 5 | Agent configuration | Instructions, model (from allowed list), tool scopes, budget limits per run/day are editable by the owner only. Changes are versioned. |
| 6 | Shared knowledge | Typed artifacts with immutable versions, status, links, full-text search. Approved artifacts are protected. |
| 7 | Tasks | Create/assign to member or agent; status; acceptance criteria; dependencies; links to artifacts. |
| 8 | Agent task execution | Assigned task can be started by the agent's owner; run executes asynchronously; produces artifact-version proposal or PR. |
| 9 | Activity tracking | Every run records status transitions, tool calls, inputs/outputs summaries, tokens and cost; visible live in the UI. |
| 10 | Structured agent communication | Agent can post a typed message (`request_info`, `notify_dependency`, `request_review`, `handoff`) to another agent's inbox; recipient's owner sees it; processing it requires the recipient owner's trigger (MVP). |
| 11 | GitHub integration | GitHub App installed on game repo; agent runs push branches and open PRs; PR/CI state mirrored via webhooks. |
| 12 | Human review & approval | Review queue; approve/request changes/reject for artifact versions and PRs; agents and their owners cannot approve their own agent's work. |
| 13 | Shared development repository | Separate game repo with Godot project, branch protection (1 human approval + green CI). |
| 14 | Playable prototype | Each merged main build (and each PR) produces a web export playable inside the Studio. |

### 4.2 Explicitly out of MVP

- Avatar/virtual office. (Brief agrees.)
- Multiplayer playtesting, presence, in-world annotations, build comparison (Phase 6).
- Autonomous agent-triggered runs without human trigger (beyond configured, budgeted event reactions — Phase 4).
- AI asset generation (images, 3D models, audio). [REC] Defer; text/code first.
- Email/Slack notifications, mobile UI, billing, multi-project org management beyond basic.
- Semantic/vector search (add when FTS + links prove insufficient).

## 5. Functional requirements (summary)

- **FR-AUTH:** GitHub OAuth sign-in; session cookies; per-project membership required for all project data.
- **FR-ROLE:** Roles carry a permission set from a fixed permission vocabulary (e.g. `task.create`, `artifact.approve:<type>`, `pr.merge`, `agent.configure.own`). Role *names* are free-form.
- **FR-AGENT:** Agent = (owner, project, name, role, instructions, model, tools, permission scopes ⊆ owner's permissions, budget). An agent can never exceed its owner's permissions.
- **FR-RUN:** Run lifecycle: `queued → running → (awaiting_input) → submitted → completed | failed | cancelled`. Hard caps: max turns, max tokens, max wall time, max cost.
- **FR-KNOW:** Artifact versions are append-only. Status transitions to `approved` require a human with `artifact.approve:<type>`. Agents may only create `draft`/`proposed` versions.
- **FR-EVENT:** All domain mutations emit an event to an append-only event log in the same DB transaction.
- **FR-REVIEW:** A review links a deliverable (artifact version or PR) to a reviewer decision; self-approval (by the agent or by the agent's owner for "significant" work) is blocked server-side.
- **FR-GIT:** Agent code changes land only via PR from a branch named `agent/<agent-handle>/<task-key>`.
- **FR-BUILD:** CI build artifacts are registered with commit SHA, PR number, status and a playable URL.

## 6. Non-functional requirements

| Area | Requirement |
|---|---|
| Security | Secrets encrypted at rest; agent sandboxes have no network and no host access; least-privilege GitHub tokens; full audit trail. See SECURITY.md. |
| Cost control | Per-run and per-agent daily budget caps enforced before each model call; cost visible per run, agent, project. |
| Reliability | Runs are resumable or cleanly failed after worker crash; no orphaned "running" states (lease/heartbeat). |
| Performance | UI interactions < 300 ms p95 for 5 concurrent users; live updates < 2 s. |
| Scale target | Designed for 3–5, must not require re-architecture up to ~50 users / ~20 concurrent runs. |
| Portability | Runs locally with `docker compose up`; no vendor lock-in for model provider. |
| Observability | Structured logs; run traces; error reporting. |

## 7. Ambiguities and open questions

| # | Ambiguity | Why it matters | Proposed default |
|---|---|---|---|
| Q1 | **What game are we building?** Genre, 2D/3D, scope, platform. | MVP item 14 and Phase 6 depend on it; agents need a vision artifact to work against. | Small 3D web-playable game (one level, one core mechanic). Owner chooses concept. |
| Q2 | Who pays for AI usage — one studio key or each member's own key (BYOK)? | Security model, budgets, UX. | Studio-level key per project, encrypted; BYOK later. |
| Q3 | Hosting & budget ceiling for infra and AI. | Determines stack choices (managed vs self-hosted). | Local-first; one small VPS/container host (~$10–40/mo) for team use; AI budget set by owner. |
| Q4 | Which model provider(s) first? | Adapter priority. | Anthropic first (Claude Opus 5.5 default, cheaper models configurable), interface for others. |
| Q5 | What does "significant contribution" mean (needs human review)? | Approval rules. | *Everything* an agent produces needs human review in MVP; relax per type later. |
| Q6 | Can agents react to events autonomously, or only when their owner triggers them? | Cost & control. | MVP: owner-triggered only; Phase 4: opt-in standing rules with budgets. |
| Q7 | Where do design docs live canonically — Studio DB or game repo? | Single source of truth. | Studio DB is canonical for design knowledge; code/assets canonical in Git. Optional export of approved docs to `game/design/` later. |
| Q8 | Is the Studio itself open source / will it be used by other teams? | Multi-tenancy, licensing. | Single-tenant internal tool for now; multi-project data model from day 1. |
| Q9 | Game asset pipeline (art source files, LFS). | Repo size, tooling. | Git LFS for binary assets in game repo; placeholder/CC0 assets in MVP. |
| Q10 | Desktop playtesting vs web-only. | Build targets. | Web export is the Studio's playable target; desktop exports optional. |

## 8. Assumptions

- [ASSUMPTION] Team members have GitHub accounts and the project will live in a GitHub organization the owner controls.
- [ASSUMPTION] The team accepts GDScript (not C#) for the game, because Godot 4.x C# projects cannot be exported to the web in official releases (see RESEARCH_REPORT.md §4).
- [ASSUMPTION] English-language UI and agent prompts initially.
- [ASSUMPTION] Agents primarily produce text (docs/specs) and code; no generative-art in MVP.
- [ASSUMPTION] Team works asynchronously; realtime collaboration (co-editing) is not required in MVP — live *updates* are.

## 9. Success metrics (for Phase 7 validation)

- % of agent runs producing an accepted deliverable without rework (target ≥ 50% in MVP).
- Median human review time per agent deliverable.
- AI cost per accepted deliverable.
- Number of cross-agent dependency notices that led to action.
- Playable build available within 15 min of merge.

## Project repository acceptance

A member can link, replace, reopen and forget a local Git checkout per project. Invalid roots or conflicting GitHub origins leave the existing link intact. Only admins may change the team repository. Local folder paths stay off the repository API.

## Device sync acceptance

A member can clone and open a shared game, opt into further clones for the same owner, receive commits and publish an approved branch. Background sync must preserve unsaved work and stop on divergent history. A second Linux client can use a shared Studio service without a separate local database.
