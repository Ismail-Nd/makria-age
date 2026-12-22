//! Run lifecycle: claim → select harness → workspace → execute (streaming
//! events in batches) → commit/cleanup → complete.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use chrono::Utc;
use contracts::{HarnessKind, RunAssignment, RunEvent, RunEventRecord, RunId, RunStatus};
use mcp::Secret;
use tokio::sync::mpsc;

use crate::exec;
use crate::harness::{
    ClaudeCodeHarness, ClaudeCodeOptions, CodexHarness, CodexOptions, Harness, McpSetup, RunContext,
};
use crate::select::{self, RateLimitTracker};
use crate::studio::{ClaimRequest, RunCompletion, StudioClient};
use crate::workspace::WorkspaceManager;

#[derive(Debug, Clone)]
pub struct RunnerConfig {
    pub runner_id: String,
    pub data_dir: PathBuf,
    /// `None` runs harnesses without the Makria MCP server.
    pub mcp_binary: Option<PathBuf>,
    pub claude: ClaudeCodeOptions,
    pub codex: CodexOptions,
    /// Overrides `max_wall_minutes` (tests).
    pub wall_timeout_override: Option<Duration>,
    pub batch_size: usize,
    pub flush_interval: Duration,
}

impl RunnerConfig {
    pub fn new(runner_id: impl Into<String>, data_dir: impl Into<PathBuf>) -> Self {
        Self {
            runner_id: runner_id.into(),
            data_dir: data_dir.into(),
            mcp_binary: None,
            claude: ClaudeCodeOptions::default(),
            codex: CodexOptions::default(),
            wall_timeout_override: None,
            batch_size: 20,
            flush_interval: Duration::from_millis(500),
        }
    }
}

pub struct Runner<C> {
    client: C,
    core: Core,
}

/// Runner state that executing a run mutates, kept apart from the client so
/// the event reporter can borrow the client concurrently.
struct Core {
    config: RunnerConfig,
    workspaces: WorkspaceManager,
    tracker: RateLimitTracker,
    installed: HashMap<HarnessKind, bool>,
}

impl<C: StudioClient> Runner<C> {
    pub fn new(client: C, config: RunnerConfig) -> Self {
        let _ = std::fs::create_dir_all(&config.data_dir);
        let tracker = RateLimitTracker::load(&config.data_dir.join("rate_limits.json"));
        Self {
            client,
            core: Core {
                workspaces: WorkspaceManager::new(&config.data_dir),
                config,
                tracker,
                installed: HashMap::new(),
            },
        }
    }

    pub fn client(&self) -> &C {
        &self.client
    }

    pub fn tracker(&self) -> &RateLimitTracker {
        &self.core.tracker
    }

    pub fn harness(&self, kind: HarnessKind) -> Box<dyn Harness> {
        self.core.harness(kind)
    }

    /// Probe (once per process) whether a harness is installed.
    pub async fn is_installed(&mut self, kind: HarnessKind) -> bool {
        self.core.is_installed(kind).await
    }

    /// Installed harnesses that are not rate-limited right now.
    pub async fn available_harnesses(&mut self) -> Vec<HarnessKind> {
        let mut out = vec![];
        for kind in [HarnessKind::ClaudeCode, HarnessKind::Codex] {
            if self.core.is_installed(kind).await && !self.core.tracker.is_limited(kind, Utc::now())
            {
                out.push(kind);
            }
        }
        out
    }

    /// Claim and execute one run. Returns `Ok(false)` when the queue is empty.
    pub async fn run_once(&mut self) -> Result<bool, crate::studio::StudioError> {
        let harnesses = self.available_harnesses().await;
        let req = ClaimRequest {
            runner_id: self.core.config.runner_id.clone(),
            harnesses,
        };
        let Some(assignment) = self.client.claim(&req).await? else {
            return Ok(false);
        };
        tracing::info!(run_id = %assignment.run_id, agent = %assignment.agent_handle, "claimed run");
        let completion = self.execute_assignment(&assignment).await;
        let token = Secret::new(assignment.run_token.clone());
        if let Err(e) = self
            .client
            .complete(assignment.run_id, &token, &completion)
            .await
        {
            tracing::error!(run_id = %assignment.run_id, error = %e, "could not report completion");
        }
        Ok(true)
    }

    /// Poll forever (until `shutdown` resolves).
    pub async fn run_forever(
        &mut self,
        poll: Duration,
        shutdown: impl std::future::Future<Output = ()>,
    ) {
        tokio::pin!(shutdown);
        loop {
            let idle = match self.run_once().await {
                Ok(claimed) => !claimed,
                Err(e) => {
                    tracing::warn!(error = %e, "claim failed");
                    true
                }
            };
            if idle {
                tokio::select! {
                    _ = &mut shutdown => return,
                    _ = tokio::time::sleep(poll) => {}
                }
            }
        }
    }

    /// Execute one assignment end to end, posting its events. Never panics on
    /// harness or workspace failures: they become a `failed` completion.
    pub async fn execute_assignment(&mut self, a: &RunAssignment) -> RunCompletion {
        let token = Secret::new(a.run_token.clone());
        let (tx, rx) = mpsc::channel::<RunEvent>(256);
        let reporter = report_events(
            &self.client,
            a.run_id,
            &token,
            rx,
            self.core.config.batch_size,
            self.core.config.flush_interval,
        );
        let work = self.core.execute_inner(a, &token, tx);
        let (mut completion, event_count) = tokio::join!(work, reporter);
        completion.event_count = event_count;
        completion
    }
}

impl Core {
    fn harness(&self, kind: HarnessKind) -> Box<dyn Harness> {
        match kind {
            HarnessKind::ClaudeCode => Box::new(ClaudeCodeHarness::new(self.config.claude.clone())),
            HarnessKind::Codex => Box::new(CodexHarness::new(self.config.codex.clone())),
        }
    }

    async fn is_installed(&mut self, kind: HarnessKind) -> bool {
        if let Some(&known) = self.installed.get(&kind) {
            return known;
        }
        let h = self.harness(kind);
        let ok = select::probe_installed(h.program()).await;
        tracing::info!(?kind, installed = ok, "probed harness");
        self.installed.insert(kind, ok);
        ok
    }

    async fn execute_inner(
        &mut self,
        a: &RunAssignment,
        token: &Secret,
        tx: mpsc::Sender<RunEvent>,
    ) -> RunCompletion {
        let mut completion = RunCompletion {
            status: RunStatus::Failed,
            harness: None,
            summary: None,
            branch: None,
            commit: None,
            num_turns: None,
            duration_ms: None,
            timed_out: false,
            event_count: 0,
        };
        let fail = |summary: String| RunEvent::Finished {
            success: false,
            num_turns: None,
            duration_ms: None,
            summary: Some(summary),
        };

        // 1. Harness.
        for &kind in &a.harness_preference {
            self.is_installed(kind).await;
        }
        let installed = self.installed.clone();
        let kind = match select::select_harness(
            &a.harness_preference,
            |k| installed.get(&k).copied().unwrap_or(false),
            &self.tracker,
            Utc::now(),
        ) {
            Ok(k) => k,
            Err(e) => {
                let msg = e.to_string();
                let _ = tx.send(fail(msg.clone())).await;
                completion.summary = Some(msg);
                return completion;
            }
        };
        completion.harness = Some(kind);
        let harness = self.harness(kind);

        // 2. Workspace.
        let ws = match self.workspaces.prepare(a).await {
            Ok(ws) => ws,
            Err(e) => {
                let msg = format!("workspace setup failed: {}", token.redact(&e.to_string()));
                let _ = tx.send(fail(msg.clone())).await;
                completion.summary = Some(msg);
                return completion;
            }
        };
        completion.branch = ws.git.as_ref().map(|g| g.branch.clone());

        // 3. Execute.
        let mcp_setup = self
            .config
            .mcp_binary
            .clone()
            .map(|binary| McpSetup { binary });
        let ctx = RunContext {
            assignment: a,
            workdir: &ws.workdir,
            run_dir: &ws.run_dir,
            mcp: mcp_setup.as_ref(),
            non_git_workdir: ws.git.is_none(),
        };
        let cmd = harness.build_command(&ctx);
        let timeout = self
            .config
            .wall_timeout_override
            .unwrap_or(Duration::from_secs(
                u64::from(a.limits.max_wall_minutes.max(1)) * 60,
            ));
        let tracker = &mut self.tracker;
        let result = exec::execute(harness.as_ref(), &cmd, timeout, &[token], &tx, |ev| {
            tracker.observe(kind, ev, Utc::now());
        })
        .await;
        match result {
            Ok(out) => {
                completion.status = if out.success {
                    RunStatus::Submitted
                } else {
                    RunStatus::Failed
                };
                completion.summary = out.summary;
                completion.num_turns = out.num_turns;
                completion.duration_ms = out.duration_ms;
                completion.timed_out = out.timed_out;
                if !out.stderr_tail.trim().is_empty() && !out.success {
                    tracing::warn!(stderr = %out.stderr_tail, "harness stderr");
                }
            }
            Err(e) => {
                let msg = token.redact(&e.to_string());
                let _ = tx.send(fail(msg.clone())).await;
                completion.summary = Some(msg);
            }
        }
        drop(tx);

        // 4. Commit + cleanup.
        let message = format!(
            "Agent run {} ({})\n\n{}",
            a.run_id,
            a.agent_handle,
            completion.summary.as_deref().unwrap_or("")
        );
        match self
            .workspaces
            .finish(&ws, &a.agent_handle, message.trim())
            .await
        {
            Ok(out) => {
                completion.commit = out.commit;
            }
            Err(e) => tracing::warn!(error = %e, "workspace cleanup failed"),
        }
        completion
    }
}

/// Batch events into `RunEventRecord`s with contiguous `seq` numbers and post
/// them. Returns the number of events produced (posted or not).
pub async fn report_events<C: StudioClient>(
    client: &C,
    run_id: RunId,
    token: &Secret,
    mut rx: mpsc::Receiver<RunEvent>,
    batch_size: usize,
    flush_interval: Duration,
) -> u64 {
    let batch_size = batch_size.max(1);
    let mut seq: u64 = 0;
    let mut batch: Vec<RunEventRecord> = Vec::with_capacity(batch_size);
    let mut ticker = tokio::time::interval(flush_interval);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        let closed = tokio::select! {
            ev = rx.recv() => match ev {
                Some(event) => {
                    batch.push(RunEventRecord { run_id, seq, at: Utc::now(), event });
                    seq += 1;
                    false
                }
                None => true,
            },
            _ = ticker.tick() => false,
        };
        let due = closed
            || batch.len() >= batch_size
            || (!batch.is_empty() && ticker_due(&batch, flush_interval));
        if due && !batch.is_empty() {
            post_with_retry(client, run_id, token, &batch).await;
            batch.clear();
        }
        if closed {
            return seq;
        }
    }
}

fn ticker_due(batch: &[RunEventRecord], flush_interval: Duration) -> bool {
    let oldest = batch[0].at;
    (Utc::now() - oldest).to_std().unwrap_or_default() >= flush_interval
}

async fn post_with_retry<C: StudioClient>(
    client: &C,
    run_id: RunId,
    token: &Secret,
    batch: &[RunEventRecord],
) {
    let mut delay = Duration::from_millis(250);
    for attempt in 1..=4 {
        match client.post_events(run_id, token, batch).await {
            Ok(()) => return,
            Err(e) => {
                tracing::warn!(%run_id, attempt, error = %e, "posting events failed");
                if attempt < 4 {
                    tokio::time::sleep(delay).await;
                    delay *= 2;
                }
            }
        }
    }
    tracing::error!(%run_id, first_seq = batch[0].seq, n = batch.len(), "dropping event batch");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::tests::{TOKEN, assignment};
    use crate::studio::MockStudioClient;
    use std::sync::Arc;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("makria-{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A fake `claude` that checks it got the run token via env (not argv),
    /// edits a file, then replays the recorded fixture.
    fn fake_claude(dir: &std::path::Path, body: &str) -> PathBuf {
        let path = dir.join("fake-claude");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }

    fn config(data: &std::path::Path, program: &std::path::Path) -> RunnerConfig {
        let mut cfg = RunnerConfig::new("test-runner", data.join("runner"));
        cfg.claude.program = program.to_string_lossy().into_owned();
        cfg.codex.program = "definitely-not-installed-codex".into();
        cfg.mcp_binary = Some("/opt/makria/makria-mcp".into());
        cfg.flush_interval = Duration::from_millis(20);
        cfg.batch_size = 2;
        cfg
    }

    #[tokio::test]
    async fn claim_execute_report_end_to_end_with_fake_harness() {
        let dir = temp_dir("e2e");
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/harness/claude_code_stream.jsonl");
        let script = format!(
            r##"[ "$1" = "--version" ] && {{ echo "2.1.0"; exit 0; }}
case "$*" in *{TOKEN}*) echo "token in argv" >&2; exit 9;; esac
[ "$MAKRIA_RUN_TOKEN" = "{TOKEN}" ] || {{ echo "no token in env" >&2; exit 8; }}
echo "# World" > world.md
cat '{}'"##,
            fixture.display()
        );
        let program = fake_claude(&dir, &script);
        let src = dir.join("game");
        std::fs::create_dir_all(&src).unwrap();
        for args in [
            vec!["init", "--quiet", "-b", "main"],
            vec![
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "--quiet",
                "--allow-empty",
                "-m",
                "init",
            ],
        ] {
            assert!(
                std::process::Command::new("git")
                    .arg("-C")
                    .arg(&src)
                    .args(&args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let mut a = assignment();
        a.repo = Some(src.to_string_lossy().into_owned());
        a.harness_preference = vec![HarnessKind::Codex, HarnessKind::ClaudeCode];

        let client = Arc::new(MockStudioClient::with_runs(vec![a.clone()]));
        let mut runner = Runner::new(client.clone(), config(&dir, &program));
        assert!(runner.run_once().await.unwrap());
        assert!(!runner.run_once().await.unwrap(), "queue drained");

        let claims = client.claims.lock().unwrap().clone();
        assert_eq!(claims[0].harnesses, vec![HarnessKind::ClaudeCode]);

        let events = client.events.lock().unwrap().clone();
        let seqs: Vec<u64> = events.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, vec![0, 1, 2, 3], "contiguous seq numbers");
        assert!(events.iter().all(|e| e.run_id == a.run_id));
        assert!(matches!(
            events[0].event,
            RunEvent::Started {
                harness: HarnessKind::ClaudeCode,
                ..
            }
        ));
        assert!(matches!(
            events[3].event,
            RunEvent::Finished { success: true, .. }
        ));

        let completions = client.completions.lock().unwrap().clone();
        assert_eq!(completions.len(), 1);
        let (run_id, c) = &completions[0];
        assert_eq!(*run_id, a.run_id);
        assert_eq!(c.status, RunStatus::Submitted, "{c:?}");
        assert_eq!(c.harness, Some(HarnessKind::ClaudeCode));
        assert_eq!(c.event_count, 4);
        assert_eq!(c.branch.as_deref(), Some("agent/nadia-world/11111111"));
        assert!(c.commit.is_some(), "agent edit committed");

        // The fixture's rate-limit event (99% of the weekly window) was recorded
        // for harness selection.
        let rl = runner.tracker().get(HarnessKind::ClaudeCode).unwrap();
        assert_eq!(rl.utilization, Some(0.99));
        assert_eq!(rl.resets_at.unwrap().timestamp(), 1797879600);

        // Nothing the runner reported contains the token; it was presented as auth only.
        let reported = serde_json::to_string(&(events, completions)).unwrap();
        assert!(!reported.contains(TOKEN));
        assert!(
            client
                .tokens_seen
                .lock()
                .unwrap()
                .iter()
                .all(|t| t == TOKEN)
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn timeout_and_unavailable_harness_fail_cleanly() {
        let dir = temp_dir("fail");
        let program = fake_claude(
            &dir,
            r#"[ "$1" = "--version" ] && exit 0
echo '{"type":"system","subtype":"init","session_id":"s","model":"m"}'
sleep 30"#,
        );
        let mut cfg = config(&dir, &program);
        cfg.wall_timeout_override = Some(Duration::from_millis(300));
        let client = Arc::new(MockStudioClient::default());
        let mut runner = Runner::new(client.clone(), cfg);

        let a = assignment();
        let c = runner.execute_assignment(&a).await;
        assert_eq!(c.status, RunStatus::Failed);
        assert!(c.timed_out);
        assert!(c.summary.unwrap().contains("timed out"));
        assert_eq!(c.event_count, 2);

        let mut b = assignment();
        b.run_id = uuid::Uuid::new_v4();
        b.harness_preference = vec![HarnessKind::Codex];
        let c = runner.execute_assignment(&b).await;
        assert_eq!(c.status, RunStatus::Failed);
        assert!(c.summary.unwrap().contains("installed"));
        let events = client.events.lock().unwrap().clone();
        let last = events.iter().rfind(|e| e.run_id == b.run_id).unwrap();
        assert!(matches!(
            last.event,
            RunEvent::Finished { success: false, .. }
        ));
        assert_eq!(last.seq, 0);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
