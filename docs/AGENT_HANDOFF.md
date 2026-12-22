# AGE continuation guide for Makria Labs

Start with **A1**. If two people are available, the second can take **B1** in a separate checkout. Give each agent one row at a time. Use Astra for now. No previous chat is required.

## 1. Open the right project

AGE is the desktop application the team uses to build a game. The game has its own repository. The owner will select that repository in AGE. Leave it unselected until then.

For teammates with access to the [private GitHub repository](https://github.com/Ismail-Nd/makria-age), use the latest main branch.

```sh
git clone https://github.com/Ismail-Nd/makria-age.git AGE
cd AGE
git status -sb
git log -1 --oneline
```

Keep origin for GitHub clones. Skip the bundle instructions below. When authorized to share your completed package, push your own branch with `git push -u origin HEAD` and open a pull request against main for review.

If you received the bundle, put it in a folder on your own computer. From that folder run the following commands with Git installed.

```sh
git clone -b main AGE-main.bundle AGE
cd AGE
git remote remove origin
git status -sb
git log -1 --oneline
git rev-parse --verify '5aa22b9^{commit}'
```

Removing origin applies only to the new bundle clone. Its origin would point at a read-only file. If you already have the working repository, keep your remotes, inspect outstanding changes and read this guide on the latest integrated main. The bundle contains committed source and main history. Each device needs its own dependencies, credentials and configuration. No game checkout, database, private .env or installed app is supplied.

## 2. Send one of these prompts

**First agent on the Linux host**

> You are the AGE connectivity engineer. Read docs/AGENT_HANDOFF.md and perform A1 only. Inspect git status first. Work on age/a1-identity. Preserve the unified desktop and the local setup. Implement and test the first authenticated two-member flow. Report files, commands, evidence, remaining risks and commit ID. Update the handoff status and stop before the next package. Do not publish or use a real game remote.

**Second agent on the Windows machine**

> You are the AGE Windows engineer. Read docs/AGENT_HANDOFF.md and perform B1 only on age/b1-windows. Build the existing desktop source and test the actual Windows client. Work in Windows-specific files and record evidence in docs/validation/B1.md. Coordinate shared file changes with A1. Report any missing hardware or permissions honestly. Commit locally and stop. Do not publish or start another agent.

**Reusable prompt for every later assignment**

> Read docs/AGENT_HANDOFF.md on the latest integrated main. Take package [ID] only. Check its dependencies and the latest development log. Create an isolated branch, implement the smallest complete change, test success and failure cases, and record reproducible evidence in docs/validation/[ID].md. Report commit ID, changed files, tests, limitations and the next eligible package. Keep working software intact. Stop at the package boundary.

## 3. Understand the checkpoint

The last implementation commit before this guide is `5aa22b9`. Read the latest entries in [Decisions](DECISIONS.md) and [Development log](DEVELOPMENT_LOG.md). Earlier web, Python and engine proposals are historical. Follow current code and owner decisions.

- One native Tauri desktop app, Rust and React. Keep the conversation mounted, review and assets on demand, and the external IDE handoff. Follow [desktop design conventions](../desktop/README.md#design-conventions), MonoCode appearance variables and T3 Code tokens. No second web product.
- Studio uses Rust, Axum and PostgreSQL. Member roles, tasks, documents, approvals, activity, plan-to-task and a bounded knowledge runner exist. The runner cannot yet implement arbitrary game changes. Use installed signed-in harnesses. No paid AI APIs or new paid infrastructure.
- Git linking, optional owner-scoped cloning, manual push and approved one-minute sync exist. Sync operates on commits. No automatic staging, conflict resolution or force pushes. Studio data uses a shared host. Development aliases are impersonable. Keep the development service private.
- Most recent sync checks passed 127 focused frontend tests and six native tests. Two checkouts used a temporary bare Git remote. SSH forwarding was tested on loopback. Physical multi-device operation, a real GitHub push, Windows packaging and live engine control remain unverified.
- Keep upstream notices and licenses. Avoid changes to the owner's game direction, real repository publication, releases, paid services, significant new dependencies, destructive Git operations or important data deletion without owner approval.

## 4. Reproduce the baseline

Linux host agents should follow [development setup](DEVELOPMENT_SETUP.md) and [desktop setup](../desktop/README.md). Generate a private .env only on fresh installations. Never overwrite an existing one or send it to a teammate. Use an isolated test database and a disposable Git remote. Run these commands from the AGE root with desktop dependencies installed.

```sh
git status -sb
cargo test --workspace
cd desktop
npm test -- --maxWorkers=4 src/age src/app/shell/GameDesk.test.ts
npm run build
cargo test --locked -p makria-age --lib -- game_sync game_repository restricts_desktop_requests game_launch
cd ..
git diff --check
```

PostgreSQL tests can skip when DATABASE_URL is absent. On a configured Linux host, verify this separately without printing credentials.

```sh
(set -a; . ./.env; set +a; test -n "$DATABASE_URL" && cargo test -p studio --test postgres -- --nocapture)
```

Use `desktop/start.sh` after building the native binary. For a trusted Linux second client, see [the SSH guide](../desktop/README.md#use-one-studio-service-on-two-linux-devices). The optional `scripts/check-studio-tunnel.sh` requires OpenSSH, Python and a running local service on 8181. The runner smoke test creates data and consumes a harness run. Reserve it for a planned integration check.

## 5. Remaining packages in order

All packages start pending. The coordinator records verified commits in the ledger below. Run at most two agents at once on independent packages. For each phase, validate its exit checks before moving to the next.

| ID | Depends on | Work and primary files | Evidence required to finish |
|---|---|---|---|
| A1 | Baseline | Inspect existing backend OAuth and session code in crates/studio and the desktop bridge in desktop/src-tauri/src/makria.rs. Connect authenticated desktop sign-in, sign-out and invitation acceptance. Keep dev login explicitly local. | Two distinct users join one project. A third cannot read it. Deny expired sessions, reused invites and unauthorized role changes. Keep tokens out of React and logs. |
| B1 | Baseline | Build the tracked Tauri app on the Windows RTX workstation. Add Windows setup and launch scripts, prerequisite checks and local packaging instructions. Use the host API. Coordinate the connection contract with A1. | Launch on Windows, open a path with spaces, use a signed-in harness, verify the IDE handoff, restart and close cleanly. Record OS and tool versions. No public release. |
| C1 | A1, B1 | Run the two-device pilot. Use a disposable shared repository and two identities. Exercise invitations, team state, clone, review, push, receive and disconnect/reconnect. | Both machines reach the same commit and task state. Dirty files survive. Divergence pauses sync. Check protected branches, LFS, changed credentials and offline recovery. Record actual failures. |
| D1 | C1 | Extend personal instructions, owner-scoped tools, assigned-task context and agent run history in crates/studio, crates/runner and crates/mcp. | Two owners run distinct tasks through their own installed harnesses. Show context sources, cancellation, retries, timeouts and permission denials. |
| D2 | D1 | Add event subscriptions, structured dependency requests, artifact version checks, discussion threads and human escalation. | Duplicate events have no duplicate effects. Block stale work, cycles and uncontrolled agent conversations. Demonstrate a dependency handoff. |
| E1 | D2 | Add isolated per-task Git worktrees and restricted execution for approved file edits and tests. Preserve the current knowledge-only path. | Two tasks run without touching the user's checkout. Deny unapproved paths, secret access and self-approval. Review a diff and recover safely on cancellation. |
| E2 | E1 | Integrate reviewed branches, GitHub pull requests, checks, build results and human approval. Use a sandbox repository authorized for integration. | Demonstrate rejection, revision and independent approval. Failed checks block integration. Trace every change from task to commit, review and build. |
| F1 | E2 | Revisit ENGINE_PILOT.md. Validate the owner's chosen engine on the actual machines. Begin with read-only engine discovery, scene inspection and optional Blender asset inspection. | Record measured performance, editor launch and permission boundaries. Confirm engine and prototype scope with owner before changing direction. |
| F2 | F1 | Build the approved playable prototype in the separate game repo. Connect repeatable builds and an on-demand preview to AGE. | Both testers can launch the same version and identify its commit. Surface failed builds. Preserve the agent-first startup. |
| G1 | F2 | Add shared playtesting, presence, object inspection, annotations and version comparison. | Two testers join the same build, attach feedback to a scene object and create a traceable task. Verify reconnection and mismatched versions. |
| H1 | G1 | Run a real 3–5 person production cycle. Review security, accessibility, onboarding, performance, harness usage and recovery. | Record time, costs, failures, conflicts, review outcomes and team feedback. Fix blockers, retest and present a release decision to the owner. |

## 6. Return work to the coordinator

Use one branch per package from current main. Keep parallel edits disjoint. The coordinator owns shared documentation and the ledger during parallel work. Record the base commit before starting. A1 example for a fresh checkout follows.

```sh
git switch -c age/a1-identity main
git rev-parse HEAD
```

When finished, review the diff, stage only intended files, run tests and commit locally. Without a shared Git server, return an incremental bundle and the validation notes through the owner's chosen private channel. Substitute the correct branch for each assignment.

```sh
git status -sb
git log -1 --oneline
git bundle create ../AGE-A1.bundle refs/heads/age/a1-identity ^main
git bundle verify ../AGE-A1.bundle
```

The coordinator can inspect the returned commits without modifying main.

```sh
git bundle verify ../AGE-A1.bundle
git fetch ../AGE-A1.bundle refs/heads/age/a1-identity:refs/heads/review/a1
git log --oneline main..review/a1
git diff --stat main...review/a1
```

Review the actual diff, rerun relevant tests on an integration branch and resolve conflicts with the author. Integrate only after review. Update this ledger, the development log and affected docs, then prepare a new main bundle for dependent tasks. Never put credentials, .env, local profiles or a database dump in the bundle.

## Checkpoint ledger

| Package | Status | Evidence / next action |
|---|---|---|
| Desktop and repository sync | Implemented locally | 5aa22b9. See development log for test scope. |
| A1 | In review | [Evidence](validation/A1.md). Needs a real GitHub OAuth app. |
| B1 | Ready in parallel | Windows workstation required for acceptance. |
| C1 | Single-computer part in review | [Evidence](validation/C1a.md). Two physical devices still required. |
| D1 | In review | [Evidence](validation/D1.md). Needs a signed-in harness for a live run. |
| D2 | In review | [Evidence](validation/D2.md). Needs a signed-in harness for a live run. |
| E1 | In review | [Evidence](validation/E1.md). Needs a signed-in harness for a live run. |
| E2 | In review | [Evidence](validation/E2.md). Needs a sandbox GitHub repository and two signed-in accounts. |
| Others through H1 | Waiting | Follow the dependency column. |
