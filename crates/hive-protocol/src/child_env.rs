//! The environment a `claude` child gets: Hive's own, minus the variables a Claude Code host
//! sets for its children.
//!
//! A Hive launched from inside a Claude Code session (a terminal in Desktop, during
//! development) inherits about 30 such variables (`CLAUDECODE=1`, `CLAUDE_CODE_*`, the
//! messaging socket, ...), and a `claude` started with them acts as that session's child. Phase
//! 0 found the set; the spec's Defaults (child environment) list it.

use std::ffi::OsString;

const PREFIXES: &[&str] = &["CLAUDE", "MCP_SERVER_CONNECTION", "MCP_CONNECTION"];
const EXACT: &[&str] = &["ANTHROPIC_BASE_URL", "DISABLE_MICROCOMPACT"];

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
