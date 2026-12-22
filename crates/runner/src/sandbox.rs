//! Bubblewrap boundary for the harness and for checks. There is no unsandboxed fallback.
use crate::Result;
use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::process::Command;

pub const WORK: &str = "/workspace";
pub const HOME: &str = "/home/agent";

pub struct Sandbox<'a> {
    pub work: &'a Path,
    /// Runner-owned directory next to the worktree, never visible inside.
    pub run_dir: &'a Path,
    /// Directories below the worktree that may be written. An empty path is the whole worktree.
    pub writable: Vec<PathBuf>,
    /// Committed files that look like credentials. They read as empty.
    pub masked: &'a [String],
    pub read_only: Vec<PathBuf>,
    /// Harness sign-in files, writable so that the harness can refresh its own login.
    pub credentials: Vec<(PathBuf, String)>,
    /// Only the harness needs its model service. Checks never get a network.
    pub network: bool,
}

impl Sandbox<'_> {
    pub fn command(&self, program: &[String]) -> Result<Command> {
        let empty = self.run_dir.join("empty");
        fs::write(&empty, "")?;
        let info = info(self.run_dir);
        let _ = fs::remove_file(&info);
        // The shell only opens descriptor 3, where bwrap reports the PID of the sandbox.
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c")
            .arg(r#"exec bwrap --info-fd 3 "$@" 3>"$0""#)
            .arg(info);
        cmd.args([
            "--unshare-all",
            "--die-with-parent",
            "--new-session",
            "--cap-drop",
            "ALL",
        ]);
        if self.network {
            cmd.arg("--share-net");
        }
        cmd.args(["--ro-bind", "/usr", "/usr"]);
        for dir in ["/bin", "/sbin", "/lib", "/lib64", "/lib32"] {
            match fs::read_link(dir) {
                Ok(target) => cmd.arg("--symlink").arg(target).arg(dir),
                Err(_) => cmd.args(["--ro-bind-try", dir, dir]),
            };
        }
        for file in [
            "alternatives",
            "ca-certificates",
            "group",
            "hosts",
            "ld.so.cache",
            "localtime",
            "nsswitch.conf",
            "passwd",
            "pki/tls/certs",
            "pki/ca-trust/extracted",
            "resolv.conf",
            "ssl/certs",
            "ssl/openssl.cnf",
        ] {
            let file = format!("/etc/{file}");
            cmd.args(["--ro-bind-try", &file, &file]);
        }
        cmd.args(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"]);
        let mut path = String::new();
        for dir in &self.read_only {
            if !dir.starts_with("/usr") {
                cmd.arg("--ro-bind").arg(dir).arg(dir);
            }
            if dir.join("bin").is_dir() {
                path += &format!("{}/bin:", dir.display());
            }
        }
        path += "/usr/local/bin:/usr/bin:/bin";
        cmd.args(["--tmpfs", HOME]);
        for (from, to) in &self.credentials {
            cmd.arg("--bind").arg(from).arg(to);
        }
        // The base is read-only, then each approved directory is opened for writing.
        let whole = self.writable.iter().any(|w| w.as_os_str().is_empty());
        cmd.arg(if whole { "--bind" } else { "--ro-bind" })
            .arg(self.work)
            .arg(WORK);
        if !whole {
            for dir in &self.writable {
                cmd.arg("--bind")
                    .arg(self.work.join(dir))
                    .arg(Path::new(WORK).join(dir));
            }
        }
        for name in std::iter::once(".git").chain(self.masked.iter().map(String::as_str)) {
            cmd.arg("--ro-bind")
                .arg(&empty)
                .arg(Path::new(WORK).join(name));
        }
        cmd.args(["--remount-ro", "/", "--chdir", WORK, "--"])
            .args(program);
        // bwrap itself is found through the runner's PATH. Nothing else is inherited.
        cmd.env_clear()
            .env("PATH", path)
            .env("HOME", HOME)
            .env("TMPDIR", "/tmp")
            .env("LANG", "C.UTF-8")
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        Ok(cmd)
    }
}

fn info(run_dir: &Path) -> PathBuf {
    run_dir.join("sandbox.json")
}

/// Fail before touching any repository if the operating system cannot enforce the boundary.
pub async fn probe() -> Result<()> {
    let temporary = crate::Workspace::new()?;
    let run_dir = temporary.0.as_path();
    let work = run_dir.join("work");
    fs::create_dir(&work)?;
    fs::write(work.join(".git"), "")?;
    let sandbox = Sandbox {
        work: &work,
        run_dir,
        writable: vec![],
        masked: &[],
        read_only: vec![],
        credentials: vec![],
        network: false,
    };
    let status = sandbox
        .command(&["/bin/sh".into(), "-c".into(), "! touch denied".into()])?
        .status()
        .await;
    if !status.is_ok_and(|s| s.success()) {
        return Err("sandbox unavailable, repository work refused".into());
    }
    gone(run_dir).await
}

/// Wait until every process in the last sandbox is dead. Its first process dies last.
pub async fn gone(run_dir: &Path) -> Result<()> {
    let Ok(text) = fs::read(info(run_dir)) else {
        return Ok(());
    };
    let Some(pid) = serde_json::from_slice::<Value>(&text)
        .ok()
        .and_then(|v| v["child-pid"].as_u64())
    else {
        return Ok(());
    };
    let start = Instant::now();
    while let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) {
        // The state follows the parenthesized name. A zombie has no processes left.
        let zombie = stat
            .rsplit_once(") ")
            .is_none_or(|(_, s)| s.starts_with(['Z', 'X']));
        // After a reboot the number may belong to something else.
        if zombie || !stat.contains("(bwrap)") {
            break;
        }
        if start.elapsed() > Duration::from_secs(10) {
            return Err("sandbox processes are still running".into());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let _ = fs::remove_file(info(run_dir));
    Ok(())
}

/// Find a program the way a shell would, without running it.
pub fn find(name: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
}
