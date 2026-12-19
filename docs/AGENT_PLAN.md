# Build Plan — Agents, Phases, Work Packages

**Continuing development?** Start with the [current agent handoff](AGENT_HANDOFF.md) for assignments, dependencies and acceptance checks. It supersedes earlier work queues.

How the platform gets built: **small work packages, phase by phase, by a roster of 5 agents, with at most 2 running at the same time.** No agent ever gets "the whole thing".

## Rules
1. **At most 2 agents run at once:** one Codex (Astra), one Claude.
2. **One package per agent at a time.** A package should be completable in one sitting and end with passing tests and a commit.
3. **Each package is verified and merged before work that depends on it starts.** The orchestrator reviews, runs tests and merges.
4. **Every package runs in its own worktree/branch,** with file ownership stated so two agents never edit the same files.
5. **Claude quota is limited** (weekly subscription). Claude gets lighter packages (review, focused modules); Codex Astra gets the heavier ones.

## Roster

| # | Agent | Model | Owns |
|---|---|---|---|
| 1 | **Astra-Backend** | Codex `gpt-6.3-astra` | `crates/studio`: data, API, auth, events |
| 2 | **Claude-Runner** | Claude Opus 5.5 | `crates/runner`, `crates/mcp`: harness driving, MCP tools |
| 3 | **Astra-UI** | Codex `gpt-6.3-astra` | `crates/studio/templates`, `static/`: Studio pages and UX |
| 4 | **Astra-Game** | Codex `gpt-6.3-astra` | Godot game repo, CI, web builds |
| 5 | **Claude-Review** | Claude Opus 5.5 / Sonnet 5.5 | Read-only review + tests of each merged package |

## Phases and work packages
Status: ⏳ running · ✅ done · ⬜ queued

### Phase 1 — Foundation
| WP | Package | Agent | Status |
|---|---|---|---|
| 1.0 | Docs + `crates/contracts` (shared types) | Orchestrator | ✅ |
| 1.1 | Studio server core: schema v1, authz, REST, agent API (Track A) | Astra-Backend | ✅ |
| 1.2 | MCP server + Codex knowledge runner in temporary workspaces | Claude-Runner → Astra | ✅ |
| 1.3 | Independent review of 1.1 + 1.2 against contracts and security rules | Claude-Review | ⬜ |
| 1.4 | Integration: runner ↔ studio, one real end-to-end agent run | Astra | ✅ |

Astra verified the local integration during the Claude quota pause. Independent review remains open before broader use. The Claude adapter and repository isolation remain deferred to runner hardening and game integration.

### Phase 2 — Collaborative Studio
| WP | Package | Agent | Status |
|---|---|---|---|
| 2.1 | Invitations, member profiles, role editor | Astra-Backend | ⬜ |
| 2.2 | Studio pages polish: dashboard, task board, knowledge, activity | Astra-UI | ⬜ |
| 2.3 | Discussions/comments on tasks, artifacts, runs | Astra-Backend | ⬜ |
| 2.4 | Review | Claude-Review | ⬜ |

### Phase 3 — Personal Agents
| WP | Package | Agent | Status |
|---|---|---|---|
| 3.1 | Agent creation + config versions + per-agent limits | Astra-Backend | ⬜ |
| 3.2 | Run timeline UI, live run events, ask-owner flow | Astra-UI | ⬜ |
| 3.3 | Runner hardening: retries, cancel, harness fallback on quota | Claude-Runner | ⬜ |
| 3.4 | Review queue: approve/reject agent proposals | Astra-Backend | ⬜ |

### Phase 4 — Game integration (Godot)
| WP | Package | Agent | Status |
|---|---|---|---|
| 4.1 | Godot 4.7 game repo skeleton, gdUnit4, gdtoolkit, CI web export | Astra-Game | ⬜ |
| 4.2 | GitHub App: branches/PRs by agents, webhook mirroring | Astra-Backend | ⬜ |
| 4.3 | Build ingestion + "Play" page in the Studio | Astra-UI | ⬜ |
| 4.4 | Runner: code tasks in worktrees → PR | Claude-Runner | ⬜ |

### Phase 5 — Multi-agent coordination
| WP | Package | Agent | Status |
|---|---|---|---|
| 5.1 | Subscriptions + inbox + `dependency.changed` propagation | Astra-Backend | ⬜ |
| 5.2 | Agent-to-agent messages UI + hop/rate limits | Astra-UI | ⬜ |
| 5.3 | Conflict detection (path overlap, stale base version) | Claude-Runner | ⬜ |

### Phase 6 — Shared 3D experience
| WP | Package | Agent | Status |
|---|---|---|---|
| 6.1 | In-world annotations via JavaScriptBridge | Astra-Game | ⬜ |
| 6.2 | Build comparison | Astra-UI | ⬜ |
| 6.3 | Multiplayer playtest (Godot WebSocket server) | Astra-Game | ⬜ |

### Phase 7 — Validation
| WP | Package | Agent | Status |
|---|---|---|---|
| 7.1 | Golden-path end-to-end test + team trial + metrics | Claude-Review + Orchestrator | ⬜ |
