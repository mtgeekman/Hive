//! Core's window state over a temporary Claude data directory: placement and the layout
//! surviving a restart, rescans, live listings, and session pages.

use std::fs;
use std::path::{Path, PathBuf};

use hive_core::claude_paths::ClaudeRoot;
use hive_core::grid::ORIGIN;
use hive_core::layout::Cell;
use hive_core::live::{Agent, Live, Whereabouts};
use hive_core::overview::{Overview, SessionLive};
use hive_core::render::{ItemBody, PayloadRef};
use hive_core::state::{PAGE_ITEMS, State, read_history};
use hive_core::transcript::open::Payload;
use serde_json::{Value, json};

fn line(value: Value) -> String {
    let mut text = serde_json::to_string(&value).unwrap();
    text.push('\n');
    text
}

/// `n` prompts in a chain, in project `cwd`.
fn prompts(cwd: &str, n: usize) -> String {
    (0..n)
        .map(|i| {
            let parent = (i > 0).then(|| format!("u{}", i - 1));
            line(
                json!({"type": "user", "uuid": format!("u{i}"), "parentUuid": parent,
                        "isSidechain": false, "cwd": cwd,
                        "timestamp": "2026-10-18T10:00:00.000Z",
                        "message": {"role": "user", "content": format!("prompt {i}")}}),
            )
        })
        .collect()
}

struct Root {
    tmp: tempfile::TempDir,
    root: ClaudeRoot,
}

impl Root {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = ClaudeRoot::at(tmp.path().join("claude"));
        fs::create_dir_all(root.projects()).unwrap();
        Self { tmp, root }
    }

    fn session(&self, folder: &str, id: &str, text: &str) -> PathBuf {
        let dir = self.root.projects().join(folder);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{id}.jsonl"));
        fs::write(&path, text).unwrap();
        path
    }

    fn layout_dir(&self) -> PathBuf {
        self.tmp.path().join("Hive")
    }

    fn open(&self) -> State {
        State::open(self.root.clone(), &self.layout_dir())
    }
}

fn set_mtime(path: &Path, secs_ago: u64) {
    let when = std::time::SystemTime::now() - std::time::Duration::from_secs(secs_ago);
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(when).unwrap();
}

/// Three projects, newest first: E:\new, E:\mid, E:\old.
fn three(r: &Root) {
    let old = r.session("E--old", "o1", &prompts("E:\\old", 2));
    let mid = r.session("E--mid", "m1", &prompts("E:\\mid", 2));
    r.session("E--new", "n1", &prompts("E:\\new", 2));
    set_mtime(&old, 300);
    set_mtime(&mid, 200);
}

/// What the overview shows, without the revision every overview gets.
fn shown(overview: Overview) -> Overview {
    Overview {
        revision: 0,
        ..overview
    }
}

fn names(state: &State) -> Vec<String> {
    let tiles = state.overview().tiles;
    tiles.into_iter().map(|t| t.name).collect()
}

fn cell_of(state: &State, name: &str) -> Cell {
    let tiles = state.overview().tiles;
    tiles.into_iter().find(|t| t.name == name).unwrap().cell
}

#[test]
fn opening_places_every_project_and_saves_the_layout() {
    let r = Root::new();
    three(&r);
    let state = r.open();
    assert_eq!(names(&state), ["new", "mid", "old"]);
    assert_eq!(
        cell_of(&state, "new"),
        ORIGIN,
        "the most recent at the centre"
    );
    assert!(r.layout_dir().join("layout.json").is_file());
    assert_eq!(state.overview().layout_notice, None);
}

#[test]
fn the_layout_survives_a_restart() {
    let r = Root::new();
    three(&r);
    let mut state = r.open();
    let target = Cell { q: 4, r: -2 };
    state.place("E:\\old", target);
    state.set_hidden("E:\\mid", true);
    state
        .create_region("Active", &[ORIGIN, Cell { q: 1, r: 0 }])
        .unwrap();
    let before = state.overview();
    drop(state);
    let again = r.open().overview();
    assert_eq!(shown(again.clone()), shown(before));
    assert_eq!(
        again.tiles.iter().find(|t| t.name == "old").unwrap().cell,
        target
    );
    assert_eq!(again.hidden[0].name, "mid");
    assert_eq!(again.regions[0].name, "Active");
}

#[test]
fn placing_on_a_tile_swaps_and_showing_returns_a_hidden_tile() {
    let r = Root::new();
    three(&r);
    let mut state = r.open();
    let (new, old) = (cell_of(&state, "new"), cell_of(&state, "old"));
    state.place("E:\\new", old);
    assert_eq!((cell_of(&state, "new"), cell_of(&state, "old")), (old, new));
    let overview = state.set_hidden("E:\\new", true);
    assert!(overview.tiles.iter().all(|t| t.name != "new"));
    let overview = state.set_hidden("E:\\new", false);
    let back = overview.tiles.iter().find(|t| t.name == "new").unwrap();
    assert_eq!(back.cell, old, "back on its own cell");
    assert!(overview.hidden.is_empty());
}

#[test]
fn region_errors_change_nothing() {
    let r = Root::new();
    three(&r);
    let mut state = r.open();
    let before = state.overview();
    assert!(state.create_region("", &[ORIGIN]).is_err());
    assert!(state.update_region("r7", Some("x"), None).is_err());
    assert!(state.delete_region("r7").is_err());
    assert_eq!(shown(state.overview()), shown(before));
}

#[test]
fn tidy_orders_a_region_by_activity() {
    let r = Root::new();
    three(&r);
    let mut state = r.open();
    let cells = [Cell { q: 5, r: 0 }, Cell { q: 6, r: 0 }];
    state.place("E:\\old", cells[0]);
    state.place("E:\\new", cells[1]);
    state.create_region("Pair", &cells).unwrap();
    state.tidy();
    assert_eq!(cell_of(&state, "new"), cells[0]);
    assert_eq!(cell_of(&state, "old"), cells[1]);
}

#[test]
fn a_rescan_reports_only_a_change_the_view_shows() {
    let r = Root::new();
    three(&r);
    let mut state = r.open();
    assert_eq!(state.rescan(), None, "nothing changed on disk");
    r.session("E--fresh", "f1", &prompts("E:\\fresh", 1));
    let overview = state.rescan().expect("a new project shows");
    let fresh = overview.tiles.iter().find(|t| t.name == "fresh").unwrap();
    let taken: Vec<Cell> = overview
        .tiles
        .iter()
        .filter(|t| t.name != "fresh")
        .map(|t| t.cell)
        .collect();
    assert!(!taken.contains(&fresh.cell));
    assert!(
        r.layout_dir().join("layout.json").is_file()
            && fs::read_to_string(r.layout_dir().join("layout.json"))
                .unwrap()
                .contains("E:\\\\fresh"),
        "the new project's cell is saved"
    );
    assert_eq!(state.rescan(), None);
}

#[test]
fn a_live_listing_reports_only_a_change_the_view_shows() {
    let r = Root::new();
    three(&r);
    let mut state = r.open();
    let agent = |status: &str| Agent {
        pid: 9,
        session_id: "m1".into(),
        status: status.into(),
        kind: Some("interactive".into()),
        cwd: Some("E:\\mid".into()),
        name: None,
        started_at_ms: None,
    };
    let overview = state.set_live(Live::Listed(vec![agent("busy")])).unwrap();
    let mid = overview.tiles.iter().find(|t| t.name == "mid").unwrap();
    assert_eq!((mid.live, mid.busy), (1, 1));
    assert_eq!(mid.sessions[0].live, SessionLive::Busy);
    assert_eq!(state.set_live(Live::Listed(vec![agent("busy")])), None);
    assert!(state.set_live(Live::Listed(vec![agent("idle")])).is_some());
}

#[test]
fn a_session_is_live_elsewhere_only_under_a_pid_hive_did_not_start() {
    let r = Root::new();
    three(&r);
    let mut state = r.open();
    let none = std::collections::HashSet::new();
    assert_eq!(
        state.whereabouts("m1", &none),
        Whereabouts::Unknown,
        "no listing yet"
    );
    let agent = Agent {
        pid: 9,
        session_id: "m1".into(),
        status: "idle".into(),
        kind: Some("interactive".into()),
        cwd: None,
        name: None,
        started_at_ms: None,
    };
    state.set_live(Live::Listed(vec![agent]));
    assert_eq!(
        state.whereabouts("m1", &none),
        Whereabouts::Elsewhere { busy: false }
    );
    let hive = std::collections::HashSet::from([9]);
    assert_eq!(state.whereabouts("m1", &hive), Whereabouts::InHive);
    assert_eq!(state.whereabouts("other", &none), Whereabouts::NotLive);
    state.set_live(Live::Unavailable("no agents command".into()));
    assert_eq!(state.whereabouts("m1", &hive), Whereabouts::Unknown);
}

#[test]
fn a_session_opens_once_and_pages_back_to_its_start() {
    let r = Root::new();
    let total = PAGE_ITEMS * 2 + 7;
    r.session("E--big", "big", &prompts("E:\\big", total));
    let state = r.open();
    let (page, shared) = state.open_session("big").unwrap();
    assert_eq!(page.items.len(), PAGE_ITEMS);
    assert!(page.more);
    let ItemBody::Prompt(last) = &page.items.last().unwrap().body else {
        panic!()
    };
    assert_eq!(last.text, format!("prompt {}", total - 1));
    read_history(&shared).unwrap();
    let mut first = page.items[0].pos;
    let mut seen = page.items.len();
    loop {
        let earlier = state.earlier("big", first).unwrap();
        assert!(earlier.complete);
        seen += earlier.items.len();
        first = earlier.items[0].pos;
        if !earlier.more {
            break;
        }
    }
    assert_eq!(seen, total);
    let (again, _) = state.open_session("big").unwrap();
    assert_eq!(again.items, page.items);
    assert_eq!(state.counters().opened, 1, "the second open parsed nothing");
}

/// A message sent early in a long turn has arrived, though the page shown starts far below its
/// row: the page names it, or the chat shows it as still on its way (the user, 2027-01-01).
#[test]
fn a_page_names_the_sent_messages_above_it() {
    let r = Root::new();
    let total = PAGE_ITEMS + 3;
    let command = line(
        json!({"type": "user", "uuid": "c0", "parentUuid": null, "isSidechain": false,
                "cwd": "E:\\big", "timestamp": "2026-10-18T10:00:00.000Z",
                "message": {"role": "user", "content":
                    "<command-name>/review</command-name>\n<command-message>review</command-message>\n<command-args></command-args>"}}),
    );
    r.session("E--big", "big", &(command + &prompts("E:\\big", total)));
    let state = r.open();
    let (page, shared) = state.open_session("big").unwrap();
    read_history(&shared).unwrap();
    // Oldest last: the newest are the ones a running turn can still hold.
    let above = ["u2", "u1", "u0", "c0"];
    assert_eq!(state.latest("big", PAGE_ITEMS).unwrap().sent_before, above);
    // A page that holds them, or the first page, has none above it.
    let first = page.items[0].pos;
    assert!(state.earlier("big", first).unwrap().sent_before.is_empty());
    assert!(
        state
            .latest("big", total + 1)
            .unwrap()
            .sent_before
            .is_empty()
    );
}

/// 7b.54 review finding 3: a page looks only so far above itself for sent messages, since the
/// transcript is held while it does.
#[test]
fn a_page_looks_a_bounded_way_up_for_sent_messages() {
    let r = Root::new();
    // Two prompts, then replies: the page is the last reply, the second prompt the 5,000th item
    // above it and the first the 5,001st. The items looked at count, not the messages found.
    let replies: String = (0..5_000)
        .map(|i| {
            let parent = if i == 0 { "u1".to_owned() } else { format!("a{}", i - 1) };
            line(
                json!({"type": "assistant", "uuid": format!("a{i}"), "parentUuid": parent,
                        "isSidechain": false, "cwd": "E:\\long",
                        "timestamp": "2026-10-18T10:00:00.000Z",
                        "message": {"id": format!("m{i}"), "role": "assistant", "model": "claude-test",
                                    "content": [{"type": "text", "text": "ok"}]}}),
            )
        })
        .collect();
    r.session("E--long", "long", &(prompts("E:\\long", 2) + &replies));
    let state = r.open();
    let (_, shared) = state.open_session("long").unwrap();
    read_history(&shared).unwrap();
    assert_eq!(state.latest("long", 5_002).unwrap().items.len(), 5_002);
    assert_eq!(state.latest("long", 1).unwrap().sent_before, ["u1"]);
}

#[test]
fn a_payload_is_read_from_an_open_session() {
    let r = Root::new();
    let result = "x".repeat(10_000);
    let lines = [
        line(
            json!({"type": "user", "uuid": "p", "parentUuid": null, "isSidechain": false,
                    "message": {"role": "user", "content": "run it"}}),
        ),
        line(
            json!({"type": "assistant", "uuid": "a", "parentUuid": "p", "isSidechain": false,
                    "message": {"id": "m", "role": "assistant", "content": [
                        {"type": "tool_use", "id": "t", "name": "Bash", "input": {"command": "ls"}}]}}),
        ),
        line(
            json!({"type": "user", "uuid": "r", "parentUuid": "a", "isSidechain": false,
                    "message": {"role": "user", "content": [
                        {"type": "tool_result", "tool_use_id": "t", "content": result}]}}),
        ),
    ];
    r.session("E--p", "s", &lines.concat());
    let state = r.open();
    let (page, _) = state.open_session("s").unwrap();
    let source: PayloadRef = page
        .items
        .iter()
        .find_map(|item| match &item.body {
            ItemBody::Reply(reply) => reply.blocks.iter().find_map(|b| match b {
                hive_core::render::ReplyBlock::Tool(call) => {
                    call.result.as_ref().map(|o| o.text.source)
                }
                _ => None,
            }),
            _ => None,
        })
        .expect("the tool result's preview");
    assert_eq!(
        state.payload("s", source).unwrap(),
        Payload::Text { text: result }
    );
}

#[test]
fn unknown_or_unopened_sessions_are_errors() {
    let r = Root::new();
    three(&r);
    let state = r.open();
    let Err(why) = state.open_session("nope") else {
        panic!("opened a session that does not exist")
    };
    assert!(why.contains("no session nope"), "{why}");
    assert!(state.earlier("n1", 0).unwrap_err().contains("not open"));
}

#[test]
fn a_layout_that_cannot_be_saved_says_so() {
    let r = Root::new();
    three(&r);
    let blocker = r.tmp.path().join("blocker");
    fs::write(&blocker, "a file where a folder should be").unwrap();
    let state = State::open(r.root.clone(), &blocker.join("Hive"));
    let notice = state.overview().layout_notice.expect("a notice");
    assert!(
        notice.contains("could not be saved") || notice.contains("will not be saved"),
        "{notice}"
    );
    assert_eq!(names(&state), ["new", "mid", "old"], "Hive still works");
}

#[test]
fn facts_and_a_patch_are_read_from_an_open_session() {
    let r = Root::new();
    let lines = [
        line(
            json!({"type": "user", "uuid": "p", "parentUuid": null, "isSidechain": false,
                    "gitBranch": "main", "message": {"role": "user", "content": "edit it"}}),
        ),
        line(
            json!({"type": "assistant", "uuid": "a", "parentUuid": "p", "isSidechain": false,
                    "message": {"id": "m", "role": "assistant", "model": "claude-opus-5-5", "content": [
                        {"type": "tool_use", "id": "t", "name": "Edit", "input": {"file_path": "a.rs"}}]}}),
        ),
        line(
            json!({"type": "user", "uuid": "r", "parentUuid": "a", "isSidechain": false,
                    "message": {"role": "user", "content": [
                        {"type": "tool_result", "tool_use_id": "t", "content": "updated"}]},
                    "toolUseResult": {"structuredPatch": [
                        {"oldStart": 1, "oldLines": 1, "newStart": 1, "newLines": 1, "lines": ["-a", "+b"]}]}}),
        ),
    ];
    r.session("E--p", "s", &lines.concat());
    let state = r.open();
    assert!(state.facts("s").is_err(), "a session not opened yet");
    let (page, _) = state.open_session("s").unwrap();
    let facts = state.facts("s").unwrap();
    assert_eq!(facts.branch.as_deref(), Some("main"));
    assert_eq!(facts.model.as_deref(), Some("claude-opus-5-5"));
    assert_eq!(facts.files.len(), 1);
    let source = page
        .items
        .iter()
        .find_map(|item| match &item.body {
            ItemBody::Reply(reply) => reply.blocks.iter().find_map(|b| match b {
                hive_core::render::ReplyBlock::Tool(call) => {
                    call.result.as_ref().map(|o| o.text.source)
                }
                _ => None,
            }),
            _ => None,
        })
        .expect("the edit's result");
    assert_eq!(
        state.patch("s", source).unwrap(),
        ["@@ -1,1 +1,1 @@", "-a", "+b"]
    );
}
