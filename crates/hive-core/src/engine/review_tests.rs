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

/// Review R1: the CLI's `total_cost_usd` is the process's running total (p24 recorded 0.00116,
/// 0.00146, 0.00172 over three turns; p17 repeats the total on a turn with no usage), so spend is
/// the last total of each process, summed over the processes this run.
#[test]
fn r1_spend_is_each_processs_running_total() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    for total in [0.00116154, 0.00145715, 0.0017213] {
        s.on_event(result(total), now);
    }
    assert!(
        (s.state.spend_usd - 0.0017213).abs() < 1e-12,
        "{}",
        s.state.spend_usd
    );
    // The process ends; the next one starts its own total from zero.
    s.exited(Some(&exit()), now);
    s.spawned(2, now);
    s.on_event(result(0.001), now);
    assert!(
        (s.state.spend_usd - 0.0027213).abs() < 1e-12,
        "{}",
        s.state.spend_usd
    );
    // A result with no cost leaves the spend as it was.
    s.on_event(parse(r#"{"type":"result","subtype":"success"}"#), now);
    assert!(
        (s.state.spend_usd - 0.0027213).abs() < 1e-12,
        "{}",
        s.state.spend_usd
    );
    // A process that ends before any result adds nothing, and the next one's total is its own.
    s.exited(Some(&exit()), now);
    s.spawned(3, now);
    s.exited(Some(&exit()), now);
    s.spawned(4, now);
    s.on_event(result(0.0005), now);
    assert!(
        (s.state.spend_usd - 0.0032213).abs() < 1e-12,
        "{}",
        s.state.spend_usd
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
