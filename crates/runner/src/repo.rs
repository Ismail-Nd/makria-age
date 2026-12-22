//! Repository assignments: isolated worktree, sandboxed harness, verified change, local checks.
use crate::{
    Outcome, Result, Run,
    config::{Check, Local, Repository},
    normalize,
    sandbox::{self, HOME, Sandbox},
    workspace::{State, Workspace},
};
use contracts::{
    HarnessKind, RunAssignment, RunEvent,
    change::{ChangeSubmission, CheckResult, CheckStatus, MAX_CHECK_OUTPUT, looks_secret},
};
use mcp::Secret;
use reqwest::StatusCode;
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader},
    signal::unix::{SignalKind, signal},
    time::{sleep, timeout},
};

const MAX_TRANSCRIPT: u64 = 64 << 20;
const REVOKED: &str = "run cancelled";

pub fn needs_repository(job: &RunAssignment) -> bool {
    job.repo.is_some() || !job.writable_paths.is_empty()
}

pub async fn execute(run: &mut Run<'_>, local: &Local, budget: Duration) -> Result<String> {
    let id = run.job.run_id;
    let state = State::open(&local.state_dir()?)?;
    state.recover().await?;
    let (mut term, mut int) = (
        signal(SignalKind::terminate())?,
        signal(SignalKind::interrupt())?,
    );
    let budget = local
        .max_run_seconds
        .map_or(budget, |s| budget.min(Duration::from_secs(s)));
    let revoked = revoked(run);
    // Dropping the work future kills its sandbox. `settle` then waits until it is gone.
    let result = tokio::select! {
        r = work(run, &state, local) => r,
        _ = revoked => Err(REVOKED.into()),
        _ = sleep(budget) => Err("run timed out".into()),
        _ = term.recv() => Err("the runner was stopped".into()),
        _ = int.recv() => Err("the runner was stopped".into()),
    };
    // A report can notice the cancellation before the poll does.
    let result = result.map_err(|e| {
        let status = e.downcast_ref::<reqwest::Error>().and_then(|e| e.status());
        if status == Some(StatusCode::UNAUTHORIZED) {
            REVOKED.into()
        } else {
            e
        }
    });
    let reason = result.as_ref().err().map(|e| e.to_string());
    run.revoked = reason.as_deref() == Some(REVOKED);
    if let Err(error) = state.settle(id, reason.as_deref()).await {
        // Recovery repeats this on the next start.
        eprintln!("Cleanup incomplete: {error}");
    }
    result
}

/// Resolves when the Studio no longer accepts this run's token.
fn revoked(run: &Run<'_>) -> impl Future<Output = ()> + use<> {
    let request = run
        .http
        .get(format!("{}/answer", run.url))
        .bearer_auth(&run.job.run_token);
    async move {
        loop {
            sleep(Duration::from_secs(1)).await;
            let Some(request) = request.try_clone() else {
                continue;
            };
            if let Ok(response) = request.send().await
                && matches!(
                    response.status(),
                    StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
                )
            {
                return;
            }
        }
    }
}

async fn work(run: &mut Run<'_>, state: &State, local: &Local) -> Result<String> {
    let job = run.job;
    let slug = job.repo.as_deref().ok_or("no repository is linked")?;
    if job.writable_paths.is_empty() {
        return Err("no writable paths are approved".into());
    }
    let repo = local
        .repository(slug)
        .ok_or("this repository is not configured on this runner")?;
    sandbox::probe().await?;
    let harness = Harness::select(job, local)?;
    let read_only = read_only(repo, &harness, state)?;
    let mut work = state
        .prepare(job.run_id, slug, &repo.checkout, &repo.base)
        .await?;
    let mut secrets = harness.secrets();
    secrets.push(job.run_token.clone());
    let summary = {
        let sandbox = Sandbox {
            work: &work.path,
            run_dir: &work.run_dir,
            writable: work.writable(&job.writable_paths)?,
            masked: &work.masked,
            read_only: read_only.clone(),
            credentials: harness.credentials.clone(),
            network: true,
        };
        converse(run, &harness, &sandbox, &secrets).await?
    };
    // No process of the harness is left, so the worktree can no longer change.
    let changes = work.changes(&job.writable_paths).await?;
    secrets.extend(harness.secrets());
    if work.contains(&changes, &secrets)? {
        return Err("the change contains a credential".into());
    }
    let mut change = ChangeSubmission {
        repo: slug.into(),
        branch: work.branch.clone(),
        base_commit: work.base.clone(),
        head_commit: "0".repeat(work.base.len()),
        files: changes.files.clone(),
        diff: changes.diff.clone(),
        checks: vec![],
    };
    change.validate(&job.writable_paths)?;
    let message = format!(
        "Changes by @{}\n\nAGE-Run: {}\n",
        job.agent_handle, job.run_id
    );
    change.head_commit = state.commit(&mut work, &changes, &message).await?;
    for check in &repo.checks {
        work.restore().await?;
        let result = verify(check, &work, &read_only).await?;
        eprintln!("Check {}: {}", result.name, json!(result.status));
        change.checks.push(result);
    }
    submit(run, &change).await?;
    state.submitted(&mut work)?;
    match change
        .checks
        .iter()
        .find(|c| c.status != CheckStatus::Passed)
    {
        Some(check) => Err(format!("check \"{}\" did not pass", check.name).into()),
        None => Ok(summary),
    }
}

/// The Studio treats an identical retry as the same submission.
async fn submit(run: &Run<'_>, change: &ChangeSubmission) -> Result<()> {
    for attempt in 1.. {
        let response = run
            .http
            .post(format!("{}/change", run.url))
            .bearer_auth(&run.job.run_token)
            .json(change)
            .send()
            .await;
        match response {
            Ok(r) if r.status().is_success() => return Ok(()),
            Ok(r) if r.status() == StatusCode::UNAUTHORIZED => return Err(REVOKED.into()),
            Ok(r) if r.status().is_client_error() => {
                return Err(format!("the Studio refused the change ({})", r.status()).into());
            }
            _ if attempt == 4 => return Err("could not submit the change".into()),
            _ => sleep(Duration::from_secs(attempt)).await,
        }
    }
    unreachable!()
}

/// Directories shown in the sandbox must not expose the home directory or the runner's own files.
fn read_only(repo: &Repository, harness: &Harness, state: &State) -> Result<Vec<PathBuf>> {
    let home = env::var_os("HOME").and_then(|h| Path::new(&h).canonicalize().ok());
    repo.read_only
        .iter()
        .chain(&harness.program)
        .map(|dir| {
            let dir = dir
                .canonicalize()
                .map_err(|_| "a read_only path is missing")?;
            if home.as_ref().is_some_and(|h| h.starts_with(&dir)) || state.root().starts_with(&dir)
            {
                return Err("read_only must not include the home or runner directory".into());
            }
            Ok(dir)
        })
        .collect()
}

struct Harness {
    kind: HarnessKind,
    executable: PathBuf,
    /// What the sandbox needs to see to start it: the file, or an npm prefix.
    program: Option<PathBuf>,
    credentials: Vec<(PathBuf, String)>,
}
impl Harness {
    /// The first preferred harness that is installed and signed in here.
    fn select(job: &RunAssignment, local: &Local) -> Result<Self> {
        for kind in &job.harness_preference {
            let (name, variable, dir, file) = match kind {
                HarnessKind::Codex => ("codex", "CODEX_HOME", ".codex", "auth.json"),
                HarnessKind::ClaudeCode => (
                    "claude",
                    "CLAUDE_CONFIG_DIR",
                    ".claude",
                    ".credentials.json",
                ),
            };
            let Some(executable) = local
                .harness
                .get(kind)
                .cloned()
                .or_else(|| sandbox::find(name))
                .and_then(|p| p.canonicalize().ok())
            else {
                continue;
            };
            let home = env::var_os(variable)
                .map(PathBuf::from)
                .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(dir)));
            let Some(login) = home.and_then(|h| h.join(file).canonicalize().ok()) else {
                continue;
            };
            let program = if executable.starts_with("/usr") {
                None
            } else {
                let path = executable.to_str().ok_or("harness path is not UTF-8")?;
                Some(match path.split_once("/lib/node_modules/") {
                    Some((prefix, _)) => prefix.into(),
                    None => executable.clone(),
                })
            };
            return Ok(Self {
                kind: *kind,
                executable,
                program,
                credentials: vec![(login, format!("{HOME}/{dir}/{file}"))],
            });
        }
        Err("no signed-in harness is available on this runner".into())
    }

    /// Token values from the sign-in files, to recognize them in anything that leaves here.
    fn secrets(&self) -> Vec<String> {
        fn collect(v: &Value, out: &mut Vec<String>) {
            match v {
                Value::String(s) if s.len() >= 20 => out.push(s.clone()),
                Value::Array(items) => items.iter().for_each(|v| collect(v, out)),
                Value::Object(items) => items.values().for_each(|v| collect(v, out)),
                _ => {}
            }
        }
        let mut out = vec![];
        for (path, _) in &self.credentials {
            if let Some(v) = fs::read(path)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
            {
                collect(&v, &mut out);
            }
        }
        out
    }

    // Neither harness gets the run token or the MCP server: a model that could reach the
    // Studio could submit a change that skipped the checks here.
    fn arguments(&self) -> Vec<String> {
        let args: &[&str] = match self.kind {
            HarnessKind::Codex => &[
                "exec",
                "--json",
                "--ephemeral",
                "--ignore-user-config",
                "--ignore-rules",
                "--skip-git-repo-check",
                "--sandbox",
                "workspace-write",
                "--disable",
                "multi_agent",
                "-c",
                "sandbox_workspace_write.network_access=false",
                "-c",
                "web_search=\"disabled\"",
                "-c",
                "forced_login_method=\"chatgpt\"",
                "-",
            ],
            // File tools only: no shell, so nothing the model writes can run or use the network.
            HarnessKind::ClaudeCode => &[
                "-p",
                "--output-format",
                "stream-json",
                "--verbose",
                "--restricted",
                "--strict-mcp-config",
                "--no-session-persistence",
                "--permission-mode",
                "acceptEdits",
                "--tools",
                "Read,Edit,Write,Glob,Grep",
            ],
        };
        std::iter::once(self.executable.display().to_string())
            .chain(args.iter().map(|a| a.to_string()))
            .collect()
    }
}

async fn converse(
    run: &mut Run<'_>,
    harness: &Harness,
    sandbox: &Sandbox<'_>,
    secrets: &[String],
) -> Result<String> {
    let job = run.job;
    let mut child = sandbox
        .command(&harness.arguments())?
        .stdin(std::process::Stdio::piped())
        .spawn()?;
    let prompt = format!(
        "Work in the current directory, a private copy of the game repository. You may change only files matching these patterns:\n{}\nAny other change discards all of your work. Do not create symlinks, credentials or Git, CI and tool configuration. Do not commit. There is no network. Checks run after you finish. End with a short summary and report any failure honestly.\n{}\nTask:\n{}",
        job.writable_paths.join("\n"),
        job.system_prompt,
        job.prompt
    );
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap().take(MAX_TRANSCRIPT);
    let feed = async move {
        let _ = stdin.write_all(prompt.as_bytes()).await;
    };
    let token = Secret::new(&job.run_token);
    let follow = async {
        let mut lines = BufReader::new(stdout).lines();
        let mut outcome = Outcome::default();
        let mut turns = 0;
        while let Some(line) = lines.next_line().await? {
            if line.trim().is_empty() {
                continue;
            }
            let v: Value = serde_json::from_str(&line).map_err(|_| "unreadable harness output")?;
            let events = match harness.kind {
                HarnessKind::Codex => codex(&v, &token, &mut outcome, &mut turns)?,
                HarnessKind::ClaudeCode => claude(&v, &mut outcome, &mut turns)?,
            };
            if turns > job.limits.max_turns {
                return Err("turn limit exceeded".into());
            }
            for event in events {
                run.event(scrub(event, secrets)).await?;
            }
        }
        Ok::<_, Box<dyn std::error::Error>>(outcome)
    };
    let (_, outcome) = tokio::join!(feed, follow);
    let outcome = outcome?;
    let status = child.wait().await?;
    sandbox::gone(sandbox.run_dir).await?;
    if !status.success() || !outcome.completed || outcome.summary.trim().is_empty() {
        return Err("the harness exited without a complete response".into());
    }
    Ok(redact(&outcome.summary, secrets))
}

/// A tool that failed along the way is normal here. The change and its checks decide.
fn codex(
    v: &Value,
    token: &Secret,
    outcome: &mut Outcome,
    turns: &mut u32,
) -> Result<Vec<RunEvent>> {
    match v["type"].as_str().unwrap_or_default() {
        "turn.started" => {
            outcome.completed = false;
            *turns += 1;
        }
        "turn.completed" => outcome.completed = true,
        "turn.failed" | "error" => return Err("Codex reported an error".into()),
        _ => {}
    }
    let item = &v["item"];
    let id = item["id"].as_str().map(str::to_owned);
    let name = item["type"].as_str().unwrap_or_default();
    // Commands and output stay local, like tool arguments in knowledge runs.
    let event = match (v["type"].as_str(), name) {
        (Some("item.started"), "command_execution" | "file_change") => Some(RunEvent::ToolCall {
            id,
            name: name.into(),
            input: Value::Null,
        }),
        (Some("item.completed"), "command_execution" | "file_change") => {
            Some(RunEvent::ToolResult {
                id,
                is_error: item["status"] != "completed",
                summary: name.into(),
            })
        }
        _ => normalize(v, token),
    };
    if let Some(event) = &event {
        outcome.record(event, v);
    }
    Ok(event.into_iter().collect())
}

fn claude(v: &Value, outcome: &mut Outcome, turns: &mut u32) -> Result<Vec<RunEvent>> {
    let text = |v: &Value| v.as_str().map(str::to_owned);
    match v["type"].as_str().unwrap_or_default() {
        "system" if v["subtype"] == "init" => {
            // Subscription logins only. A key would bill the member.
            if v["apiKeySource"].as_str().is_some_and(|s| s != "none") {
                return Err("the harness uses an API key instead of a signed-in account".into());
            }
            return Ok(vec![RunEvent::Started {
                harness: HarnessKind::ClaudeCode,
                session_id: text(&v["session_id"]),
                model: text(&v["model"]),
            }]);
        }
        "result" => {
            if v["subtype"] != "success" || v["is_error"] != false {
                return Err("Claude Code reported an error".into());
            }
            outcome.completed = true;
            if let Some(summary) = v["result"].as_str() {
                outcome.summary = summary.into();
            }
            return Ok(vec![]);
        }
        "assistant" => *turns += 1,
        "user" => {}
        _ => return Ok(vec![]),
    }
    let blocks = v["message"]["content"].as_array();
    Ok(blocks
        .into_iter()
        .flatten()
        .filter_map(|block| match block["type"].as_str()? {
            "text" => Some(RunEvent::AssistantText {
                text: text(&block["text"])?,
            }),
            "tool_use" => Some(RunEvent::ToolCall {
                id: text(&block["id"]),
                name: text(&block["name"])?,
                input: Value::Null,
            }),
            "tool_result" => Some(RunEvent::ToolResult {
                id: text(&block["tool_use_id"]),
                is_error: block["is_error"] == true,
                summary: String::new(),
            }),
            _ => None,
        })
        .collect())
}

fn redact(text: &str, secrets: &[String]) -> String {
    let mut text = text.replace('\0', "");
    for secret in secrets.iter().filter(|s| !s.is_empty()) {
        text = text.replace(secret, mcp::secret::REDACTED);
    }
    text.chars().take(8000).collect()
}

fn scrub(event: RunEvent, secrets: &[String]) -> RunEvent {
    match event {
        RunEvent::AssistantText { text } => RunEvent::AssistantText {
            text: redact(&text, secrets),
        },
        event => event,
    }
}

/// Run one check from the local configuration, without network, credentials or Git metadata.
async fn verify(check: &Check, work: &Workspace, read_only: &[PathBuf]) -> Result<CheckResult> {
    let sandbox = Sandbox {
        work: &work.path,
        run_dir: &work.run_dir,
        writable: vec![PathBuf::new()],
        masked: &work.masked,
        read_only: read_only.to_vec(),
        credentials: vec![],
        network: false,
    };
    let start = Instant::now();
    let mut child = sandbox
        .command(&check.command)?
        .stderr(std::process::Stdio::piped())
        .spawn()?;
    let (mut stdout, mut stderr) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let (mut out, mut err) = (vec![], vec![]);
    let finished = timeout(Duration::from_secs(check.timeout_seconds), async {
        let (a, b, status) = tokio::join!(
            tail(&mut stdout, &mut out),
            tail(&mut stderr, &mut err),
            child.wait()
        );
        a.and(b).and(status)
    })
    .await;
    let (status, exit_code) = match finished {
        Ok(status) => match status?.code() {
            Some(0) => (CheckStatus::Passed, Some(0)),
            code => (CheckStatus::Failed, code),
        },
        Err(_) => {
            child.kill().await?;
            (CheckStatus::TimedOut, None)
        }
    };
    sandbox::gone(&work.run_dir).await?;
    let clean = |bytes: &[u8]| String::from_utf8_lossy(bytes).replace('\0', "");
    let (out, err) = (clean(&out), clean(&err));
    let mut output = match work.masked.len() {
        0 => String::new(),
        n => format!("[{n} credential-like files of this commit were empty during the check]\n"),
    };
    if out.lines().chain(err.lines()).any(looks_secret) {
        output += "[output withheld: it appears to contain a credential]";
    } else {
        // Each stream keeps its end, and at least half of the space if it needs that much.
        let space = MAX_CHECK_OUTPUT - output.len();
        output += last(&out, space - err.len().min(space / 2));
        let space = MAX_CHECK_OUTPUT - output.len();
        output += last(&err, space);
    }
    Ok(CheckResult {
        name: check.name.clone(),
        status,
        exit_code,
        duration_ms: start.elapsed().as_millis() as u64,
        output,
    })
}

fn last(text: &str, bytes: usize) -> &str {
    let mut at = text.len().saturating_sub(bytes);
    while !text.is_char_boundary(at) {
        at += 1;
    }
    &text[at..]
}

/// Read everything but keep only the end, where test runners print their verdict.
async fn tail(stream: &mut (impl AsyncRead + Unpin), kept: &mut Vec<u8>) -> std::io::Result<()> {
    let mut chunk = [0; 8192];
    loop {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        kept.extend_from_slice(&chunk[..n]);
        if kept.len() > MAX_CHECK_OUTPUT {
            kept.drain(..kept.len() - MAX_CHECK_OUTPUT / 2);
        }
    }
}
