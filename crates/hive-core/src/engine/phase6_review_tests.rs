//! Phase 6 code review: the engine's findings, at the session's own level.

use std::time::Instant;

use hive_protocol::parse;
use serde_json::json;

use super::session::LiveSession;

fn task(id: &str, kind: &str, background: bool) -> hive_protocol::Event {
    parse(
        &json!({"type": "system", "subtype": "task_started", "task_id": id,
                "tool_use_id": format!("toolu_{id}"), "task_type": kind,
                "is_backgrounded": background, "description": id})
        .to_string(),
    )
}

fn updated(id: &str, status: &str) -> hive_protocol::Event {
    parse(
        &json!({"type": "system", "subtype": "task_updated", "task_id": id,
                "patch": {"status": status}})
        .to_string(),
    )
}

fn turn_starts() -> hive_protocol::Event {
    parse(r#"{"type":"system","subtype":"init","session_id":"s"}"#)
}

fn turn_ends() -> hive_protocol::Event {
    parse(r#"{"type":"result","subtype":"success"}"#)
}

/// Review RV2: a subagent run in the foreground ends with its turn, so one whose end the CLI
/// never reported (a Stop mid-subagent) must not keep the process from the warm pool forever.
/// Jobs run in the background still do (the 2026-10-21 decision).
#[test]
fn rv2_only_a_background_job_keeps_the_process() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.on_event(turn_starts(), now);
    s.on_event(task("fg", "local_agent", false), now);
    s.on_event(turn_ends(), now);
    assert!(!s.slot().jobs, "the foreground agent's turn has ended");
    s.on_event(task("watch", "local_bash", true), now);
    assert!(s.slot().jobs, "a shell in the background runs on");
    let mut t = LiveSession::new("t", now);
    t.on_event(task("bg", "local_agent", true), now);
    t.on_event(turn_ends(), now);
    assert!(t.slot().jobs, "an agent in the background runs on");
}

/// Review RV7: a job that runs again after it ended has no end until it ends again.
#[test]
fn rv7_a_job_running_again_has_no_end() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.on_event(task("bg", "local_agent", true), now);
    s.on_event(updated("bg", "completed"), now);
    assert!(s.state.jobs[0].ended_ms.is_some());
    s.on_event(updated("bg", "running"), now);
    assert_eq!(s.state.jobs[0].state, "started");
    assert_eq!(s.state.jobs[0].ended_ms, None);
}

/// Re-review RR1 (RV2 with RV7): a background agent that runs again after it ended is still run
/// in the background, so it keeps its process warm and its cards outlive the turn.
#[test]
fn rr1_a_resumed_background_agent_is_still_in_the_background() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.on_event(task("bg", "local_agent", true), now);
    s.on_event(updated("bg", "completed"), now);
    assert!(!s.slot().jobs);
    s.on_event(updated("bg", "running"), now);
    s.on_event(turn_ends(), now);
    assert!(s.slot().jobs, "the resumed agent runs on");
}
