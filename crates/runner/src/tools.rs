//! The project tools for a sandboxed harness. The sandbox gets a socket and a program that
//! copies the protocol to it. The run token stays in this process.
use crate::{Result, Run, Workspace, offered};
use contracts::HarnessKind;
use mcp::{HttpStudioTools, McpServer, Secret, StudioConfig, StudioTools, ToolError};
use serde_json::{Value, json};
use std::{env, path::PathBuf};
use tokio::{io::BufReader, net::UnixListener, task::JoinSet};

const PROGRAM: &str = "/.age/makria-mcp";
const SOCKET: &str = "/.age/tools.sock";

/// Read again for every call, because a harness renews its login.
pub type Secrets = std::sync::Arc<dyn Fn() -> Vec<String> + Send + Sync>;

pub struct Tools {
    pub names: Vec<&'static str>,
    /// Socket paths have a short limit, so this is not below the state directory.
    dir: Workspace,
    program: PathBuf,
    socket: UnixListener,
    config: StudioConfig,
}

impl Tools {
    pub fn open(run: &Run<'_>) -> Result<Self> {
        let dir = Workspace::new()?;
        let studio_url = run
            .url
            .split_once("/api/")
            .ok_or("unexpected Studio address")?
            .0;
        Ok(Self {
            names: offered(run.job),
            socket: UnixListener::bind(dir.0.join("tools.sock"))?,
            dir,
            program: env::current_exe()?
                .with_file_name("makria-mcp")
                .canonicalize()
                .map_err(|_| "makria-mcp is missing next to makria-runner")?,
            config: StudioConfig {
                studio_url: studio_url.into(),
                run_id: run.job.run_id,
                run_token: Secret::new(&run.job.run_token),
            },
        })
    }

    pub fn files(&self) -> Vec<(PathBuf, String)> {
        if self.names.is_empty() {
            return vec![];
        }
        vec![
            (self.program.clone(), PROGRAM.into()),
            (self.dir.0.join("tools.sock"), SOCKET.into()),
        ]
    }

    /// Runs until dropped, which also ends every open connection. `secrets` never leave through it.
    pub async fn serve(&self, secrets: Secrets) {
        let mut open = JoinSet::new();
        loop {
            tokio::select! {
                Ok((stream, _)) = self.socket.accept(), if open.len() < 16 => {
                    let Ok(tools) = HttpStudioTools::new(self.config.clone()) else {
                        continue;
                    };
                    let secrets = secrets.clone();
                    let tools = Guarded { tools, secrets };
                    let server = McpServer::new(tools, self.names.iter().copied());
                    open.spawn(async move {
                        let (from, to) = stream.into_split();
                        let _ = server.serve(BufReader::new(from), to).await;
                    });
                }
                Some(_) = open.join_next() => {}
                else => std::future::pending().await,
            }
        }
    }
}

/// The harness can read its own sign-in file. It must not write it into the project.
struct Guarded {
    tools: HttpStudioTools,
    secrets: Secrets,
}
impl StudioTools for Guarded {
    async fn call(&self, tool: &str, payload: Value) -> std::result::Result<Value, ToolError> {
        if leaks(&payload, &(self.secrets)()) {
            return Err(ToolError::InvalidArguments(
                "the text contains a credential".into(),
            ));
        }
        self.tools.call(tool, payload).await
    }
}
fn leaks(v: &Value, secrets: &[String]) -> bool {
    let found = |s: &str| {
        let mut secrets = secrets.iter().filter(|x| !x.is_empty());
        secrets.any(|x| s.contains(x.as_str()))
    };
    match v {
        Value::String(s) => found(s),
        Value::Array(all) => all.iter().any(|v| leaks(v, secrets)),
        Value::Object(all) => all.iter().any(|(k, v)| found(k) || leaks(v, secrets)),
        _ => false,
    }
}

/// Harness options that register the relay and approve exactly these tools.
pub fn arguments(kind: HarnessKind, tools: &[&str], wait: u64) -> Vec<String> {
    if tools.is_empty() {
        return vec![];
    }
    let relay = ["--relay", SOCKET];
    match kind {
        HarnessKind::Codex => {
            let mut options = vec![
                "mcp_servers.makria.required=true".into(),
                format!("mcp_servers.makria.tool_timeout_sec={wait}"),
                format!("mcp_servers.makria.enabled_tools={}", json!(tools)),
                format!("mcp_servers.makria.command={}", json!(PROGRAM)),
                format!("mcp_servers.makria.args={}", json!(relay)),
            ];
            options.extend(
                tools
                    .iter()
                    .map(|t| format!("mcp_servers.makria.tools.{t}.approval_mode=\"approve\"")),
            );
            options
                .into_iter()
                .flat_map(|o| ["-c".to_owned(), o])
                .collect()
        }
        HarnessKind::ClaudeCode => {
            let servers = json!({"mcpServers":{mcp::SERVER_NAME:
                {"type":"stdio","command":PROGRAM,"args":relay}}});
            let names: Vec<_> = tools
                .iter()
                .map(|t| format!("mcp__{}__{t}", mcp::SERVER_NAME))
                .collect();
            vec![
                "--mcp-config".into(),
                servers.to_string(),
                "--allowedTools".into(),
                names.join(","),
            ]
        }
    }
}
