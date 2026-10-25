//! Phase 7b.4 review findings in the engine: a bridge state that ends Remote Control (failed,
//! policy_disabled, both in the 2.1.305 CLI with a detail saying why) left it shown as on, the
//! process kept from the warm pool and the close dialog warning (RV2).

use std::time::Instant;

use hive_protocol::parse;
use serde_json::json;

use super::session::LiveSession;

fn bridge(state: &str, detail: Option<&str>) -> hive_protocol::Event {
    let mut line = json!({"type": "system", "subtype": "bridge_state", "state": state, "bridge_epoch": 1,
                          "uuid": "u", "session_id": "s"});
    if let Some(detail) = detail {
        line["detail"] = json!(detail);
    }
    if state == "failed" {
        line["failure_kind"] = json!("terminal");
    }
    parse(&line.to_string())
}

#[test]
fn rv2_a_bridge_that_failed_or_is_disabled_by_policy_ends_remote_control_and_says_why() {
    let now = Instant::now();
    for (state, detail) in [
        ("failed", "the bridge closed"),
        ("policy_disabled", "your organization turned it off"),
    ] {
        let mut s = LiveSession::new("s", now);
        s.on_event(bridge("connected", None), now);
        assert!(s.state.remote.is_some());
        s.on_event(bridge(state, Some(detail)), now);
        assert_eq!(s.state.remote, None, "{state}");
        assert!(!s.slot().remote, "{state}: the warm pool may stop it");
        let notice = s.state.notice.clone().unwrap_or_default();
        assert!(notice.contains(detail), "{state}: {notice}");
        // Back on if the CLI connects again.
        s.on_event(bridge("connected", None), now);
        assert_eq!(
            s.state.remote.as_ref().map(|r| r.state.as_str()),
            Some("connected")
        );
    }
}

#[test]
fn rv2_a_failure_with_no_detail_names_its_state() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.on_event(bridge("ready", None), now);
    s.on_event(bridge("failed", None), now);
    assert_eq!(s.state.remote, None);
    assert!(
        s.state
            .notice
            .clone()
            .unwrap_or_default()
            .contains("failed")
    );
}
