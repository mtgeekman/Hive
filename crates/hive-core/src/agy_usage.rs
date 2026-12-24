//! Antigravity's limits on the user's plan (7b.39, decided by the user 2026-12-03, the spec's
//! amendment of that date): read only through `agy usage --json` (agy 1.5.22+, the same JSON as
//! `agy -p "/usage"`), which the shell runs after an Antigravity session's rows settle, at most
//! once every [`EVERY`], and never from a view. It runs as a command, not a model turn (0 tokens).
//! Its groups (Gemini's models, Claude's and GPT's) each have a weekly and a five-hour window;
//! a group whose windows never reset (agy says 1970) has not been used and is left out.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::engine::CodexWindow;

/// The arguments of the usage read, after agy's program.
pub const ARGS: &[&str] = &["usage", "--json"];

/// The least time between two reads.
pub const EVERY: Duration = Duration::from_secs(5 * 60);

/// How long `agy usage --json` may run before it is killed (7b.39 review finding 5): a read that
/// hangs (a sign-in, a stalled network) would otherwise hold a thread, and the next due read
/// would start another.
pub const WITHIN: Duration = Duration::from_secs(20);

/// Runs `agy usage --json` with `program`, `path` its `PATH`: [`run_bounded`] within [`WITHIN`].
pub async fn run(
    program: &std::ffi::OsStr,
    path: Option<std::ffi::OsString>,
) -> std::io::Result<std::process::Output> {
    run_bounded(program, path, ARGS, WITHIN).await
}

/// Runs `program` with `args` to its end through the driver's short-command runner: in a process
/// tree of its own, killed tree and all past `within`, with no window.
async fn run_bounded(
    program: &std::ffi::OsStr,
    path: Option<std::ffi::OsString>,
    args: &[&str],
    within: Duration,
) -> std::io::Result<std::process::Output> {
    let env: Vec<_> = path.map(|p| ("PATH".into(), p)).into_iter().collect();
    hive_protocol::driver::run_cli(program, args, &env, within).await
}

/// Antigravity's limits as one read found them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgyUsage {
    /// The model groups in use, each with its windows.
    pub groups: Vec<AgyUsageGroup>,
    /// When it was read, in milliseconds since the Unix epoch.
    pub seen_ms: u64,
}

/// One group of models sharing their limits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgyUsageGroup {
    /// agy's name for it ("Gemini Models").
    pub name: String,
    /// Its windows, as Codex's are kept (share used, length, reset).
    pub windows: Vec<CodexWindow>,
}

/// Reads `agy usage --json`'s output, at `seen_ms`. Errs when agy says it did not succeed or the
/// output does not read.
pub fn read(output: &str, seen_ms: u64) -> Result<AgyUsage, String> {
    let v: Value = serde_json::from_str(output.trim())
        .map_err(|e| format!("agy's usage did not read: {e}"))?;
    if v["status"].as_str() != Some("SUCCESS") {
        return Err(format!(
            "agy did not give its usage: {}",
            v["status"].as_str().unwrap_or("no status")
        ));
    }
    let groups = v["command"]["data"]["groups"]
        .as_array()
        .ok_or("agy's usage names no groups")?;
    let groups = groups
        .iter()
        .filter_map(|g| {
            let windows: Vec<CodexWindow> = g["buckets"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|b| CodexWindow {
                    used: (1.0 - b["remaining_fraction"].as_f64().unwrap_or(1.0)).clamp(0.0, 1.0),
                    minutes: match b["window"].as_str() {
                        Some("weekly") => Some(7 * 24 * 60),
                        Some("5h") => Some(5 * 60),
                        _ => None,
                    },
                    resets_at: b["reset_time"].as_str().and_then(reset_secs),
                })
                .collect();
            // A group never used resets at the epoch: no window of it has a time.
            let used = windows.iter().any(|w| w.resets_at.is_some());
            used.then(|| AgyUsageGroup {
                name: g["name"].as_str().unwrap_or("Antigravity").to_owned(),
                windows,
            })
        })
        .collect();
    Ok(AgyUsage { groups, seen_ms })
}

/// A UTC time as agy writes it (`2026-12-08T22:21:08Z`, fractional seconds allowed) in seconds
/// since the epoch; none for the epoch itself or before, or for any other form.
pub(crate) fn reset_secs(time: &str) -> Option<u64> {
    let time = time.strip_suffix('Z')?;
    let (date, clock) = time.split_once('T')?;
    let mut date = date.splitn(3, '-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (date.next()??, date.next()??, date.next()??);
    let clock = clock.split('.').next()?;
    let mut clock = clock.splitn(3, ':').map(|p| p.parse::<i64>().ok());
    let (h, min, s) = (clock.next()??, clock.next()??, clock.next()??);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || h > 23 || min > 59 || s > 60 {
        return None;
    }
    // Days from the civil date (Howard Hinnant's algorithm, proleptic Gregorian).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + h * 3600 + min * 60 + s;
    (secs > 0).then_some(secs as u64)
}

#[cfg(test)]
mod tests {
    /// 7b.39 review finding 5: a usage read that hangs is killed at its deadline, not left to
    /// hold a thread while the next read starts another.
    #[tokio::test]
    async fn a_read_that_hangs_is_killed_at_its_deadline() {
        let (program, args): (&str, &[&str]) = if std::env::consts::FAMILY == "windows" {
            (
                "powershell.exe",
                &["-NoProfile", "-Command", "Start-Sleep -Seconds 30"],
            )
        } else {
            ("sh", &["-c", "sleep 30"])
        };
        let began = std::time::Instant::now();
        let ran = super::run_bounded(
            std::ffi::OsStr::new(program),
            None,
            args,
            std::time::Duration::from_secs(1),
        )
        .await;
        let err = ran.expect_err("it timed out");
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut, "{err}");
        assert!(began.elapsed() < std::time::Duration::from_secs(10));
    }

    use super::*;

    fn fixture(version: &str) -> String {
        std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../fixtures/agy-{version}/usage.json")),
        )
        .unwrap()
    }

    /// 1.5.23's `agy usage --json` and 1.5.21's `agy -p "/usage"`, as recorded 2026-12-03: the
    /// Gemini group in use with its weekly and five-hour windows; the Claude and GPT group, never
    /// used (it resets at 1970), left out.
    #[test]
    fn the_groups_in_use_are_read_with_their_windows() {
        for version in ["1.5.21", "1.5.23"] {
            let usage = read(&fixture(version), 7).unwrap();
            assert_eq!(usage.seen_ms, 7);
            assert_eq!(usage.groups.len(), 1, "{version}: {usage:?}");
            let gemini = &usage.groups[0];
            assert_eq!(gemini.name, "Gemini Models");
            assert_eq!(gemini.windows.len(), 2);
            let weekly = &gemini.windows[0];
            assert_eq!(weekly.minutes, Some(10080));
            assert!(weekly.used > 0.0 && weekly.used < 0.05, "{weekly:?}");
            assert_eq!(weekly.resets_at, Some(1_796_768_468));
            assert_eq!(gemini.windows[1].minutes, Some(300));
        }
    }

    /// 1.5.24's (7b.45, recorded 2026-12-04): the same shape, the Gemini group about 12% into its
    /// week (the text rounds it to 88% remaining).
    #[test]
    fn agy_1_5_24s_usage_reads_the_same() {
        let usage = read(&fixture("1.5.24"), 7).unwrap();
        assert_eq!(usage.groups.len(), 1, "{usage:?}");
        let weekly = &usage.groups[0].windows[0];
        assert_eq!(weekly.minutes, Some(10080));
        assert!((weekly.used - 0.12).abs() < 0.01, "{weekly:?}");
        assert_eq!(weekly.resets_at, Some(1_796_768_468));
        assert_eq!(usage.groups[0].windows[1].minutes, Some(300));
    }

    /// The last read is kept across restarts in Hive's own list of Antigravity sessions.
    #[test]
    fn the_last_read_is_kept_across_restarts() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut store, _) = crate::agy_sessions::AgySessions::load(tmp.path());
        assert_eq!(store.usage(), None);
        let usage = read(&fixture("1.5.23"), 42).unwrap();
        store.set_usage(usage.clone()).unwrap();
        let (store, _) = crate::agy_sessions::AgySessions::load(tmp.path());
        // serde_json reads a float back to within its last digit.
        let kept = store.usage().expect("kept");
        assert_eq!(kept.seen_ms, 42);
        assert_eq!(kept.groups.len(), usage.groups.len());
        for (k, u) in kept.groups[0].windows.iter().zip(&usage.groups[0].windows) {
            assert!((k.used - u.used).abs() < 1e-12, "{k:?} {u:?}");
            assert_eq!((k.minutes, k.resets_at), (u.minutes, u.resets_at));
        }
    }

    #[test]
    fn a_failed_or_unreadable_answer_is_an_error() {
        assert!(read("not json", 0).is_err());
        assert!(read(r#"{"status":"ERROR"}"#, 0).is_err());
        assert!(read(r#"{"status":"SUCCESS","command":{"data":{}}}"#, 0).is_err());
    }
}
