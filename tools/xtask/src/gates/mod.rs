//! The pillar gates: checks over Hive's shipped code (`crates/`, `src-tauri/`, `ui/`) that
//! fail when a pillar or the headless-core default is broken. Dev tools under `tools/` are
//! out of scope; they never ship.
//!
//! | Gate | Guards |
//! |---|---|
//! | `pillar-1-claude-paths` | Only a `claude_paths.rs` file names the Claude data directory |
//! | `pillar-1-codex-paths` | Only a `codex_paths.rs` file names Codex's data directory |
//! | `pillar-1-antigravity-paths` | Only an `antigravity_paths.rs` file names Antigravity's data directory |
//! | `pillar-3-csp` | The Tauri CSP, window URLs and dev URL allow no remote origin |
//! | `pillar-3-http-deps` | No HTTP client crate in a product crate's resolved dependencies |
//! | `pillar-3-frontend-network` | No remote URL in the frontend's source or assets, the shell's Rust sources or its capability files |
//! | `headless-core` | Windows code only in `hive-platform`; no Tauri in `crates/` |
//! | `licence-notices` | `THIRD-PARTY-NOTICES.md` lists what ships, under licences someone has read |

mod antigravity_paths;
mod claude_paths;
mod codex_paths;
mod csp;
mod deps;
mod frontend;
mod headless;
pub mod notices;

use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub gate: &'static str,
    /// Relative to the scanned root, with forward slashes.
    pub path: String,
    pub line: Option<usize>,
    pub message: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(n) => write!(f, "[{}] {}:{}: {}", self.gate, self.path, n, self.message),
            None => write!(f, "[{}] {}: {}", self.gate, self.path, self.message),
        }
    }
}

type Gate = fn(&Path) -> Result<Vec<Violation>, String>;

const GATES: &[(&str, Gate)] = &[
    (claude_paths::GATE, claude_paths::check),
    (codex_paths::GATE, codex_paths::check),
    (antigravity_paths::GATE, antigravity_paths::check),
    (csp::GATE, csp::check),
    (deps::GATE, deps::check),
    (frontend::GATE, frontend::check),
    (headless::GATE, headless::check),
    (notices::GATE, notices::check),
];

pub const GATE_COUNT: usize = GATES.len();

pub struct Report {
    pub violations: Vec<Violation>,
    /// Gates that could not run (a missing folder, an unreadable file, cargo failing), as
    /// "gate: reason". Never to be read as a pass.
    pub errors: Vec<String>,
}

/// Runs every gate over `root`; one gate failing to run does not stop the others.
pub fn run_all(root: &Path) -> Report {
    let mut report = Report {
        violations: Vec::new(),
        errors: Vec::new(),
    };
    for (name, gate) in GATES {
        match gate(root) {
            Ok(found) => report.violations.extend(found),
            Err(e) => report.errors.push(format!("{name}: {e}")),
        }
    }
    report
}

fn rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

fn list(dir: &Path, exts: &[&str]) -> Result<Vec<PathBuf>, String> {
    crate::walk::files(dir, exts).map_err(|e| format!("cannot scan {}: {e}", dir.display()))
}

/// Whether a host names this machine.
fn host_is_local(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    host == "localhost" || host.ends_with(".localhost") || host == "127.0.0.1" || host == "[::1]"
}

/// The host of `scheme://host[:port][/path]`, or `None` when `url` has no `://`.
fn url_host(url: &str) -> Option<&str> {
    let (_, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    if host_port.starts_with('[') {
        return Some(
            host_port
                .find(']')
                .map_or(host_port, |end| &host_port[..=end]),
        );
    }
    Some(host_port.split(':').next().unwrap_or(host_port))
}

/// Builds a temporary tree from `(relative path, contents)` pairs, for gate tests.
#[cfg(test)]
pub(crate) fn tree(files: &[(&str, &str)]) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    for (rel, text) in files {
        let path = tmp.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    tmp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_hosts() {
        for h in [
            "localhost",
            "LOCALHOST",
            "ipc.localhost",
            "127.0.0.1",
            "[::1]",
        ] {
            assert!(host_is_local(h), "{h}");
        }
        for h in [
            "localhost.evil.com",
            "example.com",
            "127.0.0.2",
            "fonts.googleapis.com",
        ] {
            assert!(!host_is_local(h), "{h}");
        }
    }

    #[test]
    fn hosts_from_urls() {
        assert_eq!(url_host("http://ipc.localhost"), Some("ipc.localhost"));
        assert_eq!(url_host("https://a.b:8443/x?y"), Some("a.b"));
        assert_eq!(url_host("http://[::1]:1420/"), Some("[::1]"));
        assert_eq!(url_host("http://user@evil.com/"), Some("evil.com"));
        assert_eq!(url_host("http://localhost/a@evil.com"), Some("localhost"));
        assert_eq!(url_host("ipc:"), None);
    }
}
