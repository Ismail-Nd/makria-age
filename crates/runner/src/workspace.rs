//! One Git worktree and branch per run, in a bare mirror that belongs to the runner.
//!
//! ```text
//! <state>/lock                 held while worktrees are created or removed
//! <state>/repos/owner__name.git
//! <state>/worktrees/<run>      the only directory a sandbox can write
//! <state>/runs/<run>/run.json  journal, plus the lock of the running process
//! ```
//! The member's checkout is only a fetch source, so its index, refs, configuration and
//! files are never opened for writing.
use crate::Result;
use contracts::change::{ChangeKind, ChangedFile, check_path, is_secret_path};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{ErrorKind, Write},
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Component, Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};
use uuid::Uuid;

const MAX_FILE_BYTES: u64 = 25 << 20;
const MAX_ENTRIES: usize = 500_000;
/// What was last read from a remote. Used only while holding the global lock.
const FETCHED: &str = "refs/age/remote";
const MAX_GIT_OUTPUT: u64 = 256 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// No agent work exists yet, so leftovers can be removed.
    Preparing,
    Working,
    Committed,
    /// The Studio has the change and the branch has the commit.
    Submitted,
    /// Unfinished or rejected work, left for the member to inspect or discard.
    Kept,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Journal {
    pub run: Uuid,
    pub repo: String,
    pub phase: Phase,
    pub base: String,
    pub reason: Option<String>,
}

/// Git with no user, system or repository-provided configuration, hooks or filters.
async fn git(dir: &Path, work: Option<(&Path, &Path)>, args: &[&str]) -> Result<Vec<u8>> {
    git_with(dir, work, args, b"", MAX_GIT_OUTPUT).await
}

async fn git_with(
    dir: &Path,
    work: Option<(&Path, &Path)>,
    args: &[&str],
    input: &[u8],
    limit: u64,
) -> Result<Vec<u8>> {
    git_as(dir, work, args, input, limit, vec![]).await
}

/// `sign_in` is only for the member's own remote. It is empty for everything else.
async fn git_as(
    dir: &Path,
    work: Option<(&Path, &Path)>,
    args: &[&str],
    input: &[u8],
    limit: u64,
    sign_in: Vec<(&'static str, std::ffi::OsString)>,
) -> Result<Vec<u8>> {
    let mut cmd = Command::new("git");
    cmd.env_clear();
    if let Some(path) = std::env::var_os("PATH") {
        cmd.env("PATH", path);
    }
    for (name, value) in [
        ("LC_ALL", "C"),
        ("HOME", "/nonexistent"),
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_ATTR_NOSYSTEM", "1"),
        ("GIT_NO_REPLACE_OBJECTS", "1"),
        ("GIT_NO_LAZY_FETCH", "1"),
        ("GIT_TERMINAL_PROMPT", "0"),
        ("GIT_AUTHOR_NAME", "AGE agent"),
        ("GIT_AUTHOR_EMAIL", "agent@age.invalid"),
        ("GIT_COMMITTER_NAME", "AGE runner"),
        ("GIT_COMMITTER_EMAIL", "runner@age.invalid"),
    ] {
        cmd.env(name, value);
    }
    cmd.envs(sign_in);
    cmd.arg("--git-dir").arg(dir);
    if let Some((tree, index)) = work {
        cmd.arg("--work-tree")
            .arg(tree)
            .env("GIT_INDEX_FILE", index)
            .current_dir(tree);
    }
    for option in [
        "core.hooksPath=/dev/null",
        "core.fsmonitor=false",
        "core.attributesFile=/dev/null",
        "core.excludesFile=/dev/null",
        "core.autocrlf=false",
        "core.quotePath=false",
        "core.protectHFS=true",
        "core.protectNTFS=true",
        "submodule.recurse=false",
        "gc.auto=0",
        "maintenance.auto=false",
    ] {
        cmd.arg("-c").arg(option);
    }
    let mut child = cmd
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap().take(limit + 1);
    let mut stderr = child.stderr.take().unwrap();
    let (mut out, mut err) = (vec![], vec![]);
    let feed = async {
        let _ = stdin.write_all(input).await;
        drop(stdin);
    };
    // Closing stdout at the limit ends Git, so an oversized result cannot block.
    let read = async {
        let result = stdout.read_to_end(&mut out).await;
        drop(stdout);
        result
    };
    let (_, read, _) = tokio::join!(feed, read, stderr.read_to_end(&mut err));
    read?;
    let status = child.wait().await?;
    if out.len() as u64 > limit {
        return Err(format!("git {}: result is too large", args[0]).into());
    }
    if !status.success() {
        // Local paths in Git messages stay on this machine.
        eprintln!(
            "git {}: {}",
            args[0],
            String::from_utf8_lossy(&err).trim_end()
        );
        return Err(format!("git {} failed", args[0]).into());
    }
    Ok(out)
}

fn text(bytes: Vec<u8>) -> Result<String> {
    Ok(String::from_utf8(bytes)?.trim().to_owned())
}

/// NUL-separated Git output. Names that are not UTF-8 are refused.
fn fields(bytes: &[u8]) -> Result<Vec<&str>> {
    let text = std::str::from_utf8(bytes).map_err(|_| "file name is not UTF-8")?;
    Ok(text.split_terminator('\0').collect())
}

async fn lock(path: &Path) -> Result<File> {
    let file = File::options()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| format!("runner lock: {e}"))?;
    while file.try_lock().is_err() {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(file)
}

fn private_dir(path: &Path) -> Result<()> {
    Ok(fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)?)
}

pub struct State {
    root: PathBuf,
}

pub struct Workspace {
    pub path: PathBuf,
    pub run_dir: PathBuf,
    pub branch: String,
    pub base: String,
    /// Committed credential-like files that the sandbox hides.
    pub masked: Vec<String>,
    mirror: PathBuf,
    /// Tree entries of the base commit: mode and size by path.
    baseline: HashMap<String, (String, u64)>,
    base_tree: String,
    link: Vec<u8>,
    journal: Journal,
    _lock: File,
}

/// The authoritative description of what a harness left behind.
#[derive(Debug)]
pub struct Changes {
    pub files: Vec<ChangedFile>,
    pub diff: String,
    tree: String,
}

impl State {
    pub fn open(root: &Path) -> Result<Self> {
        for dir in ["repos", "worktrees", "runs"] {
            private_dir(&root.join(dir))?;
        }
        Ok(Self {
            root: root.canonicalize()?,
        })
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn run_dir(&self, run: Uuid) -> PathBuf {
        self.root.join("runs").join(run.to_string())
    }
    pub fn worktree(&self, run: Uuid) -> PathBuf {
        self.root.join("worktrees").join(run.to_string())
    }
    fn mirror(&self, repo: &str) -> Result<PathBuf> {
        let safe = |s: &str| {
            !s.is_empty()
                && !s.starts_with('.')
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        };
        let (owner, name) = repo
            .split_once('/')
            .filter(|(o, n)| safe(o) && safe(n))
            .ok_or("invalid repository name")?;
        Ok(self
            .root
            .join("repos")
            .join(format!("{owner}__{name}.git").to_lowercase()))
    }
    /// `None` only if the journal was never written. An unreadable one is an error, because
    /// it may describe work that must be kept.
    fn read(&self, run: Uuid) -> Result<Option<Journal>> {
        match fs::read(self.run_dir(run).join("run.json")) {
            Err(e) if e.kind() == ErrorKind::NotFound && !self.worktree(run).exists() => Ok(None),
            Err(e) => Err(format!("unreadable record: {e}").into()),
            Ok(bytes) => Ok(Some(
                serde_json::from_slice(&bytes).map_err(|e| format!("unreadable record: {e}"))?,
            )),
        }
    }
    fn write(&self, journal: &Journal) -> Result<()> {
        let path = self.run_dir(journal.run).join("run.json");
        let next = path.with_extension("next");
        let mut file = File::create(&next)?;
        file.write_all(&serde_json::to_vec(journal)?)?;
        // Without this a power failure can leave an empty file behind the new name.
        file.sync_all()?;
        fs::rename(next, path)?;
        Ok(File::open(self.run_dir(journal.run))?.sync_all()?)
    }
    fn runs(&self) -> Result<Vec<Uuid>> {
        let names = |dir: &str| -> Result<Vec<Uuid>> {
            Ok(fs::read_dir(self.root.join(dir))?
                .filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok())
                .collect())
        };
        let mut runs = names("runs")?;
        runs.extend(names("worktrees")?);
        runs.sort();
        runs.dedup();
        Ok(runs)
    }
    pub fn list(&self) -> Result<Vec<Journal>> {
        Ok(self
            .runs()?
            .into_iter()
            .filter_map(|run| {
                self.read(run).unwrap_or_else(|e| {
                    eprintln!("Run {run}: {e}");
                    None
                })
            })
            .collect())
    }

    /// Settle runs whose runner died. Runs of live processes hold their lock and are skipped.
    pub async fn recover(&self) -> Result<()> {
        let global = lock(&self.root.join("lock")).await?;
        for run in self.runs()? {
            private_dir(&self.run_dir(run))?;
            let owner = File::options()
                .create(true)
                .append(true)
                .open(self.run_dir(run).join("lock"))?;
            if owner.try_lock().is_err() {
                continue;
            }
            // One damaged run must not stop the others or any new work.
            let settled = self
                .settle_locked(run, Some("the runner stopped before finishing"))
                .await;
            if let Err(e) = settled {
                eprintln!(
                    "Run {run} was left in {}: {e}. Remove it with: makria-runner discard {run}",
                    self.worktree(run).display()
                );
            }
        }
        drop(global);
        Ok(())
    }

    /// Finish a run in this process after its work future has ended.
    pub async fn settle(&self, run: Uuid, failure: Option<&str>) -> Result<()> {
        let _global = lock(&self.root.join("lock")).await?;
        self.settle_locked(run, failure).await
    }

    async fn settle_locked(&self, run: Uuid, failure: Option<&str>) -> Result<()> {
        crate::sandbox::gone(&self.run_dir(run)).await?;
        let Some(mut journal) = self.read(run)? else {
            return self.remove(run).await;
        };
        match journal.phase {
            Phase::Preparing => return self.remove(run).await,
            Phase::Submitted => return self.drop_worktree(run).await,
            Phase::Kept => return Ok(()),
            Phase::Working | Phase::Committed => {}
        }
        // Keep anything the agent wrote. Only an untouched worktree is removed.
        let path = self.worktree(run);
        if journal.phase == Phase::Working && self.untouched(&journal).await.unwrap_or(false) {
            return self.remove(run).await;
        }
        journal.phase = Phase::Kept;
        journal.reason = failure.map(str::to_owned);
        self.write(&journal)?;
        eprintln!(
            "Kept unfinished work in {} ({}). Remove it with: makria-runner discard {run}",
            path.display(),
            failure.unwrap_or("not submitted")
        );
        Ok(())
    }

    async fn untouched(&self, journal: &Journal) -> Result<bool> {
        let path = self.worktree(journal.run);
        // Git runs commands from the configuration of a repository inside the worktree.
        if !nested(&path)?.is_empty() {
            return Ok(false);
        }
        let mirror = self.mirror(&journal.repo)?;
        let index = self.run_dir(journal.run).join("settle-index");
        let tree = snapshot(&mirror, &path, &index, &journal.base).await;
        let _ = fs::remove_file(&index);
        let base = format!("{}^{{tree}}", journal.base);
        Ok(tree? == text(git(&mirror, None, &["rev-parse", &base]).await?)?)
    }

    /// Delete kept work after an explicit request.
    pub async fn discard(&self, run: Uuid) -> Result<()> {
        let _global = lock(&self.root.join("lock")).await?;
        if !self.run_dir(run).exists() {
            return Err("unknown run".into());
        }
        let owner = File::options()
            .create(true)
            .append(true)
            .open(self.run_dir(run).join("lock"))?;
        if owner.try_lock().is_err() {
            return Err("this run is still active, cancel it first".into());
        }
        self.remove(run).await
    }

    async fn drop_worktree(&self, run: Uuid) -> Result<()> {
        let path = self.worktree(run);
        // A Git child that was just killed may still be exiting.
        for attempt in 0.. {
            unlock(&path);
            match fs::remove_dir_all(&path) {
                Ok(()) => break,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                Err(e) if attempt == 20 => return Err(format!("remove worktree: {e}").into()),
                Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
            }
        }
        for repo in fs::read_dir(self.root.join("repos"))? {
            let admin = repo?.path().join("worktrees").join(run.to_string());
            if admin.exists() {
                fs::remove_dir_all(admin)?;
            }
        }
        Ok(())
    }

    async fn remove(&self, run: Uuid) -> Result<()> {
        self.drop_worktree(run).await?;
        for repo in fs::read_dir(self.root.join("repos"))? {
            let repo = repo?.path();
            // A mirror whose creation was interrupted has no references yet.
            if !repo.join("HEAD").exists() {
                continue;
            }
            unstick(&repo);
            for name in [branch(run), format!("refs/age/base/{run}")] {
                let _ = fs::remove_file(repo.join(format!("{name}.lock")));
                // Deleting a missing reference succeeds.
                git(&repo, None, &["update-ref", "-d", &name]).await?;
            }
        }
        match fs::remove_dir_all(self.run_dir(run)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    pub async fn prepare(
        &self,
        run: Uuid,
        repo: &str,
        checkout: &Path,
        base: &str,
    ) -> Result<Workspace> {
        let checkout = checkout
            .canonicalize()
            .map_err(|_| "the configured checkout is missing")?;
        if self.root.starts_with(&checkout) || checkout.starts_with(&self.root) {
            return Err("runner state and the checkout must be separate directories".into());
        }
        if base.is_empty() || base.starts_with('-') || base.contains(':') {
            return Err("invalid base revision".into());
        }
        let mirror = self.mirror(repo)?;
        let _global = lock(&self.root.join("lock")).await?;
        let run_dir = self.run_dir(run);
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&run_dir)
            .map_err(|_| "this run already has a local worktree")?;
        let owner = lock(&run_dir.join("lock")).await?;
        let mut journal = Journal {
            run,
            repo: repo.into(),
            phase: Phase::Preparing,
            base: String::new(),
            reason: None,
        };
        self.write(&journal)?;
        private_dir(&mirror)?;
        unstick(&mirror);
        // Also completes a mirror whose creation was interrupted.
        git(&mirror, None, &["init", "-q", "--bare", "--template="]).await?;
        let kept = format!("refs/age/base/{run}");
        let shallow = ["rev-parse", "--is-shallow-repository"];
        if git(&checkout.join(".git"), None, &shallow)
            .await
            .is_ok_and(|v| v.starts_with(b"true"))
        {
            return Err(
                "the configured checkout is a shallow clone, complete it with git fetch --unshallow"
                    .into(),
            );
        }
        git(
            &mirror,
            None,
            &[
                "fetch",
                "-q",
                "--no-tags",
                "--no-write-fetch-head",
                "--no-recurse-submodules",
                checkout.to_str().ok_or("checkout path is not UTF-8")?,
                &format!("{base}:{kept}"),
            ],
        )
        .await
        .map_err(|_| "the base could not be fetched, the checkout must be a complete clone")?;
        let commit = format!("{kept}^{{commit}}");
        let base = text(git(&mirror, None, &["rev-parse", "--verify", &commit]).await?)?;
        let path = self.worktree(run);
        let target = path.to_str().ok_or("state path is not UTF-8")?;
        let branch = branch(run);
        git(&mirror, None, &["update-ref", &branch, &base, ""]).await?;
        let short = branch.trim_start_matches("refs/heads/").to_owned();
        git(&mirror, None, &["worktree", "add", "-q", target, &short]).await?;
        let mut baseline = HashMap::new();
        for entry in fields(&git(&mirror, None, &["ls-tree", "-rlz", &base]).await?)? {
            let (meta, name) = entry.split_once('\t').ok_or("unexpected Git output")?;
            let meta: Vec<_> = meta.split_ascii_whitespace().collect();
            baseline.insert(
                name.to_owned(),
                (meta[0].to_owned(), meta[3].parse().unwrap_or(0)),
            );
        }
        let base_tree =
            text(git(&mirror, None, &["rev-parse", &format!("{base}^{{tree}}")]).await?)?;
        let clean = snapshot(&mirror, &path, &run_dir.join("index"), &base).await?;
        if clean != base_tree {
            return Err("the base commit does not check out cleanly".into());
        }
        let masked = baseline
            .iter()
            .filter(|(name, (mode, _))| mode.starts_with("100") && is_secret_path(name))
            .map(|(name, _)| name.clone())
            .collect();
        journal.phase = Phase::Working;
        journal.base.clone_from(&base);
        self.write(&journal)?;
        Ok(Workspace {
            link: fs::read(path.join(".git"))?,
            path,
            run_dir,
            branch: short,
            base,
            masked,
            mirror,
            baseline,
            base_tree,
            journal,
            _lock: owner,
        })
    }

    /// Create the reviewed branch on the remote. Never forces, and never sends commits that
    /// the remote's target branch does not have, except the reviewed one.
    pub async fn push(
        &self,
        repo: &str,
        remote: &str,
        run: Uuid,
        target: &str,
        base: &str,
        head: &str,
    ) -> Result<()> {
        let mirror = self.mirror(repo)?;
        let _global = lock(&self.root.join("lock")).await?;
        let local = git(&mirror, None, &["rev-parse", "--verify", &branch(run)]).await;
        if local.and_then(text).ok().as_deref() != Some(head) {
            return Err("this computer does not have the reviewed commit".into());
        }
        self.fetch(&mirror, remote, &format!("refs/heads/{target}"))
            .await?;
        git(
            &mirror,
            None,
            &["merge-base", "--is-ancestor", base, FETCHED],
        )
        .await
        .map_err(|_| {
            format!("the change starts from a commit that is not on {target}, push that first")
        })?;
        let to = format!("{head}:{}", branch(run));
        remote_git(&mirror, &["push", "-q", "--no-verify", remote, &to])
            .await
            .map_err(|_| "the branch could not be pushed")?;
        Ok(())
    }

    /// Check on this computer that a pull request is the commit and the diff people reviewed.
    #[allow(clippy::too_many_arguments)]
    pub async fn compare(
        &self,
        repo: &str,
        remote: &str,
        pull: u64,
        base: &str,
        head: &str,
        files: &[ChangedFile],
        diff: &str,
    ) -> Result<()> {
        let mirror = self.mirror(repo)?;
        let _global = lock(&self.root.join("lock")).await?;
        private_dir(&mirror)?;
        unstick(&mirror);
        git(&mirror, None, &["init", "-q", "--bare", "--template="]).await?;
        self.fetch(&mirror, remote, &format!("refs/pull/{pull}/head"))
            .await?;
        let shown = git(&mirror, None, &["rev-parse", FETCHED]).await?;
        if text(shown)? != head {
            return Err("the pull request no longer matches the reviewed commit".into());
        }
        let parents = git(&mirror, None, &["log", "-1", "--format=%P", head]).await?;
        if text(parents)? != base {
            return Err("the reviewed commit does not follow its base".into());
        }
        let (real_files, real_diff) = describe(&mirror, base, head).await?;
        if real_files != files || real_diff != diff {
            return Err("the commit differs from what was reviewed, do not merge it".into());
        }
        Ok(())
    }

    async fn fetch(&self, mirror: &Path, remote: &str, name: &str) -> Result<()> {
        let to = format!("+{name}:{FETCHED}");
        let args = [
            "fetch",
            "-q",
            "--no-tags",
            "--no-write-fetch-head",
            "--no-recurse-submodules",
            remote,
            &to,
        ];
        remote_git(mirror, &args)
            .await
            .map_err(|_| "the remote repository could not be read")?;
        Ok(())
    }

    pub fn submitted(&self, work: &mut Workspace) -> Result<()> {
        work.journal.phase = Phase::Submitted;
        self.write(&work.journal)
    }

    /// Record a validated change on the run branch.
    pub async fn commit(
        &self,
        work: &mut Workspace,
        changes: &Changes,
        message: &str,
    ) -> Result<String> {
        let args = ["commit-tree", &changes.tree, "-p", &work.base];
        let head = git_with(&work.mirror, None, &args, message.as_bytes(), 1000).await?;
        let head = text(head)?;
        // Fails if anything else moved the branch.
        git(
            &work.mirror,
            None,
            &["update-ref", &branch(work.journal.run), &head, &work.base],
        )
        .await?;
        work.journal.phase = Phase::Committed;
        self.write(&work.journal)?;
        Ok(head)
    }
}

/// Remove locks of a Git process that was killed. Only called while holding the global lock,
/// and commands that run without it never take these.
fn unstick(mirror: &Path) {
    for name in ["config.lock", "packed-refs.lock", "HEAD.lock"] {
        let _ = fs::remove_file(mirror.join(name));
    }
}

/// Every directory below `root`, without following links. Unreadable ones are errors.
fn directories(root: &Path, mut visit: impl FnMut(&fs::DirEntry)) -> Result<()> {
    let mut stack = vec![root.to_owned()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            visit(&entry);
            if entry.file_type()?.is_dir() {
                stack.push(entry.path());
            }
        }
    }
    Ok(())
}

/// Git metadata anywhere below the top of a worktree.
fn nested(root: &Path) -> Result<Vec<PathBuf>> {
    let mut found = vec![];
    directories(root, |entry| {
        if entry.file_name().eq_ignore_ascii_case(".git") && entry.path() != root.join(".git") {
            found.push(entry.path());
        }
    })?;
    Ok(found)
}

/// Let the runner enter and empty directories that sandboxed work made read-only.
fn unlock(root: &Path) {
    let open = |path: &Path| {
        if let Ok(meta) = path.symlink_metadata()
            && meta.is_dir()
            && meta.permissions().mode() & 0o700 != 0o700
        {
            let mode = meta.permissions().mode() | 0o700;
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
        }
    };
    open(root);
    // An error shows up again in the removal that follows.
    let _ = directories(root, |entry| open(&entry.path()));
}

fn branch(run: Uuid) -> String {
    format!("refs/heads/age/run-{run}")
}

/// Hash the whole worktree into a new index. Nothing cached by an earlier process is trusted
/// and ignored files are included.
async fn snapshot(mirror: &Path, path: &Path, index: &Path, base: &str) -> Result<String> {
    let _ = fs::remove_file(index);
    let work = Some((path, index));
    git(mirror, work, &["read-tree", base]).await?;
    git(mirror, work, &["add", "-A", "-f", "--", "."]).await?;
    text(git(mirror, work, &["write-tree"]).await?)
}

/// Files and diff between two commits or trees, exactly as they are shown for review.
async fn describe(mirror: &Path, from: &str, to: &str) -> Result<(Vec<ChangedFile>, String)> {
    let trees = [from, to];
    let diff_tree = |options: &[&'static str]| -> Vec<&str> {
        let fixed = ["diff-tree", "-r", "--no-renames"];
        fixed
            .into_iter()
            .chain(options.iter().copied())
            .chain(trees)
            .collect()
    };
    let raw = git(mirror, None, &diff_tree(&["--raw", "-z"])).await?;
    let mut files = vec![];
    for pair in fields(&raw)?.chunks(2) {
        let [meta, path] = pair else {
            return Err("unexpected Git output".into());
        };
        let meta: Vec<_> = meta.trim_start_matches(':').split(' ').collect();
        if meta[..2].iter().any(|m| matches!(*m, "120000" | "160000")) {
            return Err(format!(
                "{}: symlinks and submodules are not allowed",
                path.escape_debug()
            )
            .into());
        }
        files.push(ChangedFile {
            path: path.to_string(),
            change: match meta[4] {
                "A" => ChangeKind::Added,
                "D" => ChangeKind::Deleted,
                _ => ChangeKind::Modified,
            },
            binary: false,
            additions: 0,
            deletions: 0,
        });
    }
    if files.len() > contracts::change::MAX_FILES {
        return Err("the agent changed too many files".into());
    }
    let stats = git(mirror, None, &diff_tree(&["--numstat", "-z"])).await?;
    let stats = fields(&stats)?;
    for (file, stat) in files.iter_mut().zip(&stats) {
        let mut parts = stat.splitn(3, '\t');
        let (add, delete) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        if parts.next() != Some(&file.path) {
            return Err("unexpected Git output".into());
        }
        file.binary = add == "-";
        file.additions = add.parse().unwrap_or(0);
        file.deletions = delete.parse().unwrap_or(0);
    }
    let diff = git_with(
        mirror,
        None,
        &diff_tree(&["-p", "--no-ext-diff", "--no-textconv", "--full-index"]),
        b"",
        contracts::change::MAX_DIFF_BYTES as u64,
    )
    .await?;
    let diff = String::from_utf8(diff).map_err(|_| "changed text is not UTF-8")?;
    Ok((files, diff))
}

/// Git with the member's own sign-in, through `gh` for HTTPS and the agent for SSH.
async fn remote_git(mirror: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let helper = [
        "-c",
        "credential.helper=!gh auth git-credential",
        "-c",
        "protocol.ext.allow=never",
    ];
    let all: Vec<_> = helper.iter().chain(args).copied().collect();
    let sign_in = crate::integrate::sign_in();
    let work = git_as(mirror, None, &all, b"", MAX_GIT_OUTPUT, sign_in);
    // Other runs wait for the lock that the caller holds.
    tokio::time::timeout(std::time::Duration::from_secs(300), work)
        .await
        .map_err(|_| "the remote repository did not answer in time")?
}

impl Workspace {
    /// Turn approved globs into the directories a sandbox may write, refusing symlinks.
    pub fn writable(&self, globs: &[String]) -> Result<Vec<PathBuf>> {
        let mut roots = vec![];
        for glob in globs {
            let mut dir = PathBuf::new();
            let parts: Vec<_> = glob.split('/').collect();
            for part in &parts[..parts.len() - 1] {
                if part.contains(['*', '?']) {
                    break;
                }
                if !matches!(
                    Path::new(part).components().collect::<Vec<_>>()[..],
                    [Component::Normal(_)]
                ) {
                    return Err("invalid writable path".into());
                }
                dir.push(part);
                let full = self.path.join(&dir);
                match fs::symlink_metadata(&full) {
                    Ok(meta) if meta.is_dir() => {}
                    Ok(_) => return Err("a writable path crosses a symlink or file".into()),
                    Err(_) => fs::create_dir(&full)?,
                }
            }
            roots.push(dir);
        }
        roots.sort();
        roots.dedup();
        Ok(roots)
    }

    /// Compute every difference from the base and refuse the whole result if any is not allowed.
    pub async fn changes(&self, writable: &[String]) -> Result<Changes> {
        self.walk()?;
        let index = self.run_dir.join("index");
        let tree = snapshot(&self.mirror, &self.path, &index, &self.base).await?;
        if tree == self.base_tree {
            return Err("the agent made no changes".into());
        }
        let (files, diff) = describe(&self.mirror, &self.base_tree, &tree).await?;
        for file in &files {
            check_path(&file.path, writable)?;
        }
        let names = git(
            &self.mirror,
            None,
            &["ls-tree", "-rz", "--name-only", &tree],
        )
        .await?;
        check_case(&fields(&names)?, &files)?;
        self.check_filters(&index, &files).await?;
        Ok(Changes { files, diff, tree })
    }

    // Git skips some entries silently. Refuse them here, without following any link.
    fn walk(&self) -> Result<()> {
        let mut stack = vec![PathBuf::new()];
        let mut count = 0;
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(self.path.join(&dir))? {
                let entry = entry?;
                let path = dir.join(entry.file_name());
                let name = path.to_str().ok_or("file name is not UTF-8")?;
                let shown = name.escape_debug();
                count += 1;
                if count > MAX_ENTRIES {
                    return Err("the worktree has too many files".into());
                }
                let meta = entry.path().symlink_metadata()?;
                if name == ".git" {
                    if !meta.is_file() || fs::read(entry.path())? != self.link {
                        return Err("the agent changed Git metadata".into());
                    }
                    continue;
                }
                if entry.file_name().eq_ignore_ascii_case(".git") {
                    return Err(format!("{shown}: nested repositories are not allowed").into());
                }
                let before = self.baseline.get(name);
                if meta.is_symlink() {
                    if before.is_none_or(|(mode, _)| mode != "120000") {
                        return Err(format!("{shown}: symlinks are not allowed").into());
                    }
                } else if meta.is_dir() {
                    let submodule = before.is_some_and(|(mode, _)| mode == "160000");
                    if submodule && fs::read_dir(entry.path())?.next().is_some() {
                        return Err(format!("{shown}: submodules cannot be changed").into());
                    }
                    stack.push(path);
                } else if !meta.is_file() {
                    return Err(format!("{shown}: special files are not allowed").into());
                } else if meta.len() > MAX_FILE_BYTES
                    && before.is_none_or(|(_, size)| *size != meta.len())
                {
                    return Err(format!("{shown}: file is too large").into());
                }
            }
        }
        Ok(())
    }

    // Without the member's filter driver, an LFS file would be stored as plain content.
    async fn check_filters(&self, index: &Path, files: &[ChangedFile]) -> Result<()> {
        let input: String = files.iter().map(|f| format!("{}\0", f.path)).collect();
        let result = git_with(
            &self.mirror,
            Some((&self.path, index)),
            &["check-attr", "--cached", "-z", "--stdin", "filter"],
            input.as_bytes(),
            MAX_GIT_OUTPUT,
        )
        .await?;
        for entry in fields(&result)?.chunks(3) {
            if !matches!(entry, [_, _, "unspecified" | "unset"]) {
                return Err(
                    format!("{}: files with a Git filter are not supported", entry[0]).into(),
                );
            }
        }
        Ok(())
    }

    /// Reset to the commit under review so that a check tests exactly what people will read.
    pub async fn restore(&self) -> Result<()> {
        let admin = self
            .mirror
            .join("worktrees")
            .join(self.journal.run.to_string());
        let index = admin.join("index");
        let work = Some((self.path.as_path(), index.as_path()));
        // The previous check could write anywhere here.
        unlock(&self.path);
        for path in nested(&self.path)? {
            match path.symlink_metadata() {
                Ok(meta) if meta.is_dir() => fs::remove_dir_all(path)?,
                Ok(_) => fs::remove_file(path)?,
                // It was inside another one.
                Err(_) => {}
            }
        }
        git(&admin, work, &["reset", "-q", "--hard", "HEAD"]).await?;
        git(&admin, work, &["clean", "-ffdxq"]).await?;
        Ok(())
    }

    /// Exact search in changed files, including binary ones that the diff does not show.
    pub fn contains(&self, changes: &Changes, secrets: &[String]) -> Result<bool> {
        for file in &changes.files {
            if file.change == ChangeKind::Deleted {
                continue;
            }
            let bytes = fs::read(self.path.join(&file.path))?;
            if secrets.iter().any(|s| {
                !s.is_empty() && bytes.windows(s.len()).any(|window| window == s.as_bytes())
            }) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// On Windows and macOS `Scenes/a` and `scenes/a` are one file. Refuse new aliases.
fn check_case(tree: &[&str], changed: &[ChangedFile]) -> Result<()> {
    fn prefixes(path: &str) -> impl Iterator<Item = &str> {
        path.match_indices('/')
            .map(|(at, _)| &path[..at])
            .chain([path])
    }
    let mut spellings: HashMap<String, HashSet<&str>> = HashMap::new();
    for prefix in tree.iter().flat_map(|p| prefixes(p)) {
        spellings
            .entry(prefix.to_lowercase())
            .or_default()
            .insert(prefix);
    }
    for file in changed.iter().filter(|f| f.change != ChangeKind::Deleted) {
        if prefixes(&file.path).any(|p| spellings[&p.to_lowercase()].len() > 1) {
            return Err(format!("{}: differs from another path only by case", file.path).into());
        }
    }
    Ok(())
}
