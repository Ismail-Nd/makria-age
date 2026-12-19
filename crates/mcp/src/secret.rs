//! A string that must never be printed: run tokens, worker credentials.
//!
//! `Debug`/`Display` print `[REDACTED]`, there is no `Serialize` impl, and
//! [`redact`] scrubs a secret out of any text (error messages, stderr tails)
//! before it is logged or returned.

use std::fmt;

pub const REDACTED: &str = "[REDACTED]";

#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The raw value. Only call this where the value leaves the process in a
    /// safe channel: an `Authorization` header or a child's environment.
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Remove every occurrence of this secret from `text`.
    pub fn redact(&self, text: &str) -> String {
        redact(text, self.expose())
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTED)
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTED)
    }
}

/// Replace every occurrence of `secret` in `text` with `[REDACTED]`.
/// Secrets shorter than 4 characters are not scrubbed (they would mangle
/// ordinary text and are not real tokens).
pub fn redact(text: &str, secret: &str) -> String {
    if secret.len() < 4 {
        return text.to_string();
    }
    text.replace(secret, REDACTED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_never_formats_its_value() {
        let s = Secret::new("tok_live_abcdef123456");
        assert_eq!(format!("{s:?}"), REDACTED);
        assert_eq!(format!("{s}"), REDACTED);
        assert!(!format!("{:?}", Some(&s)).contains("abcdef"));
    }

    #[test]
    fn redact_scrubs_all_occurrences() {
        let s = Secret::new("tok_live_abcdef123456");
        let text = "Bearer tok_live_abcdef123456 failed; retry tok_live_abcdef123456";
        let out = s.redact(text);
        assert!(!out.contains("tok_live"));
        assert_eq!(out.matches(REDACTED).count(), 2);
    }
}
