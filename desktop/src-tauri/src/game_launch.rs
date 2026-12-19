//! Launch a user-selected project with an installed engine. No shell or project-supplied command.
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

fn project(root: &Path, relative: &Path) -> Result<(PathBuf, bool), String> {
    if !relative
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err("Choose a project inside the current folder.".into());
    }
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let path = root
        .join(relative)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if !path.starts_with(&root) || !path.is_file() {
        return Err("Manifest must be a file inside the project.".into());
    }
    let godot = path.file_name().is_some_and(|s| s == "project.godot");
    if !godot
        && !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("uproject"))
    {
        return Err("Select a Godot or Unreal project.".into());
    }
    Ok((path, godot))
}

fn engine_command(bin: &Path, file: &Path, godot: bool, folder: &Path) -> Command {
    let mut cmd = Command::new(bin);
    cmd.current_dir(folder);
    if godot {
        cmd.arg("--path").arg(folder);
    } else {
        cmd.arg(file).arg("-game");
    }
    cmd
}

fn launch(cwd: &str, manifest: &str) -> Result<(), String> {
    let root = crate::fs::expand_home(cwd)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let (file, godot) = project(&root, Path::new(manifest))?;
    let folder = file.parent().ok_or("Missing project folder")?;
    let names: &[&str] = if godot {
        &["godot4", "godot"]
    } else {
        &["UnrealEditor"]
    };
    let key = if godot { "AGE_GODOT" } else { "AGE_UNREAL" };
    let bin = std::env::var_os(key)
        .map(PathBuf::from)
        .or_else(|| {
            names
                .iter()
                .find_map(|name| crate::harness::resolve_gui_binary(name))
        })
        .filter(|p| p.is_absolute())
        .and_then(|p| p.canonicalize().ok())
        .filter(|p| p.is_file() && !p.starts_with(&root))
        .ok_or_else(|| {
            format!(
                "Engine unavailable. Set {key} to the installed editor executable and restart AGE."
            )
        })?;
    let mut cmd = engine_command(&bin, &file, godot, folder);
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[tauri::command]
pub async fn play_game(
    window: tauri::WebviewWindow,
    cwd: String,
    manifest: String,
) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Use the main AGE window.".into());
    }
    tauri::async_runtime::spawn_blocking(move || launch(&cwd, &manifest))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn launch_arguments_are_separate_and_preserve_spaces() {
        let dir = Path::new("Dawn Ridge");
        let godot = engine_command(Path::new("godot"), &dir.join("project.godot"), true, dir);
        assert_eq!(godot.get_current_dir(), Some(dir));
        assert_eq!(
            godot.get_args().collect::<Vec<_>>(),
            ["--path", "Dawn Ridge"]
        );
        let unreal = engine_command(
            Path::new("UnrealEditor"),
            Path::new("New Game.uproject"),
            false,
            dir,
        );
        assert_eq!(
            unreal.get_args().collect::<Vec<_>>(),
            ["New Game.uproject", "-game"]
        );
    }
    #[test]
    fn checks_manifest_and_containment() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let game = root.join("game");
        std::fs::create_dir_all(&game).unwrap();
        for name in ["project.godot", "Map.uproject", "other.txt"] {
            std::fs::write(game.join(name), "").unwrap();
        }
        assert!(project(&game, Path::new("project.godot")).unwrap().1);
        assert!(!project(&root, Path::new("game/Map.uproject")).unwrap().1);
        assert!(project(&game, Path::new("other.txt")).is_err());
        assert!(project(&game, Path::new("../game/Map.uproject")).is_err());
        assert!(project(&root, &game.join("project.godot")).is_err());
        #[cfg(unix)]
        {
            std::fs::write(root.join("out.uproject"), "").unwrap();
            std::os::unix::fs::symlink(root.join("out.uproject"), game.join("link.uproject"))
                .unwrap();
            assert!(project(&game, Path::new("link.uproject")).is_err());
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
