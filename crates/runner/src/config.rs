//! Trusted settings that exist only on the member's machine and are never sent to the Studio.
use crate::Result;
use contracts::HarnessKind;
use serde::Deserialize;
use std::{
    collections::HashMap,
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Local {
    /// Runner-owned mirrors and worktrees. Defaults to `$XDG_STATE_HOME/age/runner`.
    pub state_dir: Option<PathBuf>,
    /// Shared `owner/name` to local checkout.
    pub repositories: HashMap<String, Repository>,
    /// Harness executables that are not on `PATH`.
    pub harness: HashMap<HarnessKind, PathBuf>,
    /// Stop earlier than the limit set in the Studio.
    pub max_run_seconds: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repository {
    pub checkout: PathBuf,
    /// Committed state to start from. Uncommitted work is never copied.
    #[serde(default = "head")]
    pub base: String,
    #[serde(default)]
    pub checks: Vec<Check>,
    /// Extra toolchain directories visible inside the sandbox.
    #[serde(default)]
    pub read_only: Vec<PathBuf>,
    /// Allows `publish` and `integrate` for this repository. Absent means never.
    pub integrate: Option<Integration>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Integration {
    /// Where approved changes go, for example `main`.
    pub branch: String,
    /// Another address of the same repository, for example for SSH.
    pub remote: Option<String>,
    /// Names of the check runs that must exist and pass on GitHub, for example `build`.
    pub checks: Vec<String>,
}
impl Integration {
    pub fn remote(&self, repo: &str) -> String {
        self.remote
            .clone()
            .unwrap_or_else(|| format!("https://github.com/{repo}.git"))
    }
}

fn head() -> String {
    "HEAD".into()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub name: String,
    pub command: Vec<String>,
    #[serde(default = "check_timeout")]
    pub timeout_seconds: u64,
}
fn check_timeout() -> u64 {
    600
}

fn xdg(variable: &str, fallback: &str) -> Result<PathBuf> {
    if let Some(dir) = env::var_os(variable).filter(|d| Path::new(d).is_absolute()) {
        return Ok(dir.into());
    }
    Ok(PathBuf::from(env::var_os("HOME").ok_or("HOME is not set")?).join(fallback))
}

impl Local {
    /// A missing default file means no repository is approved on this machine.
    pub fn load(path: Option<&Path>) -> Result<Self> {
        let path = match path {
            Some(path) => path.to_owned(),
            None => {
                let path = xdg("XDG_CONFIG_HOME", ".config")?.join("age/runner.json");
                if !path.exists() {
                    return Ok(Self::default());
                }
                path
            }
        };
        #[cfg(unix)]
        if std::os::unix::fs::MetadataExt::mode(&fs::metadata(&path)?) & 0o022 != 0 {
            return Err("runner configuration must not be writable by other users".into());
        }
        let local: Self = serde_json::from_slice(&fs::read(&path)?)
            .map_err(|e| format!("runner configuration: {e}"))?;
        let path = path.canonicalize()?;
        for repo in local.repositories.values() {
            // Otherwise a pulled commit could choose the check command.
            if repo
                .checkout
                .canonicalize()
                .is_ok_and(|c| path.starts_with(c))
            {
                return Err("keep the runner configuration outside the game repository".into());
            }
            if repo.integrate.as_ref().is_some_and(|i| {
                let safe = |s: &str| {
                    !s.is_empty() && !s.starts_with('-') && !s.contains(char::is_whitespace)
                };
                !safe(&i.branch)
                    || i.branch.contains([':', '*', '?', '[', '^', '~', '\\'])
                    || i.checks.is_empty()
                    || i.checks.iter().any(|c| c.trim().is_empty())
                    || i.remote.as_deref().is_some_and(|r| !safe(r))
            }) {
                return Err("runner configuration: integrate needs a branch and the names of the required checks".into());
            }
            if repo.checks.len() > contracts::change::MAX_CHECKS
                || repo.checks.iter().any(|c| {
                    c.name.trim().is_empty()
                        || c.name.len() > 100
                        || c.command.is_empty()
                        || c.timeout_seconds == 0
                })
            {
                return Err("runner configuration: invalid check".into());
            }
        }
        Ok(local)
    }

    pub fn state_dir(&self) -> Result<PathBuf> {
        match &self.state_dir {
            Some(dir) if dir.is_absolute() => Ok(dir.clone()),
            Some(_) => Err("state_dir must be absolute".into()),
            None => Ok(xdg("XDG_STATE_HOME", ".local/state")?.join("age/runner")),
        }
    }

    /// GitHub names ignore case.
    pub fn repository(&self, slug: &str) -> Option<&Repository> {
        self.repositories
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(slug))
            .map(|(_, repo)| repo)
    }
}
