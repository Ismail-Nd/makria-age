//! Runner ↔ Studio agent API (`/api/agent/v1`).
//!
//! - `POST runs/claim` (worker credential) → `RunAssignment`, or 204 when idle
//! - `POST runs/:id/events` (run token) with `Vec<RunEventRecord>`
//! - `POST runs/:id/complete` (run token) with [`RunCompletion`]

use std::future::Future;
use std::sync::Mutex;
use std::time::Duration;

use contracts::{HarnessKind, RunAssignment, RunEventRecord, RunId, RunStatus};
use mcp::Secret;
use serde::{Deserialize, Serialize};

/// Body of `POST runs/claim`. Not in `contracts` yet (see Track B report).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClaimRequest {
    pub runner_id: String,
    /// Harnesses installed on this machine and not rate-limited right now.
    pub harnesses: Vec<HarnessKind>,
}

/// Body of `POST runs/:id/complete`. Not in `contracts` yet (see Track B report).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunCompletion {
    /// `submitted` when the harness finished successfully, else `failed`.
    pub status: RunStatus,
    pub harness: Option<HarnessKind>,
    pub summary: Option<String>,
    /// Agent branch in the runner's mirror (`agent/<handle>/<run8>`).
    pub branch: Option<String>,
    /// Commit with the agent's changes, if any.
    pub commit: Option<String>,
    pub num_turns: Option<u32>,
    pub duration_ms: Option<u64>,
    pub timed_out: bool,
    /// Number of events posted (last seq + 1).
    pub event_count: u64,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum StudioError {
    #[error("studio returned {status}: {message}")]
    Status { status: u16, message: String },
    #[error("studio unreachable: {0}")]
    Transport(String),
    #[error("invalid studio response: {0}")]
    Decode(String),
}

pub trait StudioClient: Send + Sync {
    fn claim(
        &self,
        req: &ClaimRequest,
    ) -> impl Future<Output = Result<Option<RunAssignment>, StudioError>> + Send;

    fn post_events(
        &self,
        run_id: RunId,
        run_token: &Secret,
        events: &[RunEventRecord],
    ) -> impl Future<Output = Result<(), StudioError>> + Send;

    fn complete(
        &self,
        run_id: RunId,
        run_token: &Secret,
        completion: &RunCompletion,
    ) -> impl Future<Output = Result<(), StudioError>> + Send;
}

/// reqwest (rustls) implementation.
#[derive(Debug, Clone)]
pub struct HttpStudioClient {
    base: String,
    worker_token: Option<Secret>,
    http: reqwest::Client,
}

impl HttpStudioClient {
    pub fn new(studio_url: &str, worker_token: Option<Secret>) -> Result<Self, StudioError> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .user_agent(concat!("makria-runner/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| StudioError::Transport(e.to_string()))?;
        Ok(Self {
            base: format!("{}/api/agent/v1", studio_url.trim_end_matches('/')),
            worker_token,
            http,
        })
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}/{}", self.base, path.trim_start_matches('/'))
    }

    async fn post<B: Serialize + ?Sized>(
        &self,
        path: &str,
        token: Option<&Secret>,
        body: &B,
    ) -> Result<reqwest::Response, StudioError> {
        let mut req = self
            .http
            .post(self.url(path))
            .header("Idempotency-Key", uuid::Uuid::new_v4().to_string())
            .json(body);
        if let Some(t) = token {
            req = req.bearer_auth(t.expose());
        }
        let scrub = |s: String| match token {
            Some(t) => t.redact(&s),
            None => s,
        };
        let resp = req
            .send()
            .await
            .map_err(|e| StudioError::Transport(scrub(e.without_url().to_string())))?;
        let status = resp.status();
        if status.is_success() {
            return Ok(resp);
        }
        let body = resp.text().await.unwrap_or_default();
        Err(StudioError::Status {
            status: status.as_u16(),
            message: scrub(mcp::tools::error_message(&body)),
        })
    }
}

impl StudioClient for HttpStudioClient {
    async fn claim(&self, req: &ClaimRequest) -> Result<Option<RunAssignment>, StudioError> {
        let resp = match self
            .post("runs/claim", self.worker_token.as_ref(), req)
            .await
        {
            Err(StudioError::Status { status: 404, .. }) => return Ok(None),
            other => other?,
        };
        if resp.status() == reqwest::StatusCode::NO_CONTENT {
            return Ok(None);
        }
        let text = resp
            .text()
            .await
            .map_err(|e| StudioError::Transport(e.to_string()))?;
        if text.trim().is_empty() || text.trim() == "null" {
            return Ok(None);
        }
        // Never echo the body: it contains the run token.
        serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| StudioError::Decode(format!("run assignment: {}", e.classify_name())))
    }

    async fn post_events(
        &self,
        run_id: RunId,
        run_token: &Secret,
        events: &[RunEventRecord],
    ) -> Result<(), StudioError> {
        self.post(&format!("runs/{run_id}/events"), Some(run_token), events)
            .await
            .map(drop)
    }

    async fn complete(
        &self,
        run_id: RunId,
        run_token: &Secret,
        completion: &RunCompletion,
    ) -> Result<(), StudioError> {
        self.post(
            &format!("runs/{run_id}/complete"),
            Some(run_token),
            completion,
        )
        .await
        .map(drop)
    }
}

trait ClassifyName {
    fn classify_name(&self) -> &'static str;
}

impl ClassifyName for serde_json::Error {
    fn classify_name(&self) -> &'static str {
        match self.classify() {
            serde_json::error::Category::Io => "io error",
            serde_json::error::Category::Syntax => "syntax error",
            serde_json::error::Category::Data => "schema mismatch",
            serde_json::error::Category::Eof => "truncated",
        }
    }
}

/// In-memory Studio for tests and dry runs.
#[derive(Debug, Default)]
pub struct MockStudioClient {
    pub queue: Mutex<Vec<RunAssignment>>,
    pub claims: Mutex<Vec<ClaimRequest>>,
    pub events: Mutex<Vec<RunEventRecord>>,
    pub completions: Mutex<Vec<(RunId, RunCompletion)>>,
    /// Tokens presented on events/complete, to assert they match the run.
    pub tokens_seen: Mutex<Vec<String>>,
}

impl MockStudioClient {
    pub fn with_runs(runs: Vec<RunAssignment>) -> Self {
        Self {
            queue: Mutex::new(runs),
            ..Self::default()
        }
    }
}

impl StudioClient for MockStudioClient {
    async fn claim(&self, req: &ClaimRequest) -> Result<Option<RunAssignment>, StudioError> {
        self.claims.lock().unwrap().push(req.clone());
        let mut q = self.queue.lock().unwrap();
        Ok((!q.is_empty()).then(|| q.remove(0)))
    }

    async fn post_events(
        &self,
        _run_id: RunId,
        run_token: &Secret,
        events: &[RunEventRecord],
    ) -> Result<(), StudioError> {
        self.tokens_seen
            .lock()
            .unwrap()
            .push(run_token.expose().to_string());
        self.events.lock().unwrap().extend_from_slice(events);
        Ok(())
    }

    async fn complete(
        &self,
        run_id: RunId,
        run_token: &Secret,
        completion: &RunCompletion,
    ) -> Result<(), StudioError> {
        self.tokens_seen
            .lock()
            .unwrap()
            .push(run_token.expose().to_string());
        self.completions
            .lock()
            .unwrap()
            .push((run_id, completion.clone()));
        Ok(())
    }
}

impl<T: StudioClient> StudioClient for std::sync::Arc<T> {
    fn claim(
        &self,
        req: &ClaimRequest,
    ) -> impl Future<Output = Result<Option<RunAssignment>, StudioError>> + Send {
        self.as_ref().claim(req)
    }
    fn post_events(
        &self,
        run_id: RunId,
        run_token: &Secret,
        events: &[RunEventRecord],
    ) -> impl Future<Output = Result<(), StudioError>> + Send {
        self.as_ref().post_events(run_id, run_token, events)
    }
    fn complete(
        &self,
        run_id: RunId,
        run_token: &Secret,
        completion: &RunCompletion,
    ) -> impl Future<Output = Result<(), StudioError>> + Send {
        self.as_ref().complete(run_id, run_token, completion)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::tests::{TOKEN, assignment};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Serve `responses` in order, one per connection; return raw requests.
    async fn server(responses: Vec<String>) -> (String, tokio::task::JoinHandle<Vec<String>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let h = tokio::spawn(async move {
            let mut reqs = vec![];
            for resp in responses {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = Vec::new();
                let mut chunk = [0u8; 8192];
                loop {
                    let n = sock.read(&mut chunk).await.unwrap();
                    buf.extend_from_slice(&chunk[..n]);
                    let t = String::from_utf8_lossy(&buf).to_string();
                    if let Some(i) = t.find("\r\n\r\n") {
                        let len = t[..i]
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap())
                            })
                            .unwrap_or(0);
                        if buf.len() >= i + 4 + len {
                            break;
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }
                sock.write_all(resp.as_bytes()).await.unwrap();
                sock.shutdown().await.ok();
                reqs.push(String::from_utf8_lossy(&buf).to_string());
            }
            reqs
        });
        (url, h)
    }

    fn resp(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    #[tokio::test]
    async fn http_claim_events_complete() {
        let a = assignment();
        let a_json = serde_json::to_string(&a).unwrap();
        let (url, srv) = server(vec![
            resp("200 OK", &a_json),
            resp("204 No Content", ""),
            resp("202 Accepted", "{}"),
            resp(
                "403 Forbidden",
                &format!(r#"{{"error":{{"code":"forbidden","message":"token {TOKEN} expired"}}}}"#),
            ),
        ])
        .await;
        let client = HttpStudioClient::new(&url, Some(Secret::new("worker_cred_123"))).unwrap();
        let req = ClaimRequest {
            runner_id: "laptop".into(),
            harnesses: vec![HarnessKind::ClaudeCode],
        };
        assert_eq!(client.claim(&req).await.unwrap(), Some(a.clone()));
        assert_eq!(client.claim(&req).await.unwrap(), None);
        let token = Secret::new(TOKEN);
        let rec = RunEventRecord {
            run_id: a.run_id,
            seq: 0,
            at: chrono::Utc::now(),
            event: contracts::RunEvent::AssistantText { text: "hi".into() },
        };
        client.post_events(a.run_id, &token, &[rec]).await.unwrap();
        let err = client
            .complete(
                a.run_id,
                &token,
                &RunCompletion {
                    status: RunStatus::Submitted,
                    harness: Some(HarnessKind::ClaudeCode),
                    summary: None,
                    branch: None,
                    commit: None,
                    num_turns: None,
                    duration_ms: None,
                    timed_out: false,
                    event_count: 1,
                },
            )
            .await
            .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("403") && !msg.contains(TOKEN), "{msg}");

        let reqs = srv.await.unwrap();
        assert!(reqs[0].starts_with("POST /api/agent/v1/runs/claim HTTP/1.1"));
        assert!(reqs[0].contains("authorization: Bearer worker_cred_123"));
        assert!(reqs[0].ends_with(r#"{"runner_id":"laptop","harnesses":["claude_code"]}"#));
        assert!(reqs[2].starts_with(&format!("POST /api/agent/v1/runs/{}/events", a.run_id)));
        assert!(reqs[2].contains(&format!("authorization: Bearer {TOKEN}")));
        let body = reqs[2].split("\r\n\r\n").nth(1).unwrap();
        let posted: Vec<RunEventRecord> = serde_json::from_str(body).unwrap();
        assert_eq!(posted[0].seq, 0);
        assert!(reqs[3].starts_with(&format!("POST /api/agent/v1/runs/{}/complete", a.run_id)));
    }

    #[tokio::test]
    async fn claim_decode_error_does_not_echo_token() {
        let body = format!(r#"{{"run_token":"{TOKEN}","oops":true}}"#);
        let (url, srv) = server(vec![resp("200 OK", &body)]).await;
        let client = HttpStudioClient::new(&url, None).unwrap();
        let err = client
            .claim(&ClaimRequest {
                runner_id: "r".into(),
                harnesses: vec![],
            })
            .await
            .unwrap_err();
        assert!(matches!(err, StudioError::Decode(_)));
        assert!(!err.to_string().contains(TOKEN));
        srv.await.unwrap();
    }
}
