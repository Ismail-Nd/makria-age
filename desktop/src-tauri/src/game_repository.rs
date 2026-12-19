//! Offline repository inspection. Never expose raw Git URLs to the renderer.
use crate::fs::{expand_home, git_stdout, path_to_js};
use std::path::Path;

pub(super) fn github_slug(url: &str) -> Option<String> {
    let raw = [
        "https://github.com/",
        "git@github.com:",
        "ssh://git@github.com/",
    ]
    .iter()
    .find_map(|prefix| url.strip_prefix(prefix))?
    .trim_end_matches('/');
    let slug = raw.strip_suffix(".git").unwrap_or(raw);
    let (owner, name) = slug.split_once('/')?;
    if owner.is_empty()
        || owner.len() > 39
        || owner.starts_with('-')
        || owner.ends_with('-')
        || !owner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        || matches!(name, "" | "." | "..")
        || name.len() > 100
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return None;
    }
    Some(slug.to_owned())
}

#[derive(serde::Serialize)]
pub struct Checkout {
    root: String,
    github: Option<String>,
}

pub(super) fn inspect(path: &Path) -> Result<Checkout, String> {
    let error = "Choose the root folder of an existing Git checkout.";
    if !path.is_absolute() || !path.join(".git").exists() {
        return Err(error.into());
    }
    let top = git_stdout(path, &["rev-parse", "--show-toplevel"]).ok_or(error)?;
    if path.canonicalize().map_err(|_| error)?
        != Path::new(&top).canonicalize().map_err(|_| error)?
    {
        return Err(error.into());
    }
    let github =
        git_stdout(path, &["remote", "get-url", "origin"]).and_then(|url| github_slug(&url));
    Ok(Checkout {
        root: path_to_js(Path::new(&top)),
        github,
    })
}

#[tauri::command]
pub async fn inspect_game_repository(
    window: tauri::WebviewWindow,
    cwd: String,
) -> Result<Checkout, String> {
    if window.label() != "main" {
        return Err("Use the main AGE window.".into());
    }
    tauri::async_runtime::spawn_blocking(move || inspect(&expand_home(&cwd)))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_github_identifiers_cross_the_bridge() {
        for url in [
            "https://github.com/org/game.git",
            "git@github.com:org/game.git",
            "ssh://git@github.com/org/game",
        ] {
            assert_eq!(github_slug(url).as_deref(), Some("org/game"));
        }
        for url in [
            "https://token@github.com/org/game",
            "https://fakegithub.com/org/game",
            "https://github.com/org/game?key=x",
            "file:///private",
            "git@github.com:org/../repo",
        ] {
            assert!(github_slug(url).is_none());
        }
    }

    #[test]
    fn checks_real_git_root_without_contacting_origin() {
        let dir = std::env::temp_dir().join(format!("age game {}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        assert!(inspect(&dir).is_err());
        let git = |args: &[&str]| {
            assert!(std::process::Command::new("git")
                .current_dir(&dir)
                .args(args)
                .status()
                .unwrap()
                .success())
        };
        git(&["init", "-q"]);
        let local = inspect(&dir).unwrap();
        assert!(local.github.is_none());
        assert_eq!(
            Path::new(&local.root).canonicalize().unwrap(),
            dir.canonicalize().unwrap()
        );
        git(&[
            "remote",
            "add",
            "origin",
            "git@github.com:studio/harbor.git",
        ]);
        assert_eq!(
            inspect(&dir).unwrap().github.as_deref(),
            Some("studio/harbor")
        );
        std::fs::create_dir(dir.join("nested")).unwrap();
        assert!(inspect(&dir.join("nested")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
