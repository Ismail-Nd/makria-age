//! `makria-runner`
//!
//! - `makria-runner --studio-url URL` — claim → execute → report loop
//!   (worker credential from `MAKRIA_RUNNER_TOKEN`)
//! - `makria-runner run-local --harness claude_code --prompt "..." --dir PATH`
//!   — run one prompt locally and print normalized events as JSON lines

use std::path::PathBuf;
use std::time::Duration;

use clap::{Parser, Subcommand, ValueEnum};
use contracts::{HarnessKind, RunAssignment, RunEvent, RunEventRecord, RunLimits};
use mcp::Secret;
use runner::harness::{McpSetup, RunContext};
use runner::workspace::WorkspaceManager;
use runner::{HttpStudioClient, Runner, RunnerConfig};
use tokio::sync::mpsc;

#[derive(Parser, Debug)]
#[command(
    name = "makria-runner",
    version,
    about = "Makria Runner: executes your agent's Studio runs on your own Claude Code / Codex login"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    /// Studio base URL, e.g. http://localhost:8080
    #[arg(long, env = "MAKRIA_STUDIO_URL", global = true)]
    studio_url: Option<String>,

    /// Runner data directory (mirrors, run workspaces, rate-limit state).
    #[arg(long, env = "MAKRIA_RUNNER_DATA_DIR", global = true)]
    data_dir: Option<PathBuf>,

    /// Path of the makria-mcp binary (default: next to this binary, else PATH).
    #[arg(long, env = "MAKRIA_MCP_BIN", global = true)]
    mcp_bin: Option<PathBuf>,

    /// Claude Code executable.
    #[arg(
        long,
        env = "MAKRIA_CLAUDE_BIN",
        default_value = "claude",
        global = true
    )]
    claude_bin: String,

    /// Codex executable.
    #[arg(long, env = "MAKRIA_CODEX_BIN", default_value = "codex", global = true)]
    codex_bin: String,

    /// Runner identifier reported when claiming runs.
    #[arg(long, env = "MAKRIA_RUNNER_ID")]
    runner_id: Option<String>,

    /// Seconds between claims when the queue is empty.
    #[arg(long, default_value_t = 5)]
    poll_secs: u64,

    /// Claim and execute at most one run, then exit.
    #[arg(long)]
    once: bool,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Run one prompt on a harness and print normalized events as JSON lines.
    RunLocal(RunLocal),
}

#[derive(clap::Args, Debug)]
struct RunLocal {
    #[arg(long, value_enum)]
    harness: HarnessArg,
    #[arg(long)]
    prompt: String,
    /// Repository or directory to work on. Git repos get an isolated worktree
    /// (your checkout is not modified) unless --in-place is given.
    #[arg(long)]
    dir: PathBuf,
    #[arg(long, default_value = "")]
    system_prompt: String,
    #[arg(long, default_value_t = 10)]
    max_turns: u32,
    #[arg(long, default_value_t = 10)]
    max_minutes: u32,
    /// Work directly in --dir instead of an isolated worktree.
    #[arg(long)]
    in_place: bool,
    /// Do not print the branch/commit note on stderr.
    #[arg(long)]
    quiet: bool,
    /// Studio run id: enables the Makria MCP server (token from MAKRIA_RUN_TOKEN).
    #[arg(long)]
    run_id: Option<uuid::Uuid>,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum HarnessArg {
    #[value(name = "claude_code", alias = "claude-code", alias = "claude")]
    ClaudeCode,
    Codex,
}

impl From<HarnessArg> for HarnessKind {
    fn from(h: HarnessArg) -> Self {
        match h {
            HarnessArg::ClaudeCode => HarnessKind::ClaudeCode,
            HarnessArg::Codex => HarnessKind::Codex,
        }
    }
}

fn default_data_dir() -> PathBuf {
    if let Some(x) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(x).join("makria-runner");
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".local/share/makria-runner");
    }
    std::env::temp_dir().join("makria-runner")
}

fn default_mcp_bin() -> PathBuf {
    let name = if cfg!(windows) {
        "makria-mcp.exe"
    } else {
        "makria-mcp"
    };
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join(name)))
        .filter(|p| p.exists())
        .unwrap_or_else(|| PathBuf::from(name))
}

fn env_secret(name: &str) -> Option<Secret> {
    std::env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .map(Secret::new)
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("MAKRIA_LOG")
                .unwrap_or_else(|_| "info".into()),
        )
        .init();
    let cli = Cli::parse();
    let data_dir = cli.data_dir.clone().unwrap_or_else(default_data_dir);
    let mcp_bin = cli.mcp_bin.clone().unwrap_or_else(default_mcp_bin);

    let mut config = RunnerConfig::new(
        cli.runner_id.clone().unwrap_or_else(|| {
            std::env::var("HOSTNAME").unwrap_or_else(|_| "makria-runner".into())
        }),
        &data_dir,
    );
    config.claude.program = cli.claude_bin.clone();
    config.codex.program = cli.codex_bin.clone();
    config.mcp_binary = Some(mcp_bin);

    match cli.command {
        Some(Command::RunLocal(args)) => run_local(args, cli.studio_url, config).await,
        None => {
            let Some(url) = cli.studio_url else {
                eprintln!("makria-runner: --studio-url (or MAKRIA_STUDIO_URL) is required");
                return std::process::ExitCode::from(2);
            };
            let client = match HttpStudioClient::new(&url, env_secret("MAKRIA_RUNNER_TOKEN")) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("makria-runner: {e}");
                    return std::process::ExitCode::from(2);
                }
            };
            let mut runner = Runner::new(client, config);
            if cli.once {
                return match runner.run_once().await {
                    Ok(true) => std::process::ExitCode::SUCCESS,
                    Ok(false) => {
                        eprintln!("makria-runner: no queued runs");
                        std::process::ExitCode::SUCCESS
                    }
                    Err(e) => {
                        eprintln!("makria-runner: {e}");
                        std::process::ExitCode::FAILURE
                    }
                };
            }
            tracing::info!(studio = %url, "runner started; waiting for runs");
            runner
                .run_forever(Duration::from_secs(cli.poll_secs.max(1)), async {
                    let _ = tokio::signal::ctrl_c().await;
                })
                .await;
            std::process::ExitCode::SUCCESS
        }
    }
}

async fn run_local(
    args: RunLocal,
    studio_url: Option<String>,
    config: RunnerConfig,
) -> std::process::ExitCode {
    let kind: HarnessKind = args.harness.into();
    let dir = match std::fs::canonicalize(&args.dir) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("makria-runner: --dir {}: {e}", args.dir.display());
            return std::process::ExitCode::from(2);
        }
    };
    // MCP only when pointed at a real Studio run.
    let token = env_secret(mcp::env::RUN_TOKEN);
    let mcp_enabled = studio_url.is_some() && args.run_id.is_some() && token.is_some();
    let is_git = dir.join(".git").exists();
    let assignment = RunAssignment {
        run_id: args.run_id.unwrap_or_else(uuid::Uuid::new_v4),
        project_id: uuid::Uuid::nil(),
        agent_id: uuid::Uuid::nil(),
        agent_handle: "local".into(),
        task_id: None,
        harness_preference: vec![kind],
        system_prompt: args.system_prompt,
        prompt: args.prompt,
        repo: (!args.in_place && is_git).then(|| dir.to_string_lossy().into_owned()),
        writable_paths: vec![],
        limits: RunLimits {
            max_turns: args.max_turns,
            max_wall_minutes: args.max_minutes,
        },
        run_token: token
            .as_ref()
            .map(|t| t.expose().to_string())
            .unwrap_or_default(),
        studio_url: studio_url.unwrap_or_default(),
    };
    let token = Secret::new(assignment.run_token.clone());

    let runner = Runner::new(runner::MockStudioClient::default(), config.clone());
    let harness = runner.harness(kind);
    let workspaces = WorkspaceManager::new(&config.data_dir);
    let (workdir, run_dir, ws) = if args.in_place || !is_git {
        let run_dir = config
            .data_dir
            .join("runs")
            .join(assignment.run_id.to_string());
        if let Err(e) = std::fs::create_dir_all(&run_dir) {
            eprintln!("makria-runner: {e}");
            return std::process::ExitCode::FAILURE;
        }
        (dir.clone(), run_dir, None)
    } else {
        match workspaces.prepare(&assignment).await {
            Ok(ws) => (ws.workdir.clone(), ws.run_dir.clone(), Some(ws)),
            Err(e) => {
                eprintln!("makria-runner: workspace: {e}");
                return std::process::ExitCode::FAILURE;
            }
        }
    };
    let setup = config.mcp_binary.clone().map(|binary| McpSetup { binary });
    let ctx = RunContext {
        assignment: &assignment,
        workdir: &workdir,
        run_dir: &run_dir,
        mcp: if mcp_enabled { setup.as_ref() } else { None },
        non_git_workdir: !workdir.join(".git").exists(),
    };
    let cmd = harness.build_command(&ctx);
    tracing::debug!(?cmd, "harness command");

    let (tx, mut rx) = mpsc::channel::<RunEvent>(256);
    let run_id = assignment.run_id;
    let printer = tokio::spawn(async move {
        let mut seq = 0u64;
        while let Some(event) = rx.recv().await {
            let rec = RunEventRecord {
                run_id,
                seq,
                at: chrono::Utc::now(),
                event,
            };
            seq += 1;
            println!("{}", serde_json::to_string(&rec).expect("json"));
        }
    });
    let timeout = Duration::from_secs(u64::from(args.max_minutes.max(1)) * 60);
    let result =
        runner::exec::execute(harness.as_ref(), &cmd, timeout, &[&token], &tx, |_| {}).await;
    drop(tx);
    let _ = printer.await;

    let success = match result {
        Ok(out) => out.success,
        Err(e) => {
            eprintln!("makria-runner: {}", token.redact(&e.to_string()));
            false
        }
    };
    if let Some(ws) = ws {
        match workspaces.finish(&ws, "local", "Local agent run").await {
            Ok(out) if !args.quiet => {
                if let (Some(b), Some(c)) = (out.branch, out.commit) {
                    eprintln!(
                        "makria-runner: changes committed to {b} ({c}) in {}",
                        ws.git
                            .map(|g| g.mirror.display().to_string())
                            .unwrap_or_default()
                    );
                }
            }
            Ok(_) => {}
            Err(e) => eprintln!("makria-runner: cleanup: {e}"),
        }
    } else {
        let _ = std::fs::remove_dir_all(&run_dir);
    }
    if success {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}
