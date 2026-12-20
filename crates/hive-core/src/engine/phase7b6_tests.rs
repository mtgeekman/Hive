//! Phase 7b.6 in the engine (item 34): the preview tools' server over the control channel, as
//! p36 recorded it on 2.1.311. `initialize` names it; the handshake and the tool list are answered
//! at once; the CLI's asks for its tools are allowed with no card; a call goes to the shell and its
//! outcome comes back as the call's result; a page on a host that is not this machine's waits on
//! a site card, once per host for the process's run; a cancel drops what it names; the process's
//! end clears it all.

use std::time::Instant;

use hive_protocol::{Answer, AnswerBody, Event, Outbound, PermissionAnswer, parse};
use serde_json::{Value, json};

use super::SiteAnswer;
use super::session::{Effect, LiveSession};
use crate::preview_tools::{Outcome, PreviewTool, SERVER};

pub(super) fn mcp(request_id: &str, message: Value) -> Event {
    parse(
        &json!({"type": "control_request", "request_id": request_id,
                "request": {"subtype": "mcp_message", "server_name": SERVER, "message": message}})
        .to_string(),
    )
}

pub(super) fn call(request_id: &str, id: u64, name: &str, arguments: Value) -> Event {
    mcp(
        request_id,
        json!({"method": "tools/call", "jsonrpc": "2.0", "id": id,
               "params": {"name": name, "arguments": arguments,
                          "_meta": {"claudecode/toolUseId": "toolu_1", "progressToken": id}}}),
    )
}

/// The permission ask p36 recorded for one of the server's tools.
pub(super) fn ask(request_id: &str, tool: &str, source: &str) -> Event {
    parse(
        &json!({"type": "control_request", "request_id": request_id, "request": {
            "subtype": "can_use_tool", "tool_name": format!("mcp__{SERVER}__{tool}"),
            "mcp_server": {"name": SERVER, "source": source}, "display_name": "Navigate",
            "input": {"url": "http://localhost:5173/"}, "tool_use_id": "toolu_1",
            "permission_suggestions": [{"type": "addRules", "rules": [{"toolName": "x"}],
                                        "behavior": "allow", "destination": "localSettings"}]}})
        .to_string(),
    )
}

/// The one answer a step sent: its request id and body.
pub(super) fn answered(effects: &[Effect]) -> (String, AnswerBody) {
    match effects {
        [Effect::Send(Outbound::Answer(Answer { request_id, body }))] => {
            (request_id.clone(), body.clone())
        }
        other => panic!("one answer: {other:?}"),
    }
}

/// The one JSON-RPC reply a step sent, under the request id it answered.
pub(super) fn replied(effects: &[Effect], request_id: &str) -> Value {
    match answered(effects) {
        (id, AnswerBody::Mcp(reply)) if id == request_id => reply,
        other => panic!("an mcp reply to {request_id}: {other:?}"),
    }
}

/// A call, with the shell saying yes to the check on a navigate's tab (item 130), which these
/// tests are not about.
impl LiveSession {
    pub(super) fn on_call(&mut self, event: Event, now: Instant) -> Vec<Effect> {
        let effects = self.on_event(event, now);
        match effects.as_slice() {
            [
                Effect::Preview {
                    request_id,
                    tool: PreviewTool::MayLeave | PreviewTool::MayOpen,
                    ..
                },
            ] => self
                .preview_done(request_id, &Outcome::Text("It may be left.".into()))
                .unwrap(),
            _ => effects,
        }
    }
}

pub(super) fn preview(effects: &[Effect]) -> (String, PreviewTool) {
    match effects {
        [
            Effect::Preview {
                request_id, tool, ..
            },
        ] => (request_id.clone(), tool.clone()),
        other => panic!("one preview call: {other:?}"),
    }
}

pub(super) fn live(hosted: bool, now: Instant) -> (LiveSession, Value) {
    let mut s = LiveSession::new("s", now);
    let sent = match s.spawned(7, hosted, now).as_slice() {
        [Effect::Send(request @ Outbound::Request { .. })] => request.to_value(),
        other => panic!("{other:?}"),
    };
    (s, sent)
}

#[test]
fn initialize_names_the_server_only_when_hive_serves_it() {
    let now = Instant::now();
    let (_, hosted) = live(true, now);
    assert_eq!(hosted["request"]["sdkMcpServers"], json!([SERVER]));
    let (_, plain) = live(false, now);
    assert_eq!(plain["request"].get("sdkMcpServers"), None);
}

/// 2026-12-20 (p56 on 2.1.353: `--tools` leaves an SDK server's tools to the model): a Claude
/// agent names its message for its parent in initialize, whatever its tools, and its request for
/// it asks no card; a session that is no agent names none and is asked as for any tool.
#[test]
fn a_claude_agent_is_served_its_message_for_its_parent() {
    let now = Instant::now();
    let mut s = LiveSession::new("a", now);
    s.is_agent = true;
    s.agent_server = true;
    let sent = match s.spawned(7, false, now).as_slice() {
        [Effect::Send(request @ Outbound::Request { .. })] => request.to_value(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        sent["request"]["sdkMcpServers"],
        json!([crate::agent_tools::SERVER])
    );
    let ask_parent = |request_id: &str| {
        parse(
            &json!({"type": "control_request", "request_id": request_id, "request": {
                "subtype": "can_use_tool", "tool_name": "mcp__hive-agent__message_parent",
                "mcp_server": {"name": crate::agent_tools::SERVER, "source": "sdk"},
                "display_name": "message_parent", "input": {"text": "hi"}, "tool_use_id": "toolu_9"}})
            .to_string(),
        )
    };
    match answered(&s.on_event(ask_parent("p1"), now)) {
        (id, AnswerBody::Permission(PermissionAnswer::Allow { .. })) => assert_eq!(id, "p1"),
        other => panic!("{other:?}"),
    }
    assert!(s.state.cards.is_empty());
    // As 2.1.353 asks it under --tools Read,Glob,Grep (p56, after review): answered the same.
    let recorded = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/cli-2.1.353/stream/p56-local-agent-tool.jsonl"),
    )
    .unwrap();
    let asked = recorded
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .find(|r| r["msg"]["request"]["subtype"] == "can_use_tool")
        .expect("p56 asks for message_parent");
    match answered(&s.on_event(parse(&asked["msg"].to_string()), now)) {
        (_, AnswerBody::Permission(PermissionAnswer::Allow { .. })) => {}
        other => panic!("{other:?}"),
    }
    assert!(
        s.state.cards.is_empty(),
        "the recorded request asks no card"
    );
    let mut plain = LiveSession::new("s", now);
    let _ = plain.spawned(7, false, now);
    assert!(plain.on_event(ask_parent("p2"), now).is_empty());
    assert_eq!(plain.state.cards.len(), 1, "no agent: asked as any tool");
}

#[test]
fn the_handshake_and_the_tool_list_are_answered_at_once() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    let init = s.on_event(
        mcp(
            "m1",
            json!({"method": "initialize", "jsonrpc": "2.0", "id": 0,
                   "params": {"protocolVersion": "2025-11-25", "capabilities": {}}}),
        ),
        now,
    );
    let init = replied(&init, "m1");
    assert_eq!(init["result"]["serverInfo"]["name"], SERVER);
    let note = s.on_event(
        mcp(
            "m2",
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        ),
        now,
    );
    assert_eq!(
        replied(&note, "m2"),
        json!({"jsonrpc": "2.0", "result": {}})
    );
    let list = s.on_event(
        mcp(
            "m3",
            json!({"method": "tools/list", "jsonrpc": "2.0", "id": 1}),
        ),
        now,
    );
    assert_eq!(
        replied(&list, "m3")["result"]["tools"]
            .as_array()
            .unwrap()
            .len(),
        // Seven since 7b.6; eleven since 7b.8 added the tab tools (item 52); twelve since 7b.37
        // added viewport.
        12
    );
    assert!(s.state.cards.is_empty() && s.state.sites.is_empty());
}

#[test]
fn hives_own_tools_are_allowed_with_no_card_and_a_same_named_server_elsewhere_still_asks() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    let effects = s.on_event(ask("p1", "navigate", "sdk"), now);
    match answered(&effects) {
        (id, AnswerBody::Permission(PermissionAnswer::Allow { updated_input })) => {
            assert_eq!(id, "p1");
            assert_eq!(updated_input, json!({"url": "http://localhost:5173/"}));
        }
        other => panic!("{other:?}"),
    }
    assert!(s.state.cards.is_empty());
    assert!(s.on_event(ask("p2", "navigate", "stdio"), now).is_empty());
    assert_eq!(
        s.state.cards.len(),
        1,
        "a user's own server asks as any tool does"
    );
}

#[test]
fn a_call_goes_to_the_shell_and_its_outcome_comes_back_once() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    let effects = s.on_call(
        call(
            "c1",
            2,
            "navigate",
            json!({"url": "http://localhost:5173/"}),
        ),
        now,
    );
    assert_eq!(
        preview(&effects),
        (
            "c1".into(),
            PreviewTool::Navigate {
                url: "http://localhost:5173/".into()
            }
        )
    );
    let done = s
        .preview_done("c1", &Outcome::Text("Loaded (title: Marigold)".into()))
        .unwrap();
    let reply = replied(&done, "c1");
    assert_eq!(reply["id"], 2, "under the call's own JSON-RPC id");
    assert_eq!(
        reply["result"]["content"][0]["text"],
        "Loaded (title: Marigold)"
    );
    assert!(
        s.preview_done("c1", &Outcome::Text("again".into()))
            .is_err()
    );

    let shot = s.on_call(call("c2", 3, "screenshot", json!({})), now);
    assert_eq!(preview(&shot).1, PreviewTool::Screenshot);
    let image = s
        .preview_done(
            "c2",
            &Outcome::Image {
                png_base64: "iVBO".into(),
                text: "the page".into(),
            },
        )
        .unwrap();
    assert_eq!(
        replied(&image, "c2")["result"]["content"][0]["type"],
        "image"
    );
}

#[test]
fn a_call_whose_arguments_do_not_read_is_answered_with_why_and_reaches_no_shell() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    let effects = s.on_call(
        // A file opens since item 251; another scheme is still refused.
        call("c1", 2, "navigate", json!({"url": "ftp://files.example/x"})),
        now,
    );
    let reply = replied(&effects, "c1");
    assert_eq!(reply["result"]["isError"], true);
}

#[test]
fn another_host_waits_on_a_site_card_once_for_the_run() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    let url = "https://docs.example.com/guide";
    assert!(
        s.on_call(call("c1", 2, "navigate", json!({ "url": url })), now)
            .is_empty()
    );
    assert_eq!(s.state.sites.len(), 1);
    assert_eq!(s.state.sites[0].host, "docs.example.com");
    assert_eq!(s.state.sites[0].url, url);
    assert!(s.state.needs_you(), "the taskbar and the tile say so");
    assert!(s.slot().blocked, "the warm pool keeps it");

    let opened = s.answer_site("c1", SiteAnswer::Allow).unwrap();
    assert_eq!(preview(&opened).0, "c1");
    assert!(s.state.sites.is_empty() && !s.state.needs_you());
    s.preview_done("c1", &Outcome::Text("Loaded".into()))
        .unwrap();

    // The same host again, another page: no card.
    let again = s.on_call(
        call(
            "c2",
            3,
            "navigate",
            json!({"url": "https://docs.example.com:443/api"}),
        ),
        now,
    );
    assert_eq!(preview(&again).0, "c2");
    // A local page never asks.
    let local = s.on_call(
        call(
            "c3",
            4,
            "navigate",
            json!({"url": "http://127.0.0.1:8080/"}),
        ),
        now,
    );
    assert_eq!(preview(&local).0, "c3");
    assert!(
        s.answer_site("c1", SiteAnswer::Allow).is_err(),
        "answered already"
    );
}

/// Phase 7b.8 (item 52): open_tab to another host asks as navigate does, and a call's tab
/// reaches the shell with it, after the card too.
#[test]
fn open_tab_to_another_host_waits_on_a_site_card_and_a_calls_tab_goes_with_it() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    let url = "https://docs.example.com/guide";
    assert!(
        s.on_call(call("c1", 2, "open_tab", json!({ "url": url })), now)
            .is_empty()
    );
    assert_eq!(s.state.sites.len(), 1);
    let opened = s.answer_site("c1", SiteAnswer::Allow).unwrap();
    assert_eq!(
        preview(&opened),
        ("c1".into(), PreviewTool::OpenTab { url: url.into() })
    );

    let shot = s.on_call(call("c2", 3, "screenshot", json!({"tab": 4})), now);
    let [Effect::Preview { tab, tool, .. }] = shot.as_slice() else {
        panic!("one preview call: {shot:?}")
    };
    assert_eq!((*tab, tool), (Some(4), &PreviewTool::Screenshot));
    // A navigate that waited on a card keeps its tab.
    let other = "https://other.example.net/";
    s.on_call(
        call("c3", 4, "navigate", json!({"url": other, "tab": 2})),
        now,
    );
    let after = s.answer_site("c3", SiteAnswer::Allow).unwrap();
    let [Effect::Preview { tab, .. }] = after.as_slice() else {
        panic!("one preview call: {after:?}")
    };
    assert_eq!(*tab, Some(2));
}

#[test]
fn a_refused_site_tells_the_session_and_allows_nothing() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    s.on_call(
        call("c1", 2, "navigate", json!({"url": "https://example.com/"})),
        now,
    );
    let refused = s.answer_site("c1", SiteAnswer::Deny).unwrap();
    let reply = replied(&refused, "c1");
    assert_eq!(reply["result"]["isError"], true);
    assert_eq!(
        reply["result"]["content"][0]["text"],
        "The user did not allow the preview to open example.com."
    );
    assert!(s.state.sites.is_empty());
    assert!(
        s.on_call(
            call("c2", 3, "navigate", json!({"url": "https://example.com/"})),
            now
        )
        .is_empty(),
        "asks again"
    );
    assert_eq!(s.state.sites.len(), 1);
}

#[test]
fn a_cancel_drops_the_card_or_the_call_it_names() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    s.on_call(
        call("c1", 2, "navigate", json!({"url": "https://example.com/"})),
        now,
    );
    s.on_call(call("c2", 3, "screenshot", json!({})), now);
    let cancel = |id: u64| {
        mcp(
            "n1",
            json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
                   "params": {"requestId": id, "reason": "The operation was aborted"}}),
        )
    };
    let effects = s.on_event(cancel(2), now);
    assert_eq!(
        replied(&effects, "n1"),
        json!({"jsonrpc": "2.0", "result": {}})
    );
    assert!(s.state.sites.is_empty(), "the card is gone");
    assert!(s.answer_site("c1", SiteAnswer::Allow).is_err());
    s.on_event(cancel(3), now);
    assert!(
        s.preview_done("c2", &Outcome::Text("late".into())).is_err(),
        "a late outcome is not sent"
    );
}

#[test]
fn the_process_ending_clears_the_cards_the_calls_and_the_hosts_allowed() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    s.on_call(
        call("c1", 2, "navigate", json!({"url": "https://a.example/"})),
        now,
    );
    s.answer_site("c1", SiteAnswer::Allow).unwrap();
    s.on_call(
        call("c2", 3, "navigate", json!({"url": "https://b.example/"})),
        now,
    );
    s.exited(None, now);
    assert!(s.state.sites.is_empty());
    assert!(s.preview_done("c1", &Outcome::Text("late".into())).is_err());
    let (_, _) = (s.spawned(8, true, now), ());
    assert!(
        s.on_call(
            call("c3", 2, "navigate", json!({"url": "https://a.example/"})),
            now
        )
        .is_empty(),
        "the next process asks again"
    );
}

#[test]
fn a_message_for_a_server_hive_does_not_serve_is_refused() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    let line = json!({"type": "control_request", "request_id": "x1", "request": {
        "subtype": "mcp_message", "server_name": "someone-else",
        "message": {"jsonrpc": "2.0", "id": 0, "method": "tools/list"}}});
    let effects = s.on_event(parse(&line.to_string()), now);
    match answered(&effects) {
        (id, AnswerBody::Error(why)) => {
            assert_eq!(id, "x1");
            assert!(why.contains("someone-else"), "{why}");
        }
        other => panic!("{other:?}"),
    }
}
