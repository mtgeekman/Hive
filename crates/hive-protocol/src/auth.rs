//! Whether the CLI is logged in, and how its sessions authenticate, from `claude auth status`.
//! Hive never handles auth itself; its children inherit the CLI's login (spec Defaults, Auth),
//! and the spec's Constraints have Hive check at startup and show a banner when the CLI is not
//! logged in. The check runs with a session child's environment, so a key there shows as what
//! sessions bill.

use std::ffi::{OsStr, OsString};
use std::time::Duration;

use serde_json::Value;

use crate::driver::run_cli;

/// How long `claude auth status` may take before Hive gives up on it.
const STATUS_TIMEOUT: Duration = Duration::from_secs(10);

/// What the login banner shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Login {
    LoggedIn(Account),
    LoggedOut,
    /// `claude auth status` could not be run or printed something Hive cannot read.
    Unavailable(String),
}

/// How the logged-in CLI's sessions authenticate, as `claude auth status` names it: what Hive's
/// header shows, so a key in the environment that sessions bill instead of the claude.ai login
/// is in sight. Each is the CLI's own text, `None` when it does not say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Account {
    /// `authMethod`: `claude.ai` or `api_key` on 2.1.296.
    pub method: Option<String>,
    /// `apiKeySource`, with an API key: where the key comes from (`ANTHROPIC_API_KEY`).
    pub key_source: Option<String>,
    /// `subscriptionType`, with the claude.ai login: the plan (`max`).
    pub plan: Option<String>,
}

/// Reads `claude auth status` output: a JSON object whose `loggedIn` is true or false. The
/// logged-in shape is observed (2.1.296); the logged-out one is not, and is read the same way.
pub fn parse(stdout: &[u8]) -> Result<Login, String> {
    let value: Value =
        serde_json::from_slice(stdout).map_err(|e| format!("did not print JSON ({e})"))?;
    match value.get("loggedIn") {
        Some(Value::Bool(true)) => {
            let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
            Ok(Login::LoggedIn(Account {
                method: text("authMethod"),
                key_source: text("apiKeySource"),
                plan: text("subscriptionType"),
            }))
        }
        Some(Value::Bool(false)) => Ok(Login::LoggedOut),
        Some(other) => Err(format!("printed loggedIn {other}, not true or false")),
        None => Err("printed no loggedIn".to_owned()),
    }
}

/// Runs `program auth status` with a session child's environment (plus `env`, as in
/// [`crate::SpawnOptions::env`]). Output that says logged in or out is believed whatever the
/// exit code, since a logged-out CLI may exit non-zero.
pub async fn status(program: &OsStr, env: &[(OsString, OsString)]) -> Login {
    let shown = program.to_string_lossy();
    let output = match run_cli(program, &["auth", "status"], env, STATUS_TIMEOUT).await {
        Ok(output) => output,
        Err(e) => return Login::Unavailable(format!("cannot run {shown} auth status: {e}")),
    };
    match parse(&output.stdout) {
        Ok(login) => login,
        Err(why) if output.status.success() => {
            Login::Unavailable(format!("{shown} auth status {why}"))
        }
        Err(_) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            Login::Unavailable(format!(
                "{shown} auth status failed ({}): {}",
                output.status,
                stderr.trim()
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(method: Option<&str>, key_source: Option<&str>, plan: Option<&str>) -> Login {
        Login::LoggedIn(Account {
            method: method.map(str::to_owned),
            key_source: key_source.map(str::to_owned),
            plan: plan.map(str::to_owned),
        })
    }

    #[test]
    fn logged_in_and_out_are_read_from_logged_in() {
        let observed =
            br#"{"loggedIn": true, "authMethod": "claude.ai", "apiProvider": "firstParty"}"#;
        assert_eq!(parse(observed), Ok(account(Some("claude.ai"), None, None)));
        assert_eq!(parse(br#"{"loggedIn": false}"#), Ok(Login::LoggedOut));
    }

    /// Both shapes observed on 2.1.296 (2026-10-20, ids left out): the claude.ai login, and the
    /// same CLI with `ANTHROPIC_API_KEY` set, which its sessions then bill instead.
    #[test]
    fn the_account_says_what_sessions_bill() {
        let subscription = br#"{"loggedIn": true, "authMethod": "claude.ai",
            "apiProvider": "firstParty", "email": "someone@example.com",
            "subscriptionType": "max"}"#;
        assert_eq!(
            parse(subscription),
            Ok(account(Some("claude.ai"), None, Some("max")))
        );
        let key = br#"{"loggedIn": true, "authMethod": "api_key", "apiProvider": "firstParty",
            "apiKeySource": "ANTHROPIC_API_KEY"}"#;
        assert_eq!(
            parse(key),
            Ok(account(Some("api_key"), Some("ANTHROPIC_API_KEY"), None))
        );
        // A field missing or not text is not known; the login still is.
        assert_eq!(
            parse(br#"{"loggedIn": true}"#),
            Ok(account(None, None, None))
        );
        let odd = br#"{"loggedIn": true, "authMethod": 3, "apiKeySource": null,
            "subscriptionType": ["max"]}"#;
        assert_eq!(parse(odd), Ok(account(None, None, None)));
    }

    #[test]
    fn other_output_is_an_error_saying_what_was_wrong() {
        let error = |text: &[u8]| parse(text).unwrap_err();
        assert!(error(b"Not logged in").contains("did not print JSON"));
        assert!(error(br#"{"email": "x"}"#).contains("no loggedIn"));
        assert!(error(br#"{"loggedIn": "yes"}"#).contains(r#"loggedIn "yes""#));
        assert!(error(b"[]").contains("no loggedIn"));
    }
}
