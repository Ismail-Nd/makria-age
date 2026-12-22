//! Pure parsers: one line of harness JSONL in, zero or more normalized
//! [`RunEvent`]s out. They never fail: lines they cannot map become
//! `RunEvent::Unknown` (or nothing, for blank lines and pure noise).

use chrono::{DateTime, Utc};
use contracts::{HarnessKind, RunEvent};
use serde_json::{Value, json};

/// Tool results and outputs are summarized to this many characters.
pub const SUMMARY_MAX_CHARS: usize = 2000;

fn parse_json(line: &str) -> Result<Option<Value>, RunEvent> {
    let line = line.trim();
    if line.is_empty() {
        return Ok(None);
    }
    match serde_json::from_str::<Value>(line) {
        Ok(v) if v.is_object() => Ok(Some(v)),
        _ => Err(RunEvent::Unknown {
            raw_type: "non_json".into(),
        }),
    }
}

fn str_field(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

fn u64_field(v: &Value, key: &str) -> Option<u64> {
    v.get(key).and_then(Value::as_u64)
}

/// Truncate to [`SUMMARY_MAX_CHARS`] characters, marking the cut.
pub fn summarize(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= SUMMARY_MAX_CHARS {
        return text.to_string();
    }
    let mut s: String = text.chars().take(SUMMARY_MAX_CHARS).collect();
    s.push_str(" …[truncated]");
    s
}

fn unix_to_utc(secs: &Value) -> Option<DateTime<Utc>> {
    let secs = secs.as_i64().or_else(|| secs.as_f64().map(|f| f as i64))?;
    DateTime::from_timestamp(secs, 0)
}

// ---------------------------------------------------------------------------
// Claude Code: `claude -p --output-format stream-json --verbose`
// ---------------------------------------------------------------------------

/// Parse one line of Claude Code `stream-json` output.
pub fn parse_claude_line(line: &str) -> Vec<RunEvent> {
    let v = match parse_json(line) {
        Ok(Some(v)) => v,
        Ok(None) => return vec![],
        Err(unknown) => return vec![unknown],
    };
    let ty = v.get("type").and_then(Value::as_str).unwrap_or("");
    match ty {
        "system" => {
            let subtype = v.get("subtype").and_then(Value::as_str).unwrap_or("");
            if subtype == "init" {
                vec![RunEvent::Started {
                    harness: HarnessKind::ClaudeCode,
                    session_id: str_field(&v, "session_id"),
                    model: str_field(&v, "model"),
                }]
            } else {
                vec![RunEvent::Unknown {
                    raw_type: format!("system/{subtype}"),
                }]
            }
        }
        "assistant" => claude_content(&v)
            .iter()
            .filter_map(|block| match block.get("type").and_then(Value::as_str) {
                Some("text") => {
                    let text = block.get("text").and_then(Value::as_str).unwrap_or("");
                    (!text.trim().is_empty()).then(|| RunEvent::AssistantText {
                        text: text.to_string(),
                    })
                }
                Some("tool_use") | Some("server_tool_use") => Some(RunEvent::ToolCall {
                    id: str_field(block, "id"),
                    name: str_field(block, "name").unwrap_or_else(|| "unknown".into()),
                    input: block.get("input").cloned().unwrap_or(Value::Null),
                }),
                // Reasoning is not reported to the Studio.
                Some("thinking") | Some("redacted_thinking") => None,
                other => Some(RunEvent::Unknown {
                    raw_type: format!("assistant/{}", other.unwrap_or("?")),
                }),
            })
            .collect(),
        "user" => claude_content(&v)
            .iter()
            .filter_map(|block| match block.get("type").and_then(Value::as_str) {
                Some("tool_result") => Some(RunEvent::ToolResult {
                    id: str_field(block, "tool_use_id"),
                    is_error: block
                        .get("is_error")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    summary: summarize(&content_text(block.get("content"))),
                }),
                _ => None,
            })
            .collect(),
        "rate_limit_event" => {
            let info = v.get("rate_limit_info").cloned().unwrap_or(json!({}));
            vec![RunEvent::RateLimit {
                window: str_field(&info, "rateLimitType"),
                utilization: info.get("utilization").and_then(Value::as_f64),
                resets_at: info.get("resetsAt").and_then(unix_to_utc),
                status: str_field(&info, "status"),
            }]
        }
        "result" => {
            let subtype = v.get("subtype").and_then(Value::as_str).unwrap_or("");
            let is_error = v.get("is_error").and_then(Value::as_bool).unwrap_or(true);
            let success = !is_error && subtype == "success";
            let summary = str_field(&v, "result")
                .filter(|s| !s.trim().is_empty())
                .map(|s| summarize(&s))
                .or_else(|| (!success).then(|| format!("harness error: {subtype}")));
            vec![RunEvent::Finished {
                success,
                num_turns: u64_field(&v, "num_turns").map(|n| n as u32),
                duration_ms: u64_field(&v, "duration_ms"),
                summary,
            }]
        }
        other => vec![RunEvent::Unknown {
            raw_type: if other.is_empty() {
                "?".into()
            } else {
                other.into()
            },
        }],
    }
}

fn claude_content(v: &Value) -> Vec<Value> {
    match v.pointer("/message/content") {
        Some(Value::Array(blocks)) => blocks.clone(),
        Some(Value::String(s)) => vec![json!({"type": "text", "text": s})],
        _ => vec![],
    }
}

/// Tool-result content is a string or an array of `{type:text,text}` blocks.
fn content_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .map(|p| match p.get("type").and_then(Value::as_str) {
                Some("text") => p
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                Some(other) => format!("[{other}]"),
                None => String::new(),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

// ---------------------------------------------------------------------------
// Codex CLI: `codex exec --json`
// ---------------------------------------------------------------------------

/// Parse one line of `codex exec --json` output. Tolerant by design: Codex
/// event shapes change between releases; unmapped events become `Unknown`.
pub fn parse_codex_line(line: &str) -> Vec<RunEvent> {
    let v = match parse_json(line) {
        Ok(Some(v)) => v,
        Ok(None) => return vec![],
        Err(unknown) => return vec![unknown],
    };
    let ty = v.get("type").and_then(Value::as_str).unwrap_or("");
    match ty {
        "thread.started" => vec![RunEvent::Started {
            harness: HarnessKind::Codex,
            session_id: str_field(&v, "thread_id").or_else(|| str_field(&v, "session_id")),
            model: str_field(&v, "model"),
        }],
        "turn.started" | "item.updated" => vec![],
        "turn.completed" => vec![RunEvent::Finished {
            success: true,
            num_turns: None,
            duration_ms: None,
            summary: None,
        }],
        "turn.failed" => vec![RunEvent::Finished {
            success: false,
            num_turns: None,
            duration_ms: None,
            summary: Some(
                v.pointer("/error/message")
                    .and_then(Value::as_str)
                    .map(summarize)
                    .unwrap_or_else(|| "turn failed".into()),
            ),
        }],
        "item.started" | "item.completed" => {
            let completed = ty == "item.completed";
            match v.get("item") {
                Some(item) => codex_item(item, completed),
                None => vec![RunEvent::Unknown {
                    raw_type: ty.into(),
                }],
            }
        }
        other => vec![RunEvent::Unknown {
            raw_type: if other.is_empty() {
                "?".into()
            } else {
                other.into()
            },
        }],
    }
}

fn codex_item(item: &Value, completed: bool) -> Vec<RunEvent> {
    let id = str_field(item, "id");
    let item_type = item.get("type").and_then(Value::as_str).unwrap_or("");
    let failed = item.get("status").and_then(Value::as_str) == Some("failed");
    match (item_type, completed) {
        ("agent_message", true) => {
            let text = str_field(item, "text").unwrap_or_default();
            if text.trim().is_empty() {
                vec![]
            } else {
                vec![RunEvent::AssistantText { text }]
            }
        }
        ("agent_message", false) | ("reasoning", _) | ("todo_list", _) => vec![],
        ("command_execution", false) => vec![RunEvent::ToolCall {
            id,
            name: "shell".into(),
            input: json!({ "command": item.get("command").cloned().unwrap_or(Value::Null) }),
        }],
        ("command_execution", true) => {
            let exit_code = item.get("exit_code").and_then(Value::as_i64);
            vec![RunEvent::ToolResult {
                id,
                is_error: failed || exit_code.is_some_and(|c| c != 0),
                summary: summarize(
                    item.get("aggregated_output")
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                ),
            }]
        }
        ("mcp_tool_call", false) => vec![RunEvent::ToolCall {
            id,
            name: format!(
                "mcp__{}__{}",
                item.get("server").and_then(Value::as_str).unwrap_or("?"),
                item.get("tool").and_then(Value::as_str).unwrap_or("?")
            ),
            input: item.get("arguments").cloned().unwrap_or(Value::Null),
        }],
        ("mcp_tool_call", true) => {
            let error = item
                .get("error")
                .filter(|e| !e.is_null())
                .map(content_text_or_message);
            let is_error = failed
                || error.is_some()
                || item.pointer("/result/isError").and_then(Value::as_bool) == Some(true);
            let summary = error.unwrap_or_else(|| {
                content_text(item.pointer("/result/content").or(item.get("result")))
            });
            vec![RunEvent::ToolResult {
                id,
                is_error,
                summary: summarize(&summary),
            }]
        }
        ("file_change", true) => {
            let changes = item.get("changes").cloned().unwrap_or(json!([]));
            let n = changes.as_array().map_or(0, Vec::len);
            vec![
                RunEvent::ToolCall {
                    id: id.clone(),
                    name: "file_change".into(),
                    input: json!({ "changes": changes }),
                },
                RunEvent::ToolResult {
                    id,
                    is_error: failed,
                    summary: format!("{n} file(s) changed"),
                },
            ]
        }
        ("file_change", false) => vec![],
        ("web_search", false) => vec![RunEvent::ToolCall {
            id,
            name: "web_search".into(),
            input: json!({ "query": item.get("query").cloned().unwrap_or(Value::Null) }),
        }],
        ("web_search", true) => vec![RunEvent::ToolResult {
            id,
            is_error: failed,
            summary: "search completed".into(),
        }],
        _ => vec![RunEvent::Unknown {
            raw_type: format!("item/{item_type}"),
        }],
    }
}

fn content_text_or_message(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        _ => v
            .get("message")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| v.to_string()),
    }
}

/// Dispatch to the parser for `kind`.
pub fn parse_line(kind: HarnessKind, line: &str) -> Vec<RunEvent> {
    match kind {
        HarnessKind::ClaudeCode => parse_claude_line(line),
        HarnessKind::Codex => parse_codex_line(line),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAUDE_FIXTURE: &str = include_str!("../../../fixtures/harness/claude_code_stream.jsonl");
    const CODEX_FIXTURE: &str = include_str!("../../../fixtures/harness/codex_exec_stream.jsonl");

    fn parse_all(text: &str, f: fn(&str) -> Vec<RunEvent>) -> Vec<RunEvent> {
        text.lines().flat_map(f).collect()
    }

    #[test]
    fn claude_fixture_maps_to_expected_events() {
        let events = parse_all(CLAUDE_FIXTURE, parse_claude_line);
        assert_eq!(events.len(), 4, "{events:#?}");
        assert_eq!(
            events[0],
            RunEvent::Started {
                harness: HarnessKind::ClaudeCode,
                session_id: Some("00000000-0000-0000-0000-000000000001".into()),
                model: Some("claude-opus-5-5".into()),
            }
        );
        assert_eq!(events[1], RunEvent::AssistantText { text: "ok".into() });
        match &events[2] {
            RunEvent::RateLimit {
                window,
                utilization,
                resets_at,
                status,
            } => {
                assert_eq!(window.as_deref(), Some("seven_day"));
                assert_eq!(*utilization, Some(0.99));
                assert_eq!(resets_at.unwrap().timestamp(), 1797879600);
                assert_eq!(status.as_deref(), Some("allowed_warning"));
            }
            other => panic!("expected rate limit, got {other:?}"),
        }
        assert_eq!(
            events[3],
            RunEvent::Finished {
                success: true,
                num_turns: Some(1),
                duration_ms: Some(1820),
                summary: Some("ok".into()),
            }
        );
    }

    #[test]
    fn claude_tool_use_and_tool_result() {
        let call = r#"{"type":"assistant","message":{"content":[{"type":"thinking","thinking":"hmm"},{"type":"text","text":"Searching."},{"type":"tool_use","id":"toolu_1","name":"mcp__makria__search_knowledge","input":{"query":"jump"}}]},"session_id":"s"}"#;
        let ev = parse_claude_line(call);
        assert_eq!(
            ev,
            vec![
                RunEvent::AssistantText {
                    text: "Searching.".into()
                },
                RunEvent::ToolCall {
                    id: Some("toolu_1".into()),
                    name: "mcp__makria__search_knowledge".into(),
                    input: json!({"query": "jump"}),
                },
            ]
        );
        let result = r#"{"type":"user","message":{"role":"user","content":[{"tool_use_id":"toolu_1","type":"tool_result","content":[{"type":"text","text":"2 hits"}],"is_error":false}]}}"#;
        assert_eq!(
            parse_claude_line(result),
            vec![RunEvent::ToolResult {
                id: Some("toolu_1".into()),
                is_error: false,
                summary: "2 hits".into()
            }]
        );
        let err = r#"{"type":"user","message":{"content":[{"tool_use_id":"toolu_2","type":"tool_result","content":"permission denied","is_error":true}]}}"#;
        assert_eq!(
            parse_claude_line(err),
            vec![RunEvent::ToolResult {
                id: Some("toolu_2".into()),
                is_error: true,
                summary: "permission denied".into()
            }]
        );
    }

    #[test]
    fn claude_error_result_and_noise() {
        let line = r#"{"type":"result","subtype":"error_max_turns","is_error":true,"num_turns":40,"duration_ms":90000,"session_id":"s"}"#;
        assert_eq!(
            parse_claude_line(line),
            vec![RunEvent::Finished {
                success: false,
                num_turns: Some(40),
                duration_ms: Some(90000),
                summary: Some("harness error: error_max_turns".into()),
            }]
        );
        assert!(parse_claude_line("   ").is_empty());
        assert_eq!(
            parse_claude_line("Warning: something"),
            vec![RunEvent::Unknown {
                raw_type: "non_json".into()
            }]
        );
        assert_eq!(
            parse_claude_line(r#"{"type":"stream_event","event":{}}"#),
            vec![RunEvent::Unknown {
                raw_type: "stream_event".into()
            }]
        );
        assert_eq!(
            parse_claude_line(r#"{"type":"system","subtype":"compact_boundary"}"#),
            vec![RunEvent::Unknown {
                raw_type: "system/compact_boundary".into()
            }]
        );
    }

    #[test]
    fn long_tool_output_is_truncated() {
        let big = "x".repeat(SUMMARY_MAX_CHARS * 2);
        let line = json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t","content":big}]}}).to_string();
        match &parse_claude_line(&line)[0] {
            RunEvent::ToolResult { summary, .. } => {
                assert!(summary.chars().count() < SUMMARY_MAX_CHARS + 20);
                assert!(summary.ends_with("[truncated]"));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn codex_fixture_maps_to_expected_events() {
        let events = parse_all(CODEX_FIXTURE, parse_codex_line);
        assert_eq!(
            events,
            vec![
                RunEvent::Started {
                    harness: HarnessKind::Codex,
                    session_id: Some("00000000-0000-0000-0000-000000000002".into()),
                    model: None,
                },
                RunEvent::AssistantText {
                    text: "I’ll run `echo hi` now.".into()
                },
                RunEvent::ToolCall {
                    id: Some("item_1".into()),
                    name: "shell".into(),
                    input: json!({"command": "/bin/sh -lc 'echo hi'"}),
                },
                RunEvent::ToolResult {
                    id: Some("item_1".into()),
                    is_error: false,
                    summary: "hi".into()
                },
                RunEvent::AssistantText { text: "ok".into() },
                RunEvent::Finished {
                    success: true,
                    num_turns: None,
                    duration_ms: None,
                    summary: None
                },
            ]
        );
    }

    #[test]
    fn codex_mcp_calls_failures_and_unknowns() {
        let started = r#"{"type":"item.started","item":{"id":"item_3","type":"mcp_tool_call","server":"makria","tool":"read_artifact","arguments":{"artifact_id":"x"},"status":"in_progress"}}"#;
        assert_eq!(
            parse_codex_line(started),
            vec![RunEvent::ToolCall {
                id: Some("item_3".into()),
                name: "mcp__makria__read_artifact".into(),
                input: json!({"artifact_id": "x"}),
            }]
        );
        let done = r##"{"type":"item.completed","item":{"id":"item_3","type":"mcp_tool_call","server":"makria","tool":"read_artifact","result":{"content":[{"type":"text","text":"# Vision"}]},"error":null,"status":"completed"}}"##;
        assert_eq!(
            parse_codex_line(done),
            vec![RunEvent::ToolResult {
                id: Some("item_3".into()),
                is_error: false,
                summary: "# Vision".into()
            }]
        );
        let failed_mcp = r#"{"type":"item.completed","item":{"id":"item_4","type":"mcp_tool_call","server":"makria","tool":"ask_owner","error":{"message":"denied"},"status":"failed"}}"#;
        assert_eq!(
            parse_codex_line(failed_mcp),
            vec![RunEvent::ToolResult {
                id: Some("item_4".into()),
                is_error: true,
                summary: "denied".into()
            }]
        );
        let cmd_fail = r#"{"type":"item.completed","item":{"id":"i","type":"command_execution","command":"false","aggregated_output":"","exit_code":1,"status":"failed"}}"#;
        assert!(matches!(
            &parse_codex_line(cmd_fail)[0],
            RunEvent::ToolResult { is_error: true, .. }
        ));
        let turn_failed = r#"{"type":"turn.failed","error":{"message":"usage limit reached"}}"#;
        assert_eq!(
            parse_codex_line(turn_failed),
            vec![RunEvent::Finished {
                success: false,
                num_turns: None,
                duration_ms: None,
                summary: Some("usage limit reached".into())
            }]
        );
        let fc = r#"{"type":"item.completed","item":{"id":"f","type":"file_change","changes":[{"path":"a.gd","kind":"update"}],"status":"completed"}}"#;
        let ev = parse_codex_line(fc);
        assert_eq!(ev.len(), 2);
        assert!(
            matches!(&ev[1], RunEvent::ToolResult { summary, .. } if summary == "1 file(s) changed")
        );
        assert_eq!(
            parse_codex_line(r#"{"type":"error","message":"reconnecting"}"#),
            vec![RunEvent::Unknown {
                raw_type: "error".into()
            }]
        );
        assert_eq!(
            parse_codex_line(r#"{"type":"item.completed","item":{"type":"brand_new"}}"#),
            vec![RunEvent::Unknown {
                raw_type: "item/brand_new".into()
            }]
        );
        assert!(parse_codex_line(r#"{"type":"turn.started"}"#).is_empty());
        assert!(
            parse_codex_line(r#"{"type":"item.completed","item":{"type":"reasoning","text":"…"}}"#)
                .is_empty()
        );
    }
}
