# Security — Requirements & Threat Model (Phase 0)

> Local development boundary — The shared worker secret can claim across projects, and its owner filter does not authenticate members. Members should use their own runner key instead. Keep this server private. The runner clears inherited credentials, passes a scoped token to the harness and MCP, disables shell tools, uses a temporary read-only workspace and restricts MCP to knowledge operations. This is not container isolation. Only use trusted tasks. Assistant text is shared with the project.

Status: **Proposed** · Date: 2026-12-19

## 1. Assets
Model-provider API keys · GitHub App private key & installation tokens · game source code · design knowledge · user accounts/sessions · AI budget (financial asset) · audit log integrity.

## 2. Threats & mitigations

| Threat | Mitigation |
|---|---|
| **Prompt injection** via repo files, artifacts, comments, messages causing an agent to exfiltrate or misuse access | Untrusted-data rule in the system prompt; **server-side permission checks on every tool call** (the model cannot talk its way past them); no secrets in model context or sandbox; sandbox has **no network**; all agent outputs are reviewed proposals; tools are parameterised, with no free-form shell |
| Agent escalating beyond owner's rights | Effective scope = role ∩ agent scopes ∩ owner's current perms, computed server-side and embedded in a short-TTL run token; re-validated per call |
| Sandbox escape / host compromise | Container per run: non-root, `--network none`, read-only rootfs + workspace volume, cgroup CPU/mem/pids limits, seccomp default, no Docker socket inside; gVisor as hardening; worker host separate from Studio host in production |
| Leaked provider/GitHub credentials | Secrets encrypted at rest (AES-256-GCM, master key from env/KMS, key versioning); never returned by the API; GitHub installation tokens minted per run (≤ 1 h), never persisted; `.env` never committed; secret scanning on both repos |
| Malicious/buggy game build JS attacking the Studio | Serve builds from a **separate origin** (`play.` subdomain) in a sandboxed iframe; communicate only through `postMessage` with origin checks |
| Runaway cost (loops, agent ping-pong) | Per-run/per-day budget caps checked before each model call; hop limits and rate limits on agent messages; owner-triggered runs in MVP; cost alerts |
| Unauthorized merges / direction changes | GitHub ruleset: PR + 1 human approval + green CI; App has no admin/bypass; protected artifacts require role-based human approval; owner cannot approve their own agent's protected changes |
| Webhook spoofing | Verify `X-Hub-Signature-256`; idempotent processing by delivery ID |
| Cross-project data leakage | Every query filtered by `project_id` membership through one authorization helper; integration tests for tenant isolation |
| Session/CSRF/XSS | HttpOnly, Secure, SameSite cookies; CSRF tokens on mutations; markdown rendered with sanitization; CSP headers |
| Audit tampering | Append-only `events` table (no UPDATE/DELETE grants for the app role) |

## 3. Data handling
- Content sent to model providers: project design docs and code. **The owner must accept the provider's data-retention terms** (decision D-3).
- Do not put personal data in agent context beyond member display names/handles.

## 4. MVP security acceptance criteria
- [ ] No API route returns project data to a non-member (automated tests).
- [ ] Agent tool calls outside scope are rejected and logged (tests).
- [ ] Sandbox container verified to have no network access (test: outbound connect fails).
- [ ] Provider keys are only ever decrypted inside the worker process, and never logged.
- [ ] GitHub ruleset blocks merging an agent PR without human approval (manual check, documented).

## Local engine launch

Play runs project code with the desktop user’s permissions. The main window requests confirmation before invoking play_game. Rust validates the relative manifest against the canonical checkout, rejects external targets, and launches the installed engine directly without a shell. Only run trusted projects. This command is not offered as a runner tool.

## Local repository boundary

The native inspector accepts Git checkout roots and returns only the root and an optional GitHub slug. The shared API accepts only owner/name or null. A matching remote string is a convenience check and does not prove repository ownership or content integrity. Local storage is visible to users of the same OS profile. No repository credentials or file access are granted to the shared runner by this link.

## Automatic Git operations

Only enable automatic cloning for trusted GitHub owners. Existing local Git credentials, hooks, filters and LFS configuration apply. Auto-sync can push any committed changes on the approved branch. Configure server-side branch protection and human review. SSH forwarding authenticates a device to an SSH host. It does not authenticate development aliases within AGE. Do not expose development login to untrusted users.

## Desktop sign-in

GitHub sign-in uses the system browser. Studio returns a one-use, one-minute code to a loopback port that AGE opened. The code needs a verifier held in the Rust bridge, so a link started elsewhere cannot capture the session. The database stores only hashes. Any use of a code spends it. Sessions are rows referenced by the signed cookie. Sign-out deletes the row, which also stops copied cookies and open event streams. React receives the account ID and name, never the cookie, CSRF token, code or verifier. Invitation codes do appear in React because a person has to share them. Only administrators change member roles, and a project always keeps one administrator. An invitation works only while its creator still holds the rights it grants. Another user of the same computer could read the sign-in challenge from the process list and finish the sign-in as themselves. The browser page names the account that signed in. Development login accepts any name and is refused off loopback.

## Repository runs

Repository runs require Linux and bubblewrap and refuse to start otherwise. The harness sees its own sign-in file and the host network, but not the home directory, Studio credentials or Git metadata. Checks have no network. The runner treats everything a sandbox leaves behind as hostile and never lets Git open a repository planted there. Memory, process and disk limits are not enforced. See [E1 evidence](validation/E1.md).

## Runner keys and personal agents

A runner key claims only its member's runs. Studio stores its hash, and creating a new key replaces the old one. The key appears once in the desktop because its owner has to copy it. Anyone who holds it receives that member's queued tasks, including the attached documents and the agent's instructions. Instructions are visible to the agent's owner and to administrators. Studio enforces the tool list of the version a run started with and records refused calls. The exact task text of a run is stored and visible to project members. Replacing a key stops new claims, not a run that already started: cancel that run.

## Integrating changes

Studio holds no GitHub credentials. `makria-runner publish` and `integrate` use the member's own `gh` sign-in, and only for repositories that member's local file allows. The runner never reads the token. Studio refuses the shared runner secret for these steps, and nobody integrates a change of their own agent. The integrator's computer fetches the pull request and compares the commit, its parent and its diff with what was reviewed. Studio trusts that computer's report about checks and the merge. Protect the target branch on GitHub too: require a pull request, a review and passing checks. See [E2 evidence](validation/E2.md).

Repository runs reach the project tools through a socket. The run token stays outside the sandbox, but anything inside it can call the tools its agent is allowed to use. Calls that contain an exact copy of the harness sign-in are refused.

## Coordination between agents

Messages, requests and comments reach other agents as text in which every line is marked as data. That lowers the risk of one agent steering another, but does not remove it. Limits do not depend on the model: agents cannot accept requests, finish tasks, approve documents or start runs, and Studio stops their messages after 10 without a person. Everything written in a task's thread is visible to the whole project.
