//! The fork a running Skill call started (Phase 7b.23, item 240). A forked skill's result names
//! its subagent (`agentId`), but only at the end; while it runs nothing in the session's
//! transcript does. Probe p47 (2.1.318) recorded what can link them from the files: the fork's
//! meta file names no tool call (an Agent's names its `toolUseId`), its first line is written
//! within milliseconds of the call, and its first message starts "Base directory for this skill:
//! <folder>" for a skill with a folder (a bundled one, `code-review`, has none). The live stream's
//! `task_started` names the call too, but a session Hive does not run has only the files, so this
//! one rule serves both.
//!
//! The CLI's files: read only, never written.

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;

use serde_json::Value;

use crate::claude_paths::subagents_of;

/// How long after its call a fork's first line may be written and still be the call's: p47's
/// was 11 ms.
pub const FORK_WINDOW_MS: i64 = 10_000;

/// What the first message of a skill with a folder starts with (p47).
const BASE_DIRECTORY: &str = "Base directory for this skill: ";

/// The fork that Skill call of skill `skill`, written at `called`, started, in the session whose
/// transcript is `transcript`: the one subagent whose meta file names no call, that no Skill
/// result in `claimed` names, whose first line was written from `called` to [`FORK_WINDOW_MS`]
/// after it, and whose first message names no other skill's folder. `None` when there is no
/// such subagent, or more than one, since two forks started together cannot be told apart
/// (decided 2026-11-06: show nothing rather than maybe the wrong one).
pub fn running_fork(
    transcript: &Path,
    skill: &str,
    called: &str,
    claimed: &[String],
) -> Option<String> {
    let from = epoch_ms(called)?;
    let dir = subagents_of(transcript);
    // A folder that is missing or does not list is no fork found, as a file in it that does not
    // read is passed over (7b.23 review finding 3).
    let entries = fs::read_dir(&dir).ok()?;
    // A plugin's skill is called `plugin:name`, and its folder is `name`.
    let folder = skill.rsplit(':').next().unwrap_or(skill);
    let mut found = Vec::new();
    // A file that does not read (held by the CLI as it writes, removed mid-scan) is passed over
    // (7b.23 review finding 3): no match leaves the sheet on the skill's turn, as before the
    // result, and the result names the fork when it comes.
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(agent) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix("agent-"))
            .and_then(|n| n.strip_suffix(".meta.json"))
        else {
            continue;
        };
        if claimed.iter().any(|c| c == agent) {
            continue;
        }
        // A meta file that does not read, or that names a call, is no running fork.
        let Some(meta) = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        else {
            continue;
        };
        if meta.get("toolUseId").is_some_and(|v| !v.is_null()) {
            continue;
        }
        let Some(first) = first_line(&dir.join(format!("agent-{agent}.jsonl"))) else {
            continue;
        };
        let Some(at) = first
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(epoch_ms)
        else {
            continue;
        };
        if at < from || at > from + FORK_WINDOW_MS {
            continue;
        }
        if named_folder(&first).is_some_and(|named| named != folder) {
            continue;
        }
        found.push(agent.to_owned());
    }
    match found.as_slice() {
        [one] => Some(one.clone()),
        _ => None,
    }
}

/// The first line of a transcript, read; `None` when the file or the line does not read.
fn first_line(path: &Path) -> Option<Value> {
    let mut line = String::new();
    BufReader::new(fs::File::open(path).ok()?)
        .read_line(&mut line)
        .ok()?;
    serde_json::from_str(&line).ok()
}

/// The skill folder a fork's first message names (its last path component), if it names one.
fn named_folder(first: &Value) -> Option<&str> {
    let content = first.get("message")?.get("content")?;
    let text = match content {
        Value::String(text) => text.as_str(),
        Value::Array(blocks) => blocks.iter().find_map(|b| b.get("text")?.as_str())?,
        _ => return None,
    };
    let rest = text.strip_prefix(BASE_DIRECTORY)?;
    let dir = rest.lines().next()?.trim_end();
    dir.rsplit(['\\', '/']).next()
}

/// Milliseconds since 1970 of a transcript's time stamp, `2026-11-07T01:04:21.351Z` (UTC, with
/// or without the fraction); `None` for any other shape.
pub fn epoch_ms(stamp: &str) -> Option<i64> {
    let stamp = stamp.strip_suffix('Z')?;
    let (date, time) = stamp.split_once('T')?;
    let mut d = date.splitn(3, '-').map(|p| p.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let (hms, frac) = time.split_once('.').unwrap_or((time, "0"));
    let mut t = hms.splitn(3, ':').map(|p| p.parse::<i64>().ok());
    let (h, min, s) = (t.next()??, t.next()??, t.next()??);
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) || h > 23 || min > 59 || s > 60 {
        return None;
    }
    let ms: i64 = format!("{frac:0<3}").get(..3)?.parse().ok()?;
    // Days from 1970-01-01 to the date (Howard Hinnant's days_from_civil).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(((days * 24 + h) * 60 + min) * 60_000 + s * 1000 + ms)
}

/// `ms` since the epoch as a transcript writes a time, `YYYY-MM-DDTHH:MM:SS.mmmZ` in UTC: the
/// inverse of [`epoch_ms`] (7b.45, Hive's own Antigravity rows). Howard Hinnant's
/// civil_from_days.
pub fn utc_stamp(ms: i64) -> String {
    let (days, of_day) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let (h, rest) = (of_day / 3_600_000, of_day % 3_600_000);
    let (min, rest) = (rest / 60_000, rest % 60_000);
    let (s, milli) = (rest / 1000, rest % 1000);
    format!("{year:04}-{month:02}-{day:02}T{h:02}:{min:02}:{s:02}.{milli:03}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    const CALLED: &str = "2026-11-07T01:04:21.340Z";

    /// 7b.45: a time Hive read, in milliseconds, written as a transcript writes one, and read
    /// back the same; leap-year and year-end days included.
    #[test]
    fn a_time_is_written_as_a_transcript_writes_one() {
        assert_eq!(utc_stamp(epoch_ms(CALLED).unwrap()), CALLED);
        for stamp in [
            "1970-01-01T00:00:00.000Z",
            "2024-02-29T23:59:59.999Z",
            "2026-12-31T12:00:00.005Z",
            "2000-03-01T00:00:00.000Z",
        ] {
            assert_eq!(utc_stamp(epoch_ms(stamp).unwrap()), stamp);
        }
    }

    /// A session's subagents folder with one subagent per `(id, meta, first line)`.
    fn session(agents: &[(&str, Value, Value)]) -> (tempfile::TempDir, std::path::PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let transcript = tmp.path().join("s.jsonl");
        fs::write(&transcript, "").unwrap();
        let dir = subagents_of(&transcript);
        fs::create_dir_all(&dir).unwrap();
        for (id, meta, first) in agents {
            fs::write(dir.join(format!("agent-{id}.meta.json")), meta.to_string()).unwrap();
            fs::write(dir.join(format!("agent-{id}.jsonl")), format!("{first}\n")).unwrap();
        }
        (tmp, transcript)
    }

    fn fork_meta() -> Value {
        serde_json::json!({"agentType": "general-purpose", "isBuiltIn": true, "spawnDepth": 1})
    }

    fn first(at: &str, text: &str) -> Value {
        serde_json::json!({"type": "user", "timestamp": at, "message": {"role": "user", "content": text}})
    }

    /// p47's first message, its folder shortened: only the last part is read.
    const P47: &str = "Base directory for this skill: E:\\Hive-sandbox\\skills\\hive-probe-fork\n\nCount from 1 to 20";

    #[test]
    fn the_one_fork_started_just_after_the_call_is_its() {
        let (_tmp, t) = session(&[
            ("ac1c", fork_meta(), first("2026-11-07T01:04:21.351Z", P47)),
            // An Agent's subagent names its call.
            (
                "agent1",
                serde_json::json!({"toolUseId": "toolu_x"}),
                first("2026-11-07T01:04:21.400Z", "Do it"),
            ),
            // A fork from before the call.
            ("old", fork_meta(), first("2026-11-07T01:04:20.000Z", P47)),
        ]);
        assert_eq!(
            running_fork(&t, "hive-probe-fork", CALLED, &[]),
            Some("ac1c".into())
        );
    }

    #[test]
    fn a_bundled_skill_with_no_folder_is_found_by_its_time() {
        // As the user's code-review fork began (session c7a04c03): no Base directory line.
        let (_tmp, t) = session(&[(
            "a8fc",
            fork_meta(),
            first("2026-11-07T01:04:23.000Z", "Review target: x"),
        )]);
        assert_eq!(
            running_fork(&t, "code-review", CALLED, &[]),
            Some("a8fc".into())
        );
    }

    #[test]
    fn a_fork_claimed_by_a_result_too_late_or_of_another_skill_is_not() {
        let (_tmp, t) = session(&[
            ("done", fork_meta(), first("2026-11-07T01:04:22.000Z", P47)),
            ("late", fork_meta(), first("2026-11-07T01:04:31.341Z", P47)),
            (
                "other",
                fork_meta(),
                first(
                    "2026-11-07T01:04:22.000Z",
                    "Base directory for this skill: C:\\s\\other\n\nx",
                ),
            ),
        ]);
        assert_eq!(
            running_fork(&t, "hive-probe-fork", CALLED, &["done".into()]),
            None
        );
    }

    #[test]
    fn two_forks_that_cannot_be_told_apart_show_neither() {
        let (_tmp, t) = session(&[
            (
                "a",
                fork_meta(),
                first("2026-11-07T01:04:21.351Z", "Review target: x"),
            ),
            (
                "b",
                fork_meta(),
                first("2026-11-07T01:04:21.360Z", "Review target: y"),
            ),
        ]);
        assert_eq!(running_fork(&t, "code-review", CALLED, &[]), None);
        // Each would be found alone; the folder rule tells a plugin's skill by its name.
        let (_tmp, t) = session(&[
            (
                "a",
                fork_meta(),
                first(
                    "2026-11-07T01:04:21.351Z",
                    "Base directory for this skill: /p/review\n\nx",
                ),
            ),
            (
                "b",
                fork_meta(),
                first(
                    "2026-11-07T01:04:21.360Z",
                    "Base directory for this skill: /p/lint\n\nx",
                ),
            ),
        ]);
        assert_eq!(
            running_fork(&t, "plug:review", CALLED, &[]),
            Some("a".into())
        );
    }

    /// 7b.23 review finding 3: a subagent file that cannot be read (held by the CLI, removed
    /// mid-scan) is passed over, and the fork is still found.
    #[test]
    fn a_subagent_that_cannot_be_read_is_passed_over() {
        let (_tmp, t) = session(&[("ac1c", fork_meta(), first("2026-11-07T01:04:21.351Z", P47))]);
        let dir = subagents_of(&t);
        // A meta "file" that is a folder, and a transcript that is one: neither reads.
        fs::create_dir_all(dir.join("agent-held.meta.json")).unwrap();
        fs::write(dir.join("agent-gone.meta.json"), fork_meta().to_string()).unwrap();
        fs::create_dir_all(dir.join("agent-gone.jsonl")).unwrap();
        assert_eq!(
            running_fork(&t, "hive-probe-fork", CALLED, &[]),
            Some("ac1c".into())
        );
    }

    #[test]
    fn no_subagents_folder_is_no_fork() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(
            running_fork(&tmp.path().join("s.jsonl"), "x", CALLED, &[]),
            None
        );
    }

    #[test]
    fn time_stamps_read_as_milliseconds() {
        assert_eq!(epoch_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(epoch_ms("1970-01-01T00:00:01.5Z"), Some(1500));
        // 2026-11-07T01:04:21.351Z, as `date -d ... +%s%3N` gives it.
        assert_eq!(
            epoch_ms("2026-11-07T01:04:21.351Z"),
            Some(1_794_013_461_351)
        );
        assert_eq!(epoch_ms("2000-02-29T23:59:59.999Z"), Some(951_868_799_999));
        assert_eq!(epoch_ms("2026-11-07 01:04:21Z"), None);
        assert_eq!(epoch_ms("2026-13-07T01:04:21Z"), None);
        assert_eq!(epoch_ms("2026-11-07T01:04:21+01:00"), None);
    }
}
