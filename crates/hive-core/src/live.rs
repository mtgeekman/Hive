//! Which sessions are live right now, and where.
//!
//! `claude agents --json` lists every live session on the machine, interactive and background,
//! Desktop's included, each with its pid and its session id, as soon as the process has
//! initialized (protocol-findings d: 232 ms in Phase 0; 310 ms when Phase 3 re-checked). A
//! session is live elsewhere when it is listed under a pid Hive did not spawn: Hive then opens
//! it read-only and offers a fork (spec D9). The same listing gives idle or busy for sessions
//! started outside Hive.
//!
//! When the command cannot be run or its output cannot be read, live status is unknown, and the
//! spec's fallback says what it can (item 138). The process list is [`Live::Guessed`]: with no
//! program of the kind that runs the CLI but Hive's own, nothing else can hold a session, so it is
//! not live. A session written in the last [`RECENT_WRITE_MS`] with one running elsewhere is taken
//! as live there. Anything between stays unknown, for the user to decide. A CLI run by Node or Bun
//! shows only as that program, so any such program counts: wrongly thinking one is not live would
//! have two processes write one transcript. [`Live::Unavailable`] is the list itself failing.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::time::Duration;

use hive_protocol::driver::run_cli;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{mpsc, watch};
use ts_rs::TS;

/// The interval to pass to [`LiveWatch::start`]: the spec polls every few seconds while Hive's
/// window is focused, so the shell pauses the watch ([`LiveWatch::pause`]) when focus is lost and
/// resumes it when focus returns (`hive-app`'s live tick does). Each poll is one short-lived
/// `claude` process.
pub const POLL_EVERY: Duration = Duration::from_secs(5);
/// How long one `claude agents --json` may take.
const TIMEOUT: Duration = Duration::from_secs(5);

/// One live session as the listing shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Agent {
    pub pid: u32,
    pub session_id: String,
    /// `idle` or `busy` today; any other value is kept as written.
    pub status: String,
    /// `interactive` for every session seen so far.
    pub kind: Option<String>,
    pub cwd: Option<String>,
    pub name: Option<String>,
    pub started_at_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Live {
    /// Every live session on the machine.
    Listed(Vec<Agent>),
    /// Why live status is unknown.
    Unavailable(String),
    /// Why the listing failed, and the processes that could be running the CLI.
    Guessed { why: String, runners: Vec<u32> },
}

/// The programs a `claude` runs as: the native one, or under npm's Node or Bun.
const RUNNERS: [&str; 3] = ["claude.exe", "node.exe", "bun.exe"];

/// How recently a session's transcript must have been written to be taken as live elsewhere.
pub const RECENT_WRITE_MS: u64 = 30_000;

/// Where a session is live.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Whereabouts {
    NotLive,
    /// Listed only under pids Hive spawned.
    InHive,
    /// Listed under a pid Hive did not spawn (perhaps also under one it did).
    Elsewhere {
        busy: bool,
    },
    /// Live status is unknown.
    Unknown,
}

impl Live {
    /// Where `session` is live, given the pids of the processes Hive spawned.
    pub fn whereabouts(&self, session: &str, hive_pids: &HashSet<u32>) -> Whereabouts {
        let agents = match self {
            Live::Listed(agents) => agents,
            Live::Unavailable(_) => return Whereabouts::Unknown,
            Live::Guessed { runners, .. } => {
                return if runners.iter().all(|pid| hive_pids.contains(pid)) {
                    Whereabouts::NotLive
                } else {
                    Whereabouts::Unknown
                };
            }
        };
        let listed: Vec<&Agent> = agents.iter().filter(|a| a.session_id == session).collect();
        let foreign: Vec<&&Agent> = listed
            .iter()
            .filter(|a| !hive_pids.contains(&a.pid))
            .collect();
        if !foreign.is_empty() {
            Whereabouts::Elsewhere {
                busy: foreign.iter().any(|a| a.status == "busy"),
            }
        } else if listed.is_empty() {
            Whereabouts::NotLive
        } else {
            Whereabouts::InHive
        }
    }
}

impl Live {
    /// [`Live::whereabouts`], with how many milliseconds ago the session's transcript was written:
    /// the spec's other half of the fallback.
    pub fn whereabouts_written(
        &self,
        session: &str,
        hive_pids: &HashSet<u32>,
        written_ago_ms: Option<u64>,
    ) -> Whereabouts {
        let found = self.whereabouts(session, hive_pids);
        let recent = written_ago_ms.is_some_and(|ago| ago <= RECENT_WRITE_MS);
        if matches!(self, Live::Guessed { .. }) && found == Whereabouts::Unknown && recent {
            return Whereabouts::Elsewhere { busy: true };
        }
        found
    }

    /// Why live status is not known, when it is not.
    pub fn unavailable(&self) -> Option<&str> {
        match self {
            Live::Listed(_) => None,
            Live::Unavailable(why) | Live::Guessed { why, .. } => Some(why),
        }
    }
}

/// `live`, with what the process list can say if the listing failed. The shell asks for it, since
/// what it finds is the machine's: a test on fake-claude keeps to the listing.
pub fn guess(live: Live) -> Live {
    let Live::Unavailable(why) = live else {
        return live;
    };
    match hive_platform::processes_named(&RUNNERS) {
        Ok(runners) => Live::Guessed { why, runners },
        Err(_) => Live::Unavailable(why),
    }
}

/// Reads the output of `claude agents --json`. An entry without a pid or a session id (a
/// process still starting) is left out.
pub fn parse(stdout: &[u8]) -> Live {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Raw {
        #[serde(default)]
        pid: Option<u32>,
        #[serde(default)]
        session_id: Option<String>,
        #[serde(default)]
        status: Option<String>,
        #[serde(default)]
        kind: Option<String>,
        #[serde(default)]
        cwd: Option<String>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        started_at: Option<Value>,
    }
    match serde_json::from_slice::<Vec<Raw>>(stdout) {
        Ok(raws) => Live::Listed(
            raws.into_iter()
                .filter_map(|r| {
                    Some(Agent {
                        pid: r.pid?,
                        session_id: r.session_id?,
                        status: r.status.unwrap_or_default(),
                        kind: r.kind,
                        cwd: r.cwd,
                        name: r.name,
                        started_at_ms: r.started_at.as_ref().and_then(Value::as_u64),
                    })
                })
                .collect(),
        ),
        Err(e) => Live::Unavailable(format!(
            "`claude agents --json` printed something Hive cannot read: {e}"
        )),
    }
}

/// Runs `program agents --json` with a session child's environment (plus `env`).
pub async fn poll(program: &OsStr, env: &[(OsString, OsString)]) -> Live {
    let shown = program.to_string_lossy();
    match run_cli(program, &["agents", "--json"], env, TIMEOUT).await {
        Err(e) => Live::Unavailable(format!("cannot run {shown} agents --json: {e}")),
        Ok(out) if !out.status.success() => Live::Unavailable(format!(
            "{shown} agents --json failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        )),
        Ok(out) => parse(&out.stdout),
    }
}

enum Control {
    Pause,
    Resume,
    Now,
}

/// Polls `claude agents --json` in the background and keeps the latest answer.
pub struct LiveWatch {
    latest: watch::Receiver<Option<Live>>,
    control: mpsc::UnboundedSender<Control>,
}

impl LiveWatch {
    /// Starts polling every `every` on the current tokio runtime, beginning now, each answer through
    /// [`guess`] when `guessing`. The task ends when the watch is dropped.
    pub fn start(
        program: OsString,
        env: Vec<(OsString, OsString)>,
        every: Duration,
        guessing: bool,
    ) -> Self {
        let (tx, latest) = watch::channel(None);
        let (control, mut commands) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            let mut paused = false;
            let mut due = true;
            loop {
                if due {
                    let live = poll(&program, &env).await;
                    let live = if guessing { guess(live) } else { live };
                    if tx.send(Some(live)).is_err() {
                        return;
                    }
                    due = false;
                }
                let wait = async {
                    if paused {
                        std::future::pending::<()>().await
                    } else {
                        tokio::time::sleep(every).await
                    }
                };
                tokio::select! {
                    () = wait => due = true,
                    command = commands.recv() => match command {
                        None => return,
                        Some(Control::Pause) => paused = true,
                        Some(Control::Resume) => {
                            paused = false;
                            due = true;
                        }
                        Some(Control::Now) => due = true,
                    },
                }
            }
        });
        Self { latest, control }
    }

    /// Stops polling until [`LiveWatch::resume`] (Hive's window lost focus).
    pub fn pause(&self) {
        let _ = self.control.send(Control::Pause);
    }

    /// Polls now and every interval after.
    pub fn resume(&self) {
        let _ = self.control.send(Control::Resume);
    }

    /// Polls once now, paused or not (right before Hive resumes a session).
    pub fn poll_now(&self) {
        let _ = self.control.send(Control::Now);
    }

    /// The latest answer; `None` before the first poll finishes.
    pub fn latest(&self) -> Option<Live> {
        self.latest.borrow().clone()
    }

    /// Waits for the next answer.
    pub async fn changed(&mut self) -> Option<Live> {
        self.latest.changed().await.ok()?;
        self.latest.borrow_and_update().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(pid: u32, session: &str, status: &str) -> Agent {
        Agent {
            pid,
            session_id: session.into(),
            status: status.into(),
            kind: Some("interactive".into()),
            cwd: None,
            name: None,
            started_at_ms: None,
        }
    }

    #[test]
    fn the_listing_parses_and_skips_entries_still_starting() {
        let out = br#"[
            {"pid": 10, "cwd": "E:\\a", "kind": "interactive", "startedAt": 1760000000000,
             "sessionId": "s1", "name": "n", "status": "busy", "future": {"x": 1}},
            {"pid": 11, "kind": "interactive", "status": "idle"},
            {"pid": 12, "sessionId": "s2", "status": "waiting_for_input"}
        ]"#;
        let Live::Listed(agents) = parse(out) else {
            panic!()
        };
        assert_eq!(agents.len(), 2);
        assert_eq!(agents[0].started_at_ms, Some(1_760_000_000_000));
        assert_eq!(agents[0].cwd.as_deref(), Some("E:\\a"));
        assert_eq!(agents[1].status, "waiting_for_input");
    }

    #[test]
    fn output_that_is_not_a_list_is_unavailable() {
        for out in [
            &b"not json"[..],
            b"{\"agents\": []}",
            b"[{\"pid\": \"ten\"}]",
            b"",
        ] {
            assert!(
                matches!(parse(out), Live::Unavailable(_)),
                "{}",
                String::from_utf8_lossy(out)
            );
        }
        assert_eq!(parse(b"[]"), Live::Listed(Vec::new()));
    }

    #[test]
    fn whereabouts_depend_on_whose_pid_lists_the_session() {
        let live = Live::Listed(vec![
            agent(1, "ours", "busy"),
            agent(2, "theirs", "idle"),
            agent(3, "both", "idle"),
            agent(4, "both", "busy"),
        ]);
        let hive: HashSet<u32> = [1, 3].into();
        assert_eq!(live.whereabouts("ours", &hive), Whereabouts::InHive);
        assert_eq!(
            live.whereabouts("theirs", &hive),
            Whereabouts::Elsewhere { busy: false }
        );
        assert_eq!(
            live.whereabouts("both", &hive),
            Whereabouts::Elsewhere { busy: true }
        );
        assert_eq!(live.whereabouts("none", &hive), Whereabouts::NotLive);
        let unknown = Live::Unavailable("x".into());
        assert_eq!(unknown.whereabouts("ours", &hive), Whereabouts::Unknown);
    }
}
