//! `makria-mcp`: MCP stdio server. Configuration comes only from the
//! environment: MAKRIA_STUDIO_URL, MAKRIA_RUN_ID,
//! MAKRIA_RUN_TOKEN, MAKRIA_TOOLS.
//!
//! `makria-mcp --relay SOCKET` needs none of them. Inside a repository sandbox it only copies
//! the protocol to the runner outside, which holds the run token.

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

    #[cfg(unix)]
    if let [_, option, socket] = &std::env::args().collect::<Vec<_>>()[..]
        && option == "--relay"
    {
        let result = relay(socket).await;
        if let Err(e) = &result {
            eprintln!("makria-mcp: {e}");
        }
        // Returning would wait for a read of stdin that may never end.
        std::process::exit(result.is_err().into());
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
    let allowed = std::env::var(mcp::env::TOOLS).unwrap_or_default();
    let server = McpServer::new(tools, allowed.split(',').map(str::trim));
    let stdin = BufReader::new(tokio::io::stdin());
    match server.serve(stdin, tokio::io::stdout()).await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("makria-mcp: io error: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(unix)]
async fn relay(socket: &str) -> std::io::Result<()> {
    use tokio::io::AsyncWriteExt;
    let (mut from, mut to) = tokio::net::UnixStream::connect(socket).await?.into_split();
    let send = async {
        tokio::io::copy(&mut tokio::io::stdin(), &mut to).await?;
        to.shutdown().await
    };
    let mut out = tokio::io::stdout();
    let receive = async {
        tokio::io::copy(&mut from, &mut out).await?;
        out.flush().await
    };
    // Answers may still arrive after the last question. Nothing follows the end of the answers.
    tokio::select! {
        r = receive => r,
        Err(e) = send => Err(e),
    }
}
