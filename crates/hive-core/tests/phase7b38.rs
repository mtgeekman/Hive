//! Phase 7b.38: Google's Antigravity CLI (plan-antigravity; the spec's amendment of 2026-11-27).

use std::fs;

use hive_core::antigravity_paths::AntigravityRoot;
use hive_core::claude_paths::ClaudeRoot;
use hive_core::state::State;

/// A Claude project whose folder is `home` (the user's home, say), holding Antigravity's data
/// directory (as `agy-data`, since only `antigravity_paths` names its real folder).
fn home_project(tmp: &tempfile::TempDir) -> (String, std::path::PathBuf) {
    let home = tmp.path().join("home");
    let gemini = home.join("agy-data");
    fs::create_dir_all(gemini.join("antigravity-cli")).unwrap();
    fs::write(gemini.join("antigravity-cli").join("settings.json"), "{}").unwrap();
    fs::write(home.join("notes.md"), "mine").unwrap();
    let home_text = home.to_string_lossy().into_owned();
    let mangled: String = home_text
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let dir = tmp.path().join("claude/projects").join(mangled);
    fs::create_dir_all(&dir).unwrap();
    let line = serde_json::json!({
        "type": "user", "uuid": "u", "parentUuid": null, "isSidechain": false, "cwd": home_text,
        "timestamp": "2026-12-01T00:00:00Z",
        "message": {"role": "user", "content": "hello"}
    });
    fs::write(
        dir.join("38383838-3838-4838-8838-383838383838.jsonl"),
        format!("{line}\n"),
    )
    .unwrap();
    fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    (home_text, gemini)
}

/// Pillar 1 for Antigravity: the file pane writes nothing in its data directory, even inside a
/// listed project's folder, and no session's preview tools open a file there (it holds `agy`'s
/// sign-in). Other files in the same folder stay the user's.
#[test]
fn antigravitys_data_directory_is_closed_to_the_file_pane_and_the_preview() {
    let tmp = tempfile::tempdir().unwrap();
    let (home, gemini) = home_project(&tmp);
    let state = State::open_with(
        ClaudeRoot::at(tmp.path().join("claude")),
        None,
        &tmp.path().join("Hive"),
    )
    .closing_antigravity(AntigravityRoot::at(&gemini));
    let w = state.writable(&home).expect("a listed project's folder");
    assert!(w.to_recycle(&["agy-data".to_owned()]).is_err());
    assert!(w.rename("agy-data", "gone").is_err());
    assert_eq!(w.to_recycle(&["notes.md".to_owned()]).unwrap().len(), 1);
    let address = |p: &std::path::Path| url::Url::from_file_path(p).unwrap().to_string();
    assert!(hive_core::preview_tools::is_closed(&address(
        &gemini.join("antigravity-cli").join("settings.json")
    )));
}

/// An Antigravity session's rows (the user's choice of 2026-12-01): the engine writes each whole
/// item to a log in memory, which opens as a transcript would, follows what is added, and gives
/// a tool call's output back from memory; a line not yet ended is not read.
#[test]
fn an_antigravity_sessions_log_opens_as_rows_and_grows() {
    use hive_core::agy::{Entry, Log};
    use hive_core::render::{Change, ItemBody, ReplyBlock};
    use hive_core::transcript::open::{OpenTranscript, Payload};

    let log = Log::new();
    log.push(&Entry::Prompt {
        id: "p1".into(),
        text: "Run echo hive".into(),
        images: 0,
    });
    log.push(&Entry::Tool {
        id: "call_1".into(),
        name: "run_command".into(),
        title: Some("echo hive".into()),
        tool_kind: Some("execute".into()),
        failed: false,
        input: serde_json::json!({"CommandLine": "echo hive"}),
        output: Some("hive\r\n".into()),
        started_ms: None,
        ended_ms: None,
    });
    let mut open = OpenTranscript::open_agy(log.clone(), "agy:s1");
    let items = open.model().items();
    assert_eq!(
        items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
        ["agy:p1", "agy:call_1"]
    );
    let ItemBody::Reply(reply) = &items[1].body else {
        panic!("a tool call is a reply's block");
    };
    let ReplyBlock::Tool(call) = &reply.blocks[0] else {
        panic!("its block is the call");
    };
    assert_eq!(call.subject.as_deref(), Some("echo hive"));
    let output = call.result.as_ref().unwrap().text.source;
    let Payload::Text { text } = open.payload(output).unwrap() else {
        panic!("the output is text");
    };
    assert_eq!(text, "hive\r\n");
    // Growth: a reply added later is one more row.
    log.push(&Entry::Reply {
        id: "r1".into(),
        text: "It printed hive.".into(),
    });
    let changes = open.read_growth().unwrap();
    assert!(matches!(&changes[..], [Change::Upsert { item }] if item.id == "agy:r1"));
    assert!(open.read_growth().unwrap().is_empty(), "nothing new");
    // A tool call is a reply row, as in a Claude session's count.
    assert_eq!(
        open.model().messages(),
        3,
        "a prompt, the call and the reply"
    );
}

/// An Antigravity session has no file the index lists: the state opens its rows from the log the
/// engine keeps under its id, and says plainly when there is none.
#[test]
fn the_state_opens_an_antigravity_session_from_its_log() {
    use hive_core::agy::{Entry, Log, Logs};
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("claude/projects")).unwrap();
    std::fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    let logs = Logs::default();
    let log = Log::new();
    log.push(&Entry::Prompt {
        id: "hive-u1".into(),
        text: "hello".into(),
        images: 0,
    });
    log.push(&Entry::Reply {
        id: "r1".into(),
        text: "hi".into(),
    });
    logs.insert("agy-session", log);
    let state = State::open(
        ClaudeRoot::at(tmp.path().join("claude")),
        &tmp.path().join("Hive"),
    )
    .with_agy_logs(logs);
    let (page, _) = state.open_session("agy-session").unwrap();
    let ids: Vec<&str> = page.items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["agy:hive-u1", "agy:r1"]);
    assert!(state.open_session("no-such-session").is_err());
}

/// The user's choice of 2026-12-01: Hive keeps a list of the Antigravity sessions it started, so
/// each is listed in its folder's project across restarts; a past one with no copy opens to no
/// rows, with no process started, until the user loads it (since the review's finding 5 with no
/// placeholder row; the composer says agy keeps it).
#[test]
fn an_antigravity_session_is_listed_across_restarts_and_opens_with_no_process() {
    use hive_core::agy::Logs;
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("claude/projects")).unwrap();
    std::fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    let cwd = tmp.path().join("proj").to_string_lossy().into_owned();
    let open = || {
        State::open(
            ClaudeRoot::at(tmp.path().join("claude")),
            &tmp.path().join("Hive"),
        )
        .with_agy_logs(Logs::default())
    };
    let mut state = open();
    state.record_agy("agy-1", &cwd, None, 10).unwrap();
    state
        .record_agy("agy-1", &cwd, Some("Run echo hive"), 20)
        .unwrap();
    let listed = |state: &State| {
        state
            .overview()
            .tiles
            .iter()
            .flat_map(|t| t.sessions.iter())
            .find(|s| s.id == "agy-1")
            .map(|s| (s.title.clone(), s.engine))
    };
    assert_eq!(
        listed(&state),
        Some((
            Some("Run echo hive".into()),
            Some(hive_core::index::Engine::Antigravity)
        ))
    );
    // After a restart, from Hive's own file.
    let state = open();
    assert!(listed(&state).is_some());
    let (page, _) = state.open_session("agy-1").unwrap();
    assert!(page.items.is_empty(), "{:?}", page.items);
}

/// The user's report, 2026-12-01: a new Antigravity session's second message said "Hive does not
/// know this project's folder". The UI lets go of a draft once its session has rows, and finds the
/// session's folder in the overview from then on; recording the session must therefore hand back
/// the overview that lists it, for the shell to send, and nothing when a record changes nothing
/// shown.
#[test]
fn recording_an_antigravity_session_hands_back_the_overview_listing_it() {
    use hive_core::agy::Logs;
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("claude/projects")).unwrap();
    std::fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    let cwd = tmp.path().join("proj").to_string_lossy().into_owned();
    let mut state = State::open(
        ClaudeRoot::at(tmp.path().join("claude")),
        &tmp.path().join("Hive"),
    )
    .with_agy_logs(Logs::default());
    let overview = state
        .record_agy("agy-1", &cwd, None, 10)
        .unwrap()
        .expect("the overview changed");
    let tile = overview
        .tiles
        .iter()
        .find(|t| t.sessions.iter().any(|s| s.id == "agy-1"))
        .expect("the session is listed");
    assert_eq!(tile.path.as_deref(), Some(cwd.as_str()));
    assert!(
        state.record_agy("agy-1", &cwd, None, 10).unwrap().is_none(),
        "the same record again changes nothing shown"
    );
}

/// The user's report, 2026-12-02: switching a new session to an Antigravity model made its tab
/// go, with "Hive does not know this project's folder". The draft's agy started, and its log,
/// empty and under the draft's id, opened as a session: the UI lets go of a draft whose session
/// opens. A draft's log opens only once it holds a row, as a Claude draft only once its
/// transcript exists; agy has named the session by then.
#[test]
fn an_antigravity_drafts_empty_log_is_no_session_yet() {
    use hive_core::agy::{Entry, Log, Logs};
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("claude/projects")).unwrap();
    std::fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    let logs = Logs::default();
    let state = State::open(
        ClaudeRoot::at(tmp.path().join("claude")),
        &tmp.path().join("Hive"),
    )
    .with_agy_logs(logs.clone());
    let log = Log::new();
    logs.insert("draft-1", log.clone());
    assert!(
        state.opening("draft-1").is_err(),
        "an empty draft log opened"
    );
    log.push(&Entry::Prompt {
        id: "u1".into(),
        text: "hello".into(),
        images: 0,
    });
    assert!(state.opening("draft-1").is_ok(), "a log with a row opens");
}

/// The user's choice of 2026-12-02 (option A): Hive keeps its own copy of an Antigravity
/// session's rows, so after a restart the session opens to them, with no process started and no
/// Load conversation needed.
#[test]
fn a_past_antigravity_session_opens_to_hives_copy_of_its_rows() {
    use hive_core::agy::{Entry, Log, Logs};
    use hive_core::render::ItemBody;
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("claude/projects")).unwrap();
    std::fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    let cwd = tmp.path().join("proj").to_string_lossy().into_owned();
    let open = |logs: Logs| {
        State::open(
            ClaudeRoot::at(tmp.path().join("claude")),
            &tmp.path().join("Hive"),
        )
        .with_agy_logs(logs)
    };
    let logs = Logs::default();
    let mut state = open(logs.clone());
    state.record_agy("agy-1", &cwd, None, 10).unwrap();
    let log = Log::new();
    log.push(&Entry::Prompt {
        id: "u1".into(),
        text: "hello".into(),
        images: 0,
    });
    log.push(&Entry::Reply {
        id: "r1".into(),
        text: "Hello! How can I help?".into(),
    });
    logs.insert("agy-1", log);
    state.save_agy_log("agy-1").unwrap();
    // A restart: no log in memory.
    let state = open(Logs::default());
    let (page, _) = state.open_session("agy-1").unwrap();
    let kinds: Vec<&str> = page
        .items
        .iter()
        .map(|i| match &i.body {
            ItemBody::Prompt(_) => "prompt",
            ItemBody::Reply(_) => "reply",
            ItemBody::Notice(_) => "notice",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["prompt", "reply"]);
    // One with no copy opens to no rows, waiting on Load conversation.
    let mut state = state;
    state.record_agy("agy-2", &cwd, None, 20).unwrap();
    let (page, _) = state.open_session("agy-2").unwrap();
    assert!(page.items.is_empty(), "{:?}", page.items);
}

/// An id agy names is a file's name only when it is a plain one: none reaches outside the
/// folder Hive keeps its copies in.
#[test]
fn no_copy_is_kept_under_an_id_that_is_not_a_plain_name() {
    use hive_core::agy::{Entry, Log, Logs};
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("claude/projects")).unwrap();
    std::fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    let logs = Logs::default();
    let state = State::open(
        ClaudeRoot::at(tmp.path().join("claude")),
        &tmp.path().join("Hive"),
    )
    .with_agy_logs(logs.clone());
    let log = Log::new();
    log.push(&Entry::Notice {
        id: "n".into(),
        text: "x".into(),
    });
    for id in ["../escape", "a/b", "c:d", ""] {
        logs.insert(id, log.clone());
        assert!(state.save_agy_log(id).is_err(), "{id:?}");
    }
    assert!(!tmp.path().join("escape.jsonl").exists());
    assert!(!tmp.path().join("Hive/escape.jsonl").exists());
}

/// The spec's amendment of 2026-12-03: an image agy made for a session Hive lists is read for
/// its chat; the same folder of a session Hive does not list is not.
#[test]
fn an_image_is_read_only_for_an_antigravity_session_hive_lists() {
    use hive_core::agy::Logs;
    use hive_core::antigravity_paths::AntigravityRoot;
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("claude/projects")).unwrap();
    std::fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    let agy = AntigravityRoot::at(tmp.path().join("agy-data"));
    for session in ["listed", "unlisted"] {
        let folder = agy.dir().join("antigravity-cli/brain").join(session);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("dog.jpg"), b"jpeg").unwrap();
    }
    let mut state = State::open(
        ClaudeRoot::at(tmp.path().join("claude")),
        &tmp.path().join("Hive"),
    )
    .with_agy_logs(Logs::default())
    .closing_antigravity(agy);
    let cwd = tmp.path().join("proj").to_string_lossy().into_owned();
    state.record_agy("listed", &cwd, None, 10).unwrap();
    let (path, media) = state.agy_image("listed", "dog.jpg").unwrap();
    assert_eq!(std::fs::read(path).unwrap(), b"jpeg");
    assert_eq!(media, "image/jpeg");
    assert!(state.agy_image("unlisted", "dog.jpg").is_err());
}

/// Review finding 5 (7b.38): a past Antigravity session with no copy opens to no row of Hive's
/// own; the composer says agy keeps it beside Load conversation, so no placeholder row stays
/// above the conversation once it is loaded, nor reaches Hive's copy.
#[test]
fn r5_a_past_session_with_no_copy_opens_to_no_placeholder_row() {
    use hive_core::agy::Logs;
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("claude/projects")).unwrap();
    std::fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    let mut state = State::open(
        ClaudeRoot::at(tmp.path().join("claude")),
        &tmp.path().join("Hive"),
    )
    .with_agy_logs(Logs::default());
    let cwd = tmp.path().join("proj").to_string_lossy().into_owned();
    state.record_agy("agy-1", &cwd, None, 10).unwrap();
    let (page, _) = state.open_session("agy-1").unwrap();
    assert!(page.items.is_empty(), "{:?}", page.items);
}

/// Review finding 7 (7b.38): an Antigravity session is never live elsewhere, as agy keeps no
/// listing: its tab says not live, never "unknown", while Claude's listing is not read.
#[test]
fn r7_an_antigravity_sessions_tab_is_not_live_whatever_claudes_listing_says() {
    use hive_core::agy::Logs;
    use hive_core::overview::SessionLive;
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("claude/projects")).unwrap();
    std::fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    let mut state = State::open(
        ClaudeRoot::at(tmp.path().join("claude")),
        &tmp.path().join("Hive"),
    )
    .with_agy_logs(Logs::default());
    let cwd = tmp.path().join("proj").to_string_lossy().into_owned();
    state.record_agy("agy-1", &cwd, None, 10).unwrap();
    let live = state
        .overview()
        .tiles
        .iter()
        .flat_map(|t| t.sessions.iter())
        .find(|s| s.id == "agy-1")
        .map(|s| s.live);
    assert_eq!(live, Some(SessionLive::NotLive));
}

/// 7b.39, Load again (decided by the user 2026-12-03, task t513): a session's rows are let go,
/// so it opens to none and agy's replay fills a fresh log; Hive's copy on disk stays until that
/// load settles. Only for a session Hive lists.
#[test]
fn load_again_opens_the_session_to_a_fresh_log_and_keeps_the_copy_until_then() {
    use hive_core::agy::{Entry, Log, Logs};
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("claude/projects")).unwrap();
    std::fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    let logs = Logs::default();
    let mut state = State::open(
        ClaudeRoot::at(tmp.path().join("claude")),
        &tmp.path().join("Hive"),
    )
    .with_agy_logs(logs.clone());
    let cwd = tmp.path().join("proj").to_string_lossy().into_owned();
    state.record_agy("agy-1", &cwd, None, 10).unwrap();
    let log = Log::new();
    log.push(&Entry::Prompt {
        id: "u1".into(),
        text: "partial".into(),
        images: 0,
    });
    logs.insert("agy-1", log);
    state.save_agy_log("agy-1").unwrap();
    let (page, _) = state.open_session("agy-1").unwrap();
    assert_eq!(page.items.len(), 1);
    state.load_again_agy("agy-1").unwrap();
    let (page, _) = state.open_session("agy-1").unwrap();
    assert!(page.items.is_empty(), "{:?}", page.items);
    assert!(
        logs.get("agy-1").unwrap().is_empty(),
        "a fresh log for the replay"
    );
    let copy = tmp.path().join("Hive/antigravity/agy-1.jsonl");
    assert!(std::fs::read_to_string(copy).unwrap().contains("partial"));
    assert!(state.load_again_agy("not-listed").is_err());
}
