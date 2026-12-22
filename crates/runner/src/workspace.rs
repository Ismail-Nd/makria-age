//! Per-run isolated workspaces.
//!
//! Layout under the runner data dir:
//! ```text
//! <root>/repos/<hash>.git      runner-owned bare mirror of the game repo
//! <root>/runs/<run_id>/        run scratch (MCP config, ...)
//! <root>/runs/<run_id>/work    git worktree on agent/<handle>/<run8>
//! ```
//! The member's own checkout is only ever *read* (cloned from); worktrees and
//! branches are created in the runner's mirror, never in the user's repo.

use std::path::{Path, PathBuf};

use contracts::RunAssignment;
use tokio::process::Command;

#[derive(Debug, thiserror::Error)]
pub enum WorkspaceError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("git {args} failed: {stderr}")]
    Git { args: String, stderr: String },
}

#[derive(Debug, Clone)]
pub struct WorkspaceManager {
    root: PathBuf,
}

/// A prepared run workspace.
#[derive(Debug, Clone)]
pub struct Workspace {
    pub run_dir: PathBuf,
    pub workdir: PathBuf,
    /// Set when the workspace is a git worktree.
    pub git: Option<GitWorkspace>,
}

#[derive(Debug, Clone)]
pub struct GitWorkspace {
    pub mirror: PathBuf,
    pub branch: String,
    pub base_commit: String,
}

/// What is left after cleanup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceOutcome {
    pub branch: Option<String>,
    /// Commit holding the agent's changes, if it changed anything.
    pub commit: Option<String>,
}

/// `agent/<handle>/<first 8 hex of run id>`, with the handle made ref-safe.
pub fn branch_name(handle: &str, run_id: &uuid::Uuid) -> String {
    let safe: String = handle
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let safe = safe.trim_matches('-');
    let safe = if safe.is_empty() { "agent" } else { safe };
    let short: String = run_id.simple().to_string().chars().take(8).collect();
    format!("agent/{safe}/{short}")
}

/// Stable 64-bit FNV-1a, for mirror directory names.
fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

async fn git(cwd: Option<&Path>, args: &[&str]) -> Result<String, WorkspaceError> {
    let mut cmd = Command::new("git");
    if let Some(cwd) = cwd {
        cmd.arg("-C").arg(cwd);
    }
    // Never run repository hooks, never prompt for credentials.
    cmd.args(["-c", "core.hooksPath=/dev/null"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    let out = cmd.output().await?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(WorkspaceError::Git {
            args: args.join(" "),
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        })
    }
}

impl WorkspaceManager {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn mirror_path(&self, repo: &str) -> PathBuf {
        self.root
            .join("repos")
            .join(format!("{:016x}.git", fnv1a(repo)))
    }

    /// Create (or refresh) the runner's bare mirror of `repo`.
    async fn ensure_mirror(&self, repo: &str) -> Result<PathBuf, WorkspaceError> {
        let mirror = self.mirror_path(repo);
        if mirror.join("HEAD").exists() {
            // Update branches that exist upstream. No --prune: agent branches
            // live only in the mirror.
            git(
                Some(&mirror),
                &["fetch", "--quiet", "origin", "+refs/heads/*:refs/heads/*"],
            )
            .await?;
        } else {
            tokio::fs::create_dir_all(mirror.parent().expect("parent")).await?;
            let source = resolve_repo(repo);
            git(
                None,
                &[
                    "clone",
                    "--bare",
                    "--quiet",
                    &source,
                    &mirror.to_string_lossy(),
                ],
            )
            .await?;
        }
        Ok(mirror)
    }

    /// Prepare the workspace for `a`: a git worktree if the run has a repo,
    /// otherwise an empty directory.
    pub async fn prepare(&self, a: &RunAssignment) -> Result<Workspace, WorkspaceError> {
        let run_dir = self.root.join("runs").join(a.run_id.to_string());
        let workdir = run_dir.join("work");
        if run_dir.exists() {
            // Leftover from a crashed attempt.
            tokio::fs::remove_dir_all(&run_dir).await?;
        }
        tokio::fs::create_dir_all(&run_dir).await?;
        let Some(repo) = a.repo.as_deref().filter(|r| !r.trim().is_empty()) else {
            tokio::fs::create_dir_all(&workdir).await?;
            return Ok(Workspace {
                run_dir,
                workdir,
                git: None,
            });
        };
        let mirror = self.ensure_mirror(repo).await?;
        git(Some(&mirror), &["worktree", "prune"]).await?;
        let branch = branch_name(&a.agent_handle, &a.run_id);
        git(
            Some(&mirror),
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                &branch,
                &workdir.to_string_lossy(),
                "HEAD",
            ],
        )
        .await?;
        let base_commit = git(Some(&workdir), &["rev-parse", "HEAD"]).await?;
        Ok(Workspace {
            run_dir,
            workdir,
            git: Some(GitWorkspace {
                mirror,
                branch,
                base_commit,
            }),
        })
    }

    /// Commit whatever the agent changed onto its branch (in the mirror),
    /// remove the worktree and the run directory.
    pub async fn finish(
        &self,
        ws: &Workspace,
        agent_handle: &str,
        message: &str,
    ) -> Result<WorkspaceOutcome, WorkspaceError> {
        let mut outcome = WorkspaceOutcome {
            branch: None,
            commit: None,
        };
        if let Some(g) = &ws.git {
            outcome.branch = Some(g.branch.clone());
            if ws.workdir.exists() {
                outcome.commit = commit_all(&ws.workdir, agent_handle, message, &g.base_commit)
                    .await
                    .unwrap_or_else(|e| {
                        tracing::warn!(error = %e, "could not commit agent changes");
                        None
                    });
            }
            let _ = git(
                Some(&g.mirror),
                &[
                    "worktree",
                    "remove",
                    "--force",
                    &ws.workdir.to_string_lossy(),
                ],
            )
            .await;
            let _ = git(Some(&g.mirror), &["worktree", "prune"]).await;
        }
        if ws.run_dir.exists() {
            tokio::fs::remove_dir_all(&ws.run_dir).await?;
        }
        Ok(outcome)
    }
}

/// Stage everything and commit as the agent. Returns the new HEAD if HEAD
/// moved past `base` (the agent may also have committed itself).
async fn commit_all(
    workdir: &Path,
    agent_handle: &str,
    message: &str,
    base: &str,
) -> Result<Option<String>, WorkspaceError> {
    git(Some(workdir), &["add", "-A"]).await?;
    let has_staged = git(Some(workdir), &["diff", "--cached", "--quiet"])
        .await
        .is_err();
    if has_staged {
        let name = format!("user.name={agent_handle} (Makria agent)");
        let email = format!("user.email={agent_handle}@agents.makria.invalid");
        git(
            Some(workdir),
            &[
                "-c",
                &name,
                "-c",
                &email,
                "commit",
                "--quiet",
                "--no-verify",
                "-m",
                message,
            ],
        )
        .await?;
    }
    let head = git(Some(workdir), &["rev-parse", "HEAD"]).await?;
    Ok((head != base).then_some(head))
}

/// Local relative paths are made absolute; URLs pass through.
fn resolve_repo(repo: &str) -> String {
    let p = Path::new(repo);
    if repo.contains("://") || repo.starts_with("git@") || p.is_absolute() {
        return repo.to_string();
    }
    std::fs::canonicalize(p)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| repo.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::tests::assignment;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("makria-{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    async fn make_source_repo(dir: &Path) {
        git(Some(dir), &["init", "--quiet", "-b", "main"])
            .await
            .unwrap();
        std::fs::write(dir.join("project.godot"), "config_version=5\n").unwrap();
        git(Some(dir), &["add", "-A"]).await.unwrap();
        git(
            Some(dir),
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "--quiet",
                "-m",
                "init",
            ],
        )
        .await
        .unwrap();
    }

    #[test]
    fn branch_names_are_safe() {
        let id = uuid::Uuid::parse_str("abcdef12-0000-0000-0000-000000000000").unwrap();
        assert_eq!(
            branch_name("nadia-world", &id),
            "agent/nadia-world/abcdef12"
        );
        assert_eq!(
            branch_name("Nadia World!", &id),
            "agent/nadia-world/abcdef12"
        );
        assert_eq!(branch_name("..", &id), "agent/agent/abcdef12");
    }

    #[tokio::test]
    async fn worktree_lifecycle_never_touches_source_checkout() {
        let src = temp_dir("src");
        let data = temp_dir("data");
        make_source_repo(&src).await;

        let mut a = assignment();
        a.repo = Some(src.to_string_lossy().into_owned());
        let mgr = WorkspaceManager::new(&data);
        let ws = mgr.prepare(&a).await.unwrap();
        let g = ws.git.clone().unwrap();
        assert_eq!(g.branch, "agent/nadia-world/11111111");
        assert!(ws.workdir.join("project.godot").exists());
        assert!(ws.workdir.starts_with(&data));

        // The agent edits a file.
        std::fs::write(ws.workdir.join("world.md"), "# World\n").unwrap();
        let out = mgr.finish(&ws, &a.agent_handle, "agent run").await.unwrap();
        assert_eq!(out.branch.as_deref(), Some("agent/nadia-world/11111111"));
        let commit = out.commit.expect("changes committed");
        assert!(!ws.run_dir.exists());

        // The commit is on the agent branch in the mirror.
        let tip = git(Some(&g.mirror), &["rev-parse", &g.branch])
            .await
            .unwrap();
        assert_eq!(tip, commit);
        let files = git(
            Some(&g.mirror),
            &["show", "--name-only", "--format=", &commit],
        )
        .await
        .unwrap();
        assert_eq!(files, "world.md");

        // Source checkout: no new branch, no worktree, clean tree.
        let branches = git(Some(&src), &["branch", "--format=%(refname:short)"])
            .await
            .unwrap();
        assert_eq!(branches, "main");
        let worktrees = git(Some(&src), &["worktree", "list"]).await.unwrap();
        assert_eq!(worktrees.lines().count(), 1);
        assert_eq!(
            git(Some(&src), &["status", "--porcelain"]).await.unwrap(),
            ""
        );

        // A second run reuses (and refreshes) the mirror.
        let mut b = assignment();
        b.run_id = uuid::Uuid::new_v4();
        b.repo = a.repo.clone();
        let ws2 = mgr.prepare(&b).await.unwrap();
        assert_eq!(ws2.git.as_ref().unwrap().mirror, g.mirror);
        let out2 = mgr.finish(&ws2, &b.agent_handle, "noop").await.unwrap();
        assert_eq!(out2.commit, None, "no changes → no commit");

        std::fs::remove_dir_all(src).unwrap();
        std::fs::remove_dir_all(data).unwrap();
    }

    #[tokio::test]
    async fn repo_less_run_gets_plain_directory() {
        let data = temp_dir("data");
        let mgr = WorkspaceManager::new(&data);
        let a = assignment();
        let ws = mgr.prepare(&a).await.unwrap();
        assert!(ws.git.is_none() && ws.workdir.is_dir());
        let out = mgr.finish(&ws, "x", "m").await.unwrap();
        assert_eq!(
            out,
            WorkspaceOutcome {
                branch: None,
                commit: None
            }
        );
        std::fs::remove_dir_all(data).unwrap();
    }
}
