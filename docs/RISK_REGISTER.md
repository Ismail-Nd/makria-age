# Risk Register

Scale: Likelihood (L) / Impact (I): 1 low – 3 high. Reviewed each phase.

| ID | Risk | L | I | Mitigation | Owner |
|---|---|---|---|---|---|
| R1 | **No game concept yet** → agents and team lack a vision to work against; prototype scope drifts | 3 | 3 | Owner picks concept in Sprint 1; write Vision + 1-page GDD as first approved artifacts; keep scope to one level and one mechanic | Director |
| R2 | Agent code quality in Godot is low (scene files, engine API misuse) → reviewers overwhelmed | 2 | 3 | Small scoped tasks; GDScript-only; mandatory lint + gdUnit4 + headless boot check before submit; prefer script-built scenes; measure acceptance rate | Tech Lead |
| R3 | AI cost overruns | 2 | 2 | Hard per-run/day caps; cost dashboards; prompt caching; cheaper models per agent | AI Eng |
| R4 | Prompt injection / sandbox escape | 1 | 3 | See SECURITY.md; no network sandbox; server-side tool authZ; review gate | Tech Lead |
| R5 | Over-engineering the platform before proving the golden path | 2 | 3 | Walking skeleton in Sprint 1; strict MVP cut list; no new infra without ADR | All |
| R6 | Studio work starves the actual game (meta-work trap) | 3 | 2 | Reserve ≥ 30% of capacity for game content from Sprint 2; the game is the platform's test case | Director |
| R7 | Web export limitations (WebGL2 renderer, performance, no C#) | 2 | 2 | Compatibility renderer from day 1; low-poly art direction; GDScript only | Game Dev |
| R8 | Coordination noise: too many notifications/inbox items | 2 | 2 | Deduplication, relevance filters, digest view; owner-triggered processing | AI Eng |
| R9 | Merge conflicts between concurrent agent PRs | 2 | 2 | Path scopes per agent; conflict warnings; small PRs; rebase-before-submit step | Tech Lead |
| R10 | Provider API changes / outages / model deprecations | 2 | 2 | Provider interface; model configured per agent; retries; pin SDK versions | AI Eng |
| R11 | Small team bandwidth; a 7-phase plan is long | 3 | 2 | Phases resequenced around the golden path; each sprint ships usable value | Director |
| R12 | Godot `.tscn` edits by agents corrupt scenes | 2 | 2 | Headless load validation in `run_checks`; restrict scene writes initially | Game Dev |
| R13 | Hosting long-running processes (SSE, worker, Docker) incompatible with cheap serverless hosts | 2 | 1 | Container/VM hosting chosen deliberately (ADR-004) | Tech Lead |
| R14 | Licence/terms: provider data retention, asset licences | 1 | 2 | Owner reviews provider terms; CC0/owned assets only; asset licence field in asset_spec | Director |
