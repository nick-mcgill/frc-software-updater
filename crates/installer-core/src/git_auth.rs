use crate::redaction;
use serde::{Deserialize, Serialize};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GitIdentitySource {
    GitConfig,
    GitEnv,
    GitHubEnv,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitIdentity {
    pub name: String,
    pub email: String,
    pub source: GitIdentitySource,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubAuthStatus {
    pub cli_available: bool,
    pub authenticated: bool,
    pub summary: String,
}

fn non_empty_trimmed(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|trimmed| !trimmed.is_empty())
        .map(str::to_string)
}

/// Resolves the effective Git identity for a shared-laptop session without
/// mutating global Git configuration or inventing placeholder identities.
///
/// Precedence:
/// 1. Existing configured `git` identity (`user.name` + `user.email`)
/// 2. `GIT_USER_NAME` + `GIT_USER_EMAIL`
/// 3. `GITHUB_USER_NAME` + `GITHUB_USER_EMAIL`
pub fn resolve_session_identity<F>(
    configured: Option<(&str, &str)>,
    env_lookup: F,
) -> Option<GitIdentity>
where
    F: Fn(&str) -> Option<String>,
{
    if let Some((name, email)) = configured {
        if let (Some(name), Some(email)) = (
            non_empty_trimmed(Some(name)),
            non_empty_trimmed(Some(email)),
        ) {
            return Some(GitIdentity {
                name,
                email,
                source: GitIdentitySource::GitConfig,
            });
        }
    }

    let git_name = non_empty_trimmed(env_lookup("GIT_USER_NAME").as_deref());
    let git_email = non_empty_trimmed(env_lookup("GIT_USER_EMAIL").as_deref());
    if let (Some(name), Some(email)) = (git_name, git_email) {
        return Some(GitIdentity {
            name,
            email,
            source: GitIdentitySource::GitEnv,
        });
    }

    let gh_name = non_empty_trimmed(env_lookup("GITHUB_USER_NAME").as_deref());
    let gh_email = non_empty_trimmed(env_lookup("GITHUB_USER_EMAIL").as_deref());
    if let (Some(name), Some(email)) = (gh_name, gh_email) {
        return Some(GitIdentity {
            name,
            email,
            source: GitIdentitySource::GitHubEnv,
        });
    }

    None
}

/// Resolves session Git identity using the current Git config (if available)
/// and process environment variables.
pub fn resolve_current_session_identity() -> Option<GitIdentity> {
    let configured_name = query_git_config("user.name");
    let configured_email = query_git_config("user.email");
    let configured = match (configured_name.as_deref(), configured_email.as_deref()) {
        (Some(name), Some(email)) => Some((name, email)),
        _ => None,
    };
    resolve_session_identity(configured, |key| std::env::var(key).ok())
}

fn query_git_config(key: &str) -> Option<String> {
    let output = Command::new("git")
        .args(["config", "--get", key])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    non_empty_trimmed(Some(&String::from_utf8_lossy(&output.stdout)))
}

/// Parses `gh auth status` output into a sanitized summary with secrets redacted.
pub fn parse_gh_auth_status(exit_success: bool, stdout: &str, stderr: &str) -> GitHubAuthStatus {
    let combined = if stderr.trim().is_empty() {
        stdout.trim()
    } else if stdout.trim().is_empty() {
        stderr.trim()
    } else {
        stderr.trim()
    };
    let summary = if combined.is_empty() {
        if exit_success {
            "GitHub CLI is authenticated".to_string()
        } else {
            "GitHub CLI is not authenticated".to_string()
        }
    } else {
        redaction::redact_secrets(combined)
    };

    GitHubAuthStatus {
        cli_available: true,
        authenticated: exit_success,
        summary,
    }
}

/// Checks whether GitHub CLI (`gh`) is available and authenticated without
/// modifying session credentials or exposing tokens in logs.
pub fn check_gh_auth_status() -> GitHubAuthStatus {
    match Command::new("gh").args(["auth", "status"]).output() {
        Ok(output) => parse_gh_auth_status(
            output.status.success(),
            &String::from_utf8_lossy(&output.stdout),
            &String::from_utf8_lossy(&output.stderr),
        ),
        Err(_) => GitHubAuthStatus {
            cli_available: false,
            authenticated: false,
            summary: "GitHub CLI (gh) is not available".to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env_from<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        let map: HashMap<&'a str, &'a str> = pairs.iter().copied().collect();
        move |key| map.get(key).map(|value| (*value).to_string())
    }

    #[test]
    fn prefers_existing_git_config_over_env_fallbacks() {
        let identity = resolve_session_identity(
            Some(("Alice Driver", "alice@example.org")),
            env_from(&[
                ("GIT_USER_NAME", "Env Git"),
                ("GIT_USER_EMAIL", "env-git@example.org"),
                ("GITHUB_USER_NAME", "Env GH"),
                ("GITHUB_USER_EMAIL", "env-gh@example.org"),
            ]),
        )
        .unwrap();

        assert_eq!(identity.source, GitIdentitySource::GitConfig);
        assert_eq!(identity.name, "Alice Driver");
        assert_eq!(identity.email, "alice@example.org");
    }

    #[test]
    fn falls_back_to_git_env_then_github_env() {
        let from_git = resolve_session_identity(
            None,
            env_from(&[
                ("GIT_USER_NAME", "  Bob Builder  "),
                ("GIT_USER_EMAIL", "bob@example.org"),
                ("GITHUB_USER_NAME", "GH User"),
                ("GITHUB_USER_EMAIL", "gh@example.org"),
            ]),
        )
        .unwrap();
        assert_eq!(from_git.source, GitIdentitySource::GitEnv);
        assert_eq!(from_git.name, "Bob Builder");

        let from_gh = resolve_session_identity(
            None,
            env_from(&[
                ("GIT_USER_NAME", "Only Name"),
                ("GITHUB_USER_NAME", "GH User"),
                ("GITHUB_USER_EMAIL", "gh@example.org"),
            ]),
        )
        .unwrap();
        assert_eq!(from_gh.source, GitIdentitySource::GitHubEnv);
        assert_eq!(from_gh.email, "gh@example.org");
    }

    #[test]
    fn returns_none_when_identity_pairs_are_incomplete_or_blank() {
        let result = resolve_session_identity(
            Some(("   ", "alice@example.org")),
            env_from(&[("GIT_USER_NAME", ""), ("GITHUB_USER_EMAIL", "   ")]),
        );
        assert_eq!(result, None);
    }

    #[test]
    fn parses_and_redacts_gh_auth_status() {
        let ok = parse_gh_auth_status(true, "Logged in to github.com as teamuser", "");
        assert!(ok.cli_available);
        assert!(ok.authenticated);
        assert_eq!(ok.summary, "Logged in to github.com as teamuser");

        let leaked = parse_gh_auth_status(
            false,
            "",
            "You are not logged in; token=ghp_1234567890abcdef failed",
        );
        assert!(leaked.cli_available);
        assert!(!leaked.authenticated);
        assert_eq!(
            leaked.summary,
            "You are not logged in; token=[REDACTED] failed"
        );
    }
}
