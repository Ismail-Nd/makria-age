//! Harness selection: the first harness in the run's preference list that is
//! installed and not known to be rate-limited.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, Utc};
use contracts::{HarnessKind, RunEvent};
use serde::{Deserialize, Serialize};

/// Skip a harness whose last reported utilization is at least this high
/// (while its window has not reset yet).
pub const RATE_LIMIT_SKIP_UTILIZATION: f64 = 0.98;

/// Last rate-limit signal seen from one harness.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RateLimitState {
    pub window: Option<String>,
    pub utilization: Option<f64>,
    pub resets_at: Option<DateTime<Utc>>,
    pub status: Option<String>,
    pub seen_at: DateTime<Utc>,
}

impl RateLimitState {
    /// True if this signal says the harness cannot take work at `now`.
    pub fn blocks(&self, now: DateTime<Utc>) -> bool {
        let Some(resets_at) = self.resets_at else {
            // Without a reset time we cannot know when it clears: only trust a
            // hard rejection, and only for a while.
            return self.status.as_deref() == Some("rejected")
                && now - self.seen_at < chrono::Duration::minutes(30);
        };
        if resets_at <= now {
            return false;
        }
        self.utilization
            .is_some_and(|u| u >= RATE_LIMIT_SKIP_UTILIZATION)
            || self.status.as_deref() == Some("rejected")
    }
}

/// Remembers the last rate-limit event per harness; optionally persisted as
/// JSON so a restarted runner keeps the knowledge.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RateLimitTracker {
    #[serde(default)]
    last: HashMap<HarnessKind, RateLimitState>,
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl RateLimitTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Load from `path` (missing or corrupt file → empty tracker) and save there on updates.
    pub fn load(path: &Path) -> Self {
        let mut t: Self = std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        t.path = Some(path.to_path_buf());
        t
    }

    /// Record `event` if it is a rate-limit signal from `kind`.
    pub fn observe(&mut self, kind: HarnessKind, event: &RunEvent, now: DateTime<Utc>) {
        if let RunEvent::RateLimit {
            window,
            utilization,
            resets_at,
            status,
        } = event
        {
            self.last.insert(
                kind,
                RateLimitState {
                    window: window.clone(),
                    utilization: *utilization,
                    resets_at: *resets_at,
                    status: status.clone(),
                    seen_at: now,
                },
            );
            self.save();
        }
    }

    pub fn get(&self, kind: HarnessKind) -> Option<&RateLimitState> {
        self.last.get(&kind)
    }

    pub fn is_limited(&self, kind: HarnessKind, now: DateTime<Utc>) -> bool {
        self.last.get(&kind).is_some_and(|s| s.blocks(now))
    }

    fn save(&self) {
        if let Some(path) = &self.path
            && let Ok(bytes) = serde_json::to_vec_pretty(self)
            && let Err(e) = std::fs::write(path, bytes)
        {
            tracing::warn!(error = %e, "could not persist rate-limit state");
        }
    }
}

/// Why no harness could be chosen.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SelectError {
    #[error("no harness preference given")]
    NoPreference,
    #[error("none of the preferred harnesses is installed: {0:?}")]
    NotInstalled(Vec<HarnessKind>),
    #[error("all installed preferred harnesses are rate-limited: {0:?}")]
    AllRateLimited(Vec<HarnessKind>),
}

/// Pure selection logic.
pub fn select_harness(
    preference: &[HarnessKind],
    is_installed: impl Fn(HarnessKind) -> bool,
    tracker: &RateLimitTracker,
    now: DateTime<Utc>,
) -> Result<HarnessKind, SelectError> {
    if preference.is_empty() {
        return Err(SelectError::NoPreference);
    }
    let mut limited = vec![];
    let mut any_installed = false;
    for &kind in preference {
        if !is_installed(kind) {
            continue;
        }
        any_installed = true;
        if tracker.is_limited(kind, now) {
            limited.push(kind);
            continue;
        }
        return Ok(kind);
    }
    if any_installed {
        Err(SelectError::AllRateLimited(limited))
    } else {
        Err(SelectError::NotInstalled(preference.to_vec()))
    }
}

/// True if `<program> --version` runs and exits 0 within 10 s.
pub async fn probe_installed(program: &str) -> bool {
    let fut = tokio::process::Command::new(program)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .status();
    matches!(
        tokio::time::timeout(Duration::from_secs(10), fut).await,
        Ok(Ok(status)) if status.success()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use HarnessKind::*;

    fn rl(util: f64, resets_in_secs: i64, now: DateTime<Utc>) -> RunEvent {
        RunEvent::RateLimit {
            window: Some("seven_day".into()),
            utilization: Some(util),
            resets_at: Some(now + chrono::Duration::seconds(resets_in_secs)),
            status: Some("allowed_warning".into()),
        }
    }

    #[test]
    fn picks_first_installed_and_unlimited() {
        let now = Utc::now();
        let mut t = RateLimitTracker::new();
        assert_eq!(
            select_harness(&[ClaudeCode, Codex], |_| true, &t, now),
            Ok(ClaudeCode)
        );
        assert_eq!(
            select_harness(&[ClaudeCode, Codex], |k| k == Codex, &t, now),
            Ok(Codex)
        );
        // Claude at 99% of its weekly window, resetting tomorrow → Codex.
        t.observe(ClaudeCode, &rl(0.99, 86_400, now), now);
        assert!(t.is_limited(ClaudeCode, now));
        assert_eq!(
            select_harness(&[ClaudeCode, Codex], |_| true, &t, now),
            Ok(Codex)
        );
        // After the reset time Claude is eligible again.
        let later = now + chrono::Duration::days(2);
        assert_eq!(
            select_harness(&[ClaudeCode, Codex], |_| true, &t, later),
            Ok(ClaudeCode)
        );
    }

    #[test]
    fn utilization_below_threshold_is_fine_and_errors_are_specific() {
        let now = Utc::now();
        let mut t = RateLimitTracker::new();
        t.observe(ClaudeCode, &rl(0.97, 3600, now), now);
        assert!(!t.is_limited(ClaudeCode, now));
        t.observe(ClaudeCode, &rl(0.98, 3600, now), now);
        assert_eq!(
            select_harness(&[ClaudeCode], |_| true, &t, now),
            Err(SelectError::AllRateLimited(vec![ClaudeCode]))
        );
        assert_eq!(
            select_harness(&[ClaudeCode, Codex], |_| false, &t, now),
            Err(SelectError::NotInstalled(vec![ClaudeCode, Codex]))
        );
        assert_eq!(
            select_harness(&[], |_| true, &t, now),
            Err(SelectError::NoPreference)
        );
        // Non-rate-limit events are ignored.
        t.observe(Codex, &RunEvent::AssistantText { text: "hi".into() }, now);
        assert!(t.get(Codex).is_none());
    }

    #[test]
    fn rejected_without_reset_blocks_for_a_while() {
        let now = Utc::now();
        let mut t = RateLimitTracker::new();
        let ev = RunEvent::RateLimit {
            window: None,
            utilization: None,
            resets_at: None,
            status: Some("rejected".into()),
        };
        t.observe(Codex, &ev, now);
        assert!(t.is_limited(Codex, now + chrono::Duration::minutes(5)));
        assert!(!t.is_limited(Codex, now + chrono::Duration::hours(1)));
    }

    #[test]
    fn tracker_persists() {
        let dir = std::env::temp_dir().join(format!("makria-rl-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rate_limits.json");
        let now = Utc::now();
        let mut t = RateLimitTracker::load(&path);
        t.observe(ClaudeCode, &rl(0.995, 3600, now), now);
        let t2 = RateLimitTracker::load(&path);
        assert!(t2.is_limited(ClaudeCode, now));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn probe_detects_missing_programs() {
        assert!(!probe_installed("definitely-not-a-real-harness-xyz").await);
        assert!(probe_installed("git").await);
    }
}
