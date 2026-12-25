//! The plan's usage limits as a session or an agent asks for them (7b.51, the spec's decision of
//! 2026-12-23): `usage_limits`, on the project's tool server and on the agent's, answers how much
//! of each limit is used, when it starts again and how old the reading is. Codex's and
//! Antigravity's come from what Hive keeps. Claude's is read again through `claude -p "/usage"`
//! when what Hive keeps is older than [`EVERY`]: a command, not a model turn (0 tokens, 2.1.356).

use std::ffi::{OsStr, OsString};
use std::time::Duration;

use serde_json::{Value, json};

use crate::agy_usage::AgyUsage;
use crate::engine::{CodexUsage, PlanUsage, UsageWindow};

/// The tool's name, on either server.
pub const TOOL: &str = "usage_limits";

/// The arguments of the read, after claude's program: none of the user's hooks, plugins or MCP
/// servers start for it, it has no tools, and it leaves no transcript.
pub const ARGS: &[&str] = &[
    "-p",
    "/usage",
    "--output-format",
    "stream-json",
    "--verbose",
    "--no-session-persistence",
    "--safe-mode",
    "--strict-mcp-config",
    "--tools",
    "",
];

/// A reading of Claude's limits younger than this is answered as it is.
pub const EVERY: Duration = Duration::from_secs(5 * 60);

/// How long after a read that failed the next may run.
pub const AGAIN: Duration = Duration::from_secs(60);

/// How long the read may run before it is killed (5 to 11 seconds on the user's
/// machine, 28 while it was busy).
pub const WITHIN: Duration = Duration::from_secs(60);

pub(crate) const FIVE_HOURS: u64 = 5 * 60;
pub(crate) const WEEK: u64 = 7 * 24 * 60;

/// Whose limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LimitsOf {
    Claude,
    Codex,
    Antigravity,
}

impl LimitsOf {
    pub(crate) fn name(self) -> &'static str {
        match self {
            LimitsOf::Claude => "Claude",
            LimitsOf::Codex => "Codex",
            LimitsOf::Antigravity => "Antigravity",
        }
    }
}

/// The tool as an agent is served it: on its own engine only, since it starts no agent on another.
pub fn agent_tool() -> Value {
    json!({
        "name": TOOL,
        "description": "How much of your plan's limits is used, and when each resets.",
        "inputSchema": {"type": "object", "properties": {}},
    })
}

/// The tool as a session is served it.
pub fn tool() -> Value {
    json!({
        "name": TOOL,
        "description": "How much of your plan's limits is used, and when each resets, or another engine's.",
        "inputSchema": {"type": "object", "properties": {
            "engine": {"enum": ["claude", "codex", "antigravity"]},
        }},
    })
}

/// Reads the call's engine: none is the session's own.
pub fn read_call(args: &Value) -> Result<Option<LimitsOf>, String> {
    match args.get("engine") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => match s.trim() {
            "" => Ok(None),
            "claude" => Ok(Some(LimitsOf::Claude)),
            "codex" => Ok(Some(LimitsOf::Codex)),
            "antigravity" => Ok(Some(LimitsOf::Antigravity)),
            other => Err(format!(
                "{TOOL}: no engine is named {other}; it is claude, codex or antigravity."
            )),
        },
        Some(_) => Err(format!(
            "{TOOL}'s engine is claude, codex or antigravity, a string."
        )),
    }
}

/// What a session on the user's own model server is told of its own limits.
pub const LOCAL: &str = "This session runs on the user's own model server, which has no plan \
    limit.";

/// Runs the read with `program`: killed, tree and all, past [`WITHIN`].
pub async fn run(
    program: &OsStr,
    env: &[(OsString, OsString)],
) -> std::io::Result<std::process::Output> {
    hive_protocol::driver::run_cli(program, ARGS, env, WITHIN).await
}

/// Reads the limits from [`run`]'s output, at `seen_ms`: the `usage_report` of its one assistant
/// line. A limit of a kind Hive does not know is left out. Errs when no line names a limit.
pub fn read(output: &str, seen_ms: u64) -> Result<PlanUsage, String> {
    let limits = output
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
        .find_map(|v| {
            v["usage_report"]["rate_limits"]["limits"]
                .as_array()
                .cloned()
        })
        .ok_or("claude's /usage named no limits")?;
    let mut usage = PlanUsage {
        seen_ms,
        ..PlanUsage::default()
    };
    for limit in &limits {
        let Some(percent) = limit["percent"].as_f64() else {
            continue;
        };
        let window = Some(UsageWindow {
            used: (percent / 100.0).clamp(0.0, 1.0),
            resets_at: limit["resets_at"].as_str().and_then(epoch_secs),
        });
        match limit["kind"].as_str() {
            // The five-hour window, as the CLI names its meter (2.1.356's own schema text).
            Some("session") => usage.five_hour = window,
            Some("weekly_all") => usage.seven_day = window,
            Some("weekly_scoped") if limit["scope"]["model"]["display_name"] == "Fable" => {
                usage.fable = window;
                usage.fable_seen_ms = Some(seen_ms);
            }
            _ => {}
        }
    }
    if usage.five_hour.is_none() && usage.seven_day.is_none() && usage.fable.is_none() {
        return Err("claude's /usage named no limit Hive knows".into());
    }
    Ok(usage)
}

/// An RFC 3339 time, `Z` or with an offset (the CLI has written both `+00:00` and `-07:00`), in
/// seconds since the epoch.
fn epoch_secs(time: &str) -> Option<u64> {
    let (local, offset) = if let Some(local) = time.strip_suffix('Z') {
        (local, 0)
    } else {
        let at = time.len().checked_sub(6)?;
        let (local, zone) = (time.get(..at)?, time.get(at..)?);
        let sign = match zone.get(..1)? {
            "+" => 1,
            "-" => -1,
            _ => return None,
        };
        let (h, m) = zone.get(1..)?.split_once(':')?;
        let (h, m) = (h.parse::<i64>().ok()?, m.parse::<i64>().ok()?);
        (local, sign * (h * 3600 + m * 60))
    };
    let secs = crate::agy_usage::reset_secs(&format!("{local}Z"))?;
    u64::try_from(i64::try_from(secs).ok()? - offset).ok()
}

/// What Hive holds of each engine's limits, for the answer.
#[derive(Debug, Clone, Default)]
pub struct Readings {
    pub claude: Option<PlanUsage>,
    pub codex: Option<CodexUsage>,
    pub agy: Option<AgyUsage>,
}

/// The answer on `of`'s limits, as of `now_ms`.
pub fn text(of: LimitsOf, readings: &Readings, now_ms: u64) -> String {
    let now_s = now_ms / 1000;
    let (seen_ms, lines) = match of {
        LimitsOf::Claude => {
            let Some(u) = &readings.claude else {
                return none_yet(of);
            };
            let mut lines = vec![
                line("5-hour", u.five_hour, now_s),
                line("Week", u.seven_day, now_s),
            ];
            if u.fable.is_some() {
                let mut fable = line("Week, Fable models", u.fable, now_s);
                // A report from another model keeps the last Fable window: it has its own age.
                if let Some(seen) = u.fable_seen_ms.filter(|seen| *seen < u.seen_ms) {
                    fable.push_str(&format!(" (read {})", ago(seen, now_ms)));
                }
                lines.push(fable);
            }
            (u.seen_ms, lines)
        }
        LimitsOf::Codex => {
            let Some(u) = &readings.codex else {
                return none_yet(of);
            };
            let windows: Vec<_> = [u.primary, u.secondary].into_iter().flatten().collect();
            (u.seen_ms, window_lines(&windows, "", now_s))
        }
        LimitsOf::Antigravity => {
            let Some(u) = &readings.agy else {
                return none_yet(of);
            };
            if u.groups.is_empty() {
                return format!(
                    "Antigravity reported none of its limits in use, read {}.",
                    ago(u.seen_ms, now_ms)
                );
            }
            let lines = u
                .groups
                .iter()
                .flat_map(|g| window_lines(&g.windows, &format!("{}: ", g.name), now_s))
                .collect();
            (u.seen_ms, lines)
        }
    };
    format!(
        "{}'s limits, read {}:\n- {}",
        of.name(),
        ago(seen_ms, now_ms),
        lines.join("\n- ")
    )
}

fn none_yet(of: LimitsOf) -> String {
    format!(
        "Hive has no reading of {}'s limits yet; a session on it gives one.",
        of.name()
    )
}

/// The five-hour and weekly windows, said to be missing when they are, then any other.
fn window_lines(windows: &[crate::engine::CodexWindow], before: &str, now_s: u64) -> Vec<String> {
    let as_window = |w: &crate::engine::CodexWindow| UsageWindow {
        used: w.used,
        resets_at: w.resets_at,
    };
    let of = |minutes| {
        windows
            .iter()
            .find(|w| w.minutes == Some(minutes))
            .map(as_window)
    };
    let mut lines = vec![
        line(&format!("{before}5-hour"), of(FIVE_HOURS), now_s),
        line(&format!("{before}Week"), of(WEEK), now_s),
    ];
    for w in windows {
        let name = match w.minutes {
            Some(FIVE_HOURS | WEEK) => continue,
            Some(m) => format!("{before}{}", span(m * 60)),
            None => format!("{before}Another window"),
        };
        lines.push(line(&name, Some(as_window(w)), now_s));
    }
    lines
}

fn line(name: &str, window: Option<UsageWindow>, now_s: u64) -> String {
    let Some(w) = window else {
        return format!("{name}: not reported");
    };
    let used = (w.used * 100.0).round();
    match w.resets_at {
        Some(at) if at <= now_s => {
            format!("{name}: has reset since this reading ({used}% used then)")
        }
        Some(at) => format!("{name}: {used}% used, resets in {}", span(at - now_s)),
        None => format!("{name}: {used}% used, no reset time given"),
    }
}

fn ago(seen_ms: u64, now_ms: u64) -> String {
    match now_ms.saturating_sub(seen_ms) / 1000 {
        0..60 => "just now".into(),
        s => format!("{} ago", span(s)),
    }
}

/// A length of time in its two largest units.
pub(crate) fn span(secs: u64) -> String {
    let (days, hours, minutes) = (secs / 86_400, secs / 3600 % 24, secs / 60 % 60);
    match (days, hours, minutes) {
        (0, 0, 0) => "under a minute".into(),
        (0, 0, m) => format!("{m} min"),
        (0, h, 0) => format!("{h} h"),
        (0, h, m) => format!("{h} h {m} min"),
        (d, 0, _) => format!("{d} d"),
        (d, h, _) => format!("{d} d {h} h"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agy_usage::AgyUsageGroup;
    use crate::engine::CodexWindow;

    /// The assistant line's `usage_report` as 2.1.356 wrote it (2026-12-23), among other lines.
    fn output(limits: Value) -> String {
        [
            json!({"type": "system", "subtype": "init"}),
            json!({"type": "assistant", "usage_report": {"rate_limits": {"limits": limits}}}),
            json!({"type": "result", "is_error": false}),
        ]
        .iter()
        .map(|l| l.to_string() + "\n")
        .collect()
    }

    const RESET: u64 = 1_798_207_200;

    #[test]
    fn a_usage_report_reads_its_known_limits_in_either_time_form() {
        let usage = read(
            &output(json!([
                {"kind": "session", "percent": 41, "resets_at": "2026-12-25T14:00:00Z"},
                {"kind": "weekly_all", "percent": 8, "resets_at": "2026-12-25T07:00:00-07:00"},
                {"kind": "weekly_scoped", "percent": 6, "resets_at": "2026-12-25T14:00:00+00:00",
                 "scope": {"model": {"display_name": "Fable"}}},
                {"kind": "weekly_scoped", "percent": 99, "resets_at": null,
                 "scope": {"model": {"display_name": "Another"}}},
                {"kind": "monthly", "percent": 77},
            ])),
            5_000,
        )
        .unwrap();
        let window = |used| {
            Some(UsageWindow {
                used,
                resets_at: Some(RESET),
            })
        };
        assert_eq!(usage.five_hour, window(0.41));
        assert_eq!(usage.seven_day, window(0.08));
        assert_eq!(usage.fable, window(0.06));
        assert_eq!((usage.fable_seen_ms, usage.seen_ms), (Some(5_000), 5_000));
    }

    #[test]
    fn output_with_no_limit_is_an_error_not_an_empty_reading() {
        assert!(read("", 0).is_err());
        assert!(read("not json\n{\"type\":\"result\"}", 0).is_err());
        assert!(read(&output(json!([])), 0).is_err());
        assert!(read(&output(json!([{"kind": "weekly_all", "percent": "8"}])), 0).is_err());
    }

    #[test]
    fn a_time_that_does_not_read_is_none() {
        assert_eq!(epoch_secs("2026-12-25T19:30:00+05:30"), Some(RESET));
        for bad in ["", "soon", "2026-12-25T14:00:00", "2026-12-25", "é-07:00"] {
            assert_eq!(epoch_secs(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_engine_is_the_sessions_own_unless_named() {
        assert_eq!(read_call(&json!({})), Ok(None));
        assert_eq!(read_call(&json!({"engine": null})), Ok(None));
        assert_eq!(
            read_call(&json!({"engine": "codex"})),
            Ok(Some(LimitsOf::Codex))
        );
        assert!(
            read_call(&json!({"engine": "gemini"}))
                .unwrap_err()
                .contains("gemini")
        );
        assert!(read_call(&json!({"engine": 3})).is_err());
    }

    #[test]
    fn a_missing_limit_is_not_reported_and_never_zero() {
        let now = (RESET - 90_000) * 1000;
        let readings = Readings {
            claude: Some(PlanUsage {
                seven_day: Some(UsageWindow {
                    used: 0.08,
                    resets_at: Some(RESET),
                }),
                fable: Some(UsageWindow {
                    used: 0.06,
                    resets_at: Some(RESET),
                }),
                fable_seen_ms: Some(now - 7_200_000),
                seen_ms: now - 180_000,
                ..PlanUsage::default()
            }),
            ..Readings::default()
        };
        assert_eq!(
            text(LimitsOf::Claude, &readings, now),
            "Claude's limits, read 3 min ago:\n- 5-hour: not reported\n\
             - Week: 8% used, resets in 1 d 1 h\n\
             - Week, Fable models: 6% used, resets in 1 d 1 h (read 2 h ago)"
        );
        assert_eq!(
            text(LimitsOf::Codex, &readings, now),
            "Hive has no reading of Codex's limits yet; a session on it gives one."
        );
    }

    #[test]
    fn a_window_past_its_reset_is_said_to_have_reset() {
        let codex = |primary, secondary| Readings {
            codex: Some(CodexUsage {
                primary,
                secondary,
                plan: None,
                seen_ms: RESET * 1000,
            }),
            ..Readings::default()
        };
        let window = |minutes, resets_at| {
            Some(CodexWindow {
                used: 0.5,
                minutes,
                resets_at,
            })
        };
        assert_eq!(
            text(
                LimitsOf::Codex,
                &codex(
                    window(Some(WEEK), Some(RESET + 60)),
                    window(Some(43_200), None)
                ),
                (RESET + 60) * 1000
            ),
            "Codex's limits, read 1 min ago:\n- 5-hour: not reported\n\
             - Week: has reset since this reading (50% used then)\n\
             - 30 d: 50% used, no reset time given"
        );
    }

    #[test]
    fn antigravitys_groups_are_each_named() {
        let mut readings = Readings {
            agy: Some(AgyUsage {
                groups: vec![AgyUsageGroup {
                    name: "Gemini Models".into(),
                    windows: vec![CodexWindow {
                        used: 0.25,
                        minutes: Some(FIVE_HOURS),
                        resets_at: Some(RESET + 600),
                    }],
                }],
                seen_ms: RESET * 1000,
            }),
            ..Readings::default()
        };
        assert_eq!(
            text(LimitsOf::Antigravity, &readings, RESET * 1000),
            "Antigravity's limits, read just now:\n\
             - Gemini Models: 5-hour: 25% used, resets in 10 min\n\
             - Gemini Models: Week: not reported"
        );
        readings.agy.as_mut().unwrap().groups.clear();
        assert!(
            text(LimitsOf::Antigravity, &readings, RESET * 1000)
                .contains("reported none of its limits in use")
        );
    }
}
