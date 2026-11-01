//! Phase 7b.4 in the engine: Remote Control on a live session (probe p35, 2.1.305). Turned on, it
//! shows as starting, then as the CLI's bridge says (ready, connected) with the session's link;
//! a failed turn-on leaves it off, and an unanswered one until the bridge or its late reply speaks; turned off, it goes once the CLI agrees, and it
//! ends with the process. The warm pool never stops a process with it on. A turn started from the
//! other device runs as any turn does.

use std::time::{Duration, Instant};

use hive_protocol::parse;
use serde_json::{Value, json};

use super::Turn;
use super::session::{Effect, LiveSession};

/// Asks for Remote Control on or off and returns the request's id and body.
fn asked(s: &mut LiveSession, enabled: bool, now: Instant) -> (String, Value) {
    let name = enabled.then(|| "atlas: the rail".to_owned());
    match s.set_remote(enabled, name, now).as_slice() {
        [Effect::Send(sent @ hive_protocol::Outbound::Request { request_id, .. })] => {
            (request_id.clone(), sent.to_value()["request"].clone())
        }
        other => panic!("{other:?}"),
    }
}

fn reply(id: &str, response: Value) -> hive_protocol::Event {
    let mut response = response;
    response["request_id"] = json!(id);
    parse(&json!({"type": "control_response", "response": response}).to_string())
}

fn bridge(state: &str) -> hive_protocol::Event {
    parse(
        &json!({"type": "system", "subtype": "bridge_state", "state": state, "bridge_epoch": 1,
                  "uuid": "u", "session_id": "s"})
        .to_string(),
    )
}

/// The reply p35 recorded to turning it on, sanitized.
fn linked(id: &str) -> hive_protocol::Event {
    reply(
        id,
        json!({"subtype": "success", "response": {
            "session_url": "https://example.invalid/remote-control", "connect_url": "https://example.invalid/remote-control",
            "environment_id": "", "bridge_epoch": 1, "bridge_session_id": "remote-control-REDACTED"}}),
    )
}

fn state(s: &LiveSession) -> Option<(String, Option<String>)> {
    s.state
        .remote
        .as_ref()
        .map(|r| (r.state.clone(), r.url.clone()))
}

const LINK: &str = "https://example.invalid/remote-control";

#[test]
fn turned_on_it_starts_then_says_what_the_bridge_says_with_the_link() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    assert_eq!(state(&s), Some(("starting".into(), None)));
    // As p35 has it: the bridge is ready before the reply comes.
    s.on_event(bridge("ready"), now);
    assert_eq!(state(&s), Some(("ready".into(), None)));
    s.on_event(linked(&id), now);
    assert_eq!(state(&s), Some(("ready".into(), Some(LINK.into()))));
    s.on_event(bridge("connected"), now);
    assert_eq!(state(&s), Some(("connected".into(), Some(LINK.into()))));
    assert!(s.slot().remote, "the warm pool keeps it");
}

/// Item 75: a late word from the bridge does not turn it back on in Hive's eyes.
#[test]
fn a_bridge_word_after_a_turn_off_is_ignored_and_a_new_turn_on_hears_them_again() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.on_event(linked(&id), now);
    let (off, _) = asked(&mut s, false, now);
    s.on_event(
        reply(&off, json!({"subtype": "success", "response": {}})),
        now,
    );
    assert_eq!(state(&s), None);
    s.on_event(bridge("disconnected"), now);
    assert_eq!(state(&s), None, "a late word");
    assert!(!s.slot().remote, "the warm pool is free to stop it");
    let (again, _) = asked(&mut s, true, now);
    s.on_event(bridge("ready"), now);
    assert_eq!(state(&s), Some(("ready".into(), None)));
    s.on_event(linked(&again), now);
    assert_eq!(state(&s), Some(("ready".into(), Some(LINK.into()))));
}

/// Review finding 3: a turn-on that failed is as off as one turned off.
#[test]
fn a_bridge_word_after_a_failed_turn_on_is_ignored() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.on_event(reply(&id, json!({"subtype": "error", "error": "no"})), now);
    assert_eq!(state(&s), None);
    s.on_event(bridge("ready"), now);
    assert_eq!(state(&s), None, "a late word");
    assert!(!s.slot().remote);
}

/// Review finding 4: nor does a late word that it ended say so, once it is off.
#[test]
fn a_late_end_word_after_a_turn_off_says_nothing() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.on_event(linked(&id), now);
    let (off, _) = asked(&mut s, false, now);
    s.on_event(
        reply(&off, json!({"subtype": "success", "response": {}})),
        now,
    );
    s.on_event(bridge("policy_disabled"), now);
    assert_eq!(s.state.notice, None);
}

/// Re-review 1: an unanswered turn-on may yet be one, so its bridge's word still counts.
#[test]
fn a_bridge_word_after_an_unanswered_turn_on_still_shows() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    asked(&mut s, true, now);
    s.tick(now + Duration::from_secs(60), Duration::from_secs(30));
    assert_eq!(state(&s), None);
    s.on_event(bridge("connected"), now);
    assert_eq!(state(&s), Some(("connected".into(), None)));
    assert!(s.slot().remote, "the warm pool keeps it");
}

/// Item 90: the bridge has spoken, so the CLI heard the turn-on: at the timeout it is still on.
#[test]
fn a_turn_on_with_no_reply_stays_on_once_the_bridge_has_spoken() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    asked(&mut s, true, now);
    s.on_event(bridge("connected"), now);
    s.tick(now + Duration::from_secs(60), Duration::from_secs(30));
    assert_eq!(state(&s), Some(("connected".into(), None)));
    assert!(s.slot().remote, "the warm pool keeps it");
    assert!(
        s.state
            .notice
            .as_deref()
            .unwrap_or("")
            .contains("did not answer"),
        "the link it has not brought is why it says so: {:?}",
        s.state.notice
    );
}

/// Item 90: nor does the timeout end what a later reply can say.
#[test]
fn a_late_reply_to_a_turn_on_brings_its_link_whether_or_not_the_bridge_spoke() {
    let now = Instant::now();
    let later = now + Duration::from_secs(60);
    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.on_event(bridge("ready"), now);
    s.tick(later, Duration::from_secs(30));
    s.on_event(linked(&id), later);
    assert_eq!(state(&s), Some(("ready".into(), Some(LINK.into()))));

    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.tick(later, Duration::from_secs(30));
    assert_eq!(state(&s), None, "starting, it reads as off at the timeout");
    s.on_event(linked(&id), later);
    assert_eq!(state(&s), Some(("ready".into(), Some(LINK.into()))));
    assert!(s.slot().remote);
}

/// Review 6: the reply has come, so the notice that it had not goes.
#[test]
fn a_late_reply_takes_away_the_notice_that_it_had_not_come() {
    let now = Instant::now();
    let later = now + Duration::from_secs(60);
    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.tick(later, Duration::from_secs(30));
    assert!(
        s.state
            .notice
            .as_deref()
            .unwrap_or("")
            .contains("did not answer")
    );
    s.on_event(linked(&id), later);
    assert_eq!(s.state.notice, None);
}

/// Re-review 2: a turn-off with no answer stays on, saying so, and the older turn-on's late reply is
/// no answer to it.
#[test]
fn a_late_turn_ons_reply_leaves_the_notice_of_a_turn_off_with_no_answer() {
    let now = Instant::now();
    let timeout = Duration::from_secs(30);
    let (mid, later) = (now + Duration::from_secs(31), now + Duration::from_secs(62));
    let mut s = LiveSession::new("s", now);
    let (on, _) = asked(&mut s, true, now);
    s.on_event(bridge("connected"), now);
    s.tick(mid, timeout);
    let (off, _) = asked(&mut s, false, mid);
    s.tick(later, timeout);
    let said = s.state.notice.clone().unwrap();
    assert!(said.contains("did not answer"), "{said}");
    s.on_event(linked(&on), later);
    assert_eq!(s.state.notice.as_deref(), Some(said.as_str()));
    s.on_event(
        reply(&off, json!({"subtype": "success", "response": {}})),
        later,
    );
    assert_eq!(s.state.notice, None, "its own reply takes it away");
    assert_eq!(state(&s), None);
}

/// Third round 1: a turn-off answered at once is a newer answer: the row reads off, and the notice
/// that the turn-on had none goes with it.
#[test]
fn a_newer_answer_takes_away_the_notice_of_an_older_request() {
    let now = Instant::now();
    let later = now + Duration::from_secs(60);
    let mut s = LiveSession::new("s", now);
    asked(&mut s, true, now);
    s.on_event(bridge("connected"), now);
    s.tick(later, Duration::from_secs(30));
    assert!(s.state.notice.is_some());
    let (off, _) = asked(&mut s, false, later);
    s.on_event(
        reply(&off, json!({"subtype": "success", "response": {}})),
        later,
    );
    assert_eq!(state(&s), None);
    assert_eq!(s.state.notice, None);
}

/// Third round 2: two that expire in one tick: the notice is the newer's, whatever order the map
/// gives them, so the older's late reply leaves it. A map's order differs by the map, hence the runs.
#[test]
fn of_two_that_expire_together_the_notice_is_the_newers() {
    let now = Instant::now();
    let later = now + Duration::from_secs(60);
    for _ in 0..64 {
        let mut s = LiveSession::new("s", now);
        let (on, _) = asked(&mut s, true, now);
        s.on_event(bridge("connected"), now);
        let (off, _) = asked(&mut s, false, now);
        s.tick(later, Duration::from_secs(30));
        s.on_event(linked(&on), later);
        assert!(s.state.notice.is_some(), "the turn-off still has no answer");
        s.on_event(
            reply(&off, json!({"subtype": "success", "response": {}})),
            later,
        );
        assert_eq!(s.state.notice, None);
    }
}

/// Third round 2: the first of three, all unanswered, ends nothing the later two said.
#[test]
fn the_oldest_of_three_ends_no_notice_of_a_newer_one() {
    let now = Instant::now();
    let timeout = Duration::from_secs(30);
    let at = |secs| now + Duration::from_secs(secs);
    let mut s = LiveSession::new("s", now);
    let (first, _) = asked(&mut s, true, now);
    s.tick(at(31), timeout);
    let (off, _) = asked(&mut s, false, at(31));
    s.tick(at(62), timeout);
    let (last, _) = asked(&mut s, true, at(62));
    s.tick(at(93), timeout);
    s.on_event(linked(&first), at(93));
    assert!(s.state.notice.is_some());
    s.on_event(
        reply(&off, json!({"subtype": "success", "response": {}})),
        at(93),
    );
    assert!(s.state.notice.is_some());
    s.on_event(linked(&last), at(93));
    assert_eq!(s.state.notice, None);
}

/// Review 6: a notice that has come since is another's, and stays.
#[test]
fn a_late_reply_leaves_a_newer_notice_alone() {
    let now = Instant::now();
    let later = now + Duration::from_secs(60);
    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.tick(later, Duration::from_secs(30));
    s.state.notice = Some("something newer".into());
    s.on_event(linked(&id), later);
    assert_eq!(s.state.notice.as_deref(), Some("something newer"));
}

/// Review 6: nor does its reply take away what another request's timeout said.
#[test]
fn a_reply_leaves_the_notice_of_another_requests_timeout() {
    let now = Instant::now();
    let later = now + Duration::from_secs(60);
    let mut s = LiveSession::new("s", now);
    s.set_model("opus", now);
    s.tick(later, Duration::from_secs(30));
    let said = s.state.notice.clone().unwrap();
    assert!(said.contains("did not answer"), "{said}");
    let (id, _) = asked(&mut s, true, later);
    s.on_event(linked(&id), later);
    assert_eq!(s.state.notice.as_deref(), Some(said.as_str()));
}

/// Review 6: a late refusal says why, in place of the timeout's notice.
#[test]
fn a_late_refusal_says_why() {
    let now = Instant::now();
    let later = now + Duration::from_secs(60);
    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.tick(later, Duration::from_secs(30));
    s.on_event(
        reply(
            &id,
            json!({"subtype": "error", "error": "refused by policy"}),
        ),
        later,
    );
    assert!(
        s.state
            .notice
            .as_deref()
            .unwrap_or("")
            .contains("refused by policy"),
        "{:?}",
        s.state.notice
    );
    assert!(
        !s.state
            .notice
            .as_deref()
            .unwrap_or("")
            .contains("did not answer")
    );
}

/// Item 90: it times out once: a request kept for its late reply says nothing more at each tick.
#[test]
fn a_kept_request_times_out_once() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    asked(&mut s, true, now);
    s.on_event(bridge("ready"), now);
    s.tick(now + Duration::from_secs(60), Duration::from_secs(30));
    s.state.notice = None;
    s.tick(now + Duration::from_secs(120), Duration::from_secs(30));
    assert_eq!(s.state.notice, None);
}

/// Item 90: a late yes to a turn-off takes it off, and one the user has since turned off stays so.
#[test]
fn a_late_reply_to_a_turn_off_takes_it_off_and_a_late_turn_on_after_it_does_nothing() {
    let now = Instant::now();
    let later = now + Duration::from_secs(60);
    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.on_event(linked(&id), now);
    let (off, _) = asked(&mut s, false, now);
    s.tick(later, Duration::from_secs(30));
    assert_eq!(
        state(&s),
        Some(("ready".into(), Some(LINK.into()))),
        "off, it stays as it is until the CLI agrees"
    );
    s.on_event(
        reply(&off, json!({"subtype": "success", "response": {}})),
        later,
    );
    assert_eq!(state(&s), None);

    let mut s = LiveSession::new("s", now);
    let (on, _) = asked(&mut s, true, now);
    s.tick(later, Duration::from_secs(30));
    let (off, _) = asked(&mut s, false, later);
    s.on_event(
        reply(&off, json!({"subtype": "success", "response": {}})),
        later,
    );
    s.on_event(linked(&on), later);
    assert_eq!(state(&s), None, "the user's last word was off");
}

/// Item 90: the requests that have nothing to say later are still forgotten.
#[test]
fn a_late_reply_to_any_other_request_is_not_matched() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let effects = s.set_model("opus", now);
    let [Effect::Send(hive_protocol::Outbound::Request { request_id, .. })] = effects.as_slice()
    else {
        panic!("{effects:?}");
    };
    let id = request_id.clone();
    s.tick(now + Duration::from_secs(60), Duration::from_secs(30));
    s.on_event(
        reply(&id, json!({"subtype": "success", "response": {}})),
        now + Duration::from_secs(60),
    );
    assert_ne!(
        s.state.model.as_deref(),
        Some("opus"),
        "its reply is unmatched"
    );
}

/// Item 91: a yes in a shape Hive cannot read is a yes, not "starting" for the process's life.
#[test]
fn a_turn_ons_reply_of_a_changed_shape_is_on_with_no_link_and_says_why() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.on_event(
        reply(&id, json!({"subtype": "success", "response": 7})),
        now,
    );
    // Item 133: the CLI said yes with no bridge word, so it reads as on with no link, not as
    // connecting for as long as the bridge says nothing.
    assert_eq!(state(&s), Some(("connected".into(), None)));
    assert!(s.slot().remote);
    assert!(
        s.state
            .notice
            .as_deref()
            .unwrap_or("")
            .contains("could not read"),
        "{:?}",
        s.state.notice
    );
}

/// Item 91: the bridge's word is kept, and over is still over.
#[test]
fn a_changed_shape_keeps_the_bridges_word_and_does_not_undo_an_end() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.on_event(bridge("connected"), now);
    s.on_event(
        reply(&id, json!({"subtype": "success", "response": 7})),
        now,
    );
    assert_eq!(state(&s), Some(("connected".into(), None)));

    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.on_event(bridge("policy_disabled"), now);
    s.on_event(
        reply(&id, json!({"subtype": "success", "response": 7})),
        now,
    );
    assert_eq!(state(&s), None);
}

/// Item 91: a turn-off's yes in a changed shape takes it off, as any yes does.
#[test]
fn a_turn_offs_reply_of_a_changed_shape_takes_it_off() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.on_event(linked(&id), now);
    let (off, _) = asked(&mut s, false, now);
    s.on_event(
        reply(&off, json!({"subtype": "success", "response": 7})),
        now,
    );
    assert_eq!(state(&s), None);
    assert!(!s.slot().remote);
}

/// Item 91: a changed shape on any other request leaves Remote Control as it is.
#[test]
fn a_changed_shape_elsewhere_leaves_remote_control_alone() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.on_event(linked(&id), now);
    let effects = s.read_context(now);
    let Some(Effect::Send(hive_protocol::Outbound::Request { request_id, .. })) = effects.first()
    else {
        panic!("{effects:?}");
    };
    let read = request_id.clone();
    s.on_event(
        reply(&read, json!({"subtype": "success", "response": 7})),
        now,
    );
    assert_eq!(state(&s), Some(("ready".into(), Some(LINK.into()))));
}

/// Re-review 2: over is over, and a later word does not bring it back.
#[test]
fn a_bridge_word_after_its_end_is_ignored() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.on_event(linked(&id), now);
    s.on_event(bridge("policy_disabled"), now);
    assert_eq!(
        s.state.notice.as_deref(),
        Some("Remote Control stopped: policy_disabled"),
        "the first end says so"
    );
    s.on_event(bridge("disconnected"), now);
    assert_eq!(state(&s), None);
    assert!(!s.slot().remote);
}

/// Third round: nor does the turn-on's own reply, if the end word beat it.
#[test]
fn a_turn_ons_reply_after_its_end_does_not_bring_it_back() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.on_event(bridge("policy_disabled"), now);
    s.on_event(linked(&id), now);
    assert_eq!(state(&s), None);
    assert!(!s.slot().remote);
    assert_eq!(
        s.state.notice.as_deref(),
        Some("Remote Control stopped: policy_disabled")
    );
}

/// Re-review 5: an end word that beats the turn-off's own reply says nothing either.
#[test]
fn an_end_word_before_the_turn_offs_reply_says_nothing() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.on_event(linked(&id), now);
    let (off, _) = asked(&mut s, false, now);
    s.on_event(bridge("policy_disabled"), now);
    assert_eq!(s.state.notice, None);
    s.on_event(
        reply(&off, json!({"subtype": "success", "response": {}})),
        now,
    );
    assert_eq!(state(&s), None);
    assert_eq!(s.state.notice, None);
}

/// Review finding 9: as `initialize` recorded it (p39), a command's aliases reach the composer.
#[test]
fn a_commands_aliases_reach_the_composers_list_as_recorded() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let effects = s.spawned(1, false, now);
    let Some(Effect::Send(hive_protocol::Outbound::Request { request_id, .. })) = effects.first()
    else {
        panic!("{effects:?}");
    };
    let recording = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/cli-2.1.311/stream/p39-artifacts.jsonl"
    ))
    .unwrap();
    let line = recording.lines().nth(1).unwrap();
    let recorded: Value = serde_json::from_str(line).unwrap();
    s.on_event(reply(request_id, recorded["msg"]["response"].clone()), now);
    let info = s.state.info.as_ref().unwrap();
    let usage = info.commands.iter().find(|c| c.name == "usage").unwrap();
    assert_eq!(usage.aliases, ["cost", "stats"]);
}

/// Item 75: a word with no turn-off of Hive's before it still shows.
#[test]
fn a_bridge_word_with_no_turn_off_before_it_still_shows() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.on_event(bridge("ready"), now);
    assert_eq!(state(&s), Some(("ready".into(), None)));
}

#[test]
fn a_reply_before_any_bridge_word_is_ready() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.on_event(linked(&id), now);
    assert_eq!(state(&s), Some(("ready".into(), Some(LINK.into()))));
}

#[test]
fn a_turn_on_refused_or_unanswered_leaves_it_off_and_says_why() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.on_event(
        reply(
            &id,
            json!({"subtype": "error", "error": "Remote Control initialization failed"}),
        ),
        now,
    );
    assert_eq!(state(&s), None);
    assert!(
        s.state
            .notice
            .as_deref()
            .unwrap_or("")
            .contains("initialization failed")
    );
    assert!(!s.slot().remote);
    asked(&mut s, true, now);
    s.tick(now + Duration::from_secs(61), Duration::from_secs(60));
    assert_eq!(state(&s), None);
}

#[test]
fn turned_off_it_goes_once_the_cli_agrees_and_a_refusal_keeps_it() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let (on, _) = asked(&mut s, true, now);
    s.on_event(linked(&on), now);
    let (off, body) = asked(&mut s, false, now);
    assert_eq!(body["enabled"], json!(false));
    assert!(body.get("name").is_none(), "{body}");
    assert!(state(&s).is_some(), "on until the CLI agrees");
    s.on_event(
        reply(&off, json!({"subtype": "error", "error": "busy"})),
        now,
    );
    assert_eq!(
        state(&s),
        Some(("ready".into(), Some(LINK.into()))),
        "a refused turn-off leaves it on"
    );
    let (off, _) = asked(&mut s, false, now);
    // As p35 recorded it: success, nothing in it.
    s.on_event(reply(&off, json!({"subtype": "success"})), now);
    assert_eq!(state(&s), None);
}

#[test]
fn it_ends_with_the_process() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.on_event(linked(&id), now);
    s.exited(None, now);
    assert_eq!(state(&s), None);
}

#[test]
fn the_request_names_the_session_as_claude_ai_lists_it() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let (_, body) = asked(&mut s, true, now);
    assert_eq!(
        body,
        json!({"subtype": "remote_control", "enabled": true, "name": "atlas: the rail"})
    );
}

#[test]
fn a_turn_started_on_the_other_device_runs_and_ends_as_any_turn() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    // p35's lines for the turn: the message is never on stdout.
    let lines = [
        json!({"type": "command_lifecycle", "command_uuid": "c1", "state": "queued", "uuid": "a", "session_id": "s"}),
        json!({"type": "command_lifecycle", "command_uuid": "c1", "state": "started", "uuid": "b", "session_id": "s"}),
        json!({"type": "system", "subtype": "init", "session_id": "s", "model": "claude-haiku-5-5", "permissionMode": "default"}),
    ];
    for line in lines {
        s.on_event(parse(&line.to_string()), now);
    }
    assert!(matches!(s.state.turn, Turn::Working { .. }));
    s.on_event(
        parse(
            &json!({"type": "result", "subtype": "success", "is_error": false, "session_id": "s",
                      "result": "Got it.", "total_cost_usd": 0.01})
            .to_string(),
        ),
        now,
    );
    assert_eq!(s.state.turn, Turn::Idle);
    assert_eq!(s.state.turns, 1);
}

/// 7b.13, item 109: the word of a lost connection goes once the bridge is back.
#[test]
fn a_failed_bridges_notice_goes_when_it_connects_again() {
    let now = Instant::now();
    for back in ["connected", "ready"] {
        let mut s = LiveSession::new("s", now);
        let (id, _) = asked(&mut s, true, now);
        s.on_event(linked(&id), now);
        s.on_event(bridge("failed"), now);
        assert!(
            s.state
                .notice
                .as_deref()
                .unwrap()
                .contains("lost its connection"),
            "{:?}",
            s.state.notice
        );
        s.on_event(bridge(back), now);
        assert_eq!(s.state.notice, None, "{back}");
        assert_eq!(state(&s).unwrap().0, back);
    }
}

/// 7b.13, item 109: a word that is not "back" leaves it, and a second loss says so again.
#[test]
fn a_failed_bridges_notice_stays_until_it_is_back_and_comes_again_with_a_second_loss() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.on_event(linked(&id), now);
    s.on_event(bridge("failed"), now);
    let said = s.state.notice.clone();
    s.on_event(bridge("reconnecting"), now);
    assert_eq!(s.state.notice, said);
    s.on_event(bridge("connected"), now);
    assert_eq!(s.state.notice, None);
    // Back with nothing to end: a notice of another's that came meanwhile is not its to clear.
    s.state.notice = Some("something else".to_owned());
    s.on_event(bridge("connected"), now);
    assert_eq!(s.state.notice.as_deref(), Some("something else"));
    s.on_event(bridge("failed"), now);
    assert_eq!(s.state.notice, said);
    s.on_event(bridge("connected"), now);
    assert_eq!(s.state.notice, None);
}

/// 7b.13, item 109: a notice that has come since the loss is another's, and the bridge's return
/// leaves it.
#[test]
fn a_notice_since_the_loss_stays_when_the_bridge_is_back() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.on_event(linked(&id), now);
    s.on_event(bridge("failed"), now);
    s.state.notice = Some("something else".to_owned());
    s.on_event(bridge("connected"), now);
    assert_eq!(s.state.notice.as_deref(), Some("something else"));
}

/// Item 133: a yes with its link and no bridge word yet still waits on the bridge, and a word that
/// came first is kept.
#[test]
fn a_yes_with_a_link_still_reads_as_connecting_until_the_bridge_says() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let (id, _) = asked(&mut s, true, now);
    s.on_event(linked(&id), now);
    assert_eq!(state(&s).unwrap().0, "ready");
    s.on_event(bridge("connected"), now);
    assert_eq!(state(&s).unwrap().0, "connected");

    let mut t = LiveSession::new("t", now);
    let (id, _) = asked(&mut t, true, now);
    t.on_event(bridge("ready"), now);
    t.on_event(
        reply(&id, json!({"subtype": "success", "response": 7})),
        now,
    );
    assert_eq!(state(&t), Some(("ready".into(), None)));
}

/// Item 132: a lost bridge serves no device, so it no longer holds the process for good. Its idle
/// time starts at the loss, so a bridge that comes back in time keeps it.
#[test]
fn a_lost_bridge_holds_the_process_only_for_the_idle_time_from_its_loss() {
    let start = Instant::now();
    let later = start + std::time::Duration::from_secs(3600);
    let mut s = LiveSession::new("s", start);
    let (id, _) = asked(&mut s, true, start);
    s.on_event(linked(&id), start);
    s.on_event(bridge("connected"), start);
    assert!(s.slot().remote);

    s.on_event(bridge("failed"), later);
    let slot = s.slot();
    assert!(!slot.remote, "the warm pool may stop it");
    assert_eq!(slot.last_used, later, "its idle time starts at the loss");
    assert_eq!(state(&s).unwrap().0, "failed", "and it still says Lost");

    s.on_event(bridge("connected"), later);
    assert!(s.slot().remote, "back, it is kept again");
}
