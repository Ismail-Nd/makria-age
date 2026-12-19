use clap::Parser;
use mcp::Secret;
use uuid::Uuid;

#[derive(Parser)]
#[command(
    version,
    about = "Process one member's next Makria knowledge task via signed-in Codex"
)]
struct Args {
    #[arg(long, env = "STUDIO_URL", default_value = "http://127.0.0.1:8080")]
    studio_url: String,
    #[arg(long, env = "MAKRIA_OWNER_MEMBER_ID")]
    owner: Uuid,
}
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    let key = Secret::new(std::env::var("RUNNER_SHARED_SECRET")?);
    if key.is_empty() {
        return Err("empty runner credential".into());
    }
    if runner::run_once(&args.studio_url, args.owner, &key).await? {
        println!("Submitted for human review");
    } else {
        println!("No queued tasks for this member");
    }
    Ok(())
}
