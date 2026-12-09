//! Phase 7b.16, item 150: a page the user has ready. A page tool on a page whose host the session
//! may not act on asks on a card and goes on once allowed, so the session need not know the address.

use std::time::Instant;

use serde_json::json;

use super::SiteAnswer;
use super::phase7b6_tests::{call, live, preview, replied};
use super::session::Effect;
use crate::host_server::Outcome;
use crate::preview_tools::PreviewTool;

const PAGE: &str = "https://github.com/settings/tokens/1";

fn refused() -> Outcome {
    Outcome::Refused {
        address: PAGE.to_owned(),
    }
}

/// A session with a `read_page` that the shell has said is on a page it may not act on.
fn asked(now: Instant) -> super::session::LiveSession {
    let (mut s, _) = live(true, now);
    let effects = s.on_event(call("r1", 1, "read_page", json!({})), now);
    assert_eq!(
        preview(&effects).1,
        PreviewTool::ReadPage {
            max_chars: crate::preview_tools::READ_CHARS,
            selector: None,
            offset: 0,
            how: Default::default(),
        }
    );
    s.changed = false;
    let done = s.preview_done("r1", &refused()).unwrap();
    assert!(s.changed, "the card is published");
    assert!(done.is_empty(), "no answer yet: {done:?}");
    s
}

fn text_of(reply: &serde_json::Value) -> String {
    reply["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn a_page_tool_on_a_refused_page_asks_on_a_card_naming_the_page() {
    let s = asked(Instant::now());
    let [card] = s.state.sites.as_slice() else {
        panic!("one card: {:?}", s.state.sites);
    };
    assert_eq!(card.host, "github.com");
    assert_eq!(card.url, PAGE);
    assert!(card.on_page, "it asks about a page already open");
    assert!(s.state.needs_you());
}

#[test]
fn allowed_the_call_goes_on_where_it_was_and_the_host_stays_allowed() {
    let mut s = asked(Instant::now());
    s.changed = false;
    let effects = s.answer_site("r1", SiteAnswer::Allow).unwrap();
    assert!(s.state.sites.is_empty());
    assert!(s.changed);
    let [Effect::Preview { tool, hosts, .. }] = effects.as_slice() else {
        panic!("the same call again: {effects:?}");
    };
    assert_eq!(
        *tool,
        PreviewTool::ReadPage {
            max_chars: crate::preview_tools::READ_CHARS,
            selector: None,
            offset: 0,
            how: Default::default(),
        }
    );
    assert!(hosts.allows(PAGE));
    let done = s
        .preview_done("r1", &Outcome::Text("the page".into()))
        .unwrap();
    assert_eq!(text_of(&replied(&done, "r1")), "the page");
}

#[test]
fn denied_the_session_is_told_and_nothing_is_allowed() {
    let mut s = asked(Instant::now());
    let done = s.answer_site("r1", SiteAnswer::Deny).unwrap();
    let reply = replied(&done, "r1");
    assert_eq!(reply["result"]["isError"], true);
    assert!(text_of(&reply).contains("github.com"), "{reply}");
    assert!(s.state.sites.is_empty());
    assert!(!s.state.needs_you());
}

#[test]
fn a_closed_site_asks_nothing_whatever_reaches_it() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    s.on_event(call("r1", 1, "read_page", json!({})), now);
    let closed = Outcome::Refused {
        address: "https://claude.ai/settings".to_owned(),
    };
    let done = s.preview_done("r1", &closed).unwrap();
    assert!(s.state.sites.is_empty(), "no card could allow it");
    let reply = replied(&done, "r1");
    assert_eq!(reply["result"]["isError"], true);
    assert!(text_of(&reply).contains("closed"), "{reply}");
}

#[test]
fn an_address_with_no_host_is_an_error_and_no_card() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    s.on_event(call("r1", 1, "read_page", json!({})), now);
    let odd = Outcome::Refused {
        address: "about:blank".to_owned(),
    };
    let done = s.preview_done("r1", &odd).unwrap();
    assert!(s.state.sites.is_empty());
    assert_eq!(replied(&done, "r1")["result"]["isError"], true);
}

#[test]
fn a_cancel_or_the_turns_end_takes_the_card_away() {
    let now = Instant::now();
    let mut s = asked(now);
    let cancel = super::phase7b6_tests::mcp(
        "x1",
        json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
               "params": {"requestId": 1}}),
    );
    s.on_event(cancel, now);
    assert!(s.state.sites.is_empty());
    assert!(s.answer_site("r1", SiteAnswer::Allow).is_err());
}

#[test]
fn a_refusal_for_a_call_that_is_not_a_page_tool_is_only_an_error() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    let effects = s.on_event(call("r1", 1, "list_tabs", json!({})), now);
    assert_eq!(preview(&effects).1, PreviewTool::ListTabs);
    let done = s.preview_done("r1", &refused()).unwrap();
    assert!(s.state.sites.is_empty());
    assert_eq!(replied(&done, "r1")["result"]["isError"], true);
}

/// The page can have gone to another host by the time the allowed call runs: that asks too.
#[test]
fn an_allowed_call_that_finds_another_host_asks_again() {
    let mut s = asked(Instant::now());
    s.answer_site("r1", SiteAnswer::Allow).unwrap();
    let moved = Outcome::Refused {
        address: "https://example.com/next".to_owned(),
    };
    let done = s.preview_done("r1", &moved).unwrap();
    assert!(done.is_empty(), "{done:?}");
    assert_eq!(s.state.sites[0].host, "example.com");
    assert!(s.state.sites[0].on_page);
}
