//! Phase 7b.4 review findings in the engine: a bridge state that ends Remote Control
//! (policy_disabled) left it shown as on, the process kept from the warm pool and the close dialog
//! warning (RV2); and, from the re-review, a failed bridge, which the 2.1.305 CLI keeps and may
//! connect again (its "reconnected" path), was taken as the end, losing the session's link (RR1).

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
        line["failure_kind"] = json!("auth");
    }
    parse(&line.to_string())
}

/// A session with Remote Control on and connected, its link in hand.
fn connected(now: Instant) -> LiveSession {
    let mut s = LiveSession::new("s", now);
    let effects = s.set_remote(true, None, now);
    let [super::session::Effect::Send(hive_protocol::Outbound::Request { request_id, .. })] =
        effects.as_slice()
    else {
        panic!("{effects:?}")
    };
    s.on_event(
        parse(
            &json!({"type": "control_response", "response": {"subtype": "success", "request_id": request_id,
                    "response": {"session_url": "https://remote-control.localhost/session"}}})
            .to_string(),
        ),
        now,
    );
    s.on_event(bridge("connected", None), now);
    s
}

#[test]
fn rv2_a_bridge_disabled_by_policy_ends_remote_control_and_says_why() {
    let now = Instant::now();
    let mut s = connected(now);
    s.on_event(
        bridge("policy_disabled", Some("your organization turned it off")),
        now,
    );
    assert_eq!(s.state.remote, None);
    assert!(!s.slot().remote, "the warm pool may stop it");
    let notice = s.state.notice.clone().unwrap_or_default();
    assert!(
        notice.contains("your organization turned it off"),
        "{notice}"
    );
}

#[test]
fn rr1_a_failed_bridge_says_why_and_keeps_its_link_until_it_connects_again() {
    let now = Instant::now();
    let mut s = connected(now);
    s.on_event(bridge("failed", Some("OAuth token unavailable")), now);
    let remote = s
        .state
        .remote
        .clone()
        .expect("still on: the CLI may connect again");
    assert_eq!(remote.state, "failed");
    assert_eq!(remote.detail.as_deref(), Some("OAuth token unavailable"));
    assert_eq!(
        remote.url.as_deref(),
        Some("https://remote-control.localhost/session")
    );
    assert!(
        s.state
            .notice
            .clone()
            .unwrap_or_default()
            .contains("OAuth token unavailable")
    );
    s.on_event(bridge("connected", None), now);
    let remote = s.state.remote.clone().unwrap();
    assert_eq!(remote.state, "connected");
    assert_eq!(remote.detail, None);
    assert_eq!(
        remote.url.as_deref(),
        Some("https://remote-control.localhost/session")
    );
}

#[test]
fn rv2_a_policy_stop_with_no_detail_names_its_state() {
    let now = Instant::now();
    let mut s = connected(now);
    s.on_event(bridge("policy_disabled", None), now);
    assert_eq!(s.state.remote, None);
    assert!(
        s.state
            .notice
            .clone()
            .unwrap_or_default()
            .contains("policy_disabled")
    );
}
