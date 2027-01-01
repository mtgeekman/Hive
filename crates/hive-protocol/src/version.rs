//! Which Claude Code version `claude` is, and whether Hive was tested on it.
//!
//! The spec's policy (D16): a tested set plus a banner. On a version outside [`TESTED`] Hive
//! still runs, behind a banner. This module gives the verdict the banner is drawn from.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::time::Duration;

use crate::driver::run_cli;

/// The versions Hive was tested on. Each has its recorded fixtures in
/// `fixtures/cli-<version>`, and a test keeps the two lists equal.
pub const TESTED: &[Version] = &[
    Version::new(2, 1, 296),
    Version::new(2, 1, 305),
    Version::new(2, 1, 311),
    Version::new(2, 1, 316),
    Version::new(2, 1, 318),
    Version::new(2, 1, 321),
    Version::new(2, 1, 322),
    Version::new(2, 1, 325),
    Version::new(2, 1, 332),
    Version::new(2, 1, 346),
    Version::new(2, 1, 353),
    Version::new(2, 1, 356),
    Version::new(2, 1, 358),
];

/// How long `claude --version` may take before Hive gives up on it.
const DETECT_TIMEOUT: Duration = Duration::from_secs(10);

/// A Claude Code version, `major.minor.patch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Reads `2.1.296`, or `claude --version` output such as `2.1.296 (Claude Code)`. Anything
    /// else, a pre-release suffix included, is `None`.
    pub fn parse(text: &str) -> Option<Self> {
        let word = text.split_whitespace().next()?;
        let mut parts = word.split('.').map(|p| p.parse::<u32>().ok());
        let version = Self::new(parts.next()??, parts.next()??, parts.next()??);
        parts.next().is_none().then_some(version)
    }

    pub fn is_tested(self) -> bool {
        TESTED.contains(&self)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// What the version banner shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Support {
    Tested(Version),
    /// A version outside [`TESTED`]; the spec's policy is to run anyway, behind a banner.
    Untested(Version),
    /// `claude --version` could not be run, failed, or printed something Hive cannot read.
    Unavailable(String),
}

impl Support {
    pub fn of(version: Version) -> Self {
        if version.is_tested() {
            Self::Tested(version)
        } else {
            Self::Untested(version)
        }
    }
}

/// Runs `program --version` with a session child's environment (plus `env`, as in
/// [`crate::SpawnOptions::env`]) and says whether Hive was tested on that version.
pub async fn detect(program: &OsStr, env: &[(OsString, OsString)]) -> Support {
    let shown = program.to_string_lossy();
    let output = match run_cli(program, &["--version"], env, DETECT_TIMEOUT).await {
        Ok(output) => output,
        Err(e) => return Support::Unavailable(format!("cannot run {shown} --version: {e}")),
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Support::Unavailable(format!(
            "{shown} --version failed ({}): {}",
            output.status,
            stderr.trim()
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    match Version::parse(&stdout) {
        Some(version) => Support::of(version),
        None => Support::Unavailable(format!(
            "{shown} --version printed {:?}, not a version",
            stdout.trim()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_parse_from_cli_output() {
        assert_eq!(
            Version::parse("2.1.296 (Claude Code)\n"),
            Some(Version::new(2, 1, 296))
        );
        assert_eq!(Version::parse("2.1.296"), Some(Version::new(2, 1, 296)));
        for bad in ["", "2.1", "2.1.296.1", "v2.1.296", "2.1.x", "2.2.0-beta.1"] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn versions_order_numerically() {
        assert!(Version::new(2, 1, 296) > Version::new(2, 1, 87));
        assert!(Version::new(2, 10, 0) > Version::new(2, 9, 999));
        assert_eq!(Version::new(2, 1, 296).to_string(), "2.1.296");
    }

    #[test]
    fn support_follows_the_tested_set() {
        assert_eq!(
            Support::of(Version::new(2, 1, 296)),
            Support::Tested(Version::new(2, 1, 296))
        );
        assert_eq!(
            Support::of(Version::new(2, 1, 297)),
            Support::Untested(Version::new(2, 1, 297))
        );
    }
}
