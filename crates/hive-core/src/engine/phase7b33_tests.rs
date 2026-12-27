//! Phase 7b.33 in the engine: a session's task tools change the project's task list at once, with
//! no card (decided 2026-11-15), as the session's own change, and the list goes out for an open
//! pane; a read changes nothing and sends nothing out.

use std::sync::Arc;
use std::time::Instant;

use hive_protocol::{Answer, AnswerBody, Event, Outbound, parse};
use parking_lot::Mutex;
use serde_json::{Value, json};

use super::session::{Effect, LiveSession};
use crate::notes::NotesStore;
use crate::project_tools::SERVER;
use crate::tasks::{Author, Stamp, Status, TasksStore};

const PROJECT: &str = "E:\\marigold";

fn call(request_id: &str, id: u64, name: &str, arguments: Value) -> Event {
    parse(
        &json!({"type": "control_request", "request_id": request_id,
                "request": {"subtype": "mcp_message", "server_name": SERVER, "message":
                    {"method": "tools/call", "jsonrpc": "2.0", "id": id,
                     "params": {"name": name, "arguments": arguments}}}})
        .to_string(),
    )
}

/// The session `s7` on PROJECT, with its notes and the task lists, its process up.
fn session(tasks: bool) -> (tempfile::TempDir, LiveSession, crate::tasks::Shared) {
    let dir = tempfile::tempdir().unwrap();
    let (notes, _) = NotesStore::load(dir.path());
    let (mut store, _) = TasksStore::load(dir.path());
    let user = Stamp {
        by: Author::User,
        at_ms: 1,
    };
    store
        .add_phase(PROJECT, "Fixes", Status::Active, None, user)
        .unwrap();
    let store = Arc::new(Mutex::new(store));
    let now = Instant::now();
    let mut s = LiveSession::new("s7", now);
    s.notes_at = Some((PROJECT.into(), Arc::new(Mutex::new(notes))));
    s.tasks = tasks.then(|| store.clone());
    s.spawned(7, true, now);
    (dir, s, store)
}

/// The text of the one MCP reply among `effects`, and whether it is an error.
fn reply(effects: &[Effect]) -> (String, bool) {
    let replies: Vec<&Value> = effects
        .iter()
        .filter_map(|e| match e {
            Effect::Send(Outbound::Answer(Answer {
                body: AnswerBody::Mcp(reply),
                ..
            })) => Some(reply),
            _ => None,
        })
        .collect();
    assert_eq!(replies.len(), 1, "{effects:?}");
    let result = &replies[0]["result"];
    (
        result["content"][0]["text"].as_str().unwrap().to_owned(),
        result["isError"].as_bool().unwrap_or(false),
    )
}

fn sent_list(effects: &[Effect]) -> Option<&crate::tasks::TaskList> {
    effects.iter().find_map(|e| match e {
        Effect::Tasks { project, list } if project == PROJECT => Some(list),
        _ => None,
    })
}

#[test]
fn a_sessions_item_lands_at_once_as_its_own_and_goes_out_to_the_pane() {
    let (_dir, mut s, store) = session(true);
    let now = Instant::now();
    let phase = store.lock().get(PROJECT).phases[0].id.clone();
    let added = s.on_event(
        call(
            "c1",
            2,
            "add_task",
            json!({"phase": phase, "title": "Fix the zoom test"}),
        ),
        now,
    );
    let (text, error) = reply(&added);
    assert!(!error, "{text}");
    let list = store.lock().get(PROJECT);
    let task = &list.phases[0].items[0];
    assert_eq!(task.title, "Fix the zoom test");
    assert_eq!(
        task.status,
        Status::Planned,
        "a session's item starts planned"
    );
    assert_eq!(task.added.by, Author::Session { id: "s7".into() });
    assert!(text.contains(&task.id), "{text}");
    assert_eq!(sent_list(&added), Some(&list), "the pane is sent the list");
    assert!(s.state.proposals.is_empty(), "no card");

    // Marked active, then read: the read answers the slice and sends nothing out.
    let id = task.id.clone();
    let marked = s.on_event(
        call(
            "c2",
            3,
            "update_task",
            json!({"task": id, "status": "active", "note": "on it"}),
        ),
        now,
    );
    assert!(!reply(&marked).1);
    let read = s.on_event(call("c3", 4, "read_tasks", json!({})), now);
    let (slice, _) = reply(&read);
    assert!(
        slice.contains("[active] Fix the zoom test (note: on it)"),
        "{slice}"
    );
    assert!(sent_list(&read).is_none());
}

#[test]
fn a_refused_change_is_an_error_and_changes_nothing() {
    let (_dir, mut s, store) = session(true);
    let now = Instant::now();
    let before = store.lock().get(PROJECT);
    let long = "x".repeat(crate::tasks::TITLE_MAX_CHARS + 1);
    let phase = before.phases[0].id.clone();
    let refused = s.on_event(
        call("c1", 2, "add_task", json!({"phase": phase, "title": long})),
        now,
    );
    let (text, error) = reply(&refused);
    assert!(error && text.contains("at most"), "{text}");
    let bad_status = s.on_event(
        call(
            "c2",
            3,
            "update_phase",
            json!({"phase": phase, "status": "finished"}),
        ),
        now,
    );
    assert!(reply(&bad_status).1);
    assert_eq!(store.lock().get(PROJECT), before);
    assert!(sent_list(&refused).is_none());
}

#[test]
fn with_no_task_lists_served_a_task_call_says_so() {
    let (_dir, mut s, _) = session(false);
    let read = s.on_event(call("c1", 2, "read_tasks", json!({})), Instant::now());
    let (text, error) = reply(&read);
    assert!(error && text.contains("the task lists are off"), "{text}");
}

/// The Settings switch off (7b.33, off by default): the server neither lists the task tools nor
/// says a word of them, and lists them again once it is on.
#[test]
fn with_the_task_lists_off_the_server_lists_no_task_tools() {
    let names = |s: &mut LiveSession| -> Vec<String> {
        let list = s.on_event(
            parse(
                &json!({"type": "control_request", "request_id": "l1",
                        "request": {"subtype": "mcp_message", "server_name": SERVER, "message":
                            {"method": "tools/list", "jsonrpc": "2.0", "id": 9}}})
                .to_string(),
            ),
            Instant::now(),
        );
        let reply = list
            .iter()
            .find_map(|e| match e {
                Effect::Send(Outbound::Answer(Answer {
                    body: AnswerBody::Mcp(reply),
                    ..
                })) => Some(reply.clone()),
                _ => None,
            })
            .unwrap();
        reply["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect()
    };
    let (_dir, mut off, _) = session(false);
    let listed = names(&mut off);
    assert!(listed.contains(&"read_notes".to_owned()));
    assert!(
        !listed
            .iter()
            .any(|n| crate::tasks::TOOLS.contains(&n.as_str())),
        "{listed:?}"
    );
    let (_dir, mut on, _) = session(true);
    let listed = names(&mut on);
    assert!(
        crate::tasks::TOOLS
            .iter()
            .all(|t| listed.contains(&(*t).to_owned()))
    );
    // Codex is told the same.
    let codex = crate::project_tools::codex_tools(crate::project_tools::Served {
        tasks: false,
        agents: true,
        notes: true,
        commands: true,
        inbox: true,
    })
    .to_string();
    assert!(
        !codex.contains("read_tasks")
            && crate::project_tools::codex_tools(crate::project_tools::Served::ALL)
                .to_string()
                .contains("read_tasks")
    );
}

#[test]
fn two_sessions_changing_different_items_keep_both_changes() {
    let (_dir, mut one, store) = session(true);
    let now = Instant::now();
    let mut two = LiveSession::new("s8", now);
    two.notes_at = one.notes_at.clone();
    two.tasks = Some(store.clone());
    two.spawned(8, true, now);
    let phase = store.lock().get(PROJECT).phases[0].id.clone();
    for (s, title) in [(&mut one, "A"), (&mut two, "B")] {
        let added = s.on_event(
            call("c1", 2, "add_task", json!({"phase": phase, "title": title})),
            now,
        );
        assert!(!reply(&added).1);
    }
    let ids: Vec<String> = store.lock().get(PROJECT).phases[0]
        .items
        .iter()
        .map(|t| t.id.clone())
        .collect();
    let done = one.on_event(
        call(
            "c2",
            3,
            "update_task",
            json!({"task": ids[0], "status": "done"}),
        ),
        now,
    );
    let noted = two.on_event(
        call(
            "c2",
            3,
            "update_task",
            json!({"task": ids[1], "note": "mine"}),
        ),
        now,
    );
    assert!(!reply(&done).1 && !reply(&noted).1);
    let list = store.lock().get(PROJECT);
    let items = &list.phases[0].items;
    assert_eq!(items[0].status, Status::Done);
    assert_eq!(items[0].changed.by, Author::Session { id: "s7".into() });
    assert_eq!(items[1].note.as_ref().unwrap().text, "mine");
    assert_eq!(items[1].changed.by, Author::Session { id: "s8".into() });
}

/// 7b.35 (the user's decision of 2026-11-19): a session's update_phase to active asks on a card,
/// naming the phase, its open items and the phases active now; the list is unchanged until the
/// user answers.
#[test]
fn a_sessions_ask_to_make_a_phase_active_waits_on_a_card() {
    let (_dir, mut s, store) = session(true);
    let now = Instant::now();
    let next = {
        let mut store = store.lock();
        let user = Stamp {
            by: Author::User,
            at_ms: 1,
        };
        let (next, _) = store
            .add_phase(PROJECT, "Next", Status::Planned, None, user.clone())
            .unwrap();
        store
            .add_task(
                PROJECT,
                &next.id,
                "One",
                Status::Planned,
                None,
                None,
                user.clone(),
            )
            .unwrap();
        store
            .add_task(PROJECT, &next.id, "Two", Status::Done, None, None, user)
            .unwrap();
        next.id
    };
    let before = store.lock().get(PROJECT);
    let asked = s.on_event(
        call(
            "c1",
            2,
            "update_phase",
            json!({"phase": next, "status": "active"}),
        ),
        now,
    );
    assert!(asked.is_empty(), "no answer until the user's: {asked:?}");
    assert_eq!(store.lock().get(PROJECT), before, "nothing changes yet");
    assert_eq!(
        s.state.proposals[0].change,
        super::Proposed::Phase {
            phase: next,
            name: "Next".into(),
            open: 1,
            active: vec!["Fixes".into()],
        }
    );
    assert!(s.state.needs_you());
}

/// Accepted, the phase is active as the user's own act, the phase already active stays so (the
/// user's choice), and the list goes out; declined, nothing changes. The session is told either way.
#[test]
fn the_users_answer_settles_the_ask() {
    for accept in [true, false] {
        let (_dir, mut s, store) = session(true);
        let now = Instant::now();
        let next = store
            .lock()
            .add_phase(
                PROJECT,
                "Next",
                Status::Planned,
                None,
                Stamp {
                    by: Author::User,
                    at_ms: 1,
                },
            )
            .unwrap()
            .0
            .id;
        s.on_event(
            call(
                "c1",
                2,
                "update_phase",
                json!({"phase": next, "status": "active"}),
            ),
            now,
        );
        let (_, card) = s.take_proposal("c1").unwrap();
        let (outcome, list) = s.settle_phase(&card, accept);
        let phases = store.lock().get(PROJECT).phases;
        let asked = phases.iter().find(|p| p.id == next).unwrap();
        let fixes = phases.iter().find(|p| p.name == "Fixes").unwrap();
        assert_eq!(fixes.status, Status::Active, "the other active phase stays");
        if accept {
            assert_eq!(asked.status, Status::Active);
            assert_eq!(asked.changed.by, Author::User, "the user's act");
            assert!(list.is_some());
            assert!(
                matches!(&outcome, crate::host_server::Outcome::Text(t) if t.contains("accepted")),
                "{outcome:?}"
            );
        } else {
            assert_eq!(asked.status, Status::Planned);
            assert!(list.is_none());
            assert!(
                matches!(&outcome, crate::host_server::Outcome::Text(t) if t.contains("declined")),
                "{outcome:?}"
            );
        }
    }
}

/// An ask for a phase already active is answered at once; one that also renames or moves it, or
/// names no phase, is refused, and no card is raised.
#[test]
fn an_ask_with_nothing_to_ask_raises_no_card() {
    let (_dir, mut s, store) = session(true);
    let now = Instant::now();
    let fixes = store.lock().get(PROJECT).phases[0].id.clone();
    let already = s.on_event(
        call(
            "c1",
            2,
            "update_phase",
            json!({"phase": fixes, "status": "active"}),
        ),
        now,
    );
    let (text, error) = reply(&already);
    assert!(!error && text.contains("already [active]"), "{text}");
    let both = s.on_event(
        call(
            "c2",
            3,
            "update_phase",
            json!({"phase": fixes, "status": "active", "name": "Renamed"}),
        ),
        now,
    );
    let (text, error) = reply(&both);
    assert!(error && text.contains("Ask for active alone"), "{text}");
    let gone = s.on_event(
        call(
            "c3",
            4,
            "update_phase",
            json!({"phase": "p999", "status": "active"}),
        ),
        now,
    );
    let (text, error) = reply(&gone);
    assert!(error && text.contains("no phase p999"), "{text}");
    assert!(s.state.proposals.is_empty());
}

/// 7b.35 review finding 4: a second ask for a phase already asked about raises no second card.
#[test]
fn rv4_a_second_ask_for_the_same_phase_raises_no_second_card() {
    let (_dir, mut s, store) = session(true);
    let now = Instant::now();
    let next = store
        .lock()
        .add_phase(
            PROJECT,
            "Next",
            Status::Planned,
            None,
            Stamp {
                by: Author::User,
                at_ms: 1,
            },
        )
        .unwrap()
        .0
        .id;
    let ask = |id: &str, n: u64| {
        call(
            id,
            n,
            "update_phase",
            json!({"phase": next, "status": "active"}),
        )
    };
    assert!(s.on_event(ask("c1", 2), now).is_empty());
    let again = s.on_event(ask("c2", 3), now);
    let (text, error) = reply(&again);
    assert!(error && text.contains("already asked"), "{text}");
    assert_eq!(s.state.proposals.len(), 1);
}

/// 7b.46 (the user, 2026-12-04): with the project's switch on in the Tasks pane, a session's
/// update_phase to active is made at once, as the session's change, with no card; the list goes out.
#[test]
fn with_the_switch_on_a_session_makes_a_phase_active_with_no_card() {
    let (_dir, mut s, store) = session(true);
    let now = Instant::now();
    let next = {
        let mut store = store.lock();
        store.set_sessions_activate(PROJECT, true).unwrap();
        let user = Stamp {
            by: Author::User,
            at_ms: 1,
        };
        store
            .add_phase(PROJECT, "Next", Status::Planned, None, user)
            .unwrap()
            .0
            .id
    };
    let made = s.on_event(
        call(
            "c1",
            2,
            "update_phase",
            json!({"phase": next, "status": "active"}),
        ),
        now,
    );
    let (text, error) = reply(&made);
    assert!(!error && text.contains("[active]"), "{text}");
    assert!(s.state.proposals.is_empty(), "no card");
    assert!(made.iter().any(|e| matches!(e, Effect::Tasks { .. })));
    let list = store.lock().get(PROJECT);
    let phase = list.phases.iter().find(|p| p.id == next).unwrap();
    assert_eq!(phase.status, Status::Active);
    assert_eq!(phase.changed.by, Author::Session { id: "s7".into() });
}
