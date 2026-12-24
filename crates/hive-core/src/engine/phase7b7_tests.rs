//! Phase 7b.7 in the engine (item 43): the project's tools on a second server, `hive-project`,
//! beside the preview's (p37 on 2.1.311). `initialize` names it when the session has a project's
//! notes; its asks are allowed with no card; the notes are read at once; a proposal that changes
//! something waits on a proposal card, which needs the user, and one that changes nothing is told
//! so; a cancel, the turn's end and the process's end withdraw the cards.

use std::sync::Arc;
use std::time::Instant;

use hive_protocol::{AnswerBody, Event, PermissionAnswer, parse};
use parking_lot::Mutex;
use serde_json::{Value, json};

use super::Proposed;
use super::phase7b6_tests::{answered, replied};
use super::session::LiveSession;
use crate::notes::{self, NotesStore};
use crate::project_tools::{SERVER, UNCHANGED};

const PROJECT: &str = "E:\\marigold";

fn project_mcp(request_id: &str, message: Value) -> Event {
    parse(
        &json!({"type": "control_request", "request_id": request_id,
                "request": {"subtype": "mcp_message", "server_name": SERVER, "message": message}})
        .to_string(),
    )
}

fn project_call(request_id: &str, id: u64, name: &str, arguments: Value) -> Event {
    project_mcp(
        request_id,
        json!({"method": "tools/call", "jsonrpc": "2.0", "id": id,
               "params": {"name": name, "arguments": arguments}}),
    )
}

fn turn_ends() -> Event {
    parse(r#"{"type":"result","subtype":"success","session_id":"s"}"#)
}

/// A session whose project has notes, its process up: what `initialize` sent, and the store.
fn with_notes(text: &str) -> (tempfile::TempDir, LiveSession, Value, notes::Shared) {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, _) = NotesStore::load(dir.path());
    store
        .keep(PROJECT, text.into(), "https://wiki.example/m")
        .unwrap();
    let store = Arc::new(Mutex::new(store));
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.notes_at = Some((PROJECT.into(), store.clone()));
    let sent = match s.spawned(7, true, now).as_slice() {
        [super::session::Effect::Send(request)] => request.to_value(),
        other => panic!("{other:?}"),
    };
    (dir, s, sent, store)
}

fn text_of(reply: &Value) -> &str {
    reply["result"]["content"][0]["text"].as_str().unwrap()
}

#[test]
fn initialize_names_both_servers_when_the_session_has_a_projects_notes() {
    let (_dir, _, sent, _) = with_notes("# Marigold");
    assert_eq!(
        sent["request"]["sdkMcpServers"],
        json!(["hive-preview", "hive-project"]),
        "in p37's order"
    );
    let (_, preview_only) = super::phase7b6_tests::live(true, Instant::now());
    assert_eq!(
        preview_only["request"]["sdkMcpServers"],
        json!(["hive-preview"])
    );
}

/// 7b.45 (t552): with the preview switched off a session is given no preview server, and the
/// project's still.
#[test]
fn the_preview_switch_off_names_no_preview_server() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = NotesStore::load(dir.path());
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.notes_at = Some((PROJECT.into(), Arc::new(Mutex::new(store))));
    s.features.preview = false;
    let sent = match s.spawned(7, true, now).as_slice() {
        [super::session::Effect::Send(request)] => request.to_value(),
        other => panic!("{other:?}"),
    };
    assert_eq!(sent["request"]["sdkMcpServers"], json!(["hive-project"]));
}

#[test]
fn the_project_servers_asks_are_allowed_with_no_card() {
    let (_dir, mut s, _, _) = with_notes("# Marigold");
    let ask = parse(
        &json!({"type": "control_request", "request_id": "p1", "request": {
            "subtype": "can_use_tool", "tool_name": "mcp__hive-project__propose_notes",
            "mcp_server": {"name": SERVER, "source": "sdk"}, "display_name": "Propose Notes",
            "input": {"text": "x"}, "tool_use_id": "toolu_1", "server_policy_ask_only": true}})
        .to_string(),
    );
    match answered(&s.on_event(ask, Instant::now())) {
        (id, AnswerBody::Permission(PermissionAnswer::Allow { .. })) => assert_eq!(id, "p1"),
        other => panic!("{other:?}"),
    }
    assert!(s.state.cards.is_empty() && !s.state.needs_you());
}

#[test]
fn the_notes_are_read_at_once_from_the_store() {
    let (_dir, mut s, _, store) = with_notes("# Marigold\nStart with npm run dev.");
    let now = Instant::now();
    let list = s.on_event(
        project_mcp(
            "m1",
            json!({"method": "tools/list", "jsonrpc": "2.0", "id": 1}),
        ),
        now,
    );
    assert_eq!(
        replied(&list, "m1")["result"]["tools"]
            .as_array()
            .unwrap()
            .len(),
        21,
        "usage_limits (7b.51); the agent tools of item 264 too, compact_agent (7b.31) among them; no task tools, the \
         task lists not served (7b.33); the editor tools seven, not eighteen (7b.35)"
    );
    let read = s.on_event(project_call("c1", 2, "read_notes", json!({})), now);
    assert_eq!(
        text_of(&replied(&read, "c1")),
        "Wiki link: https://wiki.example/m\n\nNotes (Markdown):\n# Marigold\nStart with npm run dev."
    );
    // The store is read at each call: the user's edit since is what the next read answers.
    store.lock().keep(PROJECT, "# Edited".into(), "").unwrap();
    let again = s.on_event(project_call("c2", 3, "read_notes", json!({})), now);
    assert_eq!(
        text_of(&replied(&again, "c2")),
        "Wiki link: none\n\nNotes (Markdown):\n# Edited"
    );
}

#[test]
fn a_proposal_waits_on_a_card_and_one_that_changes_nothing_is_told_so() {
    let (_dir, mut s, _, _) = with_notes("# Marigold");
    let now = Instant::now();
    let waits = s.on_event(
        project_call(
            "c1",
            2,
            "propose_notes",
            json!({"text": "# Marigold\n- probe done"}),
        ),
        now,
    );
    assert!(waits.is_empty(), "no answer until the user's");
    assert_eq!(s.state.proposals.len(), 1);
    let card = &s.state.proposals[0];
    assert_eq!(
        (card.request_id.as_str(), card.project.as_str()),
        ("c1", PROJECT)
    );
    assert_eq!(
        card.change,
        Proposed::Notes {
            before: "# Marigold".into(),
            after: "# Marigold\n- probe done".into()
        }
    );
    assert!(s.state.needs_you() && s.slot().blocked);

    let same = s.on_event(
        project_call(
            "c2",
            3,
            "propose_wiki_link",
            json!({"link": "https://wiki.example/m"}),
        ),
        now,
    );
    assert_eq!(text_of(&replied(&same, "c2")), UNCHANGED);
    assert_eq!(s.state.proposals.len(), 1, "no card for no change");

    let (id, taken) = s.take_proposal("c1").unwrap();
    assert_eq!((id, taken.request_id.as_str()), (json!(2), "c1"));
    assert!(s.state.proposals.is_empty() && !s.state.needs_you());
    assert!(s.take_proposal("c1").is_err(), "answered once");
}

#[test]
fn a_cancel_on_the_project_server_drops_its_card_and_one_on_the_preview_server_does_not() {
    let (_dir, mut s, _, _) = with_notes("# Marigold");
    let now = Instant::now();
    s.on_event(
        project_call("c1", 2, "propose_wiki_link", json!({"link": ""})),
        now,
    );
    assert_eq!(s.state.proposals.len(), 1);
    // JSON-RPC ids are each server's own: the preview's call 2 is not this one.
    let cancel = json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
                        "params": {"requestId": 2, "reason": "aborted"}});
    s.on_event(super::phase7b6_tests::mcp("x1", cancel.clone()), now);
    assert_eq!(s.state.proposals.len(), 1);
    let reply = s.on_event(project_mcp("x2", cancel), now);
    assert_eq!(
        replied(&reply, "x2"),
        json!({"jsonrpc": "2.0", "result": {}})
    );
    assert!(s.state.proposals.is_empty());
    assert!(s.take_proposal("c1").is_err());
}

#[test]
fn a_proposal_card_ends_with_its_turn_and_with_the_process() {
    let (_dir, mut s, _, _) = with_notes("# Marigold");
    let now = Instant::now();
    s.on_event(
        project_call("c1", 2, "propose_notes", json!({"text": "# New"})),
        now,
    );
    s.on_event(turn_ends(), now);
    assert!(s.state.proposals.is_empty(), "the card went with its turn");
    assert!(s.take_proposal("c1").is_err());

    s.on_event(
        project_call("c2", 3, "propose_notes", json!({"text": "# New"})),
        now,
    );
    s.exited(None, now);
    assert!(s.state.proposals.is_empty());
    assert!(s.take_proposal("c2").is_err());
}

#[test]
fn the_project_server_is_refused_to_a_session_with_no_notes() {
    let (mut s, _) = super::phase7b6_tests::live(true, Instant::now());
    let effects = s.on_event(
        project_call("c1", 2, "read_notes", json!({})),
        Instant::now(),
    );
    match answered(&effects) {
        (id, AnswerBody::Error(why)) => {
            assert_eq!(id, "c1");
            assert!(why.contains("hive-project"), "{why}");
        }
        other => panic!("{other:?}"),
    }
}

fn cmd(name: &str, line: &str) -> crate::notes::ProjectCommand {
    crate::notes::ProjectCommand {
        name: name.into(),
        command: line.into(),
        description: String::new(),
        section: None,
        shell: None,
    }
}

/// Item 145: a change that names no section keeps the command's, one that names any takes it, and
/// `list_commands` says it.
#[test]
fn a_proposal_with_no_section_keeps_the_commands() {
    let (_dir, mut s, _, store) = with_notes("# Marigold");
    let built = crate::notes::ProjectCommand {
        section: Some("Build".into()),
        ..cmd("build", "cargo build")
    };
    store
        .lock()
        .keep_commands(PROJECT, vec![built.clone()], true)
        .unwrap();
    let now = Instant::now();
    let listed = s.on_event(project_call("c1", 2, "list_commands", json!({})), now);
    assert!(
        text_of(&replied(&listed, "c1")).contains(
            "cargo build
  Section: Build"
        ),
        "{listed:?}"
    );
    for (id, at, args, section) in [
        (
            "c2",
            3,
            json!({"name": "build", "command": "cargo b"}),
            Some("Build"),
        ),
        (
            "c3",
            4,
            json!({"name": "build", "command": "cargo b", "section": "Ship"}),
            Some("Ship"),
        ),
        (
            "c4",
            5,
            json!({"name": "build", "command": "cargo b", "section": ""}),
            None,
        ),
        ("c5", 6, json!({"name": "new", "command": "x"}), None),
    ] {
        s.on_event(project_call(id, at, "propose_command", args), now);
        let Some(Proposed::Command {
            after: Some(after), ..
        }) = s.state.proposals.last().map(|c| c.change.clone())
        else {
            panic!("no card for {id}");
        };
        assert_eq!(after.section.as_deref(), section, "{id}");
    }
}

#[test]
fn the_commands_are_listed_at_once_and_a_command_proposal_waits_on_a_card() {
    let (_dir, mut s, _, store) = with_notes("# Marigold");
    store
        .lock()
        .keep_commands(PROJECT, vec![cmd("build", "cargo build")], true)
        .unwrap();
    let now = Instant::now();
    let listed = s.on_event(project_call("c1", 2, "list_commands", json!({})), now);
    assert_eq!(
        text_of(&replied(&listed, "c1")),
        "1 command. Run in terminal types a command and presses Enter.\n\nbuild\n  cargo build"
    );
    s.on_event(
        project_call(
            "c2",
            3,
            "propose_command",
            json!({"name": "build", "command": "cargo build --release"}),
        ),
        now,
    );
    s.on_event(
        project_call(
            "c3",
            4,
            "propose_command",
            json!({"name": "test", "command": "cargo test"}),
        ),
        now,
    );
    s.on_event(
        project_call("c4", 5, "propose_remove_command", json!({"name": "build"})),
        now,
    );
    let changes: Vec<&Proposed> = s.state.proposals.iter().map(|c| &c.change).collect();
    assert_eq!(
        changes,
        [
            &Proposed::Command {
                name: "build".into(),
                before: Some(Box::new(cmd("build", "cargo build"))),
                after: Some(Box::new(cmd("build", "cargo build --release")))
            },
            &Proposed::Command {
                name: "test".into(),
                before: None,
                after: Some(Box::new(cmd("test", "cargo test")))
            },
            &Proposed::Command {
                name: "build".into(),
                before: Some(Box::new(cmd("build", "cargo build"))),
                after: None
            },
        ]
    );
}

#[test]
fn removing_a_command_the_project_lacks_is_told_so_with_no_card() {
    let (_dir, mut s, _, _) = with_notes("# Marigold");
    let none = s.on_event(
        project_call("c1", 2, "propose_remove_command", json!({"name": "deploy"})),
        Instant::now(),
    );
    let reply = replied(&none, "c1");
    assert_eq!(reply["result"]["isError"], true);
    assert_eq!(text_of(&reply), "There is no command named deploy.");
    assert!(s.state.proposals.is_empty());
}

/// Item 161, through the session: a call reads what the editor holds, a change waits on a card, and
/// settling it gives the editor text and leaves the file as it was.
#[test]
fn a_claude_md_change_waits_on_a_card_and_settling_it_writes_nothing() {
    use crate::claude_md::{ClaudeMdKind, EditorState, Editors};

    let (_dir, mut s, _, _) = with_notes("# Marigold");
    let project = tempfile::tempdir().unwrap();
    let file = project.path().join("CLAUDE.md");
    std::fs::write(&file, "# Saved\n\n## Rules\nOld\n").unwrap();
    let editors = Editors::default();
    s.claude_md_at = Some((project.path().display().to_string(), editors.clone()));
    let now = Instant::now();

    let saved = s.on_event(
        project_call(
            "c1",
            2,
            "read_instructions",
            json!({"target": {"kind": "claude_md"}, "heading": "Rules"}),
        ),
        now,
    );
    assert_eq!(text_of(&replied(&saved, "c1")), "## Rules\nOld\n");

    editors.lock().insert(
        PROJECT.to_owned(),
        EditorState {
            project_draft: Some("# Draft\n\n## Rules\nOld\n".into()),
            ..EditorState::default()
        },
    );
    let draft = s.on_event(
        project_call(
            "c2",
            3,
            "read_instructions",
            json!({"target": {"kind": "claude_md"}}),
        ),
        now,
    );
    assert!(text_of(&replied(&draft, "c2")).contains("# Draft"));

    let waits = s.on_event(
        project_call(
            "c3",
            4,
            "propose_instructions",
            json!({"target": {"kind": "claude_md"}, "heading": "Rules", "text": "## Rules\nNew\n", "summary": "The rule says New."}),
        ),
        now,
    );
    assert!(waits.is_empty(), "no answer until the user's");
    assert!(s.state.needs_you());
    // Item 191: the card shows what the session said the change does.
    assert_eq!(
        s.state.proposals[0].summary.as_deref(),
        Some("The rule says New.")
    );
    let (_, card) = s.take_proposal("c3").unwrap();
    let settled = s.settle_claude_md(&card, crate::claude_md::Answer::Accept);
    assert_eq!(
        settled.edit,
        Some((
            ClaudeMdKind::Project,
            "# Draft\n\n## Rules\nNew\n".to_owned()
        ))
    );
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "# Saved\n\n## Rules\nOld\n",
        "only Save writes"
    );

    let same = s.on_event(
        project_call(
            "c4",
            5,
            "propose_instructions",
            json!({"target": {"kind": "claude_md"}, "heading": "Rules", "text": "## Rules\nNew\n", "summary": "Again."}),
        ),
        now,
    );
    assert_eq!(text_of(&replied(&same, "c4")), UNCHANGED);
}

/// 7b.40: a chat's session reads its project tool calls as a chat's, so its notes are no tool.
#[test]
fn a_chats_session_is_refused_the_notes() {
    let (_dir, mut s, _, _) = with_notes("# Marigold");
    s.chat = true;
    let refused = s.on_event(
        project_call("c1", 1, "read_notes", json!({})),
        Instant::now(),
    );
    let said = text_of(&replied(&refused, "c1")).to_owned();
    assert!(said.contains("is not served in a chat"), "{said}");
    s.chat = false;
    let read = s.on_event(
        project_call("c2", 2, "read_notes", json!({})),
        Instant::now(),
    );
    assert!(text_of(&replied(&read, "c2")).contains("Marigold"));
}

#[test]
fn a_session_with_no_editors_is_refused_a_claude_md_call() {
    let (_dir, mut s, _, _) = with_notes("# Marigold");
    let refused = s.on_event(
        project_call(
            "c1",
            2,
            "read_instructions",
            json!({"target": {"kind": "claude_md"}}),
        ),
        Instant::now(),
    );
    assert!(text_of(&replied(&refused, "c1")).contains("no CLAUDE.md editor"));
}

/// 7b.24 review finding 3: a change that names no shell keeps the command's (item 243), as one
/// with no section keeps its section; one that names any takes it, empty for none; and
/// `list_commands` says a command's shell, so a session can tell.
#[test]
fn a_proposal_with_no_shell_keeps_the_commands() {
    let (_dir, mut s, _, store) = with_notes("# Marigold");
    let tests = crate::notes::ProjectCommand {
        shell: Some("bash".into()),
        ..cmd("test", "./run-tests.sh")
    };
    store
        .lock()
        .keep_commands(PROJECT, vec![tests], true)
        .unwrap();
    let now = Instant::now();
    let listed = s.on_event(project_call("l1", 2, "list_commands", json!({})), now);
    assert!(
        text_of(&replied(&listed, "l1")).contains("./run-tests.sh\n  Shell: bash"),
        "{listed:?}"
    );
    for (id, at, args, shell) in [
        (
            "s1",
            3,
            json!({"name": "test", "command": "./run-tests.sh -v"}),
            Some("bash"),
        ),
        (
            "s2",
            4,
            json!({"name": "test", "command": "./run-tests.sh -v", "shell": "cmd"}),
            Some("cmd"),
        ),
        (
            "s3",
            5,
            json!({"name": "test", "command": "./run-tests.sh -v", "shell": ""}),
            None,
        ),
    ] {
        s.on_event(project_call(id, at, "propose_command", args), now);
        let Some(Proposed::Command {
            after: Some(after), ..
        }) = s.state.proposals.last().map(|c| c.change.clone())
        else {
            panic!("no card for {id}");
        };
        assert_eq!(after.shell.as_deref(), shell, "{id}");
    }
}

/// Deferred from 7b.35 (review finding 8), done in 7b.36: replace_highlighted follows a read of
/// the same file's highlight. The same words highlighted in the other editor, or the other CLAUDE.md,
/// are not what the session read, and get no card.
#[test]
fn replace_highlighted_needs_a_read_in_the_editor_and_file_it_replaces() {
    use crate::claude_md::{ClaudeMdKind, EditorState, Editors, Highlight};
    use crate::skills::{SkillFile, SkillHighlight, SkillScope, SkillsHeld};

    let (_dir, mut s, _, _) = with_notes("# Marigold");
    let project = tempfile::tempdir().unwrap();
    let editors = Editors::default();
    s.claude_md_at = Some((project.path().display().to_string(), editors.clone()));
    let now = Instant::now();
    // What the session was told at once; a card waiting on the user tells it nothing yet.
    let call = |s: &mut LiveSession, n: u64, tool: &str, args: Value| {
        let id = format!("h{n}");
        let answer = s.on_event(project_call(&id, n, tool, args), now);
        if answer.is_empty() {
            return "(a card)".to_owned();
        }
        text_of(&replied(&answer, &id)).to_owned()
    };
    let in_claude_md = |file| EditorState {
        highlight: Some(Highlight {
            file,
            start: 0,
            text: "the rule".into(),
        }),
        ..EditorState::default()
    };
    let in_skill = EditorState {
        skills: SkillsHeld {
            drafts: Vec::new(),
            highlight: Some(SkillHighlight {
                file: SkillFile {
                    scope: SkillScope::Global,
                    skill: "style".into(),
                    path: "SKILL.md".into(),
                },
                start: 0,
                text: "the rule".into(),
            }),
        },
        ..EditorState::default()
    };
    let replace = json!({"text": "a better rule", "summary": "Says it better."});

    // Read in this project's CLAUDE.md; the same words highlighted in a skill.
    editors
        .lock()
        .insert(PROJECT.to_owned(), in_claude_md(ClaudeMdKind::Project));
    call(&mut s, 1, "read_highlighted", json!({}));
    editors.lock().insert(PROJECT.to_owned(), in_skill.clone());
    let said = call(&mut s, 2, "replace_highlighted", replace.clone());
    assert!(said.contains("read_highlighted"), "{said}");
    assert!(
        s.state.proposals.is_empty(),
        "no card for a skill's text never read"
    );

    // Read in the skill; the same words highlighted in the global CLAUDE.md.
    call(&mut s, 3, "read_highlighted", json!({}));
    editors
        .lock()
        .insert(PROJECT.to_owned(), in_claude_md(ClaudeMdKind::Global));
    let said = call(&mut s, 4, "replace_highlighted", replace.clone());
    assert!(said.contains("read_highlighted"), "{said}");
    assert!(s.state.proposals.is_empty());

    // Read in this project's CLAUDE.md; the global one's same words are another file's.
    editors
        .lock()
        .insert(PROJECT.to_owned(), in_claude_md(ClaudeMdKind::Project));
    call(&mut s, 5, "read_highlighted", json!({}));
    editors
        .lock()
        .insert(PROJECT.to_owned(), in_claude_md(ClaudeMdKind::Global));
    let said = call(&mut s, 6, "replace_highlighted", replace.clone());
    assert!(said.contains("read_highlighted"), "{said}");
    assert!(s.state.proposals.is_empty());

    // Read where it is replaced: a card, as before.
    call(&mut s, 7, "read_highlighted", json!({}));
    call(&mut s, 8, "replace_highlighted", replace);
    assert_eq!(s.state.proposals.len(), 1);
}

/// 7b.35 sub-phase G: read_highlighted reads the highlight of whichever editor holds one, the
/// CLAUDE.md editor's or the skills editor's, and says plainly when neither does.
#[test]
fn read_highlighted_reads_the_editor_that_holds_a_highlight() {
    use crate::claude_md::{ClaudeMdKind, EditorState, Editors, Highlight};
    use crate::skills::{SkillFile, SkillHighlight, SkillScope, SkillsHeld};

    let (_dir, mut s, _, _) = with_notes("# Marigold");
    let project = tempfile::tempdir().unwrap();
    let editors = Editors::default();
    s.claude_md_at = Some((project.path().display().to_string(), editors.clone()));
    let now = Instant::now();
    let read = |s: &mut LiveSession, n: u64| {
        let id = format!("h{n}");
        let answer = s.on_event(project_call(&id, n, "read_highlighted", json!({})), now);
        text_of(&replied(&answer, &id)).to_owned()
    };

    assert!(read(&mut s, 1).contains("nothing highlighted in Hive's CLAUDE.md or skills editor"));

    editors.lock().insert(
        PROJECT.to_owned(),
        EditorState {
            highlight: Some(Highlight {
                file: ClaudeMdKind::Project,
                start: 0,
                text: "the rule".into(),
            }),
            ..EditorState::default()
        },
    );
    let said = read(&mut s, 2);
    assert!(
        said.contains("CLAUDE.md") && said.ends_with("the rule"),
        "{said}"
    );

    editors.lock().insert(
        PROJECT.to_owned(),
        EditorState {
            skills: SkillsHeld {
                drafts: Vec::new(),
                highlight: Some(SkillHighlight {
                    file: SkillFile {
                        scope: SkillScope::Global,
                        skill: "style".into(),
                        path: "SKILL.md".into(),
                    },
                    start: 0,
                    text: "a step".into(),
                }),
            },
            ..EditorState::default()
        },
    );
    let said = read(&mut s, 3);
    assert!(said.contains("style") && said.ends_with("a step"), "{said}");
}
