//! Phase 5b code review: the session engine's findings, at the session's own level.

use std::time::Instant;

use hive_protocol::{Exit, parse};
use serde_json::json;

use super::session::LiveSession;

fn result(total: f64) -> hive_protocol::Event {
    parse(&json!({"type": "result", "subtype": "success", "total_cost_usd": total}).to_string())
}

fn exit() -> Exit {
    Exit {
        code: Some(0),
        killed: false,
        stderr_tail: String::new(),
        stderr_truncated: false,
        problems: Vec::new(),
    }
}

/// Review R1, as the re-review corrected it (third round, T1): the CLI's `total_cost_usd` is the
/// session's running total. It grows over a process's turns (p24: 0.00116, 0.00146, 0.00172;
/// p17 repeats it on a turn with no usage), and a process that resumes the session after a clean
/// exit starts from it (p21: main 0.0010045, then b, resumed, 0.0019280 with main's tokens in its
/// modelUsage). So spend is the last total the CLI reported, never a sum.
#[test]
fn t1_spend_is_the_sessions_total_as_the_cli_reports_it() {
    let now = Instant::now();
    let close = |a: f64, b: f64| (a - b).abs() < 1e-12;
    let mut s = LiveSession::new("s", now);
    for total in [0.00116154, 0.00145715, 0.0017213] {
        s.on_event(result(total), now);
    }
    assert!(close(s.state.spend_usd, 0.0017213), "{}", s.state.spend_usd);
    // The process ends (the pool's idle stop); the spend stays as last reported.
    s.exited(None, now);
    assert!(close(s.state.spend_usd, 0.0017213), "{}", s.state.spend_usd);
    // A resumed process reports the session's total, carried over (p21's b).
    let mut r = LiveSession::new("r", now);
    r.on_event(result(0.0010045400000000002), now);
    r.exited(None, now);
    r.spawned(2, false, now);
    r.on_event(result(0.0019280100000000002), now);
    assert!(
        close(r.state.spend_usd, 0.0019280100000000002),
        "{}",
        r.state.spend_usd
    );
    // A result with no cost leaves the spend as it was.
    r.on_event(parse(r#"{"type":"result","subtype":"success"}"#), now);
    assert!(
        close(r.state.spend_usd, 0.0019280100000000002),
        "{}",
        r.state.spend_usd
    );
}

/// Review R3: a side job still running when its process ends dies with it (the process tree is
/// killed), so it is stopped, not started for good; one that had ended keeps its state.
#[test]
fn r3_side_jobs_stop_when_their_process_ends() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let started = |task: &str| {
        parse(
            &json!({"type": "system", "subtype": "task_started", "task_id": task,
                    "tool_use_id": format!("toolu_{task}"), "task_type": "local_bash",
                    "is_backgrounded": true, "description": task})
            .to_string(),
        )
    };
    let ended = |task: &str, status: &str| {
        parse(
            &json!({"type": "system", "subtype": "task_notification", "task_id": task,
                    "status": status})
            .to_string(),
        )
    };
    s.on_event(started("a"), now);
    s.on_event(started("b"), now);
    s.on_event(started("f"), now);
    s.on_event(ended("b", "completed"), now);
    s.on_event(ended("f", "failed"), now);
    s.exited(Some(&exit()), now);
    let states: Vec<(&str, &str)> = s
        .state
        .jobs
        .iter()
        .map(|j| (j.task_id.as_str(), j.state.as_str()))
        .collect();
    assert_eq!(states, [("a", "stopped"), ("b", "done"), ("f", "failed")]);
    // Hive ending the process stops them too.
    let mut t = LiveSession::new("t", now);
    t.on_event(started("c"), now);
    t.exited(None, now);
    assert_eq!(t.state.jobs[0].state, "stopped");
}

/// Item 156: p14's `task_started` for a foreground shell, as recorded on 2.1.316.
fn foreground(task: &str, call: &str, extra: serde_json::Value) -> hive_protocol::Event {
    let mut line = json!({"type": "system", "subtype": "task_started", "task_id": task,
        "tool_use_id": call, "description": "Sleep 20 seconds then echo finished",
        "is_backgrounded": false, "task_type": "local_bash"});
    line.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    parse(&line.to_string())
}

fn notified(task: &str) -> hive_protocol::Event {
    parse(
        &json!({"type": "system", "subtype": "task_notification", "task_id": task,
        "status": "completed", "output_file": ""})
        .to_string(),
    )
}

#[test]
fn a_foreground_shell_is_kept_until_its_notice_and_is_no_side_job() {
    let mut s = LiveSession::new("s1", Instant::now());
    let now = Instant::now();
    s.on_event(foreground("t1", "toolu_a", json!({})), now);
    s.on_event(foreground("t1", "toolu_a", json!({})), now);
    assert_eq!(
        s.state.foreground.len(),
        1,
        "a task told twice is kept once"
    );
    assert_eq!(s.state.foreground[0].tool_use_id, "toolu_a");
    assert_eq!(s.state.foreground[0].task_id, "t1");
    assert!(s.state.jobs.is_empty(), "a foreground shell is no side job");

    s.on_event(notified("t1"), now);
    assert!(s.state.foreground.is_empty());
}

#[test]
fn a_foreground_shell_goes_with_its_process() {
    let mut s = LiveSession::new("s1", Instant::now());
    let now = Instant::now();
    s.on_event(foreground("t1", "toolu_a", json!({})), now);
    s.exited(Some(&exit()), now);
    assert!(s.state.foreground.is_empty());
}

#[test]
fn only_the_sessions_own_foreground_shell_is_kept() {
    let mut s = LiveSession::new("s1", Instant::now());
    let now = Instant::now();
    s.on_event(
        foreground("t1", "toolu_a", json!({"owned_by_subagent": true})),
        now,
    );
    s.on_event(
        foreground("t2", "toolu_b", json!({"is_backgrounded": true})),
        now,
    );
    s.on_event(
        foreground("t3", "toolu_c", json!({"task_type": "local_agent"})),
        now,
    );
    assert!(s.state.foreground.is_empty());
    let jobs: Vec<_> = s.state.jobs.iter().map(|j| j.task_id.as_str()).collect();
    assert!(
        jobs.contains(&"t2"),
        "a background shell stays a side job: {jobs:?}"
    );
}
