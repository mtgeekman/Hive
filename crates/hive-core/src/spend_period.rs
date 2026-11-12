//! Spend over time, for the spend limits of a login with no plan bars (item 211, decided
//! 2026-11-05): each session's `cost-state` lines, with when each was written, read from the
//! transcripts changed since a time the UI names. The CLI writes one as a process ends, holding the
//! session's running total, which a resumed process carries on (a fork starts from its parent's), so
//! what one adds is its total less the line before it in the file; it counts on the day its process
//! ended. A line names no time of its own: it was written as its process ended, its `startTime`
//! plus its `totalDuration`, and the file's own time stands in for an older line without them.
//! The UI adds the points up by its own day, week and month, which are local time; core has no time
//! zone. Each file is read once, then only what it grew by.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde::Serialize;
use ts_rs::TS;

use crate::index::Session;
use crate::transcript::line;

/// What a `cost-state` line holds, found by its bytes before it is read.
const COST_STATE: &[u8] = b"\"cost-state\"";

/// One process's spend, when it ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SpendPoint {
    #[ts(type = "number")]
    pub at_ms: u64,
    #[ts(type = "number")]
    pub micros: u64,
}

/// The spend points since a time, and each session's last total, which the UI takes from a live
/// session's running total to count what it has spent since.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PeriodSpend {
    pub points: Vec<SpendPoint>,
    /// By session id.
    #[ts(type = "Record<string, number>")]
    pub last_totals: HashMap<String, u64>,
}

/// What a file's `cost-state` lines were, read up to where.
#[derive(Debug, Default)]
struct FileScan {
    read_to: u64,
    /// When each line was written, and its total, in file order.
    points: Vec<(u64, u64)>,
}

/// The files read so far, kept for the run.
#[derive(Debug, Default)]
pub struct Scans {
    files: HashMap<PathBuf, FileScan>,
}

impl Scans {
    /// `file`'s cost points, reading only what it grew by since the last read; a file found shorter
    /// than read (written again) is read afresh. A last line still being written waits.
    fn points_of(&mut self, file: &Path, modified_ms: u64) -> io::Result<&[(u64, u64)]> {
        let len = std::fs::metadata(file)?.len();
        let scan = self.files.entry(file.to_path_buf()).or_default();
        if len < scan.read_to {
            *scan = FileScan::default();
        }
        if len > scan.read_to {
            let mut f = File::open(file)?;
            f.seek(SeekFrom::Start(scan.read_to))?;
            let mut bytes = Vec::with_capacity((len - scan.read_to) as usize);
            f.take(len - scan.read_to).read_to_end(&mut bytes)?;
            let whole = bytes
                .iter()
                .rposition(|&b| b == b'\n')
                .map_or(0, |at| at + 1);
            for raw in bytes[..whole].split(|&b| b == b'\n') {
                if !contains(raw, COST_STATE) {
                    continue;
                }
                if let Some(cost) = line::cost_state(raw) {
                    let at = line::cost_state_ended(raw).unwrap_or(modified_ms);
                    scan.points.push((at, cost.micros));
                }
            }
            scan.read_to += whole as u64;
        }
        Ok(&scan.points)
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// The spend of `sessions` (all of them; only those changed since `since_ms` count) at or after
/// `since_ms`. A fork's first line holds its parent's total, so it counts from its family's
/// smallest last total, the estimate the project's spend makes ([`crate::spend::read`]): a family
/// is the sessions that copied the same first prompt, those not changed in the period included, so
/// a fork of an older session counts only what it added (review finding 6). A session in a family
/// with no cost line yet names that base as its last total, which the UI takes from its live
/// figure (review finding 7). A file that cannot be read is left out, as the project's spend
/// leaves it.
pub fn spend_since(sessions: &[Session], since_ms: u64, scans: &mut Scans) -> PeriodSpend {
    let mut out = PeriodSpend::default();
    let changed = |s: &Session| s.modified_ms >= since_ms;
    let prompts: std::collections::HashSet<&str> = sessions
        .iter()
        .filter(|s| changed(s))
        .filter_map(|s| s.first_user.as_deref())
        .collect();
    // The changed sessions, and the unchanged ones in a changed one's family.
    let relevant: Vec<&Session> = sessions
        .iter()
        .filter(|s| changed(s) || s.first_user.as_deref().is_some_and(|f| prompts.contains(f)))
        .collect();
    let lasts: Vec<Option<u64>> = relevant
        .iter()
        .map(|s| {
            scans
                .points_of(&s.file, s.modified_ms)
                .ok()
                .and_then(|p| p.last().map(|&(_, total)| total))
        })
        .collect();
    let mut members: HashMap<&str, u32> = HashMap::new();
    let mut least: HashMap<&str, (usize, u64)> = HashMap::new();
    for (i, (session, last)) in relevant.iter().zip(&lasts).enumerate() {
        let Some(first) = session.first_user.as_deref() else {
            continue;
        };
        *members.entry(first).or_default() += 1;
        if let Some(last) = last {
            let held = least.entry(first).or_insert((i, *last));
            if *last < held.1 {
                *held = (i, *last);
            }
        }
    }
    for (i, session) in relevant.iter().enumerate() {
        if !changed(session) {
            continue;
        }
        let base = session
            .first_user
            .as_deref()
            .filter(|f| members.get(f).copied().unwrap_or(0) > 1)
            .and_then(|f| least.get(f))
            .filter(|(at, _)| *at != i)
            .map_or(0, |(_, total)| *total);
        let Ok(points) = scans.points_of(&session.file, session.modified_ms) else {
            continue;
        };
        let mut before = base;
        for &(at, total) in points {
            let added = total.saturating_sub(before);
            before = before.max(total);
            if at >= since_ms && added > 0 {
                out.points.push(SpendPoint {
                    at_ms: at,
                    micros: added,
                });
            }
        }
        match points.last() {
            Some(&(_, total)) => {
                out.last_totals.insert(session.id.clone(), total);
            }
            None if base > 0 => {
                out.last_totals.insert(session.id.clone(), base);
            }
            None => {}
        }
    }
    out.points.sort_by_key(|p| p.at_ms);
    out
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn cost(total: f64, start: u64, duration: u64) -> String {
        serde_json::json!({"type": "cost-state", "sessionId": "s", "totalCostUSD": total,
            "startTime": start, "totalDuration": duration, "modelUsage": {}})
        .to_string()
    }

    fn session(
        dir: &Path,
        id: &str,
        first: Option<&str>,
        lines: &[String],
        modified_ms: u64,
    ) -> Session {
        let file = dir.join(format!("{id}.jsonl"));
        fs::write(
            &file,
            lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
        )
        .unwrap();
        Session {
            id: id.into(),
            file,
            size: 0,
            modified_ms,
            cwd: None,
            started: None,
            title: None,
            title_from: crate::index::TitleFrom::None,
            last_prompt: None,
            first_user: first.map(str::to_owned),
            engine: crate::index::Engine::Claude,
        }
    }

    #[test]
    fn each_process_counts_what_it_added_when_it_ended() {
        let tmp = tempfile::tempdir().unwrap();
        let s = session(
            tmp.path(),
            "a",
            None,
            &[cost(1.0, 1_000, 500), "{}".into(), cost(3.5, 5_000, 1_000)],
            9_000,
        );
        let got = spend_since(&[s], 0, &mut Scans::default());
        assert_eq!(
            got.points,
            [
                SpendPoint {
                    at_ms: 1_500,
                    micros: 1_000_000
                },
                SpendPoint {
                    at_ms: 6_000,
                    micros: 2_500_000
                }
            ]
        );
        assert_eq!(got.last_totals["a"], 3_500_000);
    }

    #[test]
    fn only_points_since_the_time_count_and_files_older_are_not_read() {
        let tmp = tempfile::tempdir().unwrap();
        let s = session(
            tmp.path(),
            "a",
            None,
            &[cost(1.0, 1_000, 500), cost(3.0, 5_000, 1_000)],
            9_000,
        );
        let old = session(tmp.path(), "old", None, &[cost(9.0, 10, 10)], 100);
        let got = spend_since(&[s, old], 2_000, &mut Scans::default());
        assert_eq!(
            got.points,
            [SpendPoint {
                at_ms: 6_000,
                micros: 2_000_000
            }]
        );
        assert!(!got.last_totals.contains_key("old"));
    }

    #[test]
    fn a_fork_counts_from_its_familys_smallest_total() {
        let tmp = tempfile::tempdir().unwrap();
        let parent = session(tmp.path(), "p", Some("u1"), &[cost(4.0, 1_000, 10)], 9_000);
        let fork = session(tmp.path(), "f", Some("u1"), &[cost(5.0, 2_000, 10)], 9_000);
        let got = spend_since(&[parent, fork], 0, &mut Scans::default());
        let total: u64 = got.points.iter().map(|p| p.micros).sum();
        assert_eq!(total, 5_000_000, "4 from the parent, 1 added by the fork");
    }

    #[test]
    fn a_file_is_read_again_only_for_what_it_grew_by() {
        let tmp = tempfile::tempdir().unwrap();
        let s = session(tmp.path(), "a", None, &[cost(1.0, 1_000, 500)], 9_000);
        let mut scans = Scans::default();
        assert_eq!(
            spend_since(std::slice::from_ref(&s), 0, &mut scans)
                .points
                .len(),
            1
        );
        let mut f = fs::OpenOptions::new().append(true).open(&s.file).unwrap();
        use std::io::Write;
        writeln!(f, "{}", cost(2.0, 3_000, 500)).unwrap();
        // A last line still being written waits.
        write!(f, "{{\"type\":\"cost-state\"").unwrap();
        drop(f);
        let got = spend_since(std::slice::from_ref(&s), 0, &mut scans);
        assert_eq!(got.points.len(), 2);
        assert_eq!(got.last_totals["a"], 2_000_000);
    }

    #[test]
    fn a_line_with_no_time_takes_its_files() {
        let tmp = tempfile::tempdir().unwrap();
        let line = serde_json::json!({"type": "cost-state", "sessionId": "s", "totalCostUSD": 2.0, "modelUsage": {}}).to_string();
        let s = session(tmp.path(), "a", None, &[line], 7_777);
        assert_eq!(
            spend_since(&[s], 0, &mut Scans::default()).points,
            [SpendPoint {
                at_ms: 7_777,
                micros: 2_000_000
            }]
        );
    }

    /// Review finding 6: a fork of a session not changed in the period still counts from its
    /// parent's total, not from nothing.
    #[test]
    fn r6_a_fork_of_an_older_session_counts_only_what_it_added() {
        let tmp = tempfile::tempdir().unwrap();
        let parent = session(tmp.path(), "p", Some("u1"), &[cost(40.0, 1_000, 10)], 100);
        let fork = session(
            tmp.path(),
            "f",
            Some("u1"),
            &[cost(40.5, 20_000, 10)],
            30_000,
        );
        let got = spend_since(&[parent, fork], 10_000, &mut Scans::default());
        assert_eq!(
            got.points,
            [SpendPoint {
                at_ms: 20_010,
                micros: 500_000
            }]
        );
    }

    /// Review finding 7: a fork with no cost line yet says its family's base as its last total, so
    /// the UI takes the inherited total from its live figure.
    #[test]
    fn r7_a_new_fork_names_its_base_as_its_last_total() {
        let tmp = tempfile::tempdir().unwrap();
        let parent = session(tmp.path(), "p", Some("u1"), &[cost(40.0, 1_000, 10)], 100);
        let fork = session(tmp.path(), "f", Some("u1"), &["{}".into()], 30_000);
        let got = spend_since(&[parent, fork], 10_000, &mut Scans::default());
        assert!(got.points.is_empty());
        assert_eq!(got.last_totals.get("f"), Some(&40_000_000));
    }
}
