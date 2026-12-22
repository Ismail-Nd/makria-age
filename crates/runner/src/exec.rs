//! Spawn a harness, stream its stdout through the parser, enforce the wall
//! clock limit, and guarantee exactly one `RunEvent::Finished`.

use std::collections::VecDeque;
use std::time::Duration;

use contracts::RunEvent;
use mcp::Secret;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::sync::mpsc;

use crate::harness::{Harness, HarnessCommand};

const STDERR_TAIL_BYTES: usize = 4096;
const DRAIN_AFTER_EXIT: Duration = Duration::from_secs(2);

/// SIGKILL the harness's process group (it is spawned as a group leader).
async fn kill_process_group(pid: Option<u32>) {
    #[cfg(unix)]
    if let Some(pid) = pid {
        let _ = tokio::process::Command::new("kill")
            .args(["-KILL", "--", &format!("-{pid}")])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .await;
    }
    #[cfg(not(unix))]
    let _ = pid;
}

/// How the harness process ended.
#[derive(Debug, Clone, PartialEq)]
pub struct ExecOutcome {
    pub success: bool,
    pub summary: Option<String>,
    pub num_turns: Option<u32>,
    pub duration_ms: Option<u64>,
    pub timed_out: bool,
    pub exit_code: Option<i32>,
    /// Last few KB of stderr, with secrets redacted.
    pub stderr_tail: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ExecError {
    #[error("could not write {path}: {source}")]
    WriteFile {
        path: String,
        source: std::io::Error,
    },
    #[error("could not start {program}: {source}")]
    Spawn {
        program: String,
        source: std::io::Error,
    },
}

/// Run `cmd`, sending normalized events to `tx` (and to `observe`) as they
/// arrive. The last event sent is always a `Finished`.
pub async fn execute(
    harness: &dyn Harness,
    cmd: &HarnessCommand,
    timeout: Duration,
    redact: &[&Secret],
    tx: &mpsc::Sender<RunEvent>,
    mut observe: impl FnMut(&RunEvent),
) -> Result<ExecOutcome, ExecError> {
    for (path, content) in &cmd.files {
        write_private(path, content)
            .await
            .map_err(|source| ExecError::WriteFile {
                path: path.display().to_string(),
                source,
            })?;
    }
    tracing::info!(program = %cmd.program, cwd = %cmd.cwd.display(), "starting harness");
    let mut child = cmd.to_tokio().spawn().map_err(|source| ExecError::Spawn {
        program: cmd.program.clone(),
        source,
    })?;
    let stdout = child.stdout.take().expect("stdout piped");
    let stderr = child.stderr.take().expect("stderr piped");
    let stderr_task = tokio::spawn(read_tail(stderr));

    let pid = child.id();
    let deadline = tokio::time::Instant::now() + timeout;
    // Once the harness itself exits, give its output a moment to drain;
    // grandchildren (MCP servers, shells) may keep the pipe open forever.
    let mut stop_at = deadline;
    let mut status: Option<std::process::ExitStatus> = None;
    let mut lines = BufReader::new(stdout).lines();
    let mut finished: Option<RunEvent> = None;
    let mut last_text: Option<String> = None;
    let mut timed_out = false;

    let mut emit = |ev: RunEvent, finished: &mut Option<RunEvent>| {
        observe(&ev);
        if matches!(ev, RunEvent::Finished { .. }) {
            *finished = Some(ev.clone());
        }
        ev
    };

    loop {
        tokio::select! {
            line = lines.next_line() => match line {
                Ok(Some(line)) => {
                    for ev in harness.parse_line(&line) {
                        let ev = match ev {
                            RunEvent::AssistantText { ref text } => {
                                last_text = Some(text.clone());
                                ev
                            }
                            RunEvent::Finished { success, num_turns, duration_ms, summary: None } => {
                                RunEvent::Finished { success, num_turns, duration_ms, summary: last_text.clone() }
                            }
                            other => other,
                        };
                        if finished.is_some() && matches!(ev, RunEvent::Finished { .. }) {
                            continue; // only one Finished per run
                        }
                        let ev = emit(ev, &mut finished);
                        // Receiver gone means the reporter died; keep draining.
                        let _ = tx.send(ev).await;
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    tracing::warn!(error = %e, "error reading harness stdout");
                    break;
                }
            },
            exit = child.wait(), if status.is_none() => {
                match exit {
                    Ok(s) => status = Some(s),
                    Err(e) => tracing::warn!(error = %e, "error waiting for harness"),
                }
                stop_at = deadline.min(tokio::time::Instant::now() + DRAIN_AFTER_EXIT);
                if status.is_none() {
                    break;
                }
            }
            _ = tokio::time::sleep_until(stop_at) => {
                timed_out = status.is_none();
                break;
            }
        }
    }

    if status.is_none() && !timed_out {
        // stdout closed first: wait for the exit status.
        match tokio::time::timeout_at(deadline, child.wait()).await {
            Ok(Ok(s)) => status = Some(s),
            Ok(Err(e)) => tracing::warn!(error = %e, "error waiting for harness"),
            Err(_) => timed_out = true,
        }
    }
    // Stop the harness and everything it started (MCP server, shells).
    kill_process_group(pid).await;
    let _ = child.kill().await;
    let mut stderr_tail = tokio::time::timeout(DRAIN_AFTER_EXIT, stderr_task)
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or_default();
    for s in redact {
        stderr_tail = s.redact(&stderr_tail);
    }
    let exit_code = status.and_then(|s| s.code());

    if timed_out {
        tracing::warn!(?timeout, "harness timed out; killed");
    }

    let final_event = match finished {
        // The harness reported its result; a later timeout only means it hung
        // while exiting, and the work it reported is still valid.
        Some(ev) => ev,
        None => {
            let summary = if timed_out {
                format!(
                    "timed out after {} and was stopped",
                    human_duration(timeout)
                )
            } else {
                let last_err = stderr_tail
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("")
                    .trim();
                match exit_code {
                    Some(c) => format!("harness exited with code {c} without a result. {last_err}"),
                    None => format!("harness was terminated by a signal. {last_err}"),
                }
                .trim()
                .to_string()
            };
            let ev = RunEvent::Finished {
                success: false,
                num_turns: None,
                duration_ms: None,
                summary: Some(summary),
            };
            observe(&ev);
            let _ = tx.send(ev.clone()).await;
            ev
        }
    };

    let RunEvent::Finished {
        success,
        num_turns,
        duration_ms,
        summary,
    } = final_event
    else {
        unreachable!("final event is Finished")
    };
    Ok(ExecOutcome {
        success,
        summary,
        num_turns,
        duration_ms,
        timed_out,
        exit_code,
        stderr_tail,
    })
}

fn human_duration(d: Duration) -> String {
    let secs = d.as_secs();
    if secs >= 60 && secs.is_multiple_of(60) {
        format!("{} min", secs / 60)
    } else if secs >= 1 {
        format!("{secs} s")
    } else {
        format!("{} ms", d.as_millis())
    }
}

async fn read_tail(mut r: impl tokio::io::AsyncRead + Unpin) -> String {
    let mut tail: VecDeque<u8> = VecDeque::with_capacity(STDERR_TAIL_BYTES);
    let mut buf = [0u8; 4096];
    loop {
        match r.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                for &b in &buf[..n] {
                    if tail.len() == STDERR_TAIL_BYTES {
                        tail.pop_front();
                    }
                    tail.push_back(b);
                }
            }
        }
    }
    String::from_utf8_lossy(tail.make_contiguous()).into_owned()
}

/// Write a file readable only by the current user.
async fn write_private(path: &std::path::Path, content: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let mut opts = tokio::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    opts.mode(0o600);
    let mut f = opts.open(path).await?;
    tokio::io::AsyncWriteExt::write_all(&mut f, content.as_bytes()).await?;
    tokio::io::AsyncWriteExt::flush(&mut f).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{ClaudeCodeHarness, CodexHarness, EnvValue};
    use std::path::PathBuf;

    fn sh(script: &str) -> HarnessCommand {
        HarnessCommand {
            program: "sh".into(),
            args: vec!["-c".into(), script.into()],
            env: vec![],
            cwd: std::env::temp_dir(),
            files: vec![],
        }
    }

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/harness")
            .join(name)
    }

    async fn run(
        h: &dyn Harness,
        cmd: HarnessCommand,
        timeout: Duration,
        redact: &[&Secret],
    ) -> (ExecOutcome, Vec<RunEvent>) {
        let (tx, mut rx) = mpsc::channel(1024);
        let out = execute(h, &cmd, timeout, redact, &tx, |_| {})
            .await
            .unwrap();
        drop(tx);
        let mut evs = vec![];
        while let Some(e) = rx.recv().await {
            evs.push(e);
        }
        (out, evs)
    }

    #[tokio::test]
    async fn streams_claude_fixture() {
        let cmd = sh(&format!(
            "cat '{}'",
            fixture("claude_code_stream.jsonl").display()
        ));
        let (out, evs) = run(
            &ClaudeCodeHarness::default(),
            cmd,
            Duration::from_secs(10),
            &[],
        )
        .await;
        assert!(out.success && !out.timed_out);
        assert_eq!(out.exit_code, Some(0));
        assert_eq!(out.summary.as_deref(), Some("ok"));
        assert_eq!(evs.len(), 4);
        assert!(matches!(
            evs.last(),
            Some(RunEvent::Finished { success: true, .. })
        ));
    }

    #[tokio::test]
    async fn codex_summary_falls_back_to_last_message() {
        let cmd = sh(&format!(
            "cat '{}'",
            fixture("codex_exec_stream.jsonl").display()
        ));
        let (out, evs) = run(&CodexHarness::default(), cmd, Duration::from_secs(10), &[]).await;
        assert!(out.success);
        assert_eq!(out.summary.as_deref(), Some("ok"));
        let finished: Vec<_> = evs
            .iter()
            .filter(|e| matches!(e, RunEvent::Finished { .. }))
            .collect();
        assert_eq!(finished.len(), 1);
    }

    #[tokio::test]
    async fn lingering_grandchild_does_not_block_completion() {
        let started = std::time::Instant::now();
        let cmd = sh(&format!(
            "cat '{}'; sleep 30 & exit 0",
            fixture("claude_code_stream.jsonl").display()
        ));
        let (out, evs) = run(
            &ClaudeCodeHarness::default(),
            cmd,
            Duration::from_secs(20),
            &[],
        )
        .await;
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "{:?}",
            started.elapsed()
        );
        assert!(out.success && !out.timed_out, "{out:?}");
        assert_eq!(evs.len(), 4);
    }

    #[tokio::test]
    async fn timeout_kills_and_reports() {
        let started = std::time::Instant::now();
        let cmd = sh(r#"echo '{"type":"system","subtype":"init","session_id":"s"}'; sleep 30"#);
        let (out, evs) = run(
            &ClaudeCodeHarness::default(),
            cmd,
            Duration::from_millis(300),
            &[],
        )
        .await;
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(out.timed_out && !out.success);
        assert!(matches!(evs[0], RunEvent::Started { .. }));
        match evs.last().unwrap() {
            RunEvent::Finished {
                success: false,
                summary: Some(s),
                ..
            } => {
                assert!(s.contains("timed out"), "{s}")
            }
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn crash_without_result_is_failure_with_redacted_stderr() {
        let token = Secret::new("rt_live_SECRET_abcdef");
        let mut cmd = sh(r#"echo "auth failed for $MAKRIA_RUN_TOKEN" >&2; exit 3"#);
        cmd.env = vec![("MAKRIA_RUN_TOKEN".into(), EnvValue::Secret(token.clone()))];
        let (out, evs) = run(
            &ClaudeCodeHarness::default(),
            cmd,
            Duration::from_secs(10),
            &[&token],
        )
        .await;
        assert!(!out.success);
        assert_eq!(out.exit_code, Some(3));
        assert!(!out.stderr_tail.contains("SECRET"), "{}", out.stderr_tail);
        assert!(out.stderr_tail.contains("[REDACTED]"));
        match &evs[0] {
            RunEvent::Finished {
                success: false,
                summary: Some(s),
                ..
            } => {
                assert!(
                    s.contains("code 3") && s.contains("[REDACTED]") && !s.contains("SECRET"),
                    "{s}"
                );
            }
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn missing_program_is_spawn_error_and_files_are_written() {
        let dir = std::env::temp_dir().join(format!("makria-exec-{}", uuid::Uuid::new_v4()));
        let cmd = HarnessCommand {
            program: "definitely-not-installed-harness".into(),
            args: vec![],
            env: vec![],
            cwd: std::env::temp_dir(),
            files: vec![(dir.join("cfg.json"), "{}".into())],
        };
        let (tx, _rx) = mpsc::channel(8);
        let err = execute(
            &ClaudeCodeHarness::default(),
            &cmd,
            Duration::from_secs(1),
            &[],
            &tx,
            |_| {},
        )
        .await
        .unwrap_err();
        assert!(matches!(err, ExecError::Spawn { .. }));
        let meta = std::fs::metadata(dir.join("cfg.json")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        }
        let _ = meta;
        std::fs::remove_dir_all(dir).unwrap();
    }
}
