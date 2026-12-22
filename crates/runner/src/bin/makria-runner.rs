use clap::{Parser, Subcommand};
use mcp::Secret;
use runner::config::Local;
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Parser)]
#[command(
    version,
    about = "Process one member's next Makria task via their signed-in harness"
)]
struct Args {
    #[arg(long, env = "STUDIO_URL", default_value = "http://127.0.0.1:8080")]
    studio_url: String,
    /// Whose queue to serve with RUNNER_SHARED_SECRET. AGE_RUNNER_KEY needs no owner
    #[arg(long, env = "MAKRIA_OWNER_MEMBER_ID")]
    owner: Option<Uuid>,
    /// Local repository settings. Defaults to ~/.config/age/runner.json
    #[arg(long, env = "AGE_RUNNER_CONFIG", global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Work>,
}
#[derive(Subcommand)]
enum Work {
    /// List repository runs stored on this machine
    List,
    /// Clean up after a runner that was killed, keeping unfinished work
    Recover,
    /// Delete the worktree and branch of one run
    Discard { run: Uuid },
    /// Push your agents' approved changes and open their pull requests
    Publish {
        /// One change. All that wait for you when omitted
        run: Option<Uuid>,
    },
    /// Compare a published change with its review, read its checks and merge it
    Integrate { run: Uuid },
}
#[cfg(target_os = "linux")]
async fn manage(
    command: Work,
    studio_url: &str,
    local: &Local,
) -> Result<(), Box<dyn std::error::Error>> {
    if matches!(command, Work::Publish { .. } | Work::Integrate { .. }) {
        return deliver(command, studio_url, local).await;
    }
    let state = runner::workspace::State::open(&local.state_dir()?)?;
    match command {
        Work::List => {
            for run in state.list()? {
                println!("{}", serde_json::to_string(&run)?);
            }
        }
        Work::Recover => state.recover().await?,
        Work::Discard { run } => state.discard(run).await?,
        Work::Publish { .. } | Work::Integrate { .. } => unreachable!(),
    }
    Ok(())
}
#[cfg(target_os = "linux")]
async fn deliver(
    command: Work,
    studio_url: &str,
    local: &Local,
) -> Result<(), Box<dyn std::error::Error>> {
    use runner::integrate::{Studio, integrate, publish};
    let key = std::env::var("AGE_RUNNER_KEY")
        .map_err(|_| "set AGE_RUNNER_KEY to the key from Team & agents")?;
    let key = Secret::new(key.trim());
    let (origin, http) = runner::connect(studio_url)?;
    let studio = Studio {
        http,
        origin: origin.into(),
        key: &key,
    };
    match command {
        Work::Integrate { run } => {
            let commit = integrate(&studio, local, run).await?;
            println!("Merged as {commit}");
        }
        Work::Publish { run } => {
            let runs = match run {
                Some(run) => vec![run],
                None => {
                    let waiting = studio.waiting().await?;
                    let mine = waiting.into_iter().filter(|c| c.step == "publish");
                    mine.map(|c| c.run_id).collect()
                }
            };
            if runs.is_empty() {
                println!("No approved change waits for you");
            }
            let mut failed = false;
            for run in runs {
                match publish(&studio, local, run).await {
                    Ok(number) => println!("Run {run}: pull request {number}"),
                    Err(e) => {
                        failed = true;
                        eprintln!("Run {run}: {e}");
                    }
                }
            }
            if failed {
                return Err("some changes were not published".into());
            }
        }
        _ => unreachable!(),
    }
    Ok(())
}
#[cfg(not(target_os = "linux"))]
async fn manage(_: Work, _: &str, _: &Local) -> Result<(), Box<dyn std::error::Error>> {
    Err("repository work requires Linux".into())
}
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    let local = Local::load(args.config.as_deref())?;
    if let Some(command) = args.command {
        return manage(command, &args.studio_url, &local).await;
    }
    let (key, owner) = match std::env::var("AGE_RUNNER_KEY") {
        Ok(key) => (key, None),
        Err(_) => (
            std::env::var("RUNNER_SHARED_SECRET")
                .map_err(|_| "set AGE_RUNNER_KEY to the key from Team & agents")?,
            Some(
                args.owner
                    .ok_or("RUNNER_SHARED_SECRET also needs --owner")?,
            ),
        ),
    };
    let key = Secret::new(key.trim());
    if key.is_empty() {
        return Err("empty runner credential".into());
    }
    if runner::run_once(&args.studio_url, owner, &key, &local).await? {
        println!("Submitted for human review");
    } else {
        println!("No queued tasks for this member");
    }
    Ok(())
}
