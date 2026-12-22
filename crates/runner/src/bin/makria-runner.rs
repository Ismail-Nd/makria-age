use clap::{Parser, Subcommand};
use mcp::Secret;
use runner::config::Local;
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Parser)]
#[command(
    version,
    about = "Process one member's next Makria task via their signed-in harness",
    subcommand_negates_reqs = true
)]
struct Args {
    #[arg(long, env = "STUDIO_URL", default_value = "http://127.0.0.1:8080")]
    studio_url: String,
    #[arg(long, env = "MAKRIA_OWNER_MEMBER_ID", required = true)]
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
}
#[cfg(target_os = "linux")]
async fn manage(command: Work, local: &Local) -> Result<(), Box<dyn std::error::Error>> {
    let state = runner::workspace::State::open(&local.state_dir()?)?;
    match command {
        Work::List => {
            for run in state.list()? {
                println!("{}", serde_json::to_string(&run)?);
            }
        }
        Work::Recover => state.recover().await?,
        Work::Discard { run } => state.discard(run).await?,
    }
    Ok(())
}
#[cfg(not(target_os = "linux"))]
async fn manage(_: Work, _: &Local) -> Result<(), Box<dyn std::error::Error>> {
    Err("repository work requires Linux".into())
}
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    let local = Local::load(args.config.as_deref())?;
    if let Some(command) = args.command {
        return manage(command, &local).await;
    }
    let owner = args.owner.ok_or("missing owner")?;
    let key = Secret::new(std::env::var("RUNNER_SHARED_SECRET")?);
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
