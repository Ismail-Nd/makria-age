//! Synchronize only the approved checkout and branch. Never stage, commit or force push.
use crate::fs::{expand_home, git_cmd_for_args, git_stdout};
use crate::game_repository::{github_slug, inspect};
use std::{path::Path, process::Stdio, sync::Mutex};

static RUNNING: Mutex<()> = Mutex::new(());
const CHANGED: &str = "Checkout changed. Check the branch and start sync again.";
const ACCESS: &str =
    "Git could not reach the team repository. Check your connection and Git credentials.";

fn branch(root: &Path) -> Result<String, String> {
    let name = git_stdout(root, &["symbolic-ref", "--quiet", "HEAD"])
        .ok_or("Switch to a local branch before syncing.")?;
    Ok(name.strip_prefix("refs/heads/").ok_or(CHANGED)?.to_owned())
}

fn validate(root: &Path, repo: &str) -> Result<(), String> {
    inspect(root)?;
    for args in [
        &["remote", "get-url", "--all", "origin"][..],
        &["remote", "get-url", "--push", "--all", "origin"],
    ] {
        let url = git_stdout(root, args).ok_or("Configure origin first.")?;
        if !github_slug(&url).is_some_and(|slug| slug.eq_ignore_ascii_case(repo)) {
            return Err(
                "Both fetch and push must use the team repository as their only origin.".into(),
            );
        }
    }
    Ok(())
}

fn git(root: &Path, args: &[&str]) -> Result<i32, String> {
    git_cmd_for_args(args)
        .current_dir(root)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()
        .and_then(|s| s.code())
        .ok_or_else(|| "Could not run Git.".into())
}

fn clean(root: &Path) -> Result<(), String> {
    let dir = git_stdout(root, &["rev-parse", "--absolute-git-dir"]).ok_or(CHANGED)?;
    if [
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "rebase-merge",
        "rebase-apply",
        "sequencer",
        "BISECT_LOG",
        "index.lock",
    ]
    .iter()
    .any(|name| Path::new(&dir).join(name).exists())
    {
        return Err("Finish the current Git operation before syncing.".into());
    }
    // An empty result is clean only if Git itself succeeded.
    let args = [
        "status",
        "--porcelain=v1",
        "--untracked-files=normal",
        "--ignore-submodules=none",
    ];
    let result = git_cmd_for_args(&args)
        .current_dir(root)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .output()
        .map_err(|_| CHANGED)?;
    if !result.status.success() {
        return Err(CHANGED.into());
    }
    if !result.stdout.is_empty() {
        return Err("Sync paused. Commit or stash local changes first.".into());
    }
    Ok(())
}

pub(crate) fn sync(
    root: &Path,
    approved: &str,
    push: bool,
    create: bool,
    repo: Option<&str>,
) -> Result<&'static str, String> {
    let _guard = RUNNING
        .try_lock()
        .map_err(|_| "Another game sync is running.")?;
    if let Some(slug) = repo {
        validate(root, slug)?;
    }
    if branch(root)? != approved {
        return Err(CHANGED.into());
    }
    clean(root)?;
    let head = git_stdout(root, &["rev-parse", "--verify", "HEAD"]);
    let target = format!("refs/heads/{approved}");
    let tracking = format!("refs/remotes/origin/{approved}");
    let remote = match git(
        root,
        &["ls-remote", "--exit-code", "--heads", "origin", &target],
    )? {
        0 => {
            let spec = format!("{target}:{tracking}");
            if git(
                root,
                &[
                    "fetch",
                    "--no-tags",
                    "--no-recurse-submodules",
                    "--no-write-fetch-head",
                    "--refmap=",
                    "origin",
                    &spec,
                ],
            )? != 0
            {
                return Err(ACCESS.into());
            }
            Some(git_stdout(root, &["rev-parse", "--verify", &tracking]).ok_or(CHANGED)?)
        }
        2 if create && push => None,
        2 => {
            return Err(
                "Branch missing on origin. Use Push commits to publish it explicitly.".into(),
            )
        }
        _ => return Err(ACCESS.into()),
    };
    if branch(root)? != approved || head != git_stdout(root, &["rev-parse", "--verify", "HEAD"]) {
        return Err(CHANGED.into());
    }
    if let Some(slug) = repo {
        validate(root, slug)?;
    }
    clean(root)?;
    let local = head.ok_or("Create a first commit before syncing this branch.")?;
    if let Some(other) = remote {
        if other == local {
            return Ok("current");
        }
        if git(root, &["merge-base", "--is-ancestor", &local, &other])? == 0 {
            if create {
                return Err("Remote is ahead. Get updates before pushing.".into());
            }
            if git(
                root,
                &[
                    "merge",
                    "--ff-only",
                    "--no-autostash",
                    "--no-overwrite-ignore",
                    &other,
                ],
            )? != 0
            {
                return Err("Fast-forward blocked. An ignored local file or missing Git LFS content can cause this. Inspect your checkout in the IDE.".into());
            }
            return Ok("updated");
        }
        if git(root, &["merge-base", "--is-ancestor", &other, &local])? != 0 {
            return Err(
                "Branches diverged. Resolve the history in your IDE before syncing.".into(),
            );
        }
        if !push {
            return Ok("ahead");
        }
    }
    if git(
        root,
        &[
            "-c",
            "remote.origin.mirror=false",
            "push",
            "--no-follow-tags",
            "--recurse-submodules=no",
            "origin",
            &format!("{local}:{target}"),
        ],
    )? != 0
    {
        return Err(
            "Push rejected. Check repository access, branch protection and remote changes.".into(),
        );
    }
    Ok("pushed")
}

#[tauri::command]
pub async fn game_branch(
    window: tauri::WebviewWindow,
    cwd: String,
    repo: String,
) -> Result<String, String> {
    if window.label() != "main" {
        return Err("Use the main AGE window.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let root = expand_home(&cwd);
        validate(&root, &repo)?;
        branch(&root)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn game_sync(
    window: tauri::WebviewWindow,
    cwd: String,
    repo: String,
    branch: String,
    push: bool,
    create: bool,
) -> Result<&'static str, String> {
    if window.label() != "main" {
        return Err("Use the main AGE window.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        sync(&expand_home(&cwd), &branch, push, create, Some(&repo))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn two_devices_exchange_commits_without_overwriting_work() {
        let base = std::env::temp_dir().join(format!("AGE sync {}", std::process::id()));
        fs::create_dir(&base).unwrap();
        let a = base.join("a");
        let b = base.join("b");
        let run = |dir: &Path, args: &[&str]| assert_eq!(git(dir, args).unwrap(), 0, "{args:?}");
        run(&base, &["init", "--bare", "-b", "main", "central"]);
        run(&base, &["clone", "central", "a"]);
        let commit = |dir: &Path, name: &str| {
            fs::write(dir.join(name), name).unwrap();
            run(dir, &["add", name]);
            run(
                dir,
                &[
                    "-c",
                    "user.name=Tester",
                    "-c",
                    "user.email=test@example.org",
                    "commit",
                    "--no-gpg-sign",
                    "-m",
                    name,
                ],
            );
        };
        commit(&a, "one");
        assert!(sync(&a, "main", true, false, None).is_err());
        assert_eq!(sync(&a, "main", true, true, None).unwrap(), "pushed");
        run(&base, &["clone", "central", "b"]);
        commit(&a, "two");
        assert_eq!(sync(&a, "main", false, false, None).unwrap(), "ahead");
        assert_eq!(sync(&a, "main", true, false, None).unwrap(), "pushed");
        fs::write(b.join("one"), "unsaved").unwrap();
        assert!(sync(&b, "main", true, false, None)
            .unwrap_err()
            .contains("paused"));
        assert_eq!(fs::read_to_string(b.join("one")).unwrap(), "unsaved");
        fs::write(b.join("one"), "one").unwrap();
        assert_eq!(sync(&b, "main", false, false, None).unwrap(), "updated");
        assert!(b.join("two").exists());
        assert_eq!(sync(&b, "main", true, false, None).unwrap(), "current");
        assert!(sync(&b, "other", true, false, None).is_err());
        commit(&b, "three");
        commit(&a, "four");
        assert_eq!(sync(&b, "main", true, false, None).unwrap(), "pushed");
        assert!(sync(&a, "main", true, false, None)
            .unwrap_err()
            .contains("diverged"));
        assert!(a.join("four").exists());
        run(
            &a,
            &[
                "remote",
                "set-url",
                "origin",
                "https://github.com/org/game.git",
            ],
        );
        assert!(validate(&a, "org/game").is_ok());
        run(
            &a,
            &[
                "remote",
                "set-url",
                "--push",
                "origin",
                "https://github.com/org/wrong.git",
            ],
        );
        assert!(validate(&a, "org/game").is_err());
        fs::remove_dir_all(base).unwrap();
    }
}
