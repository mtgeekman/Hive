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
