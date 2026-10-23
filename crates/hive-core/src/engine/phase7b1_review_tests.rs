//! Phase 7b.1 review findings on the session engine: an effort read that times out (RV1).

use std::time::{Duration, Instant};

use hive_protocol::{Outbound, parse};

use super::session::{Effect, LiveSession};

fn reads(effects: &[Effect]) -> usize {
    effects
        .iter()
        .filter(|e| {
            matches!(e, Effect::Send(Outbound::Request { request, .. })
                if request.subtype() == "get_settings")
        })
        .count()
}

/// RV1: a get_settings the CLI never answers is forgotten after the request timeout; the read
/// it held must not keep every later read from going.
#[test]
fn rv1_an_effort_read_that_timed_out_does_not_stop_the_next() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    assert_eq!(reads(&s.read_effort(now)), 1);
    let timeout = Duration::from_secs(30);
    s.tick(now + timeout, timeout);
    assert!(s.state.notice.is_some(), "the timeout is said");
    assert_eq!(
        reads(&s.read_effort(now + timeout)),
        1,
        "the next read goes"
    );
    // Rule pin: while one is on its way, a second still waits for it.
    assert_eq!(reads(&s.read_effort(now + timeout)), 0);
}
