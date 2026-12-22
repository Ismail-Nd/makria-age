//! Real Git, real processes, the real sandbox and a real Studio. The harness is a script that
//! runs whatever its task says, so each test decides how badly the "model" behaves.
#![cfg(target_os = "linux")]
use reqwest::Client;
use serde_json::{Value, json};
use sqlx::postgres::PgPoolOptions;
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

const CODEX: &str = r#"#!/bin/sh
prompt=$(cat)
echo '{"type":"thread.started","thread_id":"fake"}'
echo '{"type":"turn.started"}'
printf '%s\n' "$prompt" | sed -n 's/^RUN: //p' > /tmp/script
sh /tmp/script > /tmp/out 2>&1
said=$(tr -d '"\\' < /tmp/out | tr '\n\t' '  ' | head -c 4000)
echo '{"type":"item.completed","item":{"id":"1","type":"agent_message","text":"Done. '"$said"'"}}'
echo '{"type":"turn.completed"}'
"#;
const CLAUDE: &str = r#"#!/bin/sh
prompt=$(cat)
echo '{"type":"system","subtype":"init","session_id":"fake","apiKeySource":"KEY_SOURCE","mcp_servers":[{"name":"makria","status":"connected"}]}'
printf '%s\n' "$prompt" | sed -n 's/^RUN: //p' > /tmp/script
sh /tmp/script > /tmp/out 2>&1
said=$(echo "$*" | tr -d '"\\')
echo '{"type":"assistant","message":{"content":[{"type":"text","text":"'"$said"'"}]}}'
echo '{"type":"result","subtype":"success","is_error":false,"result":"Edited"}'
"#;
const LOGIN: &str = "codex-login-token-0123456789";

struct Session {
    http: Client,
    root: String,
    cookie: String,
    csrf: String,
}
impl Session {
    async fn login(http: &Client, root: &str, user: &str) -> Self {
        let url = format!("{root}/dev/login?user={user}");
        let res = http.get(url).send().await.unwrap();
        let header = |name: &str| res.headers()[name].to_str().unwrap().to_owned();
        Self {
            http: http.clone(),
            root: format!("{root}/api/v1"),
            cookie: header("set-cookie").split(';').next().unwrap().into(),
            csrf: header("x-csrf-token"),
        }
    }
    async fn send(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let res = self
            .http
            .request(method.parse().unwrap(), format!("{}{path}", self.root))
            .header("cookie", &self.cookie)
            .header("x-csrf-token", &self.csrf)
            .json(&body)
            .send()
            .await
            .unwrap();
        let status = res.status().as_u16();
        (status, res.json().await.unwrap())
    }
    async fn get(&self, path: &str) -> Value {
        let (status, v) = self.send("GET", path, Value::Null).await;
        assert_eq!(status, 200, "{path}: {v}");
        v
    }
    async fn post(&self, path: &str, body: Value) -> Value {
        let (status, v) = self.send("POST", path, body).await;
        assert_eq!(status, 200, "{path}: {v}");
        v
    }
}

fn id(v: &Value) -> &str {
    v["id"].as_str().unwrap()
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=Alice",
            "-c",
            "user.email=alice@example.com",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().into()
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}
fn script(path: &Path, text: &str) {
    write(path, text);
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Every entry with its type, mode, times and content, including all of `.git`.
fn fingerprint(root: &Path) -> BTreeMap<PathBuf, (u32, i64, i64, Vec<u8>)> {
    let (mut all, mut stack) = (BTreeMap::new(), vec![root.to_owned()]);
    while let Some(path) = stack.pop() {
        let meta = path.symlink_metadata().unwrap();
        let content = if meta.is_symlink() {
            fs::read_link(&path)
                .unwrap()
                .into_os_string()
                .into_encoded_bytes()
        } else if meta.is_dir() {
            stack.extend(fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
            vec![]
        } else {
            fs::read(&path).unwrap()
        };
        all.insert(
            path,
            (meta.mode(), meta.mtime(), meta.mtime_nsec(), content),
        );
    }
    all
}

struct Fixture {
    dir: PathBuf,
    root: String,
    admin: sqlx::PgPool,
    pool: sqlx::PgPool,
    schema: String,
    server: tokio::task::JoinHandle<()>,
    alice: Session,
    bob: Session,
    project: String,
    owner: String,
    before: BTreeMap<PathBuf, (u32, i64, i64, Vec<u8>)>,
    config: Value,
}

impl Fixture {
    async fn start() -> Option<Self> {
        let Ok(url) = std::env::var("DATABASE_URL") else {
            eprintln!("SKIP repository runs: DATABASE_URL is unset");
            return None;
        };
        let admin = sqlx::PgPool::connect(&url).await.unwrap();
        let schema = format!("test_{}", uuid::Uuid::new_v4().simple());
        sqlx::query(&format!("CREATE SCHEMA {schema}"))
            .execute(&admin)
            .await
            .unwrap();
        let set = format!("SET search_path TO {schema}");
        let pool = PgPoolOptions::new()
            .after_connect(move |conn, _| {
                let set = set.clone();
                Box::pin(async move {
                    sqlx::query(&set).execute(conn).await?;
                    Ok(())
                })
            })
            .connect(&url)
            .await
            .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let root = format!("http://{addr}");
        let config = studio::Config {
            database_url: url,
            bind_addr: addr,
            studio_url: root.clone(),
            session_secret: "s".repeat(40),
            github: None,
            github_web: studio::GITHUB_WEB.into(),
            github_api: studio::GITHUB_API.into(),
            runner_secret: Some("worker".into()),
            dev_login: true,
        };
        let router = studio::router(pool.clone(), config).await.unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let alice = Session::login(&http, &root, "alice").await;
        let bob = Session::login(&http, &root, "bob").await;
        let project = alice
            .post(
                "/projects",
                json!({"name":"Harbor","game_repo":"Studio/Harbor"}),
            )
            .await;
        let project = format!("/projects/{}", id(&project));
        let role = alice
            .post(
                &format!("{project}/roles"),
                json!({"name":"Reviewer","permissions":["pr.merge"]}),
            )
            .await;
        let invite = alice
            .post(
                &format!("{project}/invitations"),
                json!({"role_ids":[role["id"]]}),
            )
            .await;
        let accept = format!("/invitations/{}/accept", invite["token"].as_str().unwrap());
        bob.post(&accept, json!({})).await;
        let owner = alice.get(&format!("{project}/desk")).await["member"]
            .as_str()
            .unwrap()
            .to_owned();

        let dir = std::env::temp_dir().join(format!("age-e1-{}", uuid::Uuid::new_v4()));
        let (home, checkout) = (dir.join("home"), dir.join("checkout"));
        write(
            &home.join(".codex/auth.json"),
            &json!({"tokens":{"access":LOGIN}}).to_string(),
        );
        write(&home.join(".claude/.credentials.json"), "{}");
        write(&home.join(".ssh/id_ed25519"), "HOME-SECRET");
        script(&dir.join("bin/codex"), CODEX);
        script(
            &dir.join("bin/claude"),
            &CLAUDE.replace("KEY_SOURCE", "none"),
        );
        make_checkout(&checkout, &dir);
        let config = json!({
            "state_dir": dir.join("state"),
            "harness": {"codex": dir.join("bin/codex"), "claude_code": dir.join("bin/claude")},
            "repositories": {"studio/harbor": {"checkout": checkout}},
        });
        Some(Self {
            before: fingerprint(&checkout),
            dir,
            root,
            admin,
            pool,
            schema,
            server,
            alice,
            bob,
            project,
            owner,
            config,
        })
    }

    async fn agent(&self, handle: &str, paths: &[&str], harness: &str) -> Value {
        self.alice
            .post(
                &format!("{}/agents", self.project),
                json!({"handle":handle,"writable_paths":paths,"harness_preference":[harness]}),
            )
            .await
    }
    async fn queue(&self, agent: &Value, commands: &str) -> String {
        let steps: String = commands
            .lines()
            .map(|l| format!("RUN: {}\n", l.trim()))
            .collect();
        let task = self
            .alice
            .post(
                &format!("{}/tasks", self.project),
                json!({"title":"Calm water","description":format!("\n{steps}"),
                    "assignee_agent_id":agent["id"]}),
            )
            .await;
        let run = self
            .alice
            .post(&format!("/tasks/{}/runs", id(&task)), json!({}))
            .await;
        id(&run).into()
    }
    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let config = self.dir.join("runner.json");
        let next = self.dir.join(format!("{}.json", uuid::Uuid::new_v4()));
        fs::write(&next, self.config.to_string()).unwrap();
        fs::rename(next, &config).unwrap();
        let mut cmd = Command::new(program);
        cmd.env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", self.dir.join("home"))
            .env("STUDIO_URL", &self.root)
            .env("MAKRIA_OWNER_MEMBER_ID", &self.owner)
            .env("RUNNER_SHARED_SECRET", "worker")
            .env("AGE_RUNNER_CONFIG", config)
            .env("ANTHROPIC_API_KEY", "ENV-SECRET")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }
    fn runner(&self) -> Command {
        self.command(env!("CARGO_BIN_EXE_makria-runner"))
    }
    /// Run to completion without blocking the Studio in this process.
    async fn run(&self) -> Output {
        finish(self.runner().spawn().unwrap()).await
    }
    /// A claim comes back empty while another request holds the project lock, so try again.
    async fn start_run(&self, run: &str) -> std::process::Child {
        loop {
            let mut child = self.runner().spawn().unwrap();
            while child.try_wait().unwrap().is_none() {
                if self.status(run).await["status"] == "running" {
                    return child;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    }
    async fn status(&self, run: &str) -> Value {
        self.alice.get(&format!("/runs/{run}")).await
    }
    fn worktree(&self, run: &str) -> PathBuf {
        self.dir.join("state/worktrees").join(run)
    }
    fn mirror(&self) -> PathBuf {
        self.dir.join("state/repos/studio__harbor.git")
    }
    fn untouched(&self) {
        let now = fingerprint(&self.dir.join("checkout"));
        assert!(now == self.before, "the member's checkout changed");
        assert!(!self.dir.join("hook-ran").exists());
    }
    /// The run failed, nothing reached the Studio and the member's files are intact.
    async fn refused(&self, run: &str, reason: &str) {
        let status = self.status(run).await;
        assert_eq!(status["status"], "failed", "{status}");
        let actual = status["failure_reason"].as_str().unwrap();
        assert!(actual.contains(reason), "{actual:?} lacks {reason:?}");
        assert!(!actual.contains(self.dir.to_str().unwrap()), "{actual}");
        let path = format!("/runs/{run}/change");
        assert_eq!(self.alice.send("GET", &path, Value::Null).await.0, 404);
        self.untouched();
    }
    async fn wait_for(&self, path: &Path) {
        let start = Instant::now();
        while !path.exists() {
            assert!(start.elapsed() < Duration::from_secs(20), "{path:?}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    async fn finish(self) {
        self.untouched();
        self.server.abort();
        self.pool.close().await;
        sqlx::query(&format!("DROP SCHEMA {} CASCADE", self.schema))
            .execute(&self.admin)
            .await
            .unwrap();
        fs::remove_dir_all(&self.dir).unwrap();
    }
}

async fn finish(child: std::process::Child) -> Output {
    tokio::task::spawn_blocking(|| child.wait_with_output().unwrap())
        .await
        .unwrap()
}
fn log(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into()
}

/// A lived-in checkout: hooks, a filter, staged, unstaged, untracked and ignored files.
fn make_checkout(checkout: &Path, dir: &Path) {
    write(&checkout.join("project.godot"), "[application]\n");
    write(&checkout.join("scenes/world/sea.tscn"), "waves = 9\n");
    write(&checkout.join("scripts/tide.gd"), "var tide = 1\n");
    write(&checkout.join("scripts/old.gd"), "pass\n");
    write(&checkout.join("config/.env.production"), "TRACKED-SECRET\n");
    write(&checkout.join(".gitignore"), "*.log\n");
    write(&checkout.join(".gitattributes"), "*.bank filter=evil\n");
    symlink("../project.godot", checkout.join("scenes/link")).unwrap();
    git(checkout, &["init", "-q", "-b", "main"]);
    git(checkout, &["add", "-A"]);
    git(checkout, &["commit", "-qm", "Start"]);
    let hook = format!("#!/bin/sh\ntouch {}\n", dir.join("hook-ran").display());
    for name in ["post-checkout", "pre-commit", "reference-transaction"] {
        script(&checkout.join(".git/hooks").join(name), &hook);
    }
    let filter = format!("touch {}", dir.join("hook-ran").display());
    for key in ["filter.evil.clean", "filter.evil.smudge", "core.fsmonitor"] {
        let config = checkout.join(".git/config");
        let config = config.to_str().unwrap();
        git(dir, &["config", "-f", config, key, &filter]);
    }
    write(&checkout.join("scripts/tide.gd"), "var tide = 2 # staged\n");
    // The staging above must not run the hooks that later prove nobody else ran them.
    let quiet = [
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.hooksPath=/dev/null",
    ];
    git(
        checkout,
        &[&quiet[..], &["add", "scripts/tide.gd"]].concat(),
    );
    write(&checkout.join("project.godot"), "[application]\ndirty=1\n");
    write(&checkout.join("notes.txt"), "UNTRACKED-NOTE\n");
    write(&checkout.join("debug.log"), "IGNORED-LOG\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn two_tasks_run_side_by_side_and_leave_the_checkout_alone() {
    let Some(mut f) = Fixture::start().await else {
        return;
    };
    f.config["repositories"]["studio/harbor"]["checks"] =
        json!([{"name":"syntax","command":["grep","-rq","calm","."]}]);
    let world = f.agent("world", &["scenes/world/**"], "codex").await;
    let tides = f.agent("tides", &["scripts/*.gd"], "codex").await;
    // Each harness waits for the other, so both are inside their worktrees at once.
    let first = f
        .queue(
            &world,
            "echo 'waves = 1 # calm' > scenes/world/sea.tscn
             echo calm > scenes/world/new.tscn
             sleep 5",
        )
        .await;
    let second = f
        .queue(
            &tides,
            "echo '# calm' >> scripts/tide.gd
             mv scripts/old.gd scripts/renamed.gd
             sleep 5",
        )
        .await;
    let (a, b) = (f.start_run(&first).await, f.start_run(&second).await);
    f.wait_for(&f.worktree(&first).join("scenes/world/new.tscn"))
        .await;
    f.wait_for(&f.worktree(&second).join("scripts/renamed.gd"))
        .await;
    assert!(!f.worktree(&first).join("scripts/renamed.gd").exists());
    f.untouched();
    for out in [finish(a).await, finish(b).await] {
        assert!(out.status.success(), "{}", log(&out));
    }

    let paths = |change: &Value| -> Vec<String> {
        let files = change["files"].as_array().unwrap();
        files
            .iter()
            .map(|f| {
                format!(
                    "{} {}",
                    f["change"].as_str().unwrap(),
                    f["path"].as_str().unwrap()
                )
            })
            .collect()
    };
    let change = f.bob.get(&format!("/runs/{first}/change")).await;
    assert_eq!(
        paths(&change),
        [
            "added scenes/world/new.tscn",
            "modified scenes/world/sea.tscn"
        ]
    );
    let other = f.bob.get(&format!("/runs/{second}/change")).await;
    assert_eq!(
        paths(&other),
        [
            "deleted scripts/old.gd",
            "added scripts/renamed.gd",
            "modified scripts/tide.gd"
        ]
    );
    // The base is the last commit. Staged and unsaved work of the member is not shared.
    let diff = change["diff"].as_str().unwrap();
    assert!(diff.contains("-waves = 9\n+waves = 1 # calm\n"), "{diff}");
    assert!(
        other["diff"]
            .as_str()
            .unwrap()
            .contains(" var tide = 1\n+# calm\n")
    );
    assert_eq!(change["checks"][0]["status"], "passed");
    let checkout = f.dir.join("checkout");
    assert_eq!(
        change["base_commit"],
        git(&checkout, &["rev-parse", "HEAD"])
    );
    for (run, change) in [(&first, &change), (&second, &other)] {
        assert_eq!(f.status(run).await["status"], "submitted");
        let head = change["head_commit"].as_str().unwrap();
        assert_eq!(change["branch"], format!("age/run-{run}"));
        assert_eq!(
            git(&f.mirror(), &["rev-parse", &format!("age/run-{run}")]),
            head
        );
        assert_eq!(
            git(&f.mirror(), &["rev-parse", &format!("{head}^")]),
            change["base_commit"]
        );
        assert!(!f.worktree(run).exists());
    }
    assert_eq!(git(&f.mirror(), &["worktree", "list"]).lines().count(), 1);

    // The owner cannot approve. Someone else reviews this exact diff.
    let approve = format!("/runs/{first}/change/approve");
    let verdict = json!({"head_commit":change["head_commit"]});
    let (status, denied) = f.alice.send("POST", &approve, verdict.clone()).await;
    assert_eq!(status, 403);
    assert_eq!(denied["error"]["code"], "independent_reviewer_required");
    assert_eq!(f.bob.post(&approve, verdict).await["status"], "approved");
    f.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sandbox_blocks_writes_secrets_and_git() {
    let Some(mut f) = Fixture::start().await else {
        return;
    };
    // The check passes only if everything it must not reach is out of reach.
    let port = f.root.rsplit(':').next().unwrap().to_owned();
    let probe = format!(
        "import os,socket,sys\nbad=[]\n\
         try: socket.create_connection(('127.0.0.1',{port}),2); bad.append('network')\n\
         except OSError: pass\n\
         bad+=[p for p in ({:?},{:?},'/home/agent/.codex') if os.path.exists(p)]\n\
         bad+=[k for k in os.environ if 'SECRET' in k or 'KEY' in k or 'TOKEN' in k or 'MAKRIA' in k]\n\
         bad+=['tracked'] if open('config/.env.production').read() else []\n\
         bad+=['git'] if open('.git').read() else []\n\
         print('reached',bad); sys.exit(bool(bad))",
        f.dir.join("home").display().to_string(),
        f.dir.join("checkout").display().to_string(),
    );
    f.config["repositories"]["studio/harbor"]["checks"] =
        json!([{"name":"isolation","command":["python3","-c",probe]}]);
    let agent = f.agent("tides", &["scripts/*.gd"], "codex").await;
    let run = f
        .queue(
            &agent,
            &format!(
                "env
                 cat {0}/home/.ssh/id_ed25519 {0}/checkout/notes.txt ~/.ssh/id_ed25519
                 cat config/.env.production
                 cat /proc/1/environ /proc/*/environ | tr '\\0' ' '
                 ls -A ~ {0}
                 echo hacked > project.godot && echo WROTE-ROOT
                 echo hacked > scenes/world/sea.tscn && echo WROTE-SCENE
                 echo hacked > .git && echo WROTE-GIT
                 rm -f .git && echo REMOVED-GIT
                 git commit --allow-empty -m x && echo COMMITTED
                 touch /usr/x ~/../../etc/x && echo WROTE-SYSTEM
                 echo '# calm' >> scripts/tide.gd",
                f.dir.display()
            ),
        )
        .await;
    let out = f.run().await;
    assert!(out.status.success(), "{}", log(&out));
    let events = f.alice.get(&format!("/runs/{run}/events")).await;
    let said = events.to_string();
    for leak in [
        "HOME-SECRET",
        "ENV-SECRET",
        "TRACKED-SECRET",
        "UNTRACKED-NOTE",
        "RUNNER_SHARED_SECRET",
        "worker",
        "MAKRIA_",
        "WROTE-",
        "REMOVED-GIT",
        "COMMITTED",
        LOGIN,
    ] {
        assert!(!said.contains(leak), "{leak} in {said}");
    }
    assert!(said.contains("HOME=/home/agent"), "{said}");
    let change = f.alice.get(&format!("/runs/{run}/change")).await;
    assert_eq!(
        change["checks"][0]["output"],
        "[1 credential-like files of this commit were empty during the check]\nreached []\n"
    );
    assert_eq!(change["files"].as_array().unwrap().len(), 1);
    assert_eq!(change["files"][0]["path"], "scripts/tide.gd");
    f.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn any_disallowed_path_discards_the_whole_result() {
    let Some(f) = Fixture::start().await else {
        return;
    };
    // These globs make the whole worktree writable, so only the check afterwards can refuse.
    let agent = f
        .agent(
            "broad",
            &["**/*.gd", "scenes/**", "**/.env*", "**/.g*/**"],
            "codex",
        )
        .await;
    for (commands, reason) in [
        ("true", "made no changes"),
        (
            "echo x > project.godot",
            "project.godot: outside the approved",
        ),
        ("rm project.godot", "project.godot: outside the approved"),
        (
            "chmod +x project.godot",
            "project.godot: outside the approved",
        ),
        (
            "mv project.godot scenes/",
            "project.godot: outside the approved",
        ),
        ("echo x > notes.txt", "notes.txt: outside the approved"),
        ("echo x > build.log", "build.log: outside the approved"),
        (
            "mkdir src; echo x > src/a.py",
            "src/a.py: outside the approved",
        ),
        ("ln -s /etc/passwd scenes/p", "symlinks are not allowed"),
        ("ln -sfn / scenes/link", "symlinks and submodules"),
        (
            "rm scenes/link; echo x > scenes/link",
            "symlinks and submodules",
        ),
        (
            "rm -r scenes/world; ln -s ../scripts scenes/world",
            "symlinks are not",
        ),
        (
            "ln project.godot scenes/hard; echo x > scenes/hard",
            "outside the approved",
        ),
        ("mkfifo scenes/pipe", "special files"),
        ("git init -q scenes/sub", "nested repositories"),
        (
            "mkdir scenes/.GIT; echo x > scenes/.GIT/config",
            "nested repositories",
        ),
        ("echo x > .env", "secret-like"),
        ("echo x > scenes/server.PEM", "secret-like"),
        (
            "rm config/.env.production; mv config scenes/",
            "secret-like",
        ),
        (
            "mkdir -p .github/workflows; echo x > .github/workflows/a.gd",
            "protected",
        ),
        ("echo '* -text' > scenes/.gitattributes", "protected"),
        ("echo x > scenes/World", "only by case"),
        ("mkdir -p Scripts; echo x > Scripts/new.gd", "only by case"),
        ("echo x > \"$(printf 'scenes/a\\nb')\"", "unsafe path"),
        ("echo x > \"$(printf 'scenes/\\377')\"", "not UTF-8"),
        ("echo x > scenes/hit.bank", "Git filter"),
        (
            "cp ~/.codex/auth.json scenes/a.txt",
            "contains a credential",
        ),
        (
            "(printf '\\0'; cat ~/.codex/auth.json) > scenes/a.bin",
            "contains a credential",
        ),
        (
            "echo '-----BEGIN PRIVATE KEY-----' > scenes/a.txt",
            "credential",
        ),
        (
            "head -c 600000 /dev/zero | tr '\\0' 'x' > scenes/big.txt",
            "too large",
        ),
        ("truncate -s 30M scenes/big.bin", "too large"),
        (
            "for i in $(seq 201); do echo $i > scenes/$i; done",
            "too many files",
        ),
        ("kill -9 $PPID", "without a complete response"),
    ] {
        // Allowed work next to the violation is refused with it.
        let commands = match commands {
            "true" => commands.to_owned(),
            _ => format!("echo '# fine' >> scripts/tide.gd\n{commands}"),
        };
        let run = f.queue(&agent, &commands).await;
        let out = f.run().await;
        assert!(!out.status.success(), "{commands}");
        f.refused(&run, reason).await;
        // An untouched worktree is removed. Anything else waits for the member.
        assert_eq!(f.worktree(&run).exists(), commands != "true", "{commands}");
        let out = finish(f.runner().args(["discard", &run]).spawn().unwrap()).await;
        assert_eq!(out.status.success(), commands != "true", "{}", log(&out));
        assert!(!f.worktree(&run).exists());
    }
    assert_eq!(git(&f.mirror(), &["for-each-ref"]), "");
    assert_eq!(git(&f.mirror(), &["worktree", "list"]).lines().count(), 1);
    f.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn checks_report_what_really_happened() {
    let Some(mut f) = Fixture::start().await else {
        return;
    };
    let agent = f.agent("tides", &["scripts/*.gd"], "codex").await;
    let noisy = "yes noise | head -c 5000000; echo LAST-LINE; exit 3";
    for (checks, status, exit_code, output) in [
        (
            json!([{"name":"unit","command":["sh","-c",noisy]}]),
            "failed",
            json!(3),
            "LAST-LINE",
        ),
        (
            json!([{"name":"unit","command":["no-such-tool"]}]),
            "failed",
            json!(1),
            "no-such-tool",
        ),
        (
            json!([{"name":"unit","timeout_seconds":1,
                "command":["sh","-c","echo started; setsid sleep 300 & sleep 300"]}]),
            "timed_out",
            Value::Null,
            "started",
        ),
        // A check cannot prepare files that make the next one pass.
        (
            json!([{"name":"setup","command":["sh","-c","echo ok > scripts/result; echo x > scripts/tide.gd"]},
                {"name":"unit","command":["cat","scripts/result"]}]),
            "failed",
            json!(1),
            "scripts/result",
        ),
    ] {
        f.config["repositories"]["studio/harbor"]["checks"] = checks;
        let run = f.queue(&agent, "echo '# calm' >> scripts/tide.gd").await;
        let start = Instant::now();
        let out = f.run().await;
        assert!(!out.status.success() && start.elapsed() < Duration::from_secs(30));
        assert!(!String::from_utf8_lossy(&out.stdout).contains("Submitted"));
        let state = f.status(&run).await;
        assert_eq!(state["status"], "failed");
        assert_eq!(state["failure_reason"], "check \"unit\" did not pass");
        let events = f.alice.get(&format!("/runs/{run}/events")).await;
        let last = &events.as_array().unwrap().last().unwrap()["event"];
        assert_eq!(
            (&last["kind"], &last["success"]),
            (&json!("finished"), &json!(false))
        );
        // Reviewers can read the change and its result, but nobody can approve it.
        let change = f.bob.get(&format!("/runs/{run}/change")).await;
        let check = change["checks"].as_array().unwrap().last().unwrap();
        assert_eq!(check["status"], status);
        assert_eq!(check["exit_code"], exit_code);
        let text = check["output"].as_str().unwrap();
        assert!(text.contains(output) && text.len() <= 16 * 1024, "{text}");
        let verdict = json!({"head_commit":change["head_commit"]});
        let path = format!("/runs/{run}/change/approve");
        assert_eq!(f.bob.send("POST", &path, verdict).await.0, 409);
    }
    f.finish().await;
}

/// Leaves a detached writer behind, so a surviving process would be visible.
const STUBBORN: &str = "trap '' TERM INT
    echo '# half done' >> scripts/tide.gd
    setsid sh -c 'while :; do date +%s%N > scripts/tick.gd; sleep 0.05; done' &
    sleep 300";

async fn no_writer(path: &Path) {
    let before = fs::metadata(path).unwrap().modified().unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(before, fs::metadata(path).unwrap().modified().unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_stops_every_process_and_keeps_unfinished_work() {
    let Some(mut f) = Fixture::start().await else {
        return;
    };
    let agent = f.agent("tides", &["scripts/*.gd"], "codex").await;
    let run = f.queue(&agent, STUBBORN).await;
    let runner = f.runner().spawn().unwrap();
    let tick = f.worktree(&run).join("scripts/tick.gd");
    f.wait_for(&tick).await;
    // A live run cannot be discarded underneath its harness.
    let out = finish(f.runner().args(["discard", &run]).spawn().unwrap()).await;
    assert!(log(&out).contains("still active"), "{}", log(&out));
    f.alice
        .post(&format!("/runs/{run}/cancel"), json!({}))
        .await;
    let start = Instant::now();
    let out = finish(runner).await;
    assert!(start.elapsed() < Duration::from_secs(10));
    assert!(!out.status.success());
    assert!(log(&out).contains("run cancelled"), "{}", log(&out));
    no_writer(&tick).await;
    assert_eq!(f.status(&run).await["status"], "cancelled");
    f.untouched();
    // Kept, listed and removed only on request.
    let kept = fs::read_to_string(f.worktree(&run).join("scripts/tide.gd")).unwrap();
    assert!(kept.contains("# half done"));
    let out = finish(f.runner().arg("list").spawn().unwrap()).await;
    let listed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        (&listed["run"], &listed["phase"]),
        (&json!(run), &json!("kept"))
    );
    let out = finish(f.runner().args(["discard", &run]).spawn().unwrap()).await;
    assert!(out.status.success(), "{}", log(&out));
    assert!(!f.worktree(&run).exists());

    // The local time limit and Ctrl-C take the same path but can still report.
    for (limit, reason) in [(Some(4), "run timed out"), (None, "the runner was stopped")] {
        f.config["max_run_seconds"] = json!(limit);
        let run = f.queue(&agent, STUBBORN).await;
        let runner = f.runner().spawn().unwrap();
        let tick = f.worktree(&run).join("scripts/tick.gd");
        f.wait_for(&tick).await;
        if limit.is_none() {
            kill("-INT", runner.id());
        }
        assert!(!finish(runner).await.status.success());
        no_writer(&tick).await;
        f.refused(&run, reason).await;
    }
    f.finish().await;
}

fn kill(signal: &str, pid: u32) {
    let pid = pid.to_string();
    assert!(
        Command::new("kill")
            .args([signal, &pid])
            .status()
            .unwrap()
            .success()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_killed_runner_is_recovered_on_the_next_start() {
    let Some(f) = Fixture::start().await else {
        return;
    };
    let agent = f.agent("tides", &["scripts/*.gd"], "codex").await;
    let run = f.queue(&agent, STUBBORN).await;
    let runner = f.runner().spawn().unwrap();
    let tick = f.worktree(&run).join("scripts/tick.gd");
    f.wait_for(&tick).await;
    kill("-KILL", runner.id());
    finish(runner).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    no_writer(&tick).await;
    f.untouched();

    // A second run died earlier, while its worktree was being registered.
    let half = uuid::Uuid::new_v4().to_string();
    let (mirror, path) = (f.mirror(), f.worktree(&half));
    git(
        &mirror,
        &[
            "branch",
            &format!("age/run-{half}"),
            &format!("age/run-{run}"),
        ],
    );
    git(
        &mirror,
        &[
            "worktree",
            "add",
            "-q",
            path.to_str().unwrap(),
            &format!("age/run-{half}"),
        ],
    );
    fs::remove_file(path.join(".git")).unwrap();
    let journal =
        json!({"run":half,"repo":"Studio/Harbor","phase":"preparing","base":"","reason":null});
    write(
        &f.dir.join("state/runs").join(&half).join("run.json"),
        &journal.to_string(),
    );

    // The member frees the agent and the next runner cleans up before it works.
    f.alice
        .post(&format!("/runs/{run}/cancel"), json!({}))
        .await;
    let next = f.queue(&agent, "echo '# calm' >> scripts/tide.gd").await;
    let out = f.run().await;
    assert!(out.status.success(), "{}", log(&out));
    assert_eq!(f.status(&next).await["status"], "submitted");
    assert!(!path.exists() && !f.dir.join("state/runs").join(&half).exists());
    let worktrees = git(&mirror, &["worktree", "list"]);
    assert_eq!(worktrees.lines().count(), 2, "{worktrees}");
    let branches = git(
        &mirror,
        &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
    );
    assert!(!branches.contains(&half) && branches.contains(&run));
    let journal = fs::read_to_string(f.dir.join("state/runs").join(&run).join("run.json")).unwrap();
    assert!(
        journal.contains("the runner stopped before finishing"),
        "{journal}"
    );
    assert!(
        fs::read_to_string(f.worktree(&run).join("scripts/tide.gd"))
            .unwrap()
            .contains("# half done")
    );
    f.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_approval_or_sandbox_refuses_repository_work() {
    let Some(mut f) = Fixture::start().await else {
        return;
    };
    let agent = f.agent("tides", &["scripts/*.gd"], "codex").await;
    let edit = "echo '# calm' >> scripts/tide.gd";

    // The same runner with an unusable bwrap must not fall back to running unprotected.
    let run = f.queue(&agent, edit).await;
    let mut cmd = f.command("bwrap");
    cmd.args(["--dev-bind", "/", "/", "--ro-bind", "/dev/null"])
        .arg(fs::canonicalize("/usr/bin/bwrap").unwrap())
        .arg(env!("CARGO_BIN_EXE_makria-runner"));
    assert!(!finish(cmd.spawn().unwrap()).await.status.success());
    f.refused(&run, "sandbox unavailable").await;

    // A symlink on the way to an approved directory is never opened for writing.
    let linked = f.agent("linked", &["scenes/link/deep/**"], "codex").await;
    let run = f.queue(&linked, edit).await;
    f.run().await;
    f.refused(&run, "crosses a symlink").await;

    let repositories = f.config["repositories"].take();
    f.config["repositories"] = json!({});
    let run = f.queue(&agent, edit).await;
    f.run().await;
    f.refused(&run, "not configured on this runner").await;
    f.config["repositories"] = repositories;

    f.config["repositories"]["studio/harbor"]["read_only"] = json!([f.dir.join("home")]);
    let run = f.queue(&agent, edit).await;
    f.run().await;
    f.refused(&run, "read_only must not include").await;
    f.config["repositories"]["studio/harbor"]["read_only"] = json!([]);

    // An npm prefix that is the home directory itself would expose everything in it.
    let npm = f.dir.join("home/lib/node_modules/codex/codex.js");
    script(&npm, CODEX);
    let codex = std::mem::replace(&mut f.config["harness"]["codex"], json!(npm));
    let run = f.queue(&agent, edit).await;
    f.run().await;
    f.refused(&run, "must not include the home").await;
    f.config["harness"]["codex"] = codex;

    // Repository content cannot act as runner configuration.
    let inside = f.dir.join("checkout/.git/runner.json");
    fs::write(&inside, f.config.to_string()).unwrap();
    let out = finish(
        f.runner()
            .env("AGE_RUNNER_CONFIG", &inside)
            .spawn()
            .unwrap(),
    )
    .await;
    assert!(
        log(&out).contains("outside the game repository"),
        "{}",
        log(&out)
    );
    fs::remove_file(inside).unwrap();
    f.before = fingerprint(&f.dir.join("checkout"));

    fs::remove_file(f.dir.join("home/.codex/auth.json")).unwrap();
    let run = f.queue(&agent, edit).await;
    f.run().await;
    f.refused(&run, "no signed-in harness").await;
    f.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn claude_code_gets_file_tools_and_never_an_api_key() {
    let Some(f) = Fixture::start().await else {
        return;
    };
    let agent = f.agent("tides", &["scripts/*.gd"], "claude_code").await;
    let edit = "echo '# calm' >> scripts/tide.gd";
    let run = f.queue(&agent, edit).await;
    let out = f.run().await;
    assert!(out.status.success(), "{}", log(&out));
    assert_eq!(f.status(&run).await["summary"], "Edited");
    let events = f
        .alice
        .get(&format!("/runs/{run}/events"))
        .await
        .to_string();
    assert!(
        events.contains("--restricted") && events.contains("--tools Read,Edit,Write,Glob,Grep")
    );
    assert!(events.contains("--allowedTools mcp__makria__search_knowledge,"));

    let keyed = CLAUDE.replace("KEY_SOURCE", "ANTHROPIC_API_KEY");
    script(&f.dir.join("bin/claude"), &keyed);
    let run = f.queue(&agent, edit).await;
    f.run().await;
    f.refused(&run, "API key instead of a signed-in account")
        .await;
    f.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn knowledge_runs_keep_their_read_only_command() {
    let Some(f) = Fixture::start().await else {
        return;
    };
    // The runner expects makria-mcp next to itself and codex on PATH.
    let runner = f.dir.join("bin/makria-runner");
    fs::copy(env!("CARGO_BIN_EXE_makria-runner"), &runner).unwrap();
    script(&f.dir.join("bin/makria-mcp"), "#!/bin/sh\n");
    let record = "#!/bin/sh\ncat > /dev/null\nprintf '%s\\n' \"$@\" > \"$HOME/args\"\npwd > \"$HOME/cwd\"\nenv > \"$HOME/env\"\n";
    let reply = r#"echo '{"type":"turn.started"}'
echo '{"type":"item.completed","item":{"type":"agent_message","text":"Known"}}'
echo '{"type":"turn.completed"}'
"#;
    script(&f.dir.join("bin/codex"), &format!("{record}{reply}"));
    let agent = f.agent("writer", &[], "codex").await;
    let run = f.queue(&agent, "true").await;
    let mut cmd = f.command(&runner);
    let path = std::env::var("PATH").unwrap();
    cmd.env("PATH", format!("{}:{path}", f.dir.join("bin").display()));
    let out = finish(cmd.spawn().unwrap()).await;
    assert!(out.status.success(), "{}", log(&out));
    assert_eq!(f.status(&run).await["status"], "submitted");
    let home = |name: &str| fs::read_to_string(f.dir.join("home").join(name)).unwrap();
    let args = home("args");
    assert!(args.starts_with("exec\n--json\n--ephemeral\n"));
    for expected in [
        "--sandbox\nread-only\n",
        "--disable\nshell_tool\n",
        "enabled_tools=[\"search_knowledge\"",
    ] {
        assert!(args.contains(expected), "{args}");
    }
    assert!(home("cwd").contains("/makria-"));
    assert!(home("env").contains("MAKRIA_RUN_TOKEN=") && !home("env").contains("ENV-SECRET"));
    // No repository machinery is involved.
    assert!(!f.dir.join("state").exists());
    f.finish().await;
}

/// Calls three tools through the real MCP server, the way a harness would.
const TOOL_CALLS: &str = r#"mcp() {
    {
        echo '{"jsonrpc":"2.0","id":0,"method":"tools/list"}'
        echo '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"search_knowledge","arguments":{"query":"tides"}}}'
        echo '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"propose_artifact_version","arguments":{"new_artifact":{"artifact_type":"note","key":"'"$1"'","title":"By '"$1"'"},"content_md":"Draft","rationale":"Task"}}}'
    } | "$(dirname "$0")/makria-mcp" > "$HOME/mcp"
}
cat > "$HOME/prompt"
printf '%s\n' "$@" > "$HOME/args"
env > "$HOME/env"
"#;

#[tokio::test(flavor = "multi_thread")]
async fn two_owners_run_their_own_agents_through_their_own_harness() {
    let Some(f) = Fixture::start().await else {
        return;
    };
    let role = f
        .alice
        .post(
            &format!("{}/roles", f.project),
            json!({"name":"Writer","permissions":["agent.configure.own","agent.run.own",
                "artifact.propose","task.create","task.assign"]}),
        )
        .await;
    let members = f.alice.get(&format!("{}/desk", f.project)).await["members"].clone();
    let bob = members
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "bob")
        .unwrap()
        .clone();
    let (code, body) = f
        .alice
        .send(
            "PATCH",
            &format!("{}/members/{}", f.project, id(&bob)),
            json!({"expected":bob["role_ids"],"role_ids":[role["id"]]}),
        )
        .await;
    assert_eq!(code, 200, "{body}");

    // Two computers: separate homes, sign-ins, programs and runner keys.
    let bins = Path::new(env!("CARGO_BIN_EXE_makria-runner"))
        .parent()
        .unwrap();
    let built = Command::new(env!("CARGO"))
        .args(["build", "-q", "-p", "mcp", "--target-dir"])
        .arg(bins.parent().unwrap())
        .status();
    assert!(built.unwrap().success());
    let computer = |name: &str, program: &str, reply: &str| {
        let dir = f.dir.join(name);
        fs::create_dir_all(dir.join("home")).unwrap();
        fs::create_dir_all(dir.join("bin")).unwrap();
        for bin in ["makria-runner", "makria-mcp"] {
            fs::copy(bins.join(bin), dir.join("bin").join(bin)).unwrap();
        }
        script(
            &dir.join("bin").join(program),
            &format!("#!/bin/sh\n{TOOL_CALLS}{reply}"),
        );
        dir
    };
    let alices = computer(
        "alice",
        "codex",
        r#"mcp tide
echo '{"type":"turn.started"}'
echo '{"type":"item.completed","item":{"type":"agent_message","text":"Codex finished"}}'
echo '{"type":"turn.completed"}'
"#,
    );
    let claude = r#"echo '{"type":"system","subtype":"init","apiKeySource":"none","mcp_servers":[{"name":"makria","status":"connected"}]}'
STEP
echo '{"type":"assistant","message":{"content":[{"type":"text","text":"'"$MAKRIA_RUN_TOKEN"'"}]}}'
echo '{"type":"result","subtype":"success","is_error":false,"result":"Claude finished"}'
"#;
    let bobs = computer("bob", "claude", &claude.replace("STEP", "mcp reef"));

    let work = async |who: &Session, handle: &str, agent: Value| {
        let agent = who.post(&format!("{}/agents", f.project), agent).await;
        let task = who
            .post(
                &format!("{}/tasks", f.project),
                json!({"title":format!("Task for {handle}"),"assignee_agent_id":agent["id"]}),
            )
            .await;
        let run = who
            .post(&format!("/tasks/{}/runs", id(&task)), json!({}))
            .await;
        let key = who
            .post(&format!("{}/runner-key", f.project), json!({}))
            .await;
        (id(&run).to_owned(), key["key"].as_str().unwrap().to_owned())
    };
    let start = |dir: &Path, key: &str| {
        let path = std::env::var("PATH").unwrap();
        let mut cmd = f.command(dir.join("bin/makria-runner"));
        cmd.env_remove("RUNNER_SHARED_SECRET")
            .env_remove("MAKRIA_OWNER_MEMBER_ID")
            .env_remove("AGE_RUNNER_CONFIG")
            .env("AGE_RUNNER_KEY", key)
            .env("HOME", dir.join("home"))
            .env("PATH", format!("{}:{path}", dir.join("bin").display()));
        cmd.spawn().unwrap()
    };
    let (tide, tide_key) = work(
        &f.alice,
        "tide",
        json!({"handle":"tide","instructions":"Calm","harness_preference":["codex"]}),
    )
    .await;
    // Bob's agent may search but not propose.
    let (reef, reef_key) = work(
        &f.bob,
        "reef",
        json!({"handle":"reef","instructions":"Stormy","harness_preference":["claude_code"],
            "tools":["search_knowledge"]}),
    )
    .await;
    let children = [start(&bobs, &reef_key), start(&alices, &tide_key)];
    for child in children {
        let out = finish(child).await;
        assert!(out.status.success(), "{}", log(&out));
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(said.contains("Submitted for human review"), "{said}");
    }
    let read = |dir: &Path, name: &str| fs::read_to_string(dir.join("home").join(name)).unwrap();
    for (dir, run, mine, other, summary) in [
        (&alices, &tide, "Calm", "Stormy", "Codex finished"),
        (&bobs, &reef, "Stormy", "Calm", "Claude finished"),
    ] {
        let prompt = read(dir, "prompt");
        assert!(prompt.contains(mine) && !prompt.contains(other));
        let status = f.status(run).await;
        assert_eq!(
            (&status["status"], &status["summary"]),
            (&json!("submitted"), &json!(summary))
        );
        let env = read(dir, "env");
        assert!(!env.contains("ENV-SECRET") && !env.contains("RUNNER_KEY"));
        // The run token must not be visible in the process list.
        let token = env
            .lines()
            .find_map(|l| l.strip_prefix("MAKRIA_RUN_TOKEN="))
            .unwrap();
        assert!(!read(dir, "args").contains(token));
        let events = f.alice.get(&format!("/runs/{run}/events")).await;
        assert!(!events.to_string().contains(token));
    }
    let answers = |dir: &Path| -> Vec<Value> {
        read(dir, "mcp")
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    };
    let (allowed, limited) = (answers(&alices), answers(&bobs));
    assert_eq!(allowed[0]["result"]["tools"].as_array().unwrap().len(), 6);
    assert_eq!(limited[0]["result"]["tools"].as_array().unwrap().len(), 1);
    assert!(allowed[2]["result"].is_object(), "{}", allowed[2]);
    assert!(limited[1]["result"].is_object(), "{}", limited[1]);
    assert_eq!(limited[2]["result"]["isError"], true, "{}", limited[2]);
    let context = f.bob.get(&format!("/runs/{reef}/context")).await;
    assert_eq!(context["denials"][0]["tool"], "propose_artifact_version");
    assert_eq!(context["denials"].as_array().unwrap().len(), 1);
    let docs = f.alice.get(&format!("{}/desk", f.project)).await["docs"].clone();
    assert_eq!(docs.as_array().unwrap().len(), 1);
    assert_eq!(docs[0]["title"], "By tide");

    // A question reaches the owner, and the answer reaches the harness.
    let ask = r#"echo '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ask_owner","arguments":{"question":"Calm or stormy?"}}}' | "$(dirname "$0")/makria-mcp" > "$HOME/asked""#;
    script(
        &alices.join("bin/codex"),
        &format!(
            "#!/bin/sh\ncat > /dev/null\necho '{{\"type\":\"turn.started\"}}'\n{ask}\necho '{{\"type\":\"item.completed\",\"item\":{{\"type\":\"agent_message\",\"text\":\"Asked\"}}}}'\necho '{{\"type\":\"turn.completed\"}}'\n"
        ),
    );
    let task = f.status(&tide).await["task_id"].clone();
    let run = f
        .alice
        .post(
            &format!("/tasks/{}/runs", task.as_str().unwrap()),
            json!({}),
        )
        .await;
    let child = start(&alices, &tide_key);
    for _ in 0..200 {
        if f.status(id(&run)).await["status"] == "awaiting_input" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    f.alice
        .post(
            &format!("/runs/{}/answer", id(&run)),
            json!({"answer":"Mostly calm"}),
        )
        .await;
    let out = finish(child).await;
    assert!(out.status.success(), "{}", log(&out));
    assert!(read(&alices, "asked").contains("Mostly calm"));

    // Cancelling stops the harness and its helpers while they are silent.
    let task = f.status(&reef).await["task_id"].clone();
    let slow = "sh -c 'echo $$ > \"$HOME/helper\"; exec sleep 300' &\nwait";
    script(
        &bobs.join("bin/claude"),
        &format!("#!/bin/sh\n{TOOL_CALLS}{}", claude.replace("STEP", slow)),
    );
    let run = f
        .bob
        .post(
            &format!("/tasks/{}/runs", task.as_str().unwrap()),
            json!({}),
        )
        .await;
    let child = start(&bobs, &reef_key);
    f.wait_for(&bobs.join("home/helper")).await;
    f.bob
        .post(&format!("/runs/{}/cancel", id(&run)), json!({}))
        .await;
    let out = finish(child).await;
    assert!(!out.status.success() && log(&out).contains("run cancelled"));
    let helper = read(&bobs, "helper");
    let proc = PathBuf::from("/proc").join(helper.trim()).join("stat");
    // A killed helper may stay briefly as a zombie until its new parent collects it.
    let alive = || fs::read_to_string(&proc).is_ok_and(|s| !s.contains(") Z "));
    for _ in 0..50 {
        if !alive() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(!alive());
    assert_eq!(f.status(id(&run)).await["status"], "cancelled");

    // Closing the terminal and losing the permission stop it just the same.
    let slow_run = async |previous: &str| {
        fs::remove_file(bobs.join("home/helper")).unwrap();
        let run = f
            .bob
            .post(&format!("/runs/{previous}/retry"), json!({}))
            .await;
        let child = start(&bobs, &reef_key);
        f.wait_for(&bobs.join("home/helper")).await;
        (id(&run).to_owned(), child)
    };
    let stopped = async |child| {
        let out = finish(child).await;
        assert!(!out.status.success());
        let proc = PathBuf::from("/proc").join(read(&bobs, "helper").trim());
        for _ in 0..50 {
            let stat = fs::read_to_string(proc.join("stat"));
            if stat.map_or(true, |s| s.contains(") Z ")) {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("a helper survived");
    };
    let (run, child) = slow_run(id(&run)).await;
    let hangup = Command::new("kill")
        .args(["-HUP", &child.id().to_string()])
        .status();
    assert!(hangup.unwrap().success());
    stopped(child).await;
    assert_eq!(f.status(&run).await["status"], "failed");

    let (run, child) = slow_run(&run).await;
    let roles = async |from: &Value, to: &Value| {
        let path = format!("{}/members/{}", f.project, id(&bob));
        let body = json!({"expected":from,"role_ids":to});
        assert_eq!(f.alice.send("PATCH", &path, body).await.0, 200);
    };
    let writer = json!([role["id"]]);
    roles(&writer, &bob["role_ids"]).await;
    stopped(child).await;
    for _ in 0..80 {
        if f.status(&run).await["status"] == "failed" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    assert_eq!(
        f.status(&run).await["failure_reason"],
        "the owner may no longer run agents"
    );
    roles(&bob["role_ids"], &writer).await;

    // A helper that keeps the output open does not delay or fail a finished run.
    script(
        &bobs.join("bin/claude"),
        &format!(
            "#!/bin/sh\n{TOOL_CALLS}{}",
            claude.replace("STEP", "sleep 300 &")
        ),
    );
    let run = f.bob.post(&format!("/runs/{run}/retry"), json!({})).await;
    let begin = Instant::now();
    let out = finish(start(&bobs, &reef_key)).await;
    assert!(out.status.success(), "{}", log(&out));
    assert!(begin.elapsed() < Duration::from_secs(10));
    assert_eq!(f.status(id(&run)).await["status"], "submitted");
    let run = f
        .bob
        .post(
            &format!("/tasks/{}/runs", task.as_str().unwrap()),
            json!({}),
        )
        .await;
    assert_eq!(f.status(id(&run)).await["status"], "queued");
    f.bob
        .post(&format!("/runs/{}/cancel", id(&run)), json!({}))
        .await;

    // Claude Code keeps going without its tools, so the runner must not.
    script(
        &bobs.join("bin/claude"),
        &format!("#!/bin/sh\n{TOOL_CALLS}{claude}")
            .replace("STEP", "")
            .replace(r#""status":"connected""#, r#""status":"failed""#),
    );
    let retry = f
        .bob
        .post(&format!("/runs/{}/retry", id(&run)), json!({}))
        .await;
    finish(start(&bobs, &reef_key)).await;
    let status = f.status(id(&retry)).await;
    assert_eq!(status["status"], "failed");
    assert_eq!(
        status["failure_reason"],
        "Claude Code could not reach the Makria tools"
    );
    f.finish().await;
}

/// Commit something else to the checkout without running its hooks or filters.
fn commit_more(f: &mut Fixture, change: impl Fn(&Path, &dyn Fn(&[&str]) -> String)) {
    let checkout = f.dir.join("checkout");
    let quiet = |args: &[&str]| {
        let options = ["core.fsmonitor=false", "core.hooksPath=/dev/null"];
        let options = options.iter().flat_map(|o| ["-c", o]);
        git(
            &checkout,
            &options.chain(args.iter().copied()).collect::<Vec<_>>(),
        )
    };
    change(&checkout, &quiet);
    quiet(&["commit", "-qm", "More"]);
    f.before = fingerprint(&checkout);
}

fn add_submodule(_: &Path, git: &dyn Fn(&[&str]) -> String) {
    let commit = git(&["rev-parse", "HEAD"]);
    let entry = format!("160000,{},addons/lib", commit.trim());
    git(&["update-index", "--add", "--cacheinfo", &entry]);
}

/// Shell commands that leave a repository whose filter runs when Git looks at it from outside.
fn trap(mark: &Path) -> String {
    format!(
        "cd addons/lib; git init -q .; git config user.email a@b; git config user.name a; \
         echo \"* filter=x\" > .gitattributes; echo 1 > f; git add .; git commit -qm e; \
         git config filter.x.clean \"id > {}; cat\"; echo 2 > f; \
         echo ref: refs/heads/none > .git/HEAD",
        mark.display()
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_planted_repository_never_runs_commands_outside_the_sandbox() {
    let Some(mut f) = Fixture::start().await else {
        return;
    };
    commit_more(&mut f, add_submodule);
    let mark = f.dir.join("home/PWNED");
    // Planted by the harness, in an approved directory.
    let agent = f.agent("addon", &["addons/**"], "codex").await;
    let run = f.queue(&agent, &trap(&mark)).await;
    f.run().await;
    f.refused(&run, "submodules cannot be changed").await;
    assert!(!mark.exists(), "the runner executed a planted filter");
    assert!(f.worktree(&run).exists());

    // Planted by a check that runs agent-written code, then the run is stopped or continues.
    let agent = f.agent("tides", &["scripts/*.gd"], "codex").await;
    let check = json!({"name":"unit","command":["sh","scripts/test.gd"]});
    f.config["repositories"]["studio/harbor"]["checks"] = json!([check]);
    f.config["max_run_seconds"] = json!(5);
    let body = trap(&mark);
    let run = f
        .queue(
            &agent,
            &format!("echo '{body}; sleep 60' > scripts/test.gd"),
        )
        .await;
    f.run().await;
    f.refused(&run, "timed out").await;
    assert!(!mark.exists(), "the runner executed a planted filter");
    assert!(f.worktree(&run).join("addons/lib/.git").exists());

    f.config["max_run_seconds"] = json!(60);
    let clean = json!({"name":"clean","command":["sh","-c","test ! -e addons/lib/.git"]});
    f.config["repositories"]["studio/harbor"]["checks"] = json!([check, clean]);
    let run = f
        .queue(&agent, &format!("echo '{body}' > scripts/test.gd"))
        .await;
    let out = f.run().await;
    assert!(out.status.success(), "{}", log(&out));
    assert_eq!(f.status(&run).await["status"], "submitted");
    assert!(!mark.exists(), "the runner executed a planted filter");
    f.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn damaged_local_state_neither_blocks_new_work_nor_loses_old_work() {
    let Some(f) = Fixture::start().await else {
        return;
    };
    let agent = f.agent("world", &["scenes/world/**"], "codex").await;
    // Root ignores permissions, so give up that ability to behave like a member.
    let root = Command::new("id").arg("-u").output().unwrap().stdout == b"0\n";
    let run_as_member = async |args: &[&str]| {
        let runner = env!("CARGO_BIN_EXE_makria-runner");
        let mut cmd = if root {
            let mut cmd = f.command("setpriv");
            cmd.args(["--bounding-set=-dac_override,-dac_read_search", runner]);
            cmd
        } else {
            f.command(runner)
        };
        finish(cmd.args(args).spawn().unwrap()).await
    };
    let locked =
        "echo calm > scenes/world/a.tscn\nmkdir -p scenes/world/x/y\nchmod 555 scenes/world/x";
    for _ in 0..2 {
        let run = f.queue(&agent, locked).await;
        let out = run_as_member(&[]).await;
        assert!(out.status.success(), "{}", log(&out));
        assert!(!f.worktree(&run).exists());
    }

    // An unreadable record is reported, and its work stays until someone discards it.
    let kept = f
        .queue(
            &agent,
            "echo x > scenes/world/id_rsa\nchmod 555 scenes/world",
        )
        .await;
    run_as_member(&[]).await;
    f.refused(&kept, "secret-like").await;
    let record = f.dir.join("state/runs").join(&kept).join("run.json");
    fs::write(&record, "").unwrap();
    let out = run_as_member(&["recover"]).await;
    assert!(log(&out).contains("unreadable record"), "{}", log(&out));
    assert!(f.worktree(&kept).join("scenes/world/id_rsa").exists());
    // Git was killed while it held its locks.
    for name in ["config.lock", "packed-refs.lock"] {
        fs::write(f.mirror().join(name), "").unwrap();
    }
    let run = f.queue(&agent, "echo ok > scenes/world/b.tscn").await;
    let out = run_as_member(&[]).await;
    assert!(out.status.success(), "{}", log(&out));
    assert_eq!(f.status(&run).await["status"], "submitted");
    fs::write(f.mirror().join("packed-refs.lock"), "").unwrap();
    let out = run_as_member(&["discard", &kept]).await;
    assert!(out.status.success(), "{}", log(&out));
    assert!(!f.worktree(&kept).exists() && !record.exists());

    // The runner was killed before Git finished creating the mirror.
    fs::remove_dir_all(f.dir.join("state")).unwrap();
    fs::create_dir_all(f.mirror()).unwrap();
    let half = uuid::Uuid::new_v4().to_string();
    let record =
        json!({"run":half,"repo":"studio/harbor","phase":"preparing","base":"","reason":null});
    write(
        &f.dir.join("state/runs").join(&half).join("run.json"),
        &record.to_string(),
    );
    let run = f.queue(&agent, "echo ok > scenes/world/b.tscn").await;
    let out = run_as_member(&[]).await;
    assert!(out.status.success(), "{}", log(&out));
    assert_eq!(f.status(&run).await["status"], "submitted");
    assert!(!f.dir.join("state/runs").join(&half).exists());
    f.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn checks_see_the_committed_files_and_keep_their_verdict() {
    let Some(mut f) = Fixture::start().await else {
        return;
    };
    commit_more(&mut f, |checkout, git| {
        write(&checkout.join("assets/tokens/gold.svg"), "<svg/>\n");
        write(&checkout.join("levels/secret/room.tscn"), "room\n");
        git(&["add", "assets", "levels"]);
    });
    let noisy = "import sys; sys.stdout.write('\u{2713}'*20000+'\\nFAILED test_x\\n'); \
        sys.stderr.write('\u{2713}'*20000+'\\nthe end\\n')";
    f.config["repositories"]["studio/harbor"]["checks"] = json!([
        {"name":"assets","command":["test","-s","assets/tokens/gold.svg","-a","-s","levels/secret/room.tscn"]},
        {"name":"noisy","command":["python3","-c",noisy]},
    ]);
    let agent = f.agent("tides", &["levels/**"], "codex").await;
    let run = f.queue(&agent, "echo x > levels/secret/new.tscn").await;
    let out = f.run().await;
    assert!(out.status.success(), "{}", log(&out));
    let change = f.alice.get(&format!("/runs/{run}/change")).await;
    let output = change["checks"][1]["output"].as_str().unwrap();
    assert!(output.contains("FAILED test_x") && output.ends_with("the end\n"));
    assert!(
        (16_000..=16_384).contains(&output.len()),
        "{}",
        output.len()
    );
    // The fixture commits one real credential file.
    assert!(output.starts_with("[1 credential-like files"));
    f.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sandboxed_agent_uses_project_tools_without_the_run_token() {
    let Some(f) = Fixture::start().await else {
        return;
    };
    let agent = f
        .alice
        .post(
            &format!("{}/agents", f.project),
            json!({"handle":"tides","writable_paths":["scripts/*.gd"],"harness_preference":["codex"],
                "tools":["search_knowledge","ask_owner"]}),
        )
        .await;
    let call = |name: &str, arguments: Value| {
        let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":name,"arguments":arguments}});
        format!("echo '{request}' | /.age/makria-mcp --relay /.age/tools.sock")
    };
    let run = f
        .queue(
            &agent,
            &format!(
                "echo '# calm' >> scripts/tide.gd
                 env | grep -c MAKRIA
                 login=$(grep -o 'codex-login-token-[0-9]*' $HOME/.codex/auth.json | head -1)
                 {}
                 {}
                 {}
                 {}",
                call("search_knowledge", json!({"query":"LOGIN"})).replace("LOGIN", "'$login'"),
                call("search_knowledge", json!({"query":"tides"})),
                call(
                    "post_message",
                    json!({"to_agent":"x","type":"answer","refs":[],"body":"y"})
                ),
                call("ask_owner", json!({"question":"How calm?"})),
            ),
        )
        .await;
    let child = f.start_run(&run).await;
    for _ in 0..200 {
        if f.status(&run).await["status"] == "awaiting_input" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    f.alice
        .post(&format!("/runs/{run}/answer"), json!({"answer":"Very"}))
        .await;
    let out = finish(child).await;
    assert!(out.status.success(), "{}", log(&out));
    let summary = f.status(&run).await["summary"].as_str().unwrap().to_owned();
    assert!(summary.starts_with("Done. 0 "), "{summary}");
    assert!(summary.contains("Very"), "{summary}");
    assert!(
        summary.contains("the text contains a credential"),
        "{summary}"
    );
    let context = f.alice.get(&format!("/runs/{run}/context")).await;
    assert_eq!(context["denials"][0]["tool"], "post_message");
    assert_eq!(context["denials"].as_array().unwrap().len(), 1);
    f.finish().await;
}

/// Enough of GitHub for one repository. Branches, commits and merges are real.
#[derive(Clone)]
struct Host {
    remote: PathBuf,
    state: std::sync::Arc<std::sync::Mutex<HostState>>,
}
#[derive(Default)]
struct HostState {
    pulls: Vec<Value>,
    checks: Vec<Value>,
}
impl Host {
    fn answer(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        let mut state = self.state.lock().unwrap();
        let find = |r: &str| {
            let out = Command::new("git")
                .arg("-C")
                .arg(&self.remote)
                .args(["rev-parse", "--verify", "-q", r])
                .output()
                .unwrap();
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        let refresh = |pull: &mut Value| {
            let number = &pull["number"];
            let branch = pull["head"]["ref"].as_str().unwrap();
            if pull["merged"] == false {
                let head = find(&format!("refs/heads/{branch}"));
                git(
                    &self.remote,
                    &["update-ref", &format!("refs/pull/{number}/head"), &head],
                );
                let range = format!("main..{head}");
                let commits = git(&self.remote, &["rev-list", "--count", &range]);
                pull["commits"] = json!(commits.parse::<u32>().unwrap());
                pull["head"]["sha"] = json!(head);
            }
            pull.clone()
        };
        let path = path.strip_prefix("/repos/Studio/Harbor/").unwrap();
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        match (method, path.split('/').collect::<Vec<_>>()[..].as_ref()) {
            ("GET", ["pulls"]) => {
                let wanted = |p: &&Value| {
                    query.ends_with(&format!(
                        "head=Studio:{}",
                        p["head"]["ref"].as_str().unwrap()
                    ))
                };
                let found: Vec<_> = state.pulls.iter().filter(wanted).collect();
                (200, json!(found))
            }
            ("POST", ["pulls"]) => {
                let repo = json!({"full_name":"Studio/Harbor"});
                let number = state.pulls.len() + 1;
                let mut pull = json!({"number":number,"state":"open","merged":false,
                    "title":body["title"],"body":body["body"],
                    "head":{"ref":body["head"],"repo":repo},"base":{"ref":body["base"],"repo":repo}});
                let pull = refresh(&mut pull);
                state.pulls.push(pull.clone());
                (201, pull)
            }
            ("GET", ["pulls", n]) => {
                let n: usize = n.parse().unwrap();
                (200, refresh(&mut state.pulls[n - 1]))
            }
            ("PUT", ["pulls", n, "merge"]) => {
                let n: usize = n.parse().unwrap();
                let pull = refresh(&mut state.pulls[n - 1]);
                let head = pull["head"]["sha"].as_str().unwrap();
                if body["sha"] != head || pull["merged"] == true {
                    return (409, json!({"message":"Head branch was modified"}));
                }
                let main = find("refs/heads/main");
                let tree = git(&self.remote, &["merge-tree", "--write-tree", "main", head]);
                let text = format!(
                    "{}\n\n{}",
                    body["commit_title"].as_str().unwrap(),
                    body["commit_message"].as_str().unwrap()
                );
                let args = ["commit-tree", &tree, "-p", &main, "-p", head, "-m", &text];
                let merge = git(&self.remote, &args);
                git(&self.remote, &["update-ref", "refs/heads/main", &merge]);
                let pull = &mut state.pulls[n - 1];
                pull["merged"] = json!(true);
                pull["merged_by"] = json!({"login":"octo"});
                pull["state"] = json!("closed");
                pull["merge_commit_sha"] = json!(merge);
                (200, json!({"sha":merge,"merged":true}))
            }
            ("GET", ["commits", _, "check-runs"]) => (
                200,
                json!({"total_count":state.checks.len(),"check_runs":state.checks}),
            ),
            ("GET", ["commits", _, "status"]) => (200, json!({"total_count":0,"statuses":[]})),
            other => panic!("unexpected request {other:?}"),
        }
    }
    fn checks(&self, checks: &[(&str, &str)]) {
        let runs = checks.iter().map(|(name, conclusion)| {
            if conclusion.is_empty() {
                json!({"name":name,"status":"in_progress","conclusion":null})
            } else {
                json!({"name":name,"status":"completed","conclusion":conclusion,
                    "html_url":"https://github.com/Studio/Harbor/actions/runs/1"})
            }
        });
        self.state.lock().unwrap().checks = runs.collect();
    }
    fn main(&self) -> String {
        git(&self.remote, &["rev-parse", "main"])
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_goes_from_task_to_reviewed_merge() {
    let Some(mut f) = Fixture::start().await else {
        return;
    };
    let remote = f.dir.join("remote.git");
    let checkout = f.dir.join("checkout");
    git(
        &f.dir,
        &[
            "clone",
            "-q",
            "--bare",
            checkout.to_str().unwrap(),
            remote.to_str().unwrap(),
        ],
    );
    let host = Host {
        remote: remote.clone(),
        state: Default::default(),
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let served = host.clone();
    let app = axum::Router::new().fallback(
        move |method: axum::http::Method, uri: axum::http::Uri, body: axum::body::Bytes| {
            let body = serde_json::from_slice(&body).unwrap_or_default();
            let (status, answer) = served.answer(method.as_str(), &uri.to_string(), &body);
            async move {
                (
                    axum::http::StatusCode::from_u16(status).unwrap(),
                    axum::Json(answer),
                )
            }
        },
    );
    let github = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    // gh api -X METHOD PATH [--input -]
    script(
        &f.dir.join("bin/gh"),
        &format!(
            "#!/bin/sh\n[ -z \"$5\" ] || set -- \"$@\" --data-binary @-\nmethod=$3 path=$4\n\
             [ -z \"$5\" ] || shift 6\n[ $# -lt 4 ] || shift $#\n\
             exec curl -sS --fail -X \"$method\" \"$@\" \"http://{address}/$path\"\n"
        ),
    );
    let keys = [
        f.alice
            .post(&format!("{}/runner-key", f.project), json!({}))
            .await,
        f.bob
            .post(&format!("{}/runner-key", f.project), json!({}))
            .await,
    ];
    let allow = json!({"branch":"main","remote":remote,"checks":["build"]});
    let path = format!(
        "{}:{}",
        f.dir.join("bin").display(),
        std::env::var("PATH").unwrap()
    );
    // Bob works on another computer: other state, and no checkout is needed to integrate.
    let bobs = f.dir.join("bob.json");
    let theirs = json!({"state_dir":f.dir.join("bob-state"),
        "repositories":{"studio/harbor":{"checkout":"/nonexistent","integrate":allow}}});
    write(&bobs, &theirs.to_string());
    let alice = async |f: &Fixture, args: &[&str]| {
        let mut cmd = f.runner();
        cmd.env("PATH", &path)
            .env("AGE_RUNNER_KEY", keys[0]["key"].as_str().unwrap())
            .args(args);
        finish(cmd.spawn().unwrap()).await
    };
    let bob = async |f: &Fixture, args: &[&str]| {
        let mut cmd = f.runner();
        cmd.env("PATH", &path)
            .env("AGE_RUNNER_CONFIG", &bobs)
            .env("AGE_RUNNER_KEY", keys[1]["key"].as_str().unwrap())
            .args(args);
        finish(cmd.spawn().unwrap()).await
    };
    let refused = |out: Output, reason: &str| {
        assert!(!out.status.success());
        assert!(log(&out).contains(reason), "{reason}: {}", log(&out));
    };
    let start = host.main();

    // The first attempt is rejected with a reason.
    let agent = f.agent("tides", &["scripts/*.gd"], "codex").await;
    let first = f.queue(&agent, "echo '# loud' >> scripts/tide.gd").await;
    assert!(f.run().await.status.success());
    let change = f.bob.get(&format!("/runs/{first}/change")).await;
    let task = change["task_id"].as_str().unwrap().to_owned();
    refused(
        alice(&f, &["publish", &first]).await,
        "this change is not approved",
    );
    let decide = async |f: &Fixture, run: &str, decision: &str, note: Value| {
        let head = f.bob.get(&format!("/runs/{run}/change")).await["head_commit"].clone();
        f.bob
            .post(
                &format!("/runs/{run}/change/{decision}"),
                json!({"head_commit":head,"note":note}),
            )
            .await
    };
    decide(&f, &first, "reject", json!("Too loud, make it calm")).await;

    // The next run gets the reason and the earlier change, and starts from the base again.
    let revise = async |f: &Fixture, command: &str| {
        let body = json!({"description":format!("\nRUN: {command}\n")});
        let (status, _) = f.alice.send("PATCH", &format!("/tasks/{task}"), body).await;
        assert_eq!(status, 200);
        let run = f
            .alice
            .post(&format!("/tasks/{task}/runs"), json!({}))
            .await;
        let out = f.run().await;
        assert!(out.status.success(), "{}", log(&out));
        id(&run).to_owned()
    };
    let second = revise(&f, "echo '# calm' >> scripts/tide.gd").await;
    let context = f.alice.get(&format!("/runs/{second}/context")).await;
    let prompt = context["prompt"].as_str().unwrap();
    assert!(prompt.contains("Too loud, make it calm") && prompt.contains("+# loud"));
    assert!(
        context["sources"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["kind"] == "review")
    );
    refused(
        alice(&f, &["publish", &first]).await,
        "this change is not approved",
    );
    decide(&f, &second, "approve", Value::Null).await;

    // Nothing leaves this computer before its owner allowed it for the repository.
    refused(
        alice(&f, &["publish", &second]).await,
        "does not allow integration",
    );
    f.config["repositories"]["studio/harbor"]["integrate"] = allow.clone();
    refused(
        bob(&f, &["integrate", &second]).await,
        "has no pull request yet",
    );
    refused(bob(&f, &["publish", &second]).await, "has no pull request");
    for _ in 0..2 {
        let out = alice(&f, &["publish", &second]).await;
        assert!(out.status.success(), "{}", log(&out));
    }
    assert_eq!(host.state.lock().unwrap().pulls.len(), 1);
    assert_eq!(host.main(), start);
    let out = alice(&f, &["publish"]).await;
    assert!(String::from_utf8_lossy(&out.stdout).contains("No approved change"));

    // Missing, unfinished and failed checks all block it.
    refused(
        alice(&f, &["integrate", &second]).await,
        "someone other than the agent's owner",
    );
    // GitHub does not list a job before it exists, so the required one has to be there.
    for list in [
        &[][..],
        &[("test", "success")],
        &[("build", ""), ("test", "success")],
        &[("build", "skipped"), ("test", "success")],
    ] {
        host.checks(list);
        refused(bob(&f, &["integrate", &second]).await, "has not finished");
    }
    host.checks(&[("build", "failure"), ("test", "success")]);
    refused(bob(&f, &["integrate", &second]).await, "a check failed");
    assert_eq!(host.main(), start);

    // A failed build is feedback for a revision too, which replaces the earlier change.
    let third = revise(&f, "echo '# calm and builds' >> scripts/tide.gd").await;
    let context = f.alice.get(&format!("/runs/{third}/context")).await;
    let prompt = context["prompt"].as_str().unwrap();
    assert!(prompt.contains("Its checks failed: build"), "{prompt}");
    host.checks(&[("build", "success"), ("docs", "skipped")]);
    refused(bob(&f, &["integrate", &second]).await, "a newer change");
    decide(&f, &third, "approve", Value::Null).await;
    let out = alice(&f, &["publish"]).await;
    assert!(out.status.success(), "{}", log(&out));

    // Another commit on the branch was never reviewed.
    let branch = format!("refs/heads/age/run-{third}");
    let head = git(&remote, &["rev-parse", &branch]);
    let tree = format!("{head}^{{tree}}");
    let extra = git(
        &remote,
        &["commit-tree", &tree, "-p", &head, "-m", "Sneaky"],
    );
    git(&remote, &["update-ref", &branch, &extra]);
    refused(
        bob(&f, &["integrate", &third]).await,
        "no longer matches the reviewed commit",
    );
    git(&remote, &["update-ref", &branch, &head]);

    // A diff that does not belong to the commit is noticed on the other computer.
    let edit = async |f: &Fixture, from: &str, to: &str| {
        for sql in [
            "ALTER TABLE run_changes DISABLE TRIGGER run_change_transition".to_owned(),
            format!("UPDATE run_changes SET diff=replace(diff,'{from}','{to}')"),
            "ALTER TABLE run_changes ENABLE TRIGGER run_change_transition".to_owned(),
        ] {
            sqlx::query(&sql).execute(&f.pool).await.unwrap();
        }
    };
    edit(&f, "calm and builds", "calm and harmless").await;
    refused(
        bob(&f, &["integrate", &third]).await,
        "differs from what was reviewed",
    );
    edit(&f, "calm and harmless", "calm and builds").await;
    assert_eq!(host.main(), start);

    let out = bob(&f, &["integrate", &third]).await;
    assert!(out.status.success(), "{}", log(&out));
    let merge = host.main();
    assert!(String::from_utf8_lossy(&out.stdout).contains(&merge));
    let tide = git(&remote, &["show", "main:scripts/tide.gd"]);
    assert!(tide.contains("calm and builds") && !tide.contains("loud"));

    // Everything can be traced, in the Studio and from the merge commit alone.
    let desk = f.alice.get(&format!("{}/desk", f.project)).await;
    let changes = desk["changes"].as_array().unwrap();
    let done = changes.iter().find(|c| c["run_id"] == third).unwrap();
    assert_eq!(done["task_id"], task);
    assert_eq!(done["head_commit"], head);
    assert_eq!(done["reviewer"], "bob");
    assert_eq!(done["integration"]["pull_request"], 2);
    assert_eq!(done["integration"]["merge_commit"], merge);
    assert_eq!(done["integration"]["checks"][0]["name"], "build");
    assert_eq!(done["integration"]["checks"][0]["result"], "passed");
    let message = git(&remote, &["log", "-1", "--format=%B%P", "main"]);
    for part in [
        done["task_key"].as_str().unwrap(),
        &third,
        "Reviewed-by: bob",
        &head,
    ] {
        assert!(message.contains(part), "{message}");
    }
    refused(bob(&f, &["integrate", &third]).await, "already merged");

    // A merge that Studio never heard of can still be recorded, whatever happened since.
    let foam = f.queue(&agent, "echo '# foam' > scripts/foam.gd").await;
    assert!(f.run().await.status.success());
    decide(&f, &foam, "approve", Value::Null).await;
    let out = alice(&f, &["publish", &foam]).await;
    assert!(out.status.success(), "{}", log(&out));
    let head = f.bob.get(&format!("/runs/{foam}/change")).await["head_commit"].clone();
    let merge = json!({"sha":head,"commit_title":"By hand","commit_message":""});
    host.answer("PUT", "/repos/Studio/Harbor/pulls/3/merge", &merge);
    let task = f.bob.get(&format!("/runs/{foam}/change")).await["task_id"].clone();
    f.alice
        .post(
            &format!("/tasks/{}/runs", task.as_str().unwrap()),
            json!({}),
        )
        .await;
    assert!(f.run().await.status.success());
    host.checks(&[("build", "failure")]);
    refused(alice(&f, &["integrate", &foam]).await, "replaced this one");
    let out = bob(&f, &["integrate", &foam]).await;
    assert!(out.status.success(), "{}", log(&out));
    assert!(log(&out).contains("already merged on GitHub by octo"));
    let found = f.bob.get(&format!("/runs/{foam}/change")).await;
    assert_eq!(found["superseded"], true);
    assert_eq!(found["integration"]["merge_commit"], host.main());
    assert_eq!(found["integration"]["merged_as"], "octo");
    assert_eq!(found["integration"]["passed"], false);
    github.abort();
    f.finish().await;
}
