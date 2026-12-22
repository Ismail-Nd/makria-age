//! Harness adapters: turn a [`RunAssignment`] into the exact command line of a
//! member's coding-agent CLI, and parse its output.
//!
//! The run token reaches the Makria MCP server **only through the
//! environment**: the harness process gets `MAKRIA_RUN_TOKEN` etc. and the MCP
//! server (a child of the harness) inherits or is told to forward them. The
//! token is never in argv, in the MCP config file, or in any `Debug` output.

use std::fmt;
use std::path::{Path, PathBuf};

use contracts::{HarnessKind, RunAssignment, RunEvent};
use mcp::Secret;
use serde_json::json;

use crate::parse;

/// One environment variable for the child. Secret values are redacted in `Debug`.
#[derive(Clone)]
pub enum EnvValue {
    Plain(String),
    Secret(Secret),
}

impl EnvValue {
    pub fn expose(&self) -> &str {
        match self {
            Self::Plain(s) => s,
            Self::Secret(s) => s.expose(),
        }
    }
}

impl fmt::Debug for EnvValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Plain(s) => write!(f, "{s:?}"),
            Self::Secret(_) => f.write_str(mcp::secret::REDACTED),
        }
    }
}

/// A fully-specified process launch. Safe to `Debug`-log.
#[derive(Debug, Clone)]
pub struct HarnessCommand {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, EnvValue)>,
    pub cwd: PathBuf,
    /// Files to write before launch (e.g. the MCP config), relative to nothing:
    /// absolute paths. Never contain secrets.
    pub files: Vec<(PathBuf, String)>,
}

impl HarnessCommand {
    /// Build a `tokio::process::Command` (stdin closed, stdout/stderr piped,
    /// killed when dropped).
    pub fn to_tokio(&self) -> tokio::process::Command {
        let mut cmd = tokio::process::Command::new(&self.program);
        cmd.args(&self.args)
            .current_dir(&self.cwd)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        // Own process group, so a timeout can stop the harness's children too.
        #[cfg(unix)]
        cmd.process_group(0);
        for (k, v) in &self.env {
            cmd.env(k, v.expose());
        }
        cmd
    }
}

/// Where the Makria MCP server lives and how to reach the Studio.
#[derive(Debug, Clone)]
pub struct McpSetup {
    /// Path of the `makria-mcp` binary.
    pub binary: PathBuf,
}

/// Inputs for building a command for one run.
#[derive(Debug, Clone)]
pub struct RunContext<'a> {
    pub assignment: &'a RunAssignment,
    /// The run's isolated workspace (harness working directory).
    pub workdir: &'a Path,
    /// Runner-private scratch dir for this run (config files).
    pub run_dir: &'a Path,
    /// `None` disables the Makria MCP server (e.g. `run-local` without a Studio).
    pub mcp: Option<&'a McpSetup>,
    /// True when `workdir` is not a git repository.
    pub non_git_workdir: bool,
}

impl RunContext<'_> {
    fn mcp_env(&self) -> Vec<(String, EnvValue)> {
        if self.mcp.is_none() {
            return vec![];
        }
        let a = self.assignment;
        vec![
            (
                mcp::env::RUN_TOKEN.into(),
                EnvValue::Secret(Secret::new(a.run_token.clone())),
            ),
            (
                mcp::env::RUN_ID.into(),
                EnvValue::Plain(a.run_id.to_string()),
            ),
            (
                mcp::env::STUDIO_URL.into(),
                EnvValue::Plain(a.studio_url.clone()),
            ),
        ]
    }
}

/// A coding-agent CLI the runner can drive.
pub trait Harness: Send + Sync + fmt::Debug {
    fn kind(&self) -> HarnessKind;
    /// Executable name or path.
    fn program(&self) -> &str;
    fn build_command(&self, ctx: &RunContext<'_>) -> HarnessCommand;
    fn parse_line(&self, line: &str) -> Vec<RunEvent> {
        parse::parse_line(self.kind(), line)
    }
}

/// Tunables for Claude Code.
#[derive(Debug, Clone)]
pub struct ClaudeCodeOptions {
    pub program: String,
    pub model: Option<String>,
    /// `acceptEdits` lets the agent edit files in its worktree; anything else
    /// needing permission is denied in headless mode.
    pub permission_mode: String,
    pub allowed_tools: Vec<String>,
    pub disallowed_tools: Vec<String>,
}

impl Default for ClaudeCodeOptions {
    fn default() -> Self {
        Self {
            program: "claude".into(),
            model: None,
            permission_mode: "acceptEdits".into(),
            // `mcp__makria` allows every tool of the Makria server.
            allowed_tools: vec![
                format!("mcp__{}", mcp::SERVER_NAME),
                "Read".into(),
                "Glob".into(),
                "Grep".into(),
                "Edit".into(),
                "Write".into(),
            ],
            disallowed_tools: vec!["WebFetch".into(), "WebSearch".into()],
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ClaudeCodeHarness {
    pub options: ClaudeCodeOptions,
}

impl ClaudeCodeHarness {
    pub fn new(options: ClaudeCodeOptions) -> Self {
        Self { options }
    }
}

/// MCP config for Claude Code. Contains no secrets: the server inherits
/// `MAKRIA_*` from the harness environment.
pub fn claude_mcp_config(setup: &McpSetup) -> serde_json::Value {
    json!({
        "mcpServers": {
            (mcp::SERVER_NAME): {
                "type": "stdio",
                "command": setup.binary.to_string_lossy(),
                "args": [],
            }
        }
    })
}

impl Harness for ClaudeCodeHarness {
    fn kind(&self) -> HarnessKind {
        HarnessKind::ClaudeCode
    }

    fn program(&self) -> &str {
        &self.options.program
    }

    fn build_command(&self, ctx: &RunContext<'_>) -> HarnessCommand {
        let a = ctx.assignment;
        let o = &self.options;
        let mut args: Vec<String> = vec![
            "-p".into(),
            a.prompt.clone(),
            "--output-format".into(),
            "stream-json".into(),
            "--verbose".into(),
            "--max-turns".into(),
            a.limits.max_turns.to_string(),
            "--permission-mode".into(),
            o.permission_mode.clone(),
        ];
        if !a.system_prompt.trim().is_empty() {
            args.push("--append-system-prompt".into());
            args.push(a.system_prompt.clone());
        }
        if let Some(model) = &o.model {
            args.push("--model".into());
            args.push(model.clone());
        }
        let mut files = vec![];
        if let Some(setup) = ctx.mcp {
            let path = ctx.run_dir.join("claude-mcp.json");
            files.push((
                path.clone(),
                serde_json::to_string_pretty(&claude_mcp_config(setup)).expect("json"),
            ));
            args.push("--mcp-config".into());
            args.push(path.to_string_lossy().into_owned());
        }
        // Only our MCP server, never the member's personal MCP servers.
        args.push("--strict-mcp-config".into());
        if !o.allowed_tools.is_empty() {
            args.push("--allowedTools".into());
            args.push(o.allowed_tools.join(","));
        }
        if !o.disallowed_tools.is_empty() {
            args.push("--disallowedTools".into());
            args.push(o.disallowed_tools.join(","));
        }
        HarnessCommand {
            program: o.program.clone(),
            args,
            env: ctx.mcp_env(),
            cwd: ctx.workdir.to_path_buf(),
            files,
        }
    }
}

/// Tunables for Codex.
#[derive(Debug, Clone)]
pub struct CodexOptions {
    pub program: String,
    pub model: Option<String>,
    pub sandbox: String,
}

impl Default for CodexOptions {
    fn default() -> Self {
        Self {
            program: "codex".into(),
            model: None,
            sandbox: "workspace-write".into(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct CodexHarness {
    pub options: CodexOptions,
}

impl CodexHarness {
    pub fn new(options: CodexOptions) -> Self {
        Self { options }
    }
}

/// Codex has no system-prompt flag for `exec`; the platform rules lead the prompt.
pub fn codex_prompt(a: &RunAssignment) -> String {
    if a.system_prompt.trim().is_empty() {
        return a.prompt.clone();
    }
    format!(
        "<platform_instructions>\n{}\n</platform_instructions>\n\n<task>\n{}\n</task>",
        a.system_prompt.trim(),
        a.prompt.trim()
    )
}

/// TOML string literal (JSON string escapes are valid TOML basic strings).
fn toml_str(s: &str) -> String {
    serde_json::to_string(s).expect("json")
}

impl Harness for CodexHarness {
    fn kind(&self) -> HarnessKind {
        HarnessKind::Codex
    }

    fn program(&self) -> &str {
        &self.options.program
    }

    fn build_command(&self, ctx: &RunContext<'_>) -> HarnessCommand {
        let o = &self.options;
        let mut args: Vec<String> = vec![
            "exec".into(),
            "--json".into(),
            "-C".into(),
            ctx.workdir.to_string_lossy().into_owned(),
            "-s".into(),
            o.sandbox.clone(),
            // Headless: never wait for a human approval.
            "-c".into(),
            "approval_policy=\"never\"".into(),
            "--ephemeral".into(),
        ];
        if ctx.non_git_workdir {
            args.push("--skip-git-repo-check".into());
        }
        if let Some(model) = &o.model {
            args.push("-m".into());
            args.push(model.clone());
        }
        if let Some(setup) = ctx.mcp {
            let name = mcp::SERVER_NAME;
            args.push("-c".into());
            args.push(format!(
                "mcp_servers.{name}.command={}",
                toml_str(&setup.binary.to_string_lossy())
            ));
            // Forward the run credentials by *name*; values stay in the env.
            let names: Vec<String> = mcp::env::ALL.iter().map(|n| toml_str(n)).collect();
            args.push("-c".into());
            args.push(format!("mcp_servers.{name}.env_vars=[{}]", names.join(",")));
        }
        args.push("--".into());
        args.push(codex_prompt(ctx.assignment));
        HarnessCommand {
            program: o.program.clone(),
            args,
            env: ctx.mcp_env(),
            cwd: ctx.workdir.to_path_buf(),
            files: vec![],
        }
    }
}

/// Default adapter for a harness kind.
pub fn default_harness(kind: HarnessKind) -> Box<dyn Harness> {
    match kind {
        HarnessKind::ClaudeCode => Box::new(ClaudeCodeHarness::default()),
        HarnessKind::Codex => Box::new(CodexHarness::default()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use contracts::RunLimits;
    use uuid::Uuid;

    pub const TOKEN: &str = "rt_live_SUPERSECRET_9f8e7d6c";

    pub fn assignment() -> RunAssignment {
        RunAssignment {
            run_id: Uuid::parse_str("11111111-2222-3333-4444-555555555555").unwrap(),
            project_id: Uuid::new_v4(),
            agent_id: Uuid::new_v4(),
            agent_handle: "nadia-world".into(),
            task_id: None,
            harness_preference: vec![HarnessKind::ClaudeCode, HarnessKind::Codex],
            system_prompt: "Platform rules.".into(),
            prompt: "Write the world overview.".into(),
            repo: None,
            writable_paths: vec![],
            limits: RunLimits {
                max_turns: 12,
                max_wall_minutes: 5,
            },
            run_token: TOKEN.into(),
            studio_url: "http://studio.local:8080".into(),
        }
    }

    fn ctx<'a>(a: &'a RunAssignment, mcp: Option<&'a McpSetup>) -> RunContext<'a> {
        RunContext {
            assignment: a,
            workdir: Path::new("/data/runs/r1/work"),
            run_dir: Path::new("/data/runs/r1"),
            mcp,
            non_git_workdir: false,
        }
    }

    fn assert_no_token(cmd: &HarnessCommand) {
        for arg in &cmd.args {
            assert!(!arg.contains(TOKEN), "token in argv: {arg}");
        }
        for (_, content) in &cmd.files {
            assert!(!content.contains(TOKEN), "token in config file");
        }
        let dbg = format!("{cmd:?}");
        assert!(!dbg.contains(TOKEN), "token in Debug output: {dbg}");
        assert!(dbg.contains("[REDACTED]"));
        // ...but the child does get it, via env.
        let env_token = cmd
            .env
            .iter()
            .find(|(k, _)| k == "MAKRIA_RUN_TOKEN")
            .map(|(_, v)| v.expose());
        assert_eq!(env_token, Some(TOKEN));
    }

    #[test]
    fn claude_command_line() {
        let a = assignment();
        let setup = McpSetup {
            binary: "/opt/makria/makria-mcp".into(),
        };
        let cmd = ClaudeCodeHarness::default().build_command(&ctx(&a, Some(&setup)));
        assert_eq!(cmd.program, "claude");
        let args = cmd.args.join(" ");
        assert!(cmd.args.starts_with(&[
            "-p".into(),
            "Write the world overview.".into(),
            "--output-format".into(),
            "stream-json".into(),
            "--verbose".into()
        ]));
        assert!(args.contains("--max-turns 12"));
        assert!(args.contains("--append-system-prompt Platform rules."));
        assert!(args.contains("--mcp-config /data/runs/r1/claude-mcp.json"));
        assert!(args.contains("--strict-mcp-config"));
        assert!(args.contains("--allowedTools mcp__makria,Read"));
        assert!(args.contains("--permission-mode acceptEdits"));
        assert_eq!(cmd.cwd, Path::new("/data/runs/r1/work"));
        let cfg: serde_json::Value = serde_json::from_str(&cmd.files[0].1).unwrap();
        assert_eq!(
            cfg["mcpServers"]["makria"]["command"],
            "/opt/makria/makria-mcp"
        );
        assert_no_token(&cmd);
    }

    #[test]
    fn codex_command_line() {
        let a = assignment();
        let setup = McpSetup {
            binary: "/opt/makria/makria-mcp".into(),
        };
        let cmd = CodexHarness::default().build_command(&ctx(&a, Some(&setup)));
        assert_eq!(cmd.program, "codex");
        let args = cmd.args.join(" ");
        assert!(args.starts_with("exec --json -C /data/runs/r1/work -s workspace-write"));
        assert!(args.contains(r#"mcp_servers.makria.command="/opt/makria/makria-mcp""#));
        assert!(args.contains(
            r#"mcp_servers.makria.env_vars=["MAKRIA_RUN_TOKEN","MAKRIA_RUN_ID","MAKRIA_STUDIO_URL"]"#
        ));
        assert!(!args.contains("--skip-git-repo-check"));
        let prompt = cmd.args.last().unwrap();
        assert!(prompt.contains("<platform_instructions>\nPlatform rules."));
        assert!(prompt.contains("Write the world overview."));
        assert_eq!(cmd.args[cmd.args.len() - 2], "--");
        assert_no_token(&cmd);
    }

    #[test]
    fn without_mcp_no_credentials_are_passed() {
        let a = assignment();
        for h in [
            default_harness(HarnessKind::ClaudeCode),
            default_harness(HarnessKind::Codex),
        ] {
            let cmd = h.build_command(&ctx(&a, None));
            assert!(cmd.env.is_empty());
            assert!(!format!("{cmd:?}").contains(TOKEN));
            assert!(!cmd.args.join(" ").contains("makria-mcp"));
        }
    }
}
