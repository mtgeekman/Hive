//! Phase 7b.6 code review: the preview tools' findings in the engine, at the session's own level.

use std::time::Instant;

use hive_protocol::parse;
use serde_json::json;

use super::SiteAnswer;
use super::phase7b6_tests::{call, live, preview};
use super::session::Effect;
use crate::preview_tools::Hosts;

/// The hosts each preview call a step sent carries, in order.
fn hosts_of(effects: &[Effect]) -> Vec<Hosts> {
    effects
        .iter()
        .map(|e| match e {
            Effect::Preview { hosts, .. } => hosts.clone(),
            other => panic!("a preview call: {other:?}"),
        })
        .collect()
}

fn only(hosts: &[&str]) -> Hosts {
    Hosts::Only(hosts.iter().map(|h| (*h).to_owned()).collect())
}

fn turn_ends() -> hive_protocol::Event {
    parse(r#"{"type":"result","subtype":"success","session_id":"s"}"#)
}

fn agent_starts(id: &str, background: bool) -> hive_protocol::Event {
    parse(
        &json!({"type": "system", "subtype": "task_started", "task_id": id,
                "tool_use_id": format!("toolu_{id}"), "task_type": "local_agent",
                "is_backgrounded": background, "description": id})
        .to_string(),
    )
}

/// Review finding 1: a site card is its turn's, as a permission card is (review R4). Once the turn
/// ends (Stop, say) the CLI waits on it no more, so it goes, and nothing it asked can open after.
#[test]
fn rv1_a_site_card_ends_with_its_turn() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    s.on_call(
        call("c1", 2, "navigate", json!({"url": "https://example.com/"})),
        now,
    );
    assert_eq!(s.state.sites.len(), 1);
    s.on_event(turn_ends(), now);
    assert!(s.state.sites.is_empty(), "the card went with its turn");
    assert!(!s.state.needs_you() && !s.slot().blocked);
    assert!(
        s.answer_site("c1", SiteAnswer::Allow).is_err(),
        "an answer after the turn opens nothing"
    );
}

/// Review finding 1, its other side: while a subagent run in the background goes on, a site card
/// may be its, and the CLI still waits on it, so the turn's end leaves it. A pin on the fix's
/// limit: it passed before the fix, and fails if the turn's end clears every card.
#[test]
fn rv1_a_site_card_stays_while_a_background_agent_runs() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    s.on_event(agent_starts("a1", true), now);
    s.on_call(
        call("c1", 2, "navigate", json!({"url": "https://example.com/"})),
        now,
    );
    s.on_event(turn_ends(), now);
    assert_eq!(s.state.sites.len(), 1);
    assert_eq!(
        preview(&s.answer_site("c1", SiteAnswer::Allow).unwrap()).0,
        "c1"
    );
}

/// Review finding 7: allowing a host opens every page waiting on it, not only the card answered.
#[test]
fn rv7_allowing_a_host_opens_every_page_waiting_on_it() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    for (request, id, url) in [
        ("c1", 2, "https://docs.example/a"),
        ("c2", 3, "https://other.example/"),
        ("c3", 4, "https://docs.example/b"),
    ] {
        s.on_call(call(request, id, "navigate", json!({ "url": url })), now);
    }
    assert_eq!(s.state.sites.len(), 3);
    let opened = s.answer_site("c1", SiteAnswer::Allow).unwrap();
    let requests: Vec<&str> = opened
        .iter()
        .map(|e| match e {
            Effect::Preview { request_id, .. } => request_id.as_str(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(requests, ["c1", "c3"]);
    let hosts: Vec<&str> = s.state.sites.iter().map(|c| c.host.as_str()).collect();
    assert_eq!(hosts, ["other.example"], "another host still asks");
    assert!(
        s.answer_site("c3", SiteAnswer::Allow).is_err(),
        "answered with c1"
    );
    // A refusal is the one card's: the next page on that host asks again.
    let refused = s.answer_site("c2", SiteAnswer::Deny).unwrap();
    assert_eq!(refused.len(), 1);
}

/// Review finding 2 (decided 2026-10-28): the card guarded only navigate, so a click, a form or a
/// script could take the page anywhere and the session read it. Every call now carries the hosts
/// its session may act on, which the shell checks in the page itself: this machine's always, and
/// the hosts the user allowed so far.
#[test]
fn rv2_every_call_carries_the_hosts_the_session_may_act_on() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    let shot = s.on_call(call("c1", 2, "screenshot", json!({})), now);
    assert_eq!(hosts_of(&shot), [only(&[])]);
    s.on_call(
        call(
            "c2",
            3,
            "navigate",
            json!({"url": "https://docs.example/a"}),
        ),
        now,
    );
    let opened = s.answer_site("c2", SiteAnswer::Allow).unwrap();
    assert_eq!(hosts_of(&opened), [only(&["docs.example"])]);
    let read = s.on_call(call("c3", 4, "read_page", json!({})), now);
    assert_eq!(hosts_of(&read), [only(&["docs.example"])]);
}

/// Review finding 2, the user's Always allow (decided 2026-10-28): every page waiting opens, the
/// session opens any host with no card from then on, and it stays so when its process ends and
/// another starts (the session's, kept in Hive's settings; the owner sets it on each start).
#[test]
fn rv2_always_allow_opens_every_waiting_page_and_asks_no_more() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    for (request, id, url) in [
        ("c1", 2, "https://docs.example/a"),
        ("c2", 3, "https://other.example/"),
    ] {
        s.on_call(call(request, id, "navigate", json!({ "url": url })), now);
    }
    let opened = s.answer_site("c1", SiteAnswer::Always).unwrap();
    assert_eq!(hosts_of(&opened), [Hosts::Any, Hosts::Any]);
    assert!(s.state.sites.is_empty() && !s.state.needs_you());
    let third = s.on_call(
        call(
            "c3",
            4,
            "navigate",
            json!({"url": "https://third.example/"}),
        ),
        now,
    );
    assert_eq!(preview(&third).0, "c3", "no card");
    s.exited(None, now);
    s.spawned(8, true, now);
    let after = s.on_call(
        call(
            "c4",
            2,
            "navigate",
            json!({"url": "https://fourth.example/"}),
        ),
        now,
    );
    assert_eq!(hosts_of(&after), [Hosts::Any]);
}

/// Review finding 2: Always allow turned off (the right panel's Stop) asks again for a host not
/// allowed this run, and keeps the hosts allowed one by one.
#[test]
fn rv2_any_host_turned_off_asks_again() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    s.on_call(
        call("c1", 2, "navigate", json!({"url": "https://docs.example/"})),
        now,
    );
    s.answer_site("c1", SiteAnswer::Allow).unwrap();
    s.set_any_host(true);
    assert_eq!(
        hosts_of(&s.on_call(call("c2", 3, "console", json!({})), now)),
        [Hosts::Any]
    );
    s.set_any_host(false);
    assert!(
        s.on_call(
            call(
                "c3",
                4,
                "navigate",
                json!({"url": "https://other.example/"})
            ),
            now
        )
        .is_empty(),
        "a card again"
    );
    let docs = s.on_call(
        call(
            "c4",
            5,
            "navigate",
            json!({"url": "https://docs.example/b"}),
        ),
        now,
    );
    assert_eq!(hosts_of(&docs), [only(&["docs.example"])]);
}

/// Review finding 2: which addresses a session's hosts let it act on, read as the browser reads
/// them, and as the page script is handed them.
#[test]
fn rv2_hosts_allow_this_machine_and_what_the_user_allowed() {
    let docs = only(&["docs.example"]);
    assert!(docs.allows("http://localhost:3000/"));
    assert!(docs.allows("http://127.0.0.1:8080/x"));
    assert!(docs.allows("https://docs.example/guide"));
    assert!(!docs.allows("https://evil.example/"));
    assert!(!docs.allows("http://docs.example@evil.example/"));
    // Item 251 as the 7b.25 review left it (decided with the user 2026-11-11): a file is allowed
    // in a folder the session may open, its own project's from its start, and the folders below
    // it; any other asks on a card naming its folder. One on a network share is on its server,
    // allowed as a web host is.
    assert!(!docs.allows("file:///C:/x"));
    assert_eq!(
        docs.refuses("file:///C:/x/y.html"),
        Some("files in c:/x".into())
    );
    let project = Hosts::Only(
        [crate::preview_tools::files_host(std::path::Path::new(
            r"F:\Jobs",
        ))]
        .into(),
    );
    assert!(project.allows(r"F:\jobs\a.html"));
    assert!(project.allows("file:///F:/JOBS/sub/b.html"));
    assert!(!project.allows(r"F:\jobs2\c.html"));
    assert!(!project.allows(r"C:\Users\me\.ssh\id_rsa"));
    assert!(!docs.allows(r"\\nas\jobs\a.html"));
    assert!(only(&["nas"]).allows(r"\\nas\jobs\a.html"));
    assert_eq!(docs.refuses("file://nas/jobs/a.html"), Some("nas".into()));
    // The Claude data directory is closed, whatever the user allowed, Always allow included.
    crate::preview_tools::close_folder(std::path::Path::new(r"Z:\rv2-claude-data"));
    assert!(!Hosts::Any.allows(r"Z:\rv2-claude-data\.credentials.json"));
    assert!(
        !Hosts::Only(
            [crate::preview_tools::files_host(std::path::Path::new(
                r"Z:\"
            ))]
            .into()
        )
        .allows(r"Z:\rv2-claude-data\projects\x.jsonl")
    );
    assert!(Hosts::Any.allows(r"Z:\elsewhere\a.html"));
    assert!(Hosts::Any.allows("https://evil.example/"));
    assert_eq!(docs.listed(), Some(vec!["docs.example"]));
    assert_eq!(Hosts::Any.listed(), None);
}

/// Re-review RR1: the shell checks the page's address as WebView2 holds it, before and after each
/// call, which no script of the page can reach: the host refused, or none.
#[test]
fn rr1_the_shell_refuses_a_page_on_a_host_the_session_may_not_open() {
    let docs = only(&["docs.example"]);
    assert_eq!(
        docs.refuses("https://evil.example/x").as_deref(),
        Some("evil.example")
    );
    assert_eq!(docs.refuses("https://docs.example/x"), None);
    assert_eq!(docs.refuses("http://localhost:3000/"), None);
    assert_eq!(Hosts::Any.refuses("https://evil.example/"), None);
    // An address that is not http or https names no site.
    assert_eq!(docs.refuses("chrome-error://chromewebdata/"), None);
}
