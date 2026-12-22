//! Two AGE devices on one computer: separate processes, sessions, home folders and checkouts.
//! Run desktop/tests/two-device-pilot.sh. It supplies Studio and a disposable database.
use crate::{fs::clone_repo_sync, game_sync::sync, makria::request};
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    time::{Duration, Instant},
};

const REPO: &str = "studio/harbor";

/// One device. Reads an operation per line and answers with the desktop's real result.
#[test]
#[ignore = "started by two_device_pilot"]
fn device() {
    for line in std::io::stdin().lines() {
        let v: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let text = |i: usize| v[i].as_str().unwrap().to_owned();
        let result = match v[0].as_str().unwrap() {
            "api" => request(text(1), text(2), v[3].clone()),
            "clone" => {
                clone_repo_sync("git@github.com:studio/harbor.git", &text(1)).map(Value::from)
            }
            "sync" => sync(
                Path::new(&text(1)),
                &text(2),
                v[3] == true,
                v[4] == true,
                Some(REPO),
            )
            .map(Value::from),
            op => panic!("{op}"),
        };
        println!(
            "\n@@{}",
            match result {
                Ok(v) => json!({"ok":v}),
                Err(e) => json!({"err":e}),
            }
        );
    }
}

/// A device sees only its own home. Inherited Git settings could reach a real remote.
fn isolated(program: impl AsRef<std::ffi::OsStr>, home: &Path) -> Command {
    let mut command = Command::new(program);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    command
        .env("HOME", home)
        .env_remove("XDG_CONFIG_HOME")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        // The stand-in is reached over ssh and LFS over file. Nothing else is allowed.
        .env("GIT_ALLOW_PROTOCOL", "ssh:file");
    command
}

struct Device {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    home: PathBuf,
    game: PathBuf,
}
type Outcome = Result<Value, String>;
impl Device {
    fn start(base: &Path, name: &str, port: u16) -> Self {
        let home = base.join(name);
        fs::create_dir(&home).unwrap();
        let ssh = home.join("ssh");
        // Stands in for GitHub over SSH. `network` holds this device's connection state.
        fs::write(
            &ssh,
            format!(
                "#!/bin/sh\nfor last; do :; done\ncase \"$(cat '{0}/network'):$last\" in\nup:*|readonly:git-upload-pack*) cd '{1}/remote' && eval \"$last\";;\nstalled:*) exec sleep 8;;\n*) echo 'Permission denied (publickey).' >&2; exit 255;;\nesac\n",
                home.display(),
                base.display()
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&ssh, fs::Permissions::from_mode(0o700)).unwrap();
        }
        fs::write(home.join("network"), "up").unwrap();
        fs::write(
            home.join(".gitconfig"),
            format!(
                "[user]\nname={name}\nemail={name}@example.org\n[core]\nsshCommand='{}'\n[commit]\ngpgSign=false\n[lfs]\nurl=file://{}/remote/studio/harbor.git\n",
                ssh.display(),
                base.display()
            ),
        )
        .unwrap();
        let mut child = isolated(std::env::current_exe().unwrap(), &home)
            .args(["--ignored", "--exact", "pilot::device", "--nocapture"])
            .env("MAKRIA_DESKTOP_PORT", port.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let device = Self {
            input: child.stdin.take().unwrap(),
            output: BufReader::new(child.stdout.take().unwrap()),
            child,
            game: home.join("harbor"),
            home,
        };
        device.git(&["lfs", "install"]);
        device
    }
    fn send(&mut self, op: Value) {
        writeln!(self.input, "{op}").unwrap();
    }
    fn receive(&mut self) -> Outcome {
        for line in (&mut self.output).lines() {
            if let Some(v) = line.unwrap().strip_prefix("@@") {
                let v: Value = serde_json::from_str(v).unwrap();
                return match v.get("err") {
                    Some(e) => Err(e.as_str().unwrap().into()),
                    None => Ok(v["ok"].clone()),
                };
            }
        }
        panic!("device stopped");
    }
    fn api(&mut self, method: &str, path: &str, body: Value) -> Outcome {
        self.send(json!(["api", method, path, body]));
        self.receive()
    }
    fn start_sync(&mut self, branch: &str, create: bool) {
        self.send(json!(["sync", self.game, branch, true, create]));
    }
    fn sync(&mut self) -> Outcome {
        self.start_sync("main", false);
        self.receive()
    }
    fn clone_game(&mut self) -> Outcome {
        self.send(json!(["clone", self.home]));
        self.receive()
    }
    fn network(&self, state: &str) {
        fs::write(self.home.join("network"), state).unwrap();
    }
    fn try_git(&self, args: &[&str]) -> (bool, String) {
        let dir = if self.game.exists() {
            &self.game
        } else {
            &self.home
        };
        let out = isolated("git", &self.home)
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
        let text = [out.stdout, out.stderr].concat();
        (
            out.status.success(),
            String::from_utf8_lossy(&text).trim().to_owned(),
        )
    }
    fn git(&self, args: &[&str]) -> String {
        let (ok, text) = self.try_git(args);
        assert!(ok, "{args:?}: {text}");
        text
    }
    fn write(&self, name: &str, text: &str) {
        fs::write(self.game.join(name), text).unwrap();
    }
    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.game.join(name)).unwrap()
    }
    fn commit(&self, name: &str, text: &str) -> String {
        self.write(name, text);
        self.git(&["add", "--", name]);
        self.git(&["commit", "-m", name]);
        self.head()
    }
    fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"])
    }
}
impl Drop for Device {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Studio(Child);
impl Studio {
    fn start(port: u16) -> Self {
        let child = Command::new(std::env::var("AGE_PILOT_STUDIO").unwrap())
            .env("BIND_ADDR", format!("127.0.0.1:{port}"))
            .env("STUDIO_URL", format!("http://127.0.0.1:{port}"))
            .env("SESSION_SECRET", "disposable-pilot-secret-for-loopback")
            .env("STUDIO_DEV_LOGIN", "1")
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let studio = Self(child);
        let end = Instant::now() + Duration::from_secs(15);
        while ureq::get(&format!("http://127.0.0.1:{port}/api/v1/ready"))
            .call()
            .is_err()
        {
            assert!(Instant::now() < end, "Studio did not start");
            std::thread::sleep(Duration::from_millis(100));
        }
        studio
    }
}
impl Drop for Studio {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Folder(PathBuf);
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn refused(result: Outcome, reason: &str) {
    let error = result.unwrap_err();
    assert!(error.contains(reason), "{error}");
}

#[test]
#[ignore = "run desktop/tests/two-device-pilot.sh"]
fn two_device_pilot() {
    let step = |s: &str| eprintln!("PILOT {s}");
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let studio = Studio::start(port);
    let folder =
        Folder(std::env::temp_dir().join(format!("AGE pilot {}", uuid::Uuid::new_v4().simple())));
    let base = folder.0.clone();
    fs::create_dir(&base).unwrap();
    let central = base.join("remote/studio/harbor.git");
    assert!(Command::new("git")
        .args(["init", "-q", "--bare", "-b", "main"])
        .arg(&central)
        .status()
        .unwrap()
        .success());
    let mut a = Device::start(&base, "ana", port);
    let mut b = Device::start(&base, "ben", port);
    let mut c = Device::start(&base, "cat", port);

    for (device, alias) in [(&mut a, "ana"), (&mut b, "ben"), (&mut c, "cat")] {
        let who = device.api("POST", "login", json!({"alias":alias})).unwrap();
        assert_eq!(who["name"], alias);
    }
    let project = a.api("POST", "projects", json!({"name":"Harbor"})).unwrap();
    let project = format!("projects/{}", project["id"].as_str().unwrap());
    let desk = format!("{project}/desk");
    let roles = a.api("GET", &desk, Value::Null).unwrap()["roles"].clone();
    let contributor = roles
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "Contributor")
        .unwrap()["id"]
        .clone();
    let invite = a
        .api(
            "POST",
            &format!("{project}/invitations"),
            json!({"role_ids":[contributor]}),
        )
        .unwrap();
    let accept = format!("invitations/{}/accept", invite["token"].as_str().unwrap());
    b.api("POST", &accept, json!({})).unwrap();
    refused(c.api("POST", &accept, json!({})), "already used");
    refused(c.api("GET", &desk, Value::Null), "Studio rejected");
    a.api(
        "PATCH",
        &format!("{project}/repository"),
        json!({"expected":null,"game_repo":REPO}),
    )
    .unwrap();
    assert_eq!(b.api("GET", &desk, Value::Null).unwrap()["game_repo"], REPO);
    step("invitation joined the second identity; reuse and the outsider were refused");

    a.clone_game().unwrap();
    a.commit("map.txt", "one\n");
    refused(a.sync(), "Branch missing");
    a.start_sync("main", true);
    assert_eq!(a.receive().unwrap(), "pushed");
    b.clone_game().unwrap();
    assert_eq!(a.head(), b.head());
    let task = a
        .api(
            "POST",
            &format!("{project}/tasks"),
            json!({"title":"Light the pier"}),
        )
        .unwrap();
    b.api(
        "PATCH",
        &format!("tasks/{}", task["id"].as_str().unwrap()),
        json!({"status":"in_progress"}),
    )
    .unwrap();
    let state = |d: &mut Device| d.api("GET", &desk, Value::Null).unwrap()["tasks"].clone();
    assert_eq!(state(&mut a), state(&mut b));
    assert_eq!(state(&mut a)[0]["status"], "in_progress");
    step("both devices have the same commit and task state");

    let next = a.commit("map.txt", "two\n");
    assert_eq!(a.sync().unwrap(), "pushed");
    let before = b.head();
    b.write("map.txt", "unsaved\n");
    b.write("sketch.txt", "untracked\n");
    refused(b.sync(), "Commit or stash");
    assert_eq!((b.read("map.txt"), b.head()), ("unsaved\n".into(), before));
    assert_eq!(b.read("sketch.txt"), "untracked\n");
    b.write("map.txt", "one\n");
    fs::remove_file(b.game.join("sketch.txt")).unwrap();
    assert_eq!(b.sync().unwrap(), "updated");
    assert_eq!(b.head(), next);
    // An ignored local file must survive a teammate committing the same name.
    fs::write(b.game.join(".git/info/exclude"), "local.cfg\n").unwrap();
    b.write("local.cfg", "mine\n");
    a.commit("local.cfg", "shared\n");
    assert_eq!(a.sync().unwrap(), "pushed");
    refused(b.sync(), "Fast-forward blocked");
    assert_eq!(b.read("local.cfg"), "mine\n");
    assert_eq!(b.head(), next);
    fs::remove_file(b.game.join("local.cfg")).unwrap();
    assert_eq!(b.sync().unwrap(), "updated");
    step("dirty, untracked and ignored files survived; sync resumed after cleanup");

    // Both commit, then sync at the same moment. One wins and the other keeps its work.
    let (ours, theirs) = (a.commit("ana.txt", "a\n"), b.commit("ben.txt", "b\n"));
    a.start_sync("main", false);
    b.start_sync("main", false);
    let (first, second) = (a.receive(), b.receive());
    assert_eq!(
        first.is_ok() as u8 + second.is_ok() as u8,
        1,
        "{first:?} {second:?}"
    );
    assert_eq!((a.head(), b.head()), (ours, theirs));
    let (winner, loser) = if first.is_ok() {
        (&mut a, &mut b)
    } else {
        (&mut b, &mut a)
    };
    refused(loser.sync(), "diverged");
    loser.git(&["merge", "-m", "Join both", "origin/main"]);
    assert_eq!(loser.sync().unwrap(), "pushed");
    assert_eq!(winner.sync().unwrap(), "updated");
    assert_eq!(a.head(), b.head());
    assert_eq!(
        (a.read("ben.txt"), b.read("ana.txt")),
        ("b\n".into(), "a\n".into())
    );
    step("simultaneous pushes kept both commits; divergence paused until merged");

    let hook = central.join("hooks/pre-receive");
    fs::write(
        &hook,
        "#!/bin/sh\nwhile read _ _ ref; do [ \"$ref\" != refs/heads/main ] || { echo 'protected branch' >&2; exit 1; }; done\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let shared = b.head();
    let blocked = a.commit("map.txt", "protected\n");
    refused(a.sync(), "branch protection");
    assert_eq!(a.head(), blocked);
    assert_eq!(b.sync().unwrap(), "current");
    assert_eq!(b.head(), shared);
    a.git(&["switch", "-c", "review/map"]);
    refused(a.sync(), "Checkout changed");
    a.start_sync("review/map", true);
    assert_eq!(a.receive().unwrap(), "pushed");
    fs::remove_file(&hook).unwrap();
    a.git(&["switch", "main"]);
    assert_eq!(a.sync().unwrap(), "pushed");
    assert_eq!(b.sync().unwrap(), "updated");
    step("a protected branch refused the push; a review branch was accepted");

    let known = b.head();
    a.network("denied");
    let waiting = a.commit("map.txt", "denied\n");
    refused(a.sync(), "Git credentials");
    a.network("readonly");
    refused(a.sync(), "Push rejected");
    assert_eq!((a.head(), b.sync().unwrap()), (waiting, "current".into()));
    assert_eq!(b.head(), known);
    a.network("stalled");
    let started = Instant::now();
    refused(a.sync(), "Check your connection");
    assert!(started.elapsed() < Duration::from_secs(7));
    a.network("up");
    assert_eq!(a.sync().unwrap(), "pushed");
    assert_eq!(b.sync().unwrap(), "updated");
    step("revoked, read-only and stalled access failed safely; restored access recovered");

    b.network("offline");
    b.commit("map.txt", "offline one\n");
    let last = b.commit("map.txt", "offline two\n");
    refused(b.sync(), "Check your connection");
    drop(studio);
    refused(a.api("GET", &desk, Value::Null), "Could not reach");
    refused(
        a.api(
            "POST",
            &format!("{project}/tasks"),
            json!({"title":"Lost while offline"}),
        ),
        "Could not reach",
    );
    let _studio = Studio::start(port);
    b.network("up");
    assert_eq!(b.sync().unwrap(), "pushed");
    assert_eq!(a.sync().unwrap(), "updated");
    assert_eq!(a.head(), last);
    // Sessions outlive a Studio restart, and a refused change is not replayed later.
    assert_eq!(state(&mut a), state(&mut b));
    assert_eq!(state(&mut a).as_array().unwrap().len(), 1);
    step("offline commits and a restarted Studio recovered without signing in again");

    a.git(&["lfs", "track", "*.bin"]);
    a.git(&["add", ".gitattributes"]);
    let big = "texture ".repeat(4000);
    a.commit("rock.bin", &big);
    assert!(a
        .git(&["cat-file", "-p", "HEAD:rock.bin"])
        .starts_with("version https://git-lfs"));
    assert_eq!(a.sync().unwrap(), "pushed");
    assert_eq!(b.sync().unwrap(), "updated");
    assert_eq!(b.read("rock.bin"), big);
    let leaves = "leaf ".repeat(4000);
    // Ordinary changes in the same commit must not be half-applied when an object is missing.
    a.write("map.txt", "with trees\n");
    a.git(&["rm", "-q", "ana.txt"]);
    a.write("rock.bin", &leaves);
    a.git(&["add", "map.txt", "rock.bin"]);
    a.commit("tree.bin", &leaves);
    assert_eq!(a.sync().unwrap(), "pushed");
    let (store, away) = (central.join("lfs"), base.join("lfs-away"));
    fs::rename(&store, &away).unwrap();
    let held = b.head();
    refused(b.sync(), "Git LFS files could not be downloaded");
    assert_eq!(b.head(), held);
    assert_eq!(b.git(&["status", "--porcelain"]), "");
    assert_eq!(b.read("rock.bin"), big);
    // The client may have recreated an empty store while looking for the object.
    let _ = fs::remove_dir_all(&store);
    fs::rename(&away, &store).unwrap();
    assert_eq!(b.sync().unwrap(), "updated");
    assert_eq!((b.head(), b.read("tree.bin")), (a.head(), leaves));
    step("LFS content arrived; a missing object left the checkout unchanged until restored");

    b.api("POST", "logout", json!({})).unwrap();
    refused(b.api("GET", &desk, Value::Null), "Sign in again");
    assert!(a.api("GET", &desk, Value::Null).is_ok());
    step("signing out one device left the other signed in");
}
