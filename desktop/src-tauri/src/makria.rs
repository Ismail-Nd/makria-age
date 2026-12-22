//! The signed session lives in Rust. Only the main desktop window may use it.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
    time::{Duration, Instant},
};

struct Session {
    cookie: String,
    csrf: String,
}
static SESSION: Mutex<Option<Session>> = Mutex::new(None);
/// Bumped to abandon a browser sign-in that is still waiting.
static ATTEMPT: AtomicU64 = AtomicU64::new(0);
/// Tests share the process-wide session.
#[cfg(test)]
static STATE: Mutex<()> = Mutex::new(());
const OFFLINE: &str = "Could not reach the local Studio service.";
const BROWSER_WAIT: Duration = Duration::from_secs(300);

fn allowed(method: &str, path: &str) -> bool {
    if !path.split('/').all(|part| {
        !part.is_empty() && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
    }) {
        return false;
    }
    matches!(
        (method, path.split('/').collect::<Vec<_>>().as_slice()),
        ("GET" | "POST", ["projects"])
            | (
                "GET",
                ["projects", _, "desk"]
                    | ["runs", _, "events" | "context" | "change"]
                    | ["agents", _]
                    | ["tasks", _, "comments"]
            )
            | ("DELETE", ["tasks", _, "documents" | "dependencies", _])
            | (
                "POST",
                [
                    "projects",
                    _,
                    "tasks" | "agents" | "invitations" | "artifacts" | "runner-key"
                ] | ["invitations", _, "accept"]
                    | [
                        "tasks",
                        _,
                        "runs" | "dependencies" | "documents" | "comments"
                    ]
                    | ["dependency-requests", _, "accept" | "decline"]
                    | ["notices", _, "dismiss"]
                    | ["runs", _, "answer" | "retry" | "cancel"]
                    | ["runs", _, "change", "approve" | "reject"]
                    | ["artifacts", _, "versions"]
                    | ["artifacts", _, "versions", _, "approve" | "reject"]
            )
            | (
                "PATCH",
                ["tasks" | "agents", _]
                    | ["tasks", _, "discussion"]
                    | ["projects", _, "repository"]
                    | ["projects", _, "members", _]
            )
    )
}

fn studio() -> Result<(ureq::Agent, String), String> {
    let port = std::env::var("MAKRIA_DESKTOP_PORT")
        .unwrap_or_else(|_| "8181".into())
        .parse::<u16>()
        .map_err(|_| "Invalid Studio port")?;
    let client = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(8))
        .redirects(0)
        .build();
    Ok((client, format!("http://127.0.0.1:{port}")))
}

/// Keep the new session in Rust. React learns only who signed in.
fn adopt(
    client: &ureq::Agent,
    base: &str,
    response: ureq::Response,
    attempt: u64,
) -> Result<Value, String> {
    if response.status() != 303 {
        return Err("Unexpected login response".into());
    }
    let session = Session {
        cookie: response
            .header("set-cookie")
            .and_then(|s| s.split(';').next())
            .filter(|v| v.starts_with("studio="))
            .ok_or("Missing session")?
            .to_owned(),
        csrf: response
            .header("x-csrf-token")
            .ok_or("Missing session token")?
            .to_owned(),
    };
    let account = client
        .get(&format!("{base}/api/v1/session"))
        .set("cookie", &session.cookie)
        .call()
        .ok()
        .and_then(|r| serde_json::from_reader::<_, Value>(r.into_reader()).ok());
    let Some(account) = account else {
        revoke(&session);
        return Err(OFFLINE.into());
    };
    let mut state = SESSION.lock().map_err(|_| "Session unavailable")?;
    if ATTEMPT.load(Ordering::SeqCst) != attempt {
        drop(state);
        revoke(&session);
        return Err("Sign-in cancelled.".into());
    }
    *state = Some(session);
    Ok(json!({"id":account["user_id"],"name":account["name"]}))
}

/// If Studio cannot be reached, its copy expires by itself.
fn revoke(session: &Session) {
    if let Ok((client, base)) = studio() {
        let _ = client
            .post(&format!("{base}/logout"))
            .set("cookie", &session.cookie)
            .set("x-csrf-token", &session.csrf)
            .call();
    }
}

/// Every sign-in, cancellation and sign-out ends whatever came before it.
fn supersede() -> Result<u64, String> {
    let mut state = SESSION.lock().map_err(|_| "Session unavailable")?;
    let attempt = ATTEMPT.fetch_add(1, Ordering::SeqCst) + 1;
    let old = state.take();
    drop(state);
    if let Some(old) = old {
        revoke(&old);
    }
    Ok(attempt)
}

fn dev_sign_in(body: &Value) -> Result<Value, String> {
    let alias = body["alias"]
        .as_str()
        .ok_or("Enter your local profile name.")?;
    let (client, base) = studio()?;
    let attempt = supersede()?;
    let response = client
        .get(&format!("{base}/dev/login"))
        .query("user", alias)
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(..) => {
                "Local sign-in unavailable. Check your alias and development configuration."
            }
            _ => OFFLINE,
        })?;
    adopt(&client, &base, response, attempt)
}

/// Sign in through the system browser. GitHub's answer returns to a loopback port that only
/// this computer can reach, as a one-use code that needs the verifier held here.
fn browser_sign_in(
    open: impl FnOnce(&str) -> std::io::Result<()>,
    wait: Duration,
) -> Result<Value, String> {
    let (client, base) = studio()?;
    let attempt = supersede()?;
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let verifier = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let challenge = format!("{:x}", Sha256::digest(&verifier));
    open(&format!(
        "{base}/auth/github?port={port}&challenge={challenge}"
    ))
    .map_err(|_| "Could not open your browser.")?;
    let deadline = Instant::now() + wait;
    let (mut browser, answer) = loop {
        if ATTEMPT.load(Ordering::SeqCst) != attempt {
            return Err("Sign-in cancelled.".into());
        }
        if Instant::now() >= deadline {
            return Err("Sign-in timed out. Try again.".into());
        }
        match listener.accept() {
            // Anything else on this computer may knock. Only a matching answer counts.
            Ok((mut stream, _)) => match answer(&mut stream, &challenge) {
                Some(answer) => break (stream, answer),
                None => reply(&mut stream, "404 Not Found", "Nothing here."),
            },
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    };
    let result = answer.and_then(|code| {
        let response = client
            .post(&format!("{base}/auth/desktop/token"))
            .set("content-type", "application/json")
            .send_string(&json!({"code":code,"verifier":verifier}).to_string())
            .map_err(|e| match e {
                ureq::Error::Status(..) => "Studio refused this sign-in. Try again.",
                _ => OFFLINE,
            })?;
        adopt(&client, &base, response, attempt)
    });
    let text = match &result {
        Ok(who) => format!(
            "Signed in as {}. You can close this tab and return to AGE.",
            who["name"].as_str().unwrap_or_default()
        ),
        Err(_) => "Sign-in did not finish. Return to AGE to try again.".into(),
    };
    reply(&mut browser, "200 OK", &text);
    result
}

/// `None` for unrelated requests, otherwise the one-use code or GitHub's refusal.
fn answer(stream: &mut TcpStream, challenge: &str) -> Option<Result<String, String>> {
    stream.set_nonblocking(false).ok()?;
    let end = Instant::now() + Duration::from_secs(2);
    let mut head = Vec::new();
    let mut chunk = [0; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let left = end.checked_duration_since(Instant::now())?;
        stream
            .set_read_timeout(Some(left.max(Duration::from_millis(1))))
            .ok()?;
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 || head.len() > 16384 {
            return None;
        }
        head.extend_from_slice(&chunk[..n]);
    }
    let head = String::from_utf8(head).ok()?;
    let target = head.strip_prefix("GET ")?.split(' ').next()?;
    let url = url::Url::parse("http://127.0.0.1")
        .ok()?
        .join(target)
        .ok()?;
    let get = |key: &str| {
        url.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.into_owned())
    };
    if url.path() != "/age" || get("state")? != challenge {
        return None;
    }
    Some(get("code").ok_or_else(|| {
        match get("error").as_deref() {
            Some("permission_denied") => "GitHub sign-in was not approved.",
            _ => "Studio could not complete GitHub sign-in. Try again.",
        }
        .into()
    }))
}

fn reply(stream: &mut TcpStream, status: &str, text: &str) {
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\ncontent-type: text/plain; charset=utf-8\r\ncontent-length: {}\r\ncache-control: no-store\r\nreferrer-policy: no-referrer\r\nconnection: close\r\n\r\n{text}",
        text.len()
    );
}

fn sign_in_methods() -> Result<Value, String> {
    let (client, base) = studio()?;
    let ready: Value = client
        .get(&format!("{base}/api/v1/ready"))
        .call()
        .map_err(|_| OFFLINE)
        .and_then(|r| {
            serde_json::from_reader(r.into_reader()).map_err(|_| "Invalid Studio response")
        })?;
    Ok(json!({"github":ready["sign_in"]["github"] == true,"dev":ready["sign_in"]["dev"] == true}))
}

pub(crate) fn request(method: String, path: String, body: Value) -> Result<Value, String> {
    match (method.as_str(), path.as_str()) {
        ("GET", "sign-in") => return sign_in_methods(),
        ("POST", "login") => return dev_sign_in(&body),
        ("POST", "login/github") => {
            return browser_sign_in(|url| open::that_detached(url), BROWSER_WAIT)
        }
        // Also stops a sign-in that is still waiting for the browser.
        ("POST", "logout") => return supersede().map(|_| Value::Null),
        _ => {}
    }
    if !allowed(&method, &path) {
        return Err("Unknown Studio operation".into());
    }
    let (client, base) = studio()?;
    let mut state = SESSION.lock().map_err(|_| "Session unavailable")?;
    let session = state.as_ref().ok_or("Sign in again.")?;
    let req = client
        .request(&method, &format!("{base}/api/v1/{path}"))
        .set("cookie", &session.cookie)
        .set("x-csrf-token", &session.csrf);
    let res = if method == "GET" {
        req.call()
    } else {
        req.set("content-type", "application/json")
            .send_string(&body.to_string())
    };
    let response = match res {
        Ok(r) if r.status() == 200 => r,
        Err(ureq::Error::Status(401, _)) => {
            *state = None;
            return Err("Sign in again.".into());
        }
        Err(ureq::Error::Status(403, _)) => {
            return Err("Your role cannot perform this action.".into())
        }
        Err(ureq::Error::Status(404, _)) if path.starts_with("invitations/") => {
            return Err("This invitation is invalid, expired or already used.".into())
        }
        Err(ureq::Error::Status(409, _)) if path.starts_with("invitations/") => {
            return Err("You already belong to this project.".into())
        }
        Err(ureq::Error::Status(409, r)) => {
            let body: Value = serde_json::from_reader(r.into_reader()).unwrap_or_default();
            return Err(match body["error"]["code"].as_str() {
                Some("task_already_running") => "This task already has a run in progress.",
                Some("task_closed") => "This task is closed. Reopen it to run it again.",
                Some("task_blocked") => "This task waits for other tasks to be done.",
                Some("stale_version") => {
                    "A newer version was approved meanwhile. Revise the approved version."
                }
                Some("stale_document") => {
                    "A document this change is based on has a newer approved version. Run the task again."
                }
                Some("dependency_cycle") => "These tasks would wait for each other.",
                Some("attempt_limit") => "This run was retried the maximum number of times.",
                _ => "This change conflicts with project data. Refresh and try again.",
            }
            .into());
        }
        Err(ureq::Error::Transport(_)) => return Err(OFFLINE.into()),
        _ => return Err("Studio rejected the request. Check your changes.".into()),
    };
    serde_json::from_reader(response.into_reader()).map_err(|_| "Invalid Studio response".into())
}

#[tauri::command]
pub async fn makria_request(
    window: tauri::WebviewWindow,
    method: String,
    path: String,
    body: Value,
) -> Result<Value, String> {
    if window.label() != "main" {
        return Err("Open the main Studio window.".into());
    }
    tauri::async_runtime::spawn_blocking(move || request(method, path, body))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restricts_desktop_requests() {
        assert!(allowed("GET", "projects/abc-123/desk"));
        assert!(allowed("PATCH", "projects/abc-123/repository"));
        assert!(!allowed("POST", "projects/abc-123/repository"));
        assert!(allowed("PATCH", "projects/abc-123/members/def"));
        for path in ["session", "auth/desktop/token", "login/github", "logout"] {
            assert!(!allowed("POST", path) && !allowed("GET", path));
        }
        assert!(allowed("POST", "artifacts/abc/versions/1/approve"));
        assert!(allowed("GET", "runs/abc/change"));
        assert!(allowed("POST", "runs/abc/change/approve"));
        assert!(allowed("POST", "runs/abc/cancel"));
        assert!(!allowed("POST", "runs/abc/change"));
        assert!(allowed("POST", "dependency-requests/abc/accept"));
        assert!(allowed("GET", "tasks/abc/comments"));
        assert!(allowed("PATCH", "tasks/abc/discussion"));
        for path in [
            "../agent/v1/runs/claim",
            "projects/../desk",
            "projects/a?b/desk",
            "http://example.com",
            "projects//desk",
            "runs/claim",
        ] {
            assert!(!allowed("GET", path));
        }
        assert!(!allowed("DELETE", "projects"));
        assert!(allowed("GET", "agents/abc") && allowed("PATCH", "agents/abc"));
        assert!(allowed("GET", "runs/abc/context") && allowed("POST", "runs/abc/retry"));
        assert!(allowed("POST", "projects/abc/runner-key"));
        assert!(allowed("DELETE", "tasks/abc/documents/def"));
        assert!(allowed("DELETE", "tasks/abc/dependencies/def"));
        assert!(!allowed("DELETE", "tasks/abc") && !allowed("DELETE", "agents/abc"));
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires running loopback Studio with a local test profile"]
fn live_desktop_session() {
    let _one = STATE.lock().unwrap();
    request(
        "POST".into(),
        "login".into(),
        json!({"alias":"makria-test"}),
    )
    .unwrap();
    let games = request("GET".into(), "projects".into(), Value::Null).unwrap();
    let id = games[0]["id"].as_str().expect("existing test project");
    let data = request("GET".into(), format!("projects/{id}/desk"), Value::Null).unwrap();
    assert!(data["tasks"].is_array() && data["members"].is_array());
    request("POST".into(), "logout".into(), json!({})).unwrap();
    assert!(request("GET".into(), "projects".into(), Value::Null).is_err());
}

#[cfg(test)]
mod browser_sign_in_tests {
    use super::*;

    fn get(url: &str, cookie: &str) -> ureq::Response {
        let agent = ureq::AgentBuilder::new().redirects(0).build();
        match agent.get(url).set("cookie", cookie).call() {
            Ok(r) | Err(ureq::Error::Status(_, r)) => r,
            Err(e) => panic!("{e}"),
        }
    }
    fn query(url: &str, key: &str) -> String {
        let url = url::Url::parse(url).unwrap();
        let found = url.query_pairs().find(|(k, _)| k == key).unwrap().1;
        found.into_owned()
    }

    #[test]
    fn listener_ignores_strangers_and_stops_when_cancelled() {
        let _one = STATE.lock().unwrap();
        // A stranger, then GitHub's refusal with the right challenge.
        let refused = browser_sign_in(
            |url| {
                let (port, challenge) = (query(url, "port"), query(url, "challenge"));
                std::thread::spawn(move || {
                    let base = format!("http://127.0.0.1:{port}/age");
                    assert_eq!(
                        get(&format!("{base}?state=x&code=stolen"), "").status(),
                        404
                    );
                    get(
                        &format!("{base}?state={challenge}&error=permission_denied"),
                        "",
                    );
                });
                Ok(())
            },
            Duration::from_secs(10),
        );
        assert_eq!(refused.unwrap_err(), "GitHub sign-in was not approved.");
        let cancelled = browser_sign_in(
            |_| {
                std::thread::spawn(|| supersede().map(|_| ()));
                Ok(())
            },
            Duration::from_secs(10),
        );
        assert_eq!(cancelled.unwrap_err(), "Sign-in cancelled.");
        let late = browser_sign_in(|_| Ok(()), Duration::from_millis(50));
        assert_eq!(late.unwrap_err(), "Sign-in timed out. Try again.");
    }

    /// Start Studio with GITHUB_WEB_URL and GITHUB_API_URL at MAKRIA_FAKE_GITHUB (host:port).
    #[test]
    #[ignore = "requires running loopback Studio configured for a fake GitHub"]
    fn live_browser_sign_in() {
        let _one = STATE.lock().unwrap();
        let address = std::env::var("MAKRIA_FAKE_GITHUB").unwrap();
        let provider = TcpListener::bind(address).unwrap();
        std::thread::spawn(move || {
            for stream in provider.incoming() {
                let mut stream = stream.unwrap();
                let mut seen = [0; 4096];
                let n = stream.read(&mut seen).unwrap();
                let body = if seen[..n].starts_with(b"POST") {
                    r#"{"access_token":"t","token_type":"bearer"}"#
                } else {
                    r#"{"id":77,"login":"player-77","avatar_url":null}"#
                };
                write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        let who = browser_sign_in(
            |url| {
                let url = url.to_owned();
                std::thread::spawn(move || {
                    let first = get(&url, "");
                    let cookie = first
                        .header("set-cookie")
                        .unwrap()
                        .split(';')
                        .next()
                        .unwrap();
                    let state = query(first.header("location").unwrap(), "state");
                    let base = url.split("/auth").next().unwrap();
                    let next = get(
                        &format!("{base}/auth/github/callback?code=1&state={state}"),
                        cookie,
                    );
                    get(next.header("location").unwrap(), "");
                });
                Ok(())
            },
            Duration::from_secs(20),
        )
        .unwrap();
        assert_eq!(who["name"], "player-77");
        assert_eq!(who.as_object().unwrap().len(), 2);
        assert!(request("GET".into(), "projects".into(), Value::Null).is_ok());
        let copied = SESSION.lock().unwrap().as_ref().unwrap().cookie.clone();
        request("POST".into(), "logout".into(), json!({})).unwrap();
        assert!(request("GET".into(), "projects".into(), Value::Null).is_err());
        let (_, base) = studio().unwrap();
        assert_eq!(
            get(&format!("{base}/api/v1/projects"), &copied).status(),
            401
        );
    }
}

/// Extract only the proposed plan, never the surrounding transcript.
#[tauri::command]
pub fn extract_age_plan(text: String) -> Option<String> {
    age_plan::extract_proposed_plan_text(&text)
}
