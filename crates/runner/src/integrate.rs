//! Publish approved changes as pull requests and merge them, on a member's own computer with
//! that member's own Git host sign-in. The Studio decides who may take which step.
use crate::{
    Result,
    config::{Integration, Local},
    find,
    workspace::State,
};
use contracts::change::ChangedFile;
use mcp::Secret;
use reqwest::Client;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{env, process::Stdio, time::Duration};
use tokio::{io::AsyncWriteExt, process::Command, time::timeout};
use uuid::Uuid;

#[derive(Debug, Deserialize)]
pub struct Change {
    pub run_id: Uuid,
    pub repo: String,
    pub branch: String,
    pub base_commit: String,
    pub head_commit: String,
    pub files: Vec<ChangedFile>,
    pub task_key: String,
    pub title: String,
    pub agent: String,
    pub reviewer: Option<String>,
    pub pull_request: Option<u64>,
    pub base_branch: Option<String>,
    #[serde(default)]
    pub diff: String,
    #[serde(default)]
    pub step: String,
    #[serde(default)]
    superseded: bool,
    #[serde(default)]
    outdated: bool,
}
impl Change {
    /// GitHub limits titles, and a line break could imitate a trailer.
    fn heading(&self) -> String {
        let title: String = self
            .title
            .replace(char::is_control, " ")
            .chars()
            .take(180)
            .collect();
        format!("{}: {title}", self.task_key)
    }

    fn trailers(&self) -> String {
        format!(
            "AGE-Task: {}\nAGE-Run: {}\nAGE-Agent: {}\nReviewed-by: {}\n",
            self.task_key,
            self.run_id,
            self.agent,
            self.reviewer
                .as_deref()
                .unwrap_or("unknown")
                .replace(['\r', '\n'], " ")
        )
    }
}

pub struct Studio<'a> {
    pub http: Client,
    pub origin: String,
    pub key: &'a Secret,
}
impl Studio<'_> {
    async fn send(&self, path: &str, body: Option<Value>) -> Result<Value> {
        let url = format!("{}/api/agent/v1/changes{path}", self.origin);
        let request = match &body {
            Some(body) => self.http.post(url).json(body),
            None => self.http.get(url),
        };
        let response = request.bearer_auth(self.key.expose()).send().await?;
        let status = response.status();
        let body: Value = response.json().await.unwrap_or_default();
        if status.is_success() {
            return Ok(body);
        }
        Err(match body["error"]["code"].as_str().unwrap_or_default() {
            "not_approved" => "this change is not approved",
            "not_published" => "this change has no pull request yet, its owner has to publish it",
            "already_merged" => "this change is already merged",
            "stale_review" => "a newer change or another repository replaced this one",
            "stale_document" => "a document this change is based on has a newer approved version",
            "independent_reviewer_required" => {
                "someone other than the agent's owner has to do this"
            }
            "checks_not_passed" => "the checks did not pass",
            _ => return Err(format!("the Studio refused this step ({status})").into()),
        }
        .into())
    }
    pub async fn waiting(&self) -> Result<Vec<Change>> {
        Ok(serde_json::from_value(self.send("", None).await?)?)
    }
    async fn change(&self, run: Uuid) -> Result<Change> {
        Ok(serde_json::from_value(
            self.send(&format!("/{run}"), None).await?,
        )?)
    }
}

/// Repositories are only changed after the member allowed it in their local file.
fn target<'a>(local: &'a Local, change: &Change) -> Result<&'a Integration> {
    local
        .repository(&change.repo)
        .ok_or("this repository is not configured on this computer")?
        .integrate
        .as_ref()
        .ok_or_else(|| "this computer does not allow integration for this repository".into())
}

pub async fn publish(studio: &Studio<'_>, local: &Local, run: Uuid) -> Result<u64> {
    let change = studio.change(run).await?;
    let target = target(local, &change)?;
    let host = GitHub::new(&change.repo)?;
    let state = State::open(&local.state_dir()?)?;
    let remote = target.remote(&change.repo);
    state
        .push(
            &change.repo,
            &remote,
            run,
            &target.branch,
            &change.base_commit,
            &change.head_commit,
        )
        .await?;
    let owner = change.repo.split_once('/').unwrap_or_default().0;
    let query = format!("pulls?state=all&head={owner}:{}", change.branch);
    let existing = host.call("GET", &query, None).await?;
    let pull = match existing.as_array().and_then(|all| all.first()) {
        Some(pull) => pull.clone(),
        None => {
            let body = json!({
                "title": change.heading(),
                "head": change.branch,
                "base": target.branch,
                "body": format!(
                    "Approved in AGE. Merge it with `makria-runner integrate {run}`, which repeats every check on another computer.\n\n{}",
                    change.trailers()
                ),
            });
            host.call("POST", "pulls", Some(body)).await?
        }
    };
    let number = pull["number"].as_u64().ok_or("unexpected answer from gh")?;
    same(&pull, &change, &target.branch)?;
    let body =
        json!({"pull_request":number,"base_branch":target.branch,"head_commit":change.head_commit});
    studio
        .send(&format!("/{run}/published"), Some(body))
        .await?;
    Ok(number)
}

/// The pull request has to be exactly the reviewed commit, going to the agreed branch.
fn same(pull: &Value, change: &Change, branch: &str) -> Result<()> {
    if pull["head"]["sha"] != change.head_commit {
        return Err("the pull request no longer matches the reviewed commit".into());
    }
    let repo = |side: &str| {
        pull[side]["repo"]["full_name"]
            .as_str()
            .is_some_and(|name| name.eq_ignore_ascii_case(&change.repo))
    };
    if !repo("head") || !repo("base") || pull["base"]["ref"] != branch {
        return Err("the pull request goes to another branch or repository".into());
    }
    Ok(())
}

pub async fn integrate(studio: &Studio<'_>, local: &Local, run: Uuid) -> Result<String> {
    let change = studio.change(run).await?;
    let target = target(local, &change)?;
    let number = change
        .pull_request
        .ok_or("this change has no pull request")?;
    if change.base_branch.as_deref() != Some(&target.branch) {
        return Err("this computer integrates into another branch".into());
    }
    let host = GitHub::new(&change.repo)?;
    let path = format!("pulls/{number}");
    let pull = host.call("GET", &path, None).await?;
    same(&pull, &change, &target.branch)?;
    // Unreviewed commits below the reviewed one would come along.
    if pull["commits"] != 1 {
        return Err("the pull request contains commits that nobody reviewed".into());
    }
    let done = pull["merged"] == true;
    if !done && pull["state"] != "open" {
        return Err("the pull request was closed".into());
    }
    if !done && change.superseded {
        return Err("a newer change or another repository replaced this one".into());
    }
    if !done && change.outdated {
        return Err("a document this change is based on has a newer approved version".into());
    }
    // The diff in the Studio came from the owner's computer. Compare it with the real commit.
    let state = State::open(&local.state_dir()?)?;
    state
        .compare(
            &change.repo,
            &target.remote(&change.repo),
            number,
            &change.base_commit,
            &change.head_commit,
            &change.files,
            &change.diff,
        )
        .await?;

    let checks = host.checks(&change.head_commit, &target.checks).await?;
    for check in &checks {
        eprintln!(
            "Check {}: {}",
            check["name"].as_str().unwrap_or_default(),
            check["result"].as_str().unwrap_or_default()
        );
    }
    if done {
        // For example after a lost connection. Record what happened, whatever the checks say now.
        let commit = pull["merge_commit_sha"]
            .as_str()
            .ok_or("unexpected answer from gh")?;
        let account = pull["merged_by"]["login"].as_str().unwrap_or("unknown");
        let body = json!({"head_commit":change.head_commit,"merge_commit":commit,
            "found":{"merged_as":account,"checks":checks}});
        studio.send(&format!("/{run}/merged"), Some(body)).await?;
        eprintln!("This pull request was already merged on GitHub by {account}");
        return Ok(commit.into());
    }
    let body = json!({"head_commit":change.head_commit,"checks":checks});
    let recorded = studio.send(&format!("/{run}/checks"), Some(body)).await?;
    if recorded["passed"] != true {
        let is = |result: &str| checks.iter().any(|c| c["result"] == result);
        return Err(if is("failed") {
            "a check failed, so this was not merged"
        } else if is("pending") {
            "a check has not finished, or a required one has not appeared yet. Try again later"
        } else {
            "the pull request has no passing check, so this was not merged"
        }
        .into());
    }
    let commit = {
        // GitHub refuses if the branch moved after the comparison above.
        let body = json!({
            "sha": change.head_commit,
            "merge_method": "merge",
            "commit_title": format!("{} (#{number})", change.heading()),
            "commit_message": change.trailers(),
        });
        host.call("PUT", &format!("{path}/merge"), Some(body))
            .await?["sha"]
            .clone()
    };
    let commit = commit.as_str().ok_or("unexpected answer from gh")?;
    let body = json!({"head_commit":change.head_commit,"merge_commit":commit});
    studio
        .send(&format!("/{run}/merged"), Some(body))
        .await
        .map_err(|e| {
            format!("merged as {commit}, but not recorded: {e}. Run the same command again")
        })?;
    Ok(commit.into())
}

/// GitHub through the member's signed-in `gh`. This program never sees the token.
struct GitHub {
    program: std::path::PathBuf,
    repo: String,
}
impl GitHub {
    fn new(repo: &str) -> Result<Self> {
        Ok(Self {
            program: find("gh").ok_or("install the GitHub CLI and sign in with: gh auth login")?,
            repo: repo.into(),
        })
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value> {
        let mut cmd = Command::new(&self.program);
        cmd.env_clear().envs(sign_in()).args(["api", "-X", method]);
        cmd.arg(format!("repos/{}/{path}", self.repo));
        if body.is_some() {
            cmd.args(["--input", "-"]);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true)
            .spawn()?;
        let mut stdin = child.stdin.take().unwrap();
        if let Some(body) = body {
            let _ = stdin.write_all(body.to_string().as_bytes()).await;
        }
        drop(stdin);
        let out = timeout(Duration::from_secs(60), child.wait_with_output())
            .await
            .map_err(|_| "gh did not answer")??;
        if !out.status.success() {
            return Err(format!("gh could not {method} {path}").into());
        }
        serde_json::from_slice(&out.stdout).map_err(|_| "unexpected answer from gh".into())
    }

    /// Check runs, for example GitHub Actions builds, and the older commit statuses.
    ///
    /// GitHub lists a job only once it exists, so the member's file names the ones to wait for.
    /// Anyone who can push can write a status, so only a check run counts as a required one.
    async fn checks(&self, commit: &str, required: &[String]) -> Result<Vec<Value>> {
        let link = |v: &Value| {
            v.as_str()
                .filter(|u| u.starts_with("https://"))
                .map(str::to_owned)
        };
        let mut checks = vec![];
        let runs = self
            .call(
                "GET",
                &format!("commits/{commit}/check-runs?per_page=100"),
                None,
            )
            .await?;
        let statuses = self
            .call(
                "GET",
                &format!("commits/{commit}/status?per_page=100"),
                None,
            )
            .await?;
        for run in runs["check_runs"].as_array().into_iter().flatten() {
            let result = match (run["status"].as_str(), run["conclusion"].as_str()) {
                (Some("completed"), Some("success")) => "passed",
                (Some("completed"), Some("neutral" | "skipped")) => "skipped",
                (Some("completed"), _) => "failed",
                _ => "pending",
            };
            checks.push(json!({"name":run["name"],"result":result,"url":link(&run["html_url"])}));
        }
        let listed = checks.len();
        for name in required {
            if !checks
                .iter()
                .any(|c| c["name"] == **name && c["result"] == "passed")
            {
                checks.push(json!({"name":name,"result":"pending","url":null}));
            }
        }
        let missing = checks.len() - listed;
        for status in statuses["statuses"].as_array().into_iter().flatten() {
            let result = match status["state"].as_str() {
                Some("success") => "passed",
                Some("pending") => "pending",
                _ => "failed",
            };
            checks.push(
                json!({"name":status["context"],"result":result,"url":link(&status["target_url"])}),
            );
        }
        let total = [&runs, &statuses]
            .iter()
            .filter_map(|v| v["total_count"].as_u64())
            .sum::<u64>();
        if total != (checks.len() - missing) as u64 {
            return Err("the pull request has too many checks to read".into());
        }
        Ok(checks)
    }
}

/// What `gh` and SSH need to find the member's own sign-in. Tokens in variables are not passed.
pub fn sign_in() -> Vec<(&'static str, std::ffi::OsString)> {
    let mut all: Vec<_> = [
        "PATH",
        "HOME",
        "USER",
        "GH_CONFIG_DIR",
        "XDG_CONFIG_HOME",
        "XDG_RUNTIME_DIR",
        "DBUS_SESSION_BUS_ADDRESS",
        "SSH_AUTH_SOCK",
        "HTTPS_PROXY",
        "SSL_CERT_FILE",
    ]
    .into_iter()
    .filter_map(|name| Some((name, env::var_os(name)?)))
    .collect();
    all.push(("GH_PROMPT_DISABLED", "1".into()));
    all.push(("NO_COLOR", "1".into()));
    // Nobody can answer a question that SSH asks here.
    all.push(("GIT_SSH_COMMAND", "ssh -o BatchMode=yes".into()));
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_title_stays_one_short_line() {
        let change: Change = serde_json::from_value(json!({
            "run_id":Uuid::nil(),"repo":"a/b","branch":"x","base_commit":"","head_commit":"","files":[],
            "task_key":"MKR-1","title":format!("Calm\nReviewed-by: eve {}", "x".repeat(3000)),
            "agent":"tide","reviewer":"Bob\nAGE-Run: 1","pull_request":null,"base_branch":null
        }))
        .unwrap();
        assert!(!change.heading().contains('\n') && change.heading().chars().count() < 250);
        assert_eq!(change.trailers().lines().count(), 4);
    }
}
