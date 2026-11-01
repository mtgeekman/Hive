//! Phase 7b.14's engine items.

use std::time::Instant;

use serde_json::json;

use super::SiteAnswer;
use super::phase7b6_tests::{ask, call, live, preview, replied};
use super::session::Effect;
use crate::preview_tools::{Outcome, PreviewTool};

/// Item 130: a navigate from a tab on a closed site raised a site card, and the shell then refused
/// it, so the user answered for a page that never opened and the grant stayed.
#[test]
fn a_navigate_the_shell_will_refuse_raises_no_card_and_grants_nothing() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    let url = "https://example.com/";
    let asked = s.on_event(call("c1", 2, "navigate", json!({ "url": url })), now);
    let (id, tool) = preview(&asked);
    assert_eq!(tool, PreviewTool::MayLeave);
    assert!(s.state.sites.is_empty());
    let why = "That tab holds a page on claude.ai.";
    let done = s.preview_done(&id, &Outcome::Error(why.into())).unwrap();
    assert!(s.state.sites.is_empty());
    assert_eq!(replied(&done, "c1")["result"]["isError"], json!(true));
    assert!(replied(&done, "c1").to_string().contains(why));
    // Nothing was allowed: a later visit from another tab still asks.
    let again = s.on_call(call("c2", 3, "open_tab", json!({ "url": url })), now);
    assert!(again.is_empty());
    assert_eq!(s.state.sites.len(), 1);
}

#[test]
fn a_navigate_the_shell_will_let_go_raises_the_card_then_opens_the_page() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    let url = "https://example.com/";
    let asked = s.on_event(
        call("c1", 2, "navigate", json!({ "url": url, "tab": 4 })),
        now,
    );
    let (id, _) = preview(&asked);
    assert!(
        s.preview_done(&id, &Outcome::Text("ok".into()))
            .unwrap()
            .is_empty()
    );
    assert_eq!(s.state.sites.len(), 1);
    let opened = s.answer_site("c1", SiteAnswer::Allow).unwrap();
    let [Effect::Preview { tab, tool, .. }] = opened.as_slice() else {
        panic!("{opened:?}")
    };
    assert_eq!(*tab, Some(4));
    assert_eq!(*tool, PreviewTool::Navigate { url: url.into() });
}

/// A host allowed while the check was on its way needs no card.
#[test]
fn a_host_allowed_during_the_check_opens_with_no_card() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    let url = "https://example.com/";
    let (first, _) = preview(&s.on_event(call("c1", 2, "navigate", json!({ "url": url })), now));
    let (second, _) = preview(&s.on_event(call("c2", 3, "navigate", json!({ "url": url })), now));
    s.preview_done(&first, &Outcome::Text("ok".into())).unwrap();
    s.answer_site("c1", SiteAnswer::Allow).unwrap();
    let opened = s
        .preview_done(&second, &Outcome::Text("ok".into()))
        .unwrap();
    assert!(matches!(
        opened.as_slice(),
        [Effect::Preview {
            tool: PreviewTool::Navigate { .. },
            ..
        }]
    ));
    assert!(s.state.sites.is_empty());
}

/// A cancel or the process's end drops a check on its way; its late answer is not taken.
#[test]
fn a_cancel_drops_a_check_on_its_way() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    let url = "https://example.com/";
    let (id, _) = preview(&s.on_event(call("c1", 2, "navigate", json!({ "url": url })), now));
    let cancel = super::phase7b6_tests::mcp(
        "c9",
        json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
               "params": {"requestId": 2}}),
    );
    s.on_event(cancel, now);
    assert!(s.preview_done(&id, &Outcome::Text("ok".into())).is_err());
    assert!(s.state.sites.is_empty());
}

/// 7b.14 re-review 4: open_tab at the cap asks no card either.
#[test]
fn an_open_tab_the_shell_will_refuse_raises_no_card() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    let asked = s.on_event(
        call(
            "c1",
            2,
            "open_tab",
            json!({ "url": "https://example.com/" }),
        ),
        now,
    );
    let (id, tool) = preview(&asked);
    assert_eq!(tool, PreviewTool::MayOpen);
    let done = s
        .preview_done(&id, &Outcome::Error("at the cap".into()))
        .unwrap();
    assert!(s.state.sites.is_empty());
    assert_eq!(replied(&done, "c1")["result"]["isError"], json!(true));
}

/// A host allowed needs no check.
#[test]
fn only_a_call_to_a_host_not_allowed_is_checked() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    let on_this_machine = s.on_event(
        call(
            "c1",
            2,
            "navigate",
            json!({ "url": "http://localhost:1420/" }),
        ),
        now,
    );
    assert!(matches!(
        preview(&on_this_machine).1,
        PreviewTool::Navigate { .. }
    ));
    let opened = s.on_call(
        call(
            "c2",
            3,
            "open_tab",
            json!({ "url": "https://example.com/" }),
        ),
        now,
    );
    assert!(opened.is_empty());
    assert_eq!(s.state.sites.len(), 1);
}

/// 7b.14 review 1: the processes a batch file started are Hive's own; a `claude.exe`'s need no look.
#[test]
fn own_pids_looks_below_a_batch_file_only() {
    use std::collections::HashSet;
    use std::ffi::OsStr;

    let started: HashSet<u32> = [5].into();
    let children = |roots: &[u32]| {
        assert_eq!(roots, [5]);
        vec![6]
    };
    let own = |program: &str| super::own_pids_with(started.clone(), OsStr::new(program), children);
    assert_eq!(own("x/claude.cmd"), [5, 6].into());
    assert_eq!(own("x/claude.BAT"), [5, 6].into());
    assert_eq!(own("claude.exe"), started);
    assert_eq!(own("claude"), started);
}

/// Item 124: how long a card waited on the user, which history does not record.
#[test]
fn a_decision_says_how_long_its_card_waited() {
    let now = Instant::now();
    let mut s = super::session::LiveSession::new("s", now);
    s.on_event(ask("r1", "Bash", "stdio"), now);
    assert_eq!(s.state.cards.len(), 1);
    s.state.cards[0].since_ms -= 5_000;
    s.answer("r1", super::Choice::Allow, now).unwrap();
    let waited = s.state.decisions[0].waited_ms;
    assert!((5_000..60_000).contains(&waited), "{waited}");
}
