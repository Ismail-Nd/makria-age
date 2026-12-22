//! Shared contracts between the Makria Studio (server), the Makria Runner
//! (per-member daemon driving a coding-agent harness) and the Makria MCP server.
//!
//! Rules: types here are the wire format. Change them deliberately, keep
//! `serde` representations stable, and add a round-trip test for new types.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub mod change;

pub type ProjectId = Uuid;
pub type MemberId = Uuid;
pub type AgentId = Uuid;
pub type TaskId = Uuid;
pub type ArtifactId = Uuid;
pub type RunId = Uuid;

// ---------------------------------------------------------------------------
// Permissions
// ---------------------------------------------------------------------------

/// Fixed permission vocabulary. Roles are project-defined sets of these.
pub mod permissions {
    pub const PROJECT_ADMIN: &str = "project.admin";
    pub const MEMBER_INVITE: &str = "member.invite";
    pub const TASK_CREATE: &str = "task.create";
    pub const TASK_ASSIGN: &str = "task.assign";
    pub const ARTIFACT_PROPOSE: &str = "artifact.propose";
    /// Suffix with `:<artifact_type>`, e.g. `artifact.approve:mechanic`, or `:*`.
    pub const ARTIFACT_APPROVE_PREFIX: &str = "artifact.approve";
    pub const AGENT_CONFIGURE_OWN: &str = "agent.configure.own";
    pub const AGENT_RUN_OWN: &str = "agent.run.own";
    pub const PR_MERGE: &str = "pr.merge";

    pub fn artifact_approve(artifact_type: &str) -> String {
        format!("{ARTIFACT_APPROVE_PREFIX}:{artifact_type}")
    }

    /// True if `granted` contains the permission `needed` (supports `prefix:*`).
    pub fn allows(granted: &[String], needed: &str) -> bool {
        granted.iter().any(|g| {
            g == needed
                || g == PROJECT_ADMIN
                || (g.ends_with(":*") && needed.starts_with(&g[..g.len() - 1]))
        })
    }
}

// ---------------------------------------------------------------------------
// Domain enums
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Backlog,
    Ready,
    InProgress,
    InReview,
    Done,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactType {
    Vision,
    GddSection,
    TddSection,
    Character,
    Mechanic,
    World,
    Level,
    AssetSpec,
    Adr,
    Note,
}

impl ArtifactType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Vision => "vision",
            Self::GddSection => "gdd_section",
            Self::TddSection => "tdd_section",
            Self::Character => "character",
            Self::Mechanic => "mechanic",
            Self::World => "world",
            Self::Level => "level",
            Self::AssetSpec => "asset_spec",
            Self::Adr => "adr",
            Self::Note => "note",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionStatus {
    Draft,
    Proposed,
    Approved,
    Rejected,
    Superseded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkRelation {
    Implements,
    DependsOn,
    References,
    Supersedes,
    Blocks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Queued,
    Running,
    AwaitingInput,
    Submitted,
    Completed,
    Failed,
    Cancelled,
}

impl RunStatus {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }

    /// Allowed lifecycle transitions (see docs/AGENT_ARCHITECTURE.md §3).
    pub fn can_transition_to(self, next: RunStatus) -> bool {
        use RunStatus::*;
        matches!(
            (self, next),
            (Queued, Running)
                | (Queued, Cancelled)
                | (Running, AwaitingInput)
                | (AwaitingInput, Running)
                | (Running, Submitted)
                | (Running, Failed)
                | (Running, Cancelled)
                | (AwaitingInput, Cancelled)
                | (AwaitingInput, Failed)
                | (AwaitingInput, Submitted)
                | (Submitted, Completed)
                | (Submitted, Failed)
        )
    }
}

// ---------------------------------------------------------------------------
// Events (append-only log; also the audit trail)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActorType {
    Member,
    Agent,
    System,
    Github,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Actor {
    #[serde(rename = "type")]
    pub kind: ActorType,
    pub id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityRef {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: Uuid,
}

/// Canonical event type names. Stored as text in `events.type`.
pub mod event_types {
    pub const PROJECT_CREATED: &str = "project.created";
    pub const MEMBER_JOINED: &str = "member.joined";
    pub const TASK_CREATED: &str = "task.created";
    pub const TASK_ASSIGNED: &str = "task.assigned";
    pub const TASK_UPDATED: &str = "task.updated";
    pub const TASK_COMPLETED: &str = "task.completed";
    pub const ARTIFACT_CREATED: &str = "artifact.created";
    pub const ARTIFACT_UPDATED: &str = "artifact.updated";
    pub const ARTIFACT_APPROVED: &str = "artifact.approved";
    pub const AGENT_RUN_QUEUED: &str = "agent.run.queued";
    pub const AGENT_RUN_STARTED: &str = "agent.run.started";
    pub const AGENT_RUN_COMPLETED: &str = "agent.run.completed";
    pub const AGENT_RUN_FAILED: &str = "agent.run.failed";
    pub const REVIEW_REQUESTED: &str = "review.requested";
    pub const REVIEW_APPROVED: &str = "review.approved";
    pub const REVIEW_REJECTED: &str = "review.rejected";
    pub const BUILD_COMPLETED: &str = "build.completed";
    pub const DEPENDENCY_CHANGED: &str = "dependency.changed";
    pub const MESSAGE_POSTED: &str = "message.posted";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventEnvelope {
    pub id: i64,
    #[serde(rename = "type")]
    pub event_type: String,
    pub project_id: ProjectId,
    pub actor: Actor,
    pub entity: EntityRef,
    pub payload: serde_json::Value,
    pub occurred_at: DateTime<Utc>,
}

// ---------------------------------------------------------------------------
// Agent-to-agent messages
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageType {
    RequestInfo,
    NotifyDependency,
    RequestReview,
    Handoff,
    Answer,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ref {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<i32>,
}

pub const MESSAGE_BODY_MAX_CHARS: usize = 4000;
pub const MESSAGE_MAX_HOPS: i32 = 3;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentMessage {
    #[serde(rename = "type")]
    pub message_type: MessageType,
    /// Recipient agent handle.
    pub to_agent: String,
    #[serde(default)]
    pub refs: Vec<Ref>,
    pub body: String,
    #[serde(default)]
    pub in_reply_to: Option<Uuid>,
}

impl AgentMessage {
    pub fn validate(&self) -> Result<(), String> {
        if self.body.trim().is_empty() {
            return Err("body must not be empty".into());
        }
        if self.body.contains('\0') {
            return Err("body must be text".into());
        }
        if self.body.chars().count() > MESSAGE_BODY_MAX_CHARS {
            return Err(format!("body exceeds {MESSAGE_BODY_MAX_CHARS} characters"));
        }
        if self.to_agent.trim().is_empty() || self.to_agent.contains('\0') {
            return Err("to_agent must not be empty".into());
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Runner protocol (Studio <-> Makria Runner)
// ---------------------------------------------------------------------------

/// Coding-agent harnesses a runner can drive with the member's own login.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HarnessKind {
    /// `claude -p --output-format stream-json --verbose`
    ClaudeCode,
    /// `codex exec --json`
    Codex,
}

/// What the Studio hands a runner when it claims a run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunAssignment {
    pub run_id: RunId,
    pub project_id: ProjectId,
    pub agent_id: AgentId,
    pub agent_handle: String,
    pub task_id: Option<TaskId>,
    /// Ordered preference; the runner uses the first one installed and not rate-limited.
    pub harness_preference: Vec<HarnessKind>,
    /// Platform rules + role responsibilities + owner instructions.
    pub system_prompt: String,
    /// The task statement plus assembled context summary.
    pub prompt: String,
    /// Shared `owner/name` of the game repository, if the run touches code. The runner
    /// maps it to a checkout with its own local configuration.
    pub repo: Option<String>,
    /// Glob patterns the agent may modify inside the repo.
    #[serde(default)]
    pub writable_paths: Vec<String>,
    /// Makria tools the owner allows. The Studio enforces the same list.
    #[serde(default)]
    pub tools: Vec<String>,
    pub limits: RunLimits,
    /// Short-lived token for the Makria MCP server / Studio agent API (never logged).
    pub run_token: String,
    /// Base URL of the Studio agent API the MCP server talks to.
    pub studio_url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RunLimits {
    pub max_turns: u32,
    pub max_wall_minutes: u32,
}

impl Default for RunLimits {
    fn default() -> Self {
        Self {
            max_turns: 40,
            max_wall_minutes: 30,
        }
    }
}

/// Harness-independent events a runner reports back while a run executes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RunEvent {
    Started {
        harness: HarnessKind,
        session_id: Option<String>,
        model: Option<String>,
    },
    AssistantText {
        text: String,
    },
    ToolCall {
        id: Option<String>,
        name: String,
        input: serde_json::Value,
    },
    ToolResult {
        id: Option<String>,
        is_error: bool,
        summary: String,
    },
    /// Subscription quota signal from the harness (utilization 0.0–1.0).
    RateLimit {
        window: Option<String>,
        utilization: Option<f64>,
        resets_at: Option<DateTime<Utc>>,
        status: Option<String>,
    },
    Finished {
        success: bool,
        num_turns: Option<u32>,
        duration_ms: Option<u64>,
        summary: Option<String>,
    },
    /// Something the runner could not map; kept for debugging.
    Unknown {
        raw_type: String,
    },
}

/// One event in the stream a runner posts to `POST /api/agent/v1/runs/:id/events`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunEventRecord {
    pub run_id: RunId,
    pub seq: u64,
    pub at: DateTime<Utc>,
    pub event: RunEvent,
}

// ---------------------------------------------------------------------------
// MCP tool payloads (Makria MCP server <-> Studio agent API)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchKnowledge {
    pub query: String,
    #[serde(default)]
    pub types: Vec<ArtifactType>,
    #[serde(default = "default_limit")]
    pub limit: u32,
}

fn default_limit() -> u32 {
    10
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeHit {
    pub artifact_id: ArtifactId,
    pub artifact_type: ArtifactType,
    pub title: String,
    pub version: i32,
    pub status: VersionStatus,
    pub snippet: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtifactVersionView {
    pub artifact_id: ArtifactId,
    pub artifact_type: ArtifactType,
    pub key: String,
    pub title: String,
    pub version: i32,
    pub status: VersionStatus,
    pub content_md: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProposeArtifactVersion {
    /// Existing artifact, or `None` to create a new artifact.
    pub artifact_id: Option<ArtifactId>,
    /// Required when creating a new artifact.
    pub new_artifact: Option<NewArtifact>,
    pub base_version: Option<i32>,
    pub content_md: String,
    pub rationale: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewArtifact {
    pub artifact_type: ArtifactType,
    pub key: String,
    pub title: String,
}

/// Ask another agent's owner for work the current task needs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestDependency {
    /// Handle of the agent that should provide it.
    pub to_agent: String,
    pub title: String,
    pub needs: String,
}

impl RequestDependency {
    pub fn validate(&self) -> Result<(), String> {
        if self.title.contains('\0') || self.needs.contains('\0') {
            return Err("title and needs must be text".into());
        }
        if self.title.trim().is_empty() || self.title.chars().count() > 200 {
            return Err("title must have 1 to 200 characters".into());
        }
        if self
            .title
            .contains(|c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        {
            return Err("title must be one line".into());
        }
        if self.to_agent.contains('\0') {
            return Err("to_agent must be text".into());
        }
        if self.needs.trim().is_empty() || self.needs.chars().count() > MESSAGE_BODY_MAX_CHARS {
            return Err(format!(
                "needs must have 1 to {MESSAGE_BODY_MAX_CHARS} characters"
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AskOwner {
    pub question: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn roundtrip<T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug>(v: &T) {
        let s = serde_json::to_string(v).unwrap();
        let back: T = serde_json::from_str(&s).unwrap();
        assert_eq!(&back, v, "round-trip failed for {s}");
    }

    #[test]
    fn permissions_support_wildcards_and_admin() {
        let granted = vec!["artifact.approve:*".to_string(), "task.create".to_string()];
        assert!(permissions::allows(
            &granted,
            &permissions::artifact_approve("mechanic")
        ));
        assert!(permissions::allows(&granted, permissions::TASK_CREATE));
        assert!(!permissions::allows(&granted, permissions::PR_MERGE));
        assert!(permissions::allows(
            &["project.admin".into()],
            permissions::PR_MERGE
        ));
    }

    #[test]
    fn run_status_transitions() {
        use RunStatus::*;
        assert!(Queued.can_transition_to(Running));
        assert!(Running.can_transition_to(Submitted));
        assert!(!Completed.can_transition_to(Running));
        assert!(!Queued.can_transition_to(Completed));
        assert!(Failed.is_terminal() && !Submitted.is_terminal());
    }

    #[test]
    fn wire_formats_are_stable() {
        let ev = RunEvent::RateLimit {
            window: Some("seven_day".into()),
            utilization: Some(0.5),
            resets_at: None,
            status: Some("allowed".into()),
        };
        let v = serde_json::to_value(&ev).unwrap();
        assert_eq!(v["kind"], "rate_limit");
        assert_eq!(
            serde_json::to_value(HarnessKind::ClaudeCode).unwrap(),
            json!("claude_code")
        );
        assert_eq!(
            serde_json::to_value(ArtifactType::GddSection).unwrap(),
            json!("gdd_section")
        );
        let msg: AgentMessage = serde_json::from_value(json!({
            "type": "request_info", "to_agent": "world", "body": "Which biome is v1?"
        }))
        .unwrap();
        assert_eq!(msg.message_type, MessageType::RequestInfo);
        assert!(msg.refs.is_empty());
    }

    #[test]
    fn types_round_trip() {
        roundtrip(&RunAssignment {
            run_id: Uuid::new_v4(),
            project_id: Uuid::new_v4(),
            agent_id: Uuid::new_v4(),
            agent_handle: "nadia-world".into(),
            task_id: None,
            harness_preference: vec![HarnessKind::Codex, HarnessKind::ClaudeCode],
            system_prompt: "rules".into(),
            prompt: "task".into(),
            repo: Some("https://github.com/example/game".into()),
            writable_paths: vec!["scenes/world/**".into()],
            tools: vec!["read_artifact".into()],
            limits: RunLimits::default(),
            run_token: "secret".into(),
            studio_url: "http://localhost:8080".into(),
        });
        roundtrip(&RunEventRecord {
            run_id: Uuid::new_v4(),
            seq: 3,
            at: Utc::now(),
            event: RunEvent::ToolCall {
                id: Some("t1".into()),
                name: "read_artifact".into(),
                input: json!({"id": 1}),
            },
        });
        roundtrip(&ProposeArtifactVersion {
            artifact_id: None,
            new_artifact: Some(NewArtifact {
                artifact_type: ArtifactType::Mechanic,
                key: "M-3".into(),
                title: "Double jump".into(),
            }),
            base_version: None,
            content_md: "# Double jump".into(),
            rationale: "requested by task".into(),
        });
    }

    #[test]
    fn message_validation() {
        let mut m = AgentMessage {
            message_type: MessageType::Handoff,
            to_agent: "gameplay".into(),
            refs: vec![],
            body: "ok".into(),
            in_reply_to: None,
        };
        assert!(m.validate().is_ok());
        m.body = "x".repeat(MESSAGE_BODY_MAX_CHARS + 1);
        assert!(m.validate().is_err());
        m.body = "  ".into();
        assert!(m.validate().is_err());
    }
}
