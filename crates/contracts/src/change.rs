//! A reviewable code change. The runner and the Studio both run [`ChangeSubmission::validate`].
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const MAX_FILES: usize = 200;
pub const MAX_DIFF_BYTES: usize = 512 * 1024;
pub const MAX_CHECKS: usize = 10;
pub const MAX_CHECK_OUTPUT: usize = 16 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
}

/// Renames are reported as a deletion plus an addition so both paths are checked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangedFile {
    pub path: String,
    pub change: ChangeKind,
    /// Git shows no text for this file, so a reviewer cannot read it in the diff.
    pub binary: bool,
    pub additions: u32,
    pub deletions: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Passed,
    Failed,
    TimedOut,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckResult {
    pub name: String,
    pub status: CheckStatus,
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
    pub output: String,
}

/// Sent to `POST /api/agent/v1/runs/{run}/change`. Contains no local paths.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeSubmission {
    pub repo: String,
    pub branch: String,
    pub base_commit: String,
    pub head_commit: String,
    pub files: Vec<ChangedFile>,
    pub diff: String,
    pub checks: Vec<CheckResult>,
}

impl ChangeSubmission {
    pub fn checks_passed(&self) -> bool {
        self.checks.iter().all(|c| c.status == CheckStatus::Passed)
    }

    pub fn validate(&self, writable: &[String]) -> Result<(), String> {
        let commit = |s: &str| {
            matches!(s.len(), 40 | 64)
                && s.bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        };
        if !commit(&self.base_commit)
            || !commit(&self.head_commit)
            || self.base_commit == self.head_commit
        {
            return Err("invalid commit".into());
        }
        if self.branch.is_empty()
            || self.branch.len() > 200
            || !self
                .branch
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_/".contains(&c))
        {
            return Err("invalid branch".into());
        }
        if self.files.is_empty() || self.files.len() > MAX_FILES {
            return Err(format!("change must touch 1 to {MAX_FILES} files"));
        }
        if self.diff.len() > MAX_DIFF_BYTES {
            return Err(format!("diff exceeds {MAX_DIFF_BYTES} bytes"));
        }
        let mut seen = HashSet::new();
        for file in &self.files {
            check_path(&file.path, writable)?;
            if !seen.insert(file.path.to_lowercase()) {
                return Err(format!("{}: paths differ only by case", file.path));
            }
        }
        self.check_diff()?;
        if self.checks.len() > MAX_CHECKS {
            return Err("too many checks".into());
        }
        for check in &self.checks {
            if check.name.trim().is_empty()
                || check.name.contains(char::is_control)
                || check.name.len() > 100
                || check.output.len() > MAX_CHECK_OUTPUT
                || check.output.contains('\0')
                || (check.status == CheckStatus::Passed) != (check.exit_code == Some(0))
            {
                return Err("invalid check result".into());
            }
        }
        Ok(())
    }

    // The declared files must be exactly the files in the diff, in the same order.
    fn check_diff(&self) -> Result<(), String> {
        if self.diff.contains('\0') {
            return Err("diff contains binary data".into());
        }
        let mut files = self.files.iter();
        for line in self.diff.split('\n') {
            if line.starts_with("diff ") {
                let expected = files
                    .next()
                    .map(|f| format!("diff --git a/{0} b/{0}", f.path));
                if expected.as_deref() != Some(line) {
                    return Err("diff does not match the listed files".into());
                }
            }
            let metadata = ["index ", "old mode ", "new mode ", "new file ", "deleted "];
            if metadata.iter().any(|m| line.starts_with(m))
                && (line.ends_with(" 120000") || line.ends_with(" 160000"))
            {
                return Err("symlinks and submodules are not allowed".into());
            }
            if line.starts_with('+') && looks_secret(line) {
                return Err("diff appears to contain a credential".into());
            }
        }
        if files.next().is_some() {
            return Err("diff does not match the listed files".into());
        }
        Ok(())
    }
}

/// Deny malformed, protected and out-of-scope paths, in that order.
pub fn check_path(path: &str, writable: &[String]) -> Result<(), String> {
    if !well_formed(path) {
        return Err(format!("{}: unsafe path", path.escape_debug()));
    }
    if is_secret_path(path) {
        return Err(format!("{path}: secret-like files are not allowed"));
    }
    if is_protected_path(path) {
        return Err(format!(
            "{path}: Git, CI and tool configuration is protected"
        ));
    }
    if !writable.iter().any(|pattern| glob(pattern, path)) {
        return Err(format!("{path}: outside the approved paths"));
    }
    Ok(())
}

fn well_formed(path: &str) -> bool {
    path.len() <= 1024
        && path.split('/').all(|part| {
            !matches!(part, "" | "." | "..")
                && !part.ends_with(['.', ' '])
                && !part.starts_with(' ')
                && !reserved(part)
        })
        // Some systems cannot store these, or give them a meaning.
        // Invisible characters let two paths look alike.
        && !path.chars().any(|c| {
            c.is_control()
                || matches!(c, '\\' | ':' | '"' | '*' | '?' | '<' | '>' | '|' | '\u{ad}' | '\u{115f}'
                    | '\u{1160}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                    | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}')
        })
}

/// Device names that Windows does not allow, with or without an extension.
fn reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let stem = stem.to_lowercase();
    matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || ["com", "lpt"].iter().any(|p| {
            stem.strip_prefix(p)
                .is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9']))
        })
}

/// Files that commonly hold credentials. Matching ignores case.
pub fn is_secret_path(path: &str) -> bool {
    path.to_lowercase().split('/').any(|name| {
        matches!(
            name,
            ".npmrc"
                | ".netrc"
                | "_netrc"
                | ".pypirc"
                | ".htpasswd"
                | ".git-credentials"
                | ".envrc"
                | ".aws"
                | ".ssh"
                | ".gnupg"
                | ".kube"
                | ".docker"
                | "auth.json"
                | "token.txt"
                | "tokens.txt"
                | "token.json"
                | ".secrets"
                | "export_credentials.cfg"
        ) || name == ".env"
            || name.starts_with(".env.")
            || name.ends_with(".env")
            // Games have secret rooms and gold tokens. Only configuration formats count.
            || matches!(
                name.split_once('.'),
                Some((
                    "secret" | "secrets",
                    "json" | "yaml" | "yml" | "toml" | "env" | "ini" | "cfg" | "txt"
                ))
            )
            || ["credentials", ".credentials"].iter().any(|s| {
                name.strip_prefix(s)
                    .is_some_and(|r| r.is_empty() || r.starts_with('.'))
            })
            || ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"]
                .iter()
                .any(|s| name.starts_with(s))
            || [
                ".pem",
                ".key",
                ".p12",
                ".pfx",
                ".jks",
                ".keystore",
                ".kdbx",
                ".ppk",
                ".token",
            ]
            .iter()
            .any(|s| name.ends_with(s))
    })
}

fn is_protected_path(path: &str) -> bool {
    path.to_lowercase().split('/').any(|name| {
        (name.starts_with(".git") && name != ".gitkeep")
            || name.starts_with("git~")
            || name.starts_with(".pre-commit")
            || name.starts_with(".woodpecker")
            || matches!(
                name,
                ".circleci"
                    | ".husky"
                    | ".buildkite"
                    | ".travis.yml"
                    | ".drone.yml"
                    | ".appveyor.yml"
                    | "appveyor.yml"
                    | "azure-pipelines.yml"
                    | "bitbucket-pipelines.yml"
                    | "jenkinsfile"
                    | "lefthook.yml"
                    | ".lefthook.yml"
                    | ".lfsconfig"
                    | ".claude"
                    | ".codex"
                    | ".mcp.json"
                    | ".vscode"
                    | ".idea"
            )
    })
}

/// `*` and `?` stay inside one path segment. A whole `**` segment spans any number.
/// Everything else is literal and case-sensitive, so `dir` does not include `dir/file`.
pub fn glob(pattern: &str, path: &str) -> bool {
    /// Match with one kind of item that stands for any number of others. Returning only to
    /// the last one is enough and keeps the time quadratic.
    fn matches<P, S>(
        p: &[P],
        s: &[S],
        any: impl Fn(&P) -> bool,
        one: impl Fn(&P, &S) -> bool,
    ) -> bool {
        let (mut i, mut j, mut star) = (0, 0, None);
        while j < s.len() {
            if i < p.len() && any(&p[i]) {
                star = Some((i, j));
                i += 1;
            } else if i < p.len() && one(&p[i], &s[j]) {
                i += 1;
                j += 1;
            } else if let Some((at, from)) = star {
                star = Some((at, from + 1));
                i = at + 1;
                j = from + 1;
            } else {
                return false;
            }
        }
        p[i..].iter().all(any)
    }
    let segment = |pattern: &&str, name: &&str| {
        let (p, s): (Vec<_>, Vec<_>) = (pattern.chars().collect(), name.chars().collect());
        matches(&p, &s, |p| *p == '*', |p, s| *p == '?' || p == s)
    };
    let mut parts: Vec<_> = pattern.split('/').collect();
    // A trailing `**` needs at least one file below the directory.
    if parts.last() == Some(&"**") {
        parts.push("*");
    }
    let path: Vec<_> = path.split('/').collect();
    matches(&parts, &path, |p| *p == "**", segment)
}

/// Recognize common credential formats. This is a safety net, not a complete scanner.
pub fn looks_secret(text: &str) -> bool {
    if text.contains("-----BEGIN") && text.contains("PRIVATE KEY") {
        return true;
    }
    [
        ("ghp_", 30),
        ("gho_", 30),
        ("ghs_", 30),
        ("ghu_", 30),
        ("github_pat_", 30),
        ("glpat-", 20),
        ("sk-", 32),
        ("xoxb-", 20),
        ("xoxp-", 20),
        ("AKIA", 16),
        ("AIza", 35),
        ("eyJ", 60),
    ]
    .iter()
    .any(|(prefix, length)| {
        text.match_indices(prefix).any(|(at, _)| {
            let word = |c: &char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
            !text[..at].chars().next_back().is_some_and(|c| word(&c))
                && text[at + prefix.len()..].chars().take_while(word).count() >= *length
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(paths: &[&str]) -> ChangeSubmission {
        ChangeSubmission {
            repo: "studio/harbor".into(),
            branch: "age/run-1".into(),
            base_commit: "a".repeat(40),
            head_commit: "b".repeat(40),
            files: paths
                .iter()
                .map(|p| ChangedFile {
                    path: p.to_string(),
                    change: ChangeKind::Modified,
                    binary: false,
                    additions: 1,
                    deletions: 0,
                })
                .collect(),
            diff: paths
                .iter()
                .map(|p| format!("diff --git a/{p} b/{p}\n@@ -0,0 +1 @@\n+x\n"))
                .collect(),
            checks: vec![],
        }
    }

    #[test]
    fn globs_are_anchored_and_case_sensitive() {
        for (pattern, path, expected) in [
            ("scenes/world/**", "scenes/world/a.tscn", true),
            ("scenes/world/**", "scenes/world/deep/a.tscn", true),
            ("scenes/world/**", "scenes/world", false),
            ("scenes/world/**", "scenes/worlds/a", false),
            ("scenes/world/**", "x/scenes/world/a", false),
            ("scenes/world/**", "Scenes/world/a", false),
            ("scenes/world", "scenes/world/a", false),
            ("src/*.gd", "src/a.gd", true),
            ("src/*.gd", "src/sub/a.gd", false),
            ("src/?.gd", "src/ab.gd", false),
            ("**/*.gd", "a.gd", true),
            ("**/*.gd", "x/y/a.gd", true),
            ("a/**/b", "a/b", true),
            ("a/**/b", "a/x/y/b", true),
            ("a*b*c", "aXbXbc", true),
            ("**", "a", true),
            ("**/x/**/y", "a/x/b/x/c/y", true),
            ("**/x/**/y", "a/x/b/x/c", false),
            ("{a,b}/**", "a/x", false),
            ("", "a", false),
        ] {
            assert_eq!(glob(pattern, path), expected, "{pattern} {path}");
        }
    }

    #[test]
    fn hostile_patterns_finish_quickly() {
        let start = std::time::Instant::now();
        let path = vec!["x"; 512].join("/");
        assert!(!glob("**/x/**/x/**/x/**/x/**/y", &path));
        assert!(start.elapsed().as_secs() < 2);
    }

    #[test]
    fn protected_and_malformed_paths_are_denied_even_in_scope() {
        let all = ["**".to_string()];
        for path in [
            "../x",
            "a/../b",
            "/etc/passwd",
            "a//b",
            "./a",
            "a\\b",
            "C:x",
            "a\nb",
            "a\"b",
            "a/b.",
            "a/b ",
            "a/\u{202e}b",
            ".git/config",
            "a/.GIT/hooks/x",
            "GIT~1/config",
            ".gitattributes",
            ".gitmodules",
            ".github/workflows/ci.yml",
            ".Husky/pre-commit",
            ".gitlab-ci.yml",
            ".env",
            "a/.ENV.local",
            "prod.env",
            "certs/server.PEM",
            "x.key",
            "id_rsa",
            "a/.ssh/config",
            "credentials.json",
            "secrets.yaml",
            "config/secret.json",
            "aux.gd",
            "a/COM1",
            "a*b",
            "a?b",
            "a\u{3164}",
            ".claude/settings.json",
        ] {
            assert!(check_path(path, &all).is_err(), "{path:?}");
        }
        for path in [
            "a.gd",
            "a/environment.tscn",
            "a/keys.gd",
            "a/.gitkeep",
            "assets/tokens/gold.png",
            "design/tokens.json",
            "levels/secret/room.tscn",
            "ui/secret.gd",
            "console.gd",
            "ü/λ.md",
        ] {
            assert_eq!(check_path(path, &all), Ok(()), "{path:?}");
        }
        assert!(check_path("a.gd", &[]).is_err());
    }

    #[test]
    fn submission_must_describe_its_own_diff() {
        let scope = ["src/**".to_string()];
        assert_eq!(change(&["src/a", "src/b"]).validate(&scope), Ok(()));
        let mut hidden = change(&["src/a", "src/b"]);
        hidden.files.pop();
        assert!(hidden.validate(&scope).is_err());
        let mut missing = change(&["src/a"]);
        missing.diff.clear();
        assert!(missing.validate(&scope).is_err());
        assert!(change(&["src/a", "src/A"]).validate(&scope).is_err());
        assert!(change(&["src/a", "other"]).validate(&scope).is_err());
        assert!(change(&[]).validate(&scope).is_err());
        for (from, to) in [
            ("@@ -0,0 +1 @@", "new file mode 120000"),
            ("@@ -0,0 +1 @@", "index 1..2 160000"),
            ("+x", "+-----BEGIN RSA PRIVATE KEY-----"),
        ] {
            let mut bad = change(&["src/a"]);
            bad.diff = bad.diff.replace(from, to);
            assert!(bad.validate(&scope).is_err(), "{to}");
        }
        let mut large = change(&["src/a"]);
        large.diff.push_str(&" x\n".repeat(MAX_DIFF_BYTES / 3));
        assert!(large.validate(&scope).is_err());
    }

    #[test]
    fn a_failed_check_cannot_claim_to_pass() {
        let scope = ["src/**".to_string()];
        let mut c = change(&["src/a"]);
        assert!(c.checks_passed());
        for (status, exit_code, valid) in [
            (CheckStatus::Passed, Some(0), true),
            (CheckStatus::Passed, Some(1), false),
            (CheckStatus::Passed, None, false),
            (CheckStatus::Failed, Some(0), false),
            (CheckStatus::Failed, Some(1), true),
            (CheckStatus::TimedOut, None, true),
        ] {
            c.checks = vec![CheckResult {
                name: "unit".into(),
                status,
                exit_code,
                duration_ms: 1,
                output: String::new(),
            }];
            assert_eq!(c.validate(&scope).is_ok(), valid);
            assert_eq!(c.checks_passed(), status == CheckStatus::Passed);
        }
    }

    #[test]
    fn credential_formats_are_recognized() {
        assert!(looks_secret(&format!("t = \"ghp_{}\"", "a1".repeat(18))));
        assert!(looks_secret(&format!("eyJ{}", "a".repeat(80))));
        assert!(!looks_secret(&format!("task-{}", "a".repeat(40))));
        assert!(!looks_secret("eyJ is how a JWT starts"));
    }
}
