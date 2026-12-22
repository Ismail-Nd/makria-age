//! Makria Runner: the per-member daemon that executes Studio agent runs on the
//! member's own signed-in coding-agent harness (Claude Code or Codex CLI).
//! See docs/DECISIONS.md ADR-016.
//!
//! - [`parse`]: pure JSONL → `contracts::RunEvent` parsers per harness
//! - [`harness`]: command-line builders (`Harness` trait)
//! - [`select`]: installed + rate-limit-aware harness choice
//! - [`workspace`]: isolated git worktree per run
//! - [`exec`]: spawn, stream, timeout
//! - [`studio`]: Studio agent API client (`StudioClient` trait, HTTP + mock)
//! - [`run`]: the claim → execute → report lifecycle

pub mod exec;
pub mod harness;
pub mod parse;
pub mod run;
pub mod select;
pub mod studio;
pub mod workspace;

pub use harness::{ClaudeCodeHarness, CodexHarness, Harness, HarnessCommand};
pub use parse::{parse_claude_line, parse_codex_line};
pub use run::{Runner, RunnerConfig};
pub use studio::{HttpStudioClient, MockStudioClient, RunCompletion, StudioClient};
