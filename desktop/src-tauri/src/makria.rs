//! The signed session lives in Rust. Only the main desktop window may use it.
use serde_json::{json, Value};
use std::{sync::Mutex, time::Duration};

struct Session {
    cookie: String,
    csrf: String,
}
static SESSION: Mutex<Option<Session>> = Mutex::new(None);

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
                ["projects", _, "desk"] | ["runs", _, "events" | "change"]
            )
            | (
                "POST",
                [
                    "projects",
                    _,
                    "tasks" | "agents" | "invitations" | "artifacts"
                ] | ["invitations", _, "accept"]
                    | ["tasks", _, "runs" | "dependencies"]
                    | ["runs", _, "answer" | "cancel"]
                    | ["runs", _, "change", "approve" | "reject"]
                    | ["artifacts", _, "versions"]
                    | ["artifacts", _, "versions", _, "approve" | "reject"]
            )
            | ("PATCH", ["tasks", _] | ["projects", _, "repository"])
    )
}

fn request(method: String, path: String, body: Value) -> Result<Value, String> {
    let port = std::env::var("MAKRIA_DESKTOP_PORT")
        .unwrap_or_else(|_| "8181".into())
        .parse::<u16>()
        .map_err(|_| "Invalid Studio port")?;
    let base = format!("http://127.0.0.1:{port}");
    let client = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(8))
        .redirects(0)
        .build();
    let mut state = SESSION.lock().map_err(|_| "Session unavailable")?;
    let offline = "Could not reach the local Studio service.";
    if method == "POST" && path == "logout" {
        *state = None;
        return Ok(Value::Null);
    }
    if method == "POST" && path == "login" {
        *state = None;
        let alias = body["alias"]
            .as_str()
            .ok_or("Enter your local profile name.")?;
        let response = client
            .get(&format!("{base}/dev/login"))
            .query("user", alias)
            .call()
            .map_err(|e| match e {
                ureq::Error::Status(..) => {
                    "Local sign-in unavailable. Check your alias and development configuration."
                }
                _ => offline,
            })?;
        if response.status() != 303 {
            return Err("Unexpected login response".into());
        }
        let cookie = response
            .header("set-cookie")
            .and_then(|s| s.split(';').next())
            .filter(|v| v.starts_with("studio="))
            .ok_or("Missing session")?;
        let csrf = response
            .header("x-csrf-token")
            .ok_or("Missing session token")?;
        *state = Some(Session {
            cookie: cookie.to_owned(),
            csrf: csrf.to_owned(),
        });
        return Ok(json!(true));
    }
    if !allowed(&method, &path) {
        return Err("Unknown Studio operation".into());
    }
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
        Err(ureq::Error::Status(409, _)) => {
            return Err("This change conflicts with project data. Refresh and try again.".into())
        }
        Err(ureq::Error::Transport(_)) => return Err(offline.into()),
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
        assert!(allowed("POST", "artifacts/abc/versions/1/approve"));
        assert!(allowed("GET", "runs/abc/change"));
        assert!(allowed("POST", "runs/abc/change/approve"));
        assert!(allowed("POST", "runs/abc/cancel"));
        assert!(!allowed("POST", "runs/abc/change"));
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
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires running loopback Studio with a local test profile"]
fn live_desktop_session() {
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

/// Extract only the proposed plan, never the surrounding transcript.
#[tauri::command]
pub fn extract_age_plan(text: String) -> Option<String> {
    age_plan::extract_proposed_plan_text(&text)
}
