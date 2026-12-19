//! `makria-mcp`: MCP stdio server. Configuration comes only from the
//! environment: MAKRIA_STUDIO_URL, MAKRIA_RUN_ID, MAKRIA_RUN_TOKEN.

use mcp::{HttpStudioTools, McpServer, StudioConfig};
use tokio::io::BufReader;

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    // stdout is the protocol channel: logs go to stderr only.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("MAKRIA_LOG")
                .unwrap_or_else(|_| "warn".into()),
        )
        .init();

    if std::env::args().any(|a| a == "--version" || a == "-V") {
        println!("makria-mcp {}", env!("CARGO_PKG_VERSION"));
        return std::process::ExitCode::SUCCESS;
    }

    let config = match StudioConfig::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("makria-mcp: {e}");
            return std::process::ExitCode::from(2);
        }
    };
    let tools = match HttpStudioTools::new(config) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("makria-mcp: {e}");
            return std::process::ExitCode::from(2);
        }
    };
    let server = McpServer::new(tools);
    let stdin = BufReader::new(tokio::io::stdin());
    match server.serve(stdin, tokio::io::stdout()).await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("makria-mcp: io error: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
