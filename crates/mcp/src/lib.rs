//! Makria MCP server: exposes Studio knowledge and actions to a coding-agent
//! harness (Claude Code, Codex) over MCP stdio.
//!
//! The runner launches `makria-mcp` as an MCP server of the harness and passes
//! the run's credentials through the environment ([`env`]), never on the
//! command line. Each tool call is validated against `contracts` types and
//! forwarded to the Studio agent API, which re-checks the run token's scopes.

pub mod secret;
pub mod server;
pub mod tools;

/// Environment variables the runner sets for the MCP server process.
pub mod env {
    pub const RUN_TOKEN: &str = "MAKRIA_RUN_TOKEN";
    pub const RUN_ID: &str = "MAKRIA_RUN_ID";
    pub const STUDIO_URL: &str = "MAKRIA_STUDIO_URL";
    /// Comma-separated tools to offer. Offers none when unset.
    pub const TOOLS: &str = "MAKRIA_TOOLS";
    pub const ALL: [&str; 4] = [RUN_TOKEN, RUN_ID, STUDIO_URL, TOOLS];
}

/// Name under which the runner registers this server with the harness.
/// Claude Code exposes its tools as `mcp__makria__<tool>`.
pub const SERVER_NAME: &str = "makria";

pub use secret::Secret;
pub use server::McpServer;
pub use tools::{HttpStudioTools, MockStudioTools, StudioConfig, StudioTools, ToolError};
