//! The environment a `claude` child gets: Hive's own, minus the variables a Claude Code host
//! sets for its children.
//!
//! A Hive launched from inside a Claude Code session (a terminal in Desktop, during
//! development) inherits about 30 such variables (`CLAUDECODE=1`, `CLAUDE_CODE_*`, the
//! messaging socket, ...), and a `claude` started with them acts as that session's child. Phase
//! 0 found the set; the spec's Defaults (child environment) list it. A session's child gets
//! [`session_vars`] as well: the engine adds them to the child's own variables, which the driver
//! sets after taking the host's out.

use std::ffi::OsString;

const PREFIXES: &[&str] = &["CLAUDE", "MCP_SERVER_CONNECTION", "MCP_CONNECTION"];
const EXACT: &[&str] = &["ANTHROPIC_BASE_URL", "DISABLE_MICROCOMPACT"];

/// What turns on the CLI's `Artifact` tools, `/slides` and the real `/design` in a session, which
/// one started as Hive starts it otherwise goes without (`sdk_default_off`; tested on 2.1.311,
/// 2026-10-30). Hive sets it only while the settings page's switch is on (decided 2026-10-30). The
/// CLI's docs do not name it, so the smoke script checks that it still does this.
pub const ARTIFACTS: &str = "CLAUDE_CODE_ARTIFACT";

/// What a session calls the program that started it. The CLI defaults to `sdk-cli`.
pub const ENTRYPOINT: &str = "CLAUDE_CODE_ENTRYPOINT";

/// Hive's own name for [`ENTRYPOINT`]. It never says `cli`, which is the terminal app's.
pub const HIVE_ENTRYPOINT: &str = "hive";

/// The variables a session's child gets, by how the CLI is logged in and the artifacts switch.
///
/// With the claude.ai login a session says it is Hive's: `sdk-cli` was measured using about 1.5x as
/// much of the 5-hour limit per token (2.1.316, 2026-11-02, deliberately on the user's account;
/// Phase 7b.17, item 164). That rests on no promise of the CLI's, so it may stop helping. Any other
/// login keeps the CLI's default, since a subscriber's API credits refuse an unknown name (t3code
/// #29393). Under any name but the default the Artifact tools are on unless told otherwise, so the
/// switch is then always said, 1 or 0, or it would stop meaning off.
pub fn session_vars(subscription: bool, artifacts: bool) -> Vec<(OsString, OsString)> {
    let mut vars = Vec::new();
    if subscription {
        vars.push((ENTRYPOINT.into(), HIVE_ENTRYPOINT.into()));
        vars.push((ARTIFACTS.into(), if artifacts { "1" } else { "0" }.into()));
    } else if artifacts {
        vars.push((ARTIFACTS.into(), "1".into()));
    }
    vars
}

/// Whether a child must not inherit variable `name`. Case-insensitive, as Windows names are.
pub fn is_host_var(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    PREFIXES.iter().any(|p| upper.starts_with(p)) || EXACT.contains(&upper.as_str())
}

/// The names in Hive's own environment that a child must not inherit.
pub fn host_vars() -> Vec<OsString> {
    std::env::vars_os()
        .map(|(name, _)| name)
        .filter(|name| name.to_str().is_some_and(is_host_var))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(subscription: bool, artifacts: bool) -> Vec<(String, String)> {
        session_vars(subscription, artifacts)
            .into_iter()
            .map(|(name, value)| {
                (
                    name.to_string_lossy().into_owned(),
                    value.to_string_lossy().into_owned(),
                )
            })
            .collect()
    }

    fn pair(name: &str, value: &str) -> (String, String) {
        (name.to_owned(), value.to_owned())
    }

    #[test]
    fn the_claude_ai_login_names_hive_and_always_says_the_switch() {
        assert_eq!(
            vars(true, false),
            [pair(ENTRYPOINT, "hive"), pair(ARTIFACTS, "0")]
        );
        assert_eq!(
            vars(true, true),
            [pair(ENTRYPOINT, "hive"), pair(ARTIFACTS, "1")]
        );
    }

    #[test]
    fn any_other_login_keeps_the_clis_default_name() {
        assert_eq!(vars(false, false), []);
        assert_eq!(vars(false, true), [pair(ARTIFACTS, "1")]);
    }

    #[test]
    fn host_variables_are_recognized() {
        for name in [
            "CLAUDECODE",
            "CLAUDE_CODE_ENTRYPOINT",
            "claude_code_messaging_socket",
            "MCP_CONNECTION_NONBLOCKING",
            "MCP_SERVER_CONNECTION_TIMEOUT",
            "ANTHROPIC_BASE_URL",
            "DISABLE_MICROCOMPACT",
        ] {
            assert!(is_host_var(name), "{name}");
        }
        for name in [
            "PATH",
            "USERPROFILE",
            "ANTHROPIC_API_KEY",
            "MCP_TIMEOUT",
            "DISABLE_AUTOUPDATER",
            "MY_CLAUDE",
        ] {
            assert!(!is_host_var(name), "{name}");
        }
    }
}
