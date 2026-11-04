//! Phase 7b.4 in core: pinned projects (decided 2026-10-25: kept in the layout, version 4, in the
//! order pinned; a hidden project keeps its pin but is not listed) and the rail's open state kept
//! in the settings (version 2); each project's notes and wiki link, kept in a notes file of their
//! own (decided 2026-10-25); a search of a session's text, and the page a jump to a match far above
//! loads.

use std::fs;
use std::path::{Path, PathBuf};

use hive_core::claude_paths::ClaudeRoot;
use hive_core::render::{ItemBody, SEARCH_HITS_MAX};
use hive_core::settings::SETTINGS_VERSION;
use hive_core::state::{State, Window, read_history};
use serde_json::{Value, json};

struct Root {
    tmp: tempfile::TempDir,
    root: ClaudeRoot,
}

impl Root {
    /// Three projects, newest first: E:\new, E:\mid, E:\old.
    fn three() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = ClaudeRoot::at(tmp.path().join("claude"));
        let r = Self { tmp, root };
        for (folder, cwd, secs_ago) in [
            ("E--old", "E:\\old", 300),
            ("E--mid", "E:\\mid", 200),
            ("E--new", "E:\\new", 0),
        ] {
            let dir = r.root.projects().join(folder);
            fs::create_dir_all(&dir).unwrap();
            let path = dir.join("s1.jsonl");
            let line = json!({"type": "user", "uuid": "u0", "parentUuid": null, "isSidechain": false,
                              "cwd": cwd, "timestamp": "2026-10-25T10:00:00.000Z",
                              "message": {"role": "user", "content": "hello"}});
            fs::write(&path, format!("{line}\n")).unwrap();
            set_mtime(&path, secs_ago);
        }
        r
    }

    fn dir(&self) -> PathBuf {
        self.tmp.path().join("Hive")
    }

    fn open(&self) -> State {
        State::open(self.root.clone(), &self.dir())
    }
}

fn set_mtime(path: &Path, secs_ago: u64) {
    let when = std::time::SystemTime::now() - std::time::Duration::from_secs(secs_ago);
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(when).unwrap();
}

#[test]
fn pins_keep_the_order_pinned_and_survive_a_restart() {
    let r = Root::three();
    let mut state = r.open();
    assert!(state.overview().pinned.is_empty());
    state.set_pinned("E:\\old", true);
    let overview = state.set_pinned("E:\\new", true);
    assert_eq!(
        overview.pinned,
        ["E:\\old", "E:\\new"],
        "the order pinned, not by activity"
    );
    // Pinning again keeps its spot.
    assert_eq!(
        state.set_pinned("E:\\old", true).pinned,
        ["E:\\old", "E:\\new"]
    );
    assert_eq!(state.set_pinned("E:\\old", false).pinned, ["E:\\new"]);
    state.set_pinned("E:\\old", true);
    drop(state);
    let again = r.open();
    assert_eq!(again.overview().pinned, ["E:\\new", "E:\\old"]);
    let text = fs::read_to_string(r.dir().join("layout.json")).unwrap();
    assert!(
        text.contains(&format!(
            "\"version\": {}",
            hive_core::layout::LAYOUT_VERSION
        )),
        "{text}"
    );
}

#[test]
fn a_hidden_project_keeps_its_pin_but_is_not_listed() {
    let r = Root::three();
    let mut state = r.open();
    state.set_pinned("E:\\mid", true);
    state.set_pinned("E:\\old", true);
    assert_eq!(state.set_hidden("E:\\mid", true).pinned, ["E:\\old"]);
    assert_eq!(
        state.set_hidden("E:\\mid", false).pinned,
        ["E:\\mid", "E:\\old"]
    );
}

#[test]
fn pinning_what_is_no_project_changes_nothing() {
    let r = Root::three();
    let mut state = r.open();
    let before = fs::read_to_string(r.dir().join("layout.json")).unwrap();
    assert!(state.set_pinned("E:\\nowhere", true).pinned.is_empty());
    assert_eq!(
        fs::read_to_string(r.dir().join("layout.json")).unwrap(),
        before
    );
    // Unpinning what is not pinned writes nothing either.
    state.set_pinned("E:\\old", false);
    assert_eq!(
        fs::read_to_string(r.dir().join("layout.json")).unwrap(),
        before
    );
}

#[test]
fn the_rail_is_open_or_closed_as_last_left() {
    let r = Root::three();
    let mut state = r.open();
    assert!(!state.settings().rail_open);
    assert!(state.set_rail_open(true).unwrap().rail_open);
    drop(state);
    let mut again = r.open();
    assert!(again.settings().rail_open);
    let text = fs::read_to_string(r.dir().join("settings.json")).unwrap();
    // Written at the version of the day (2 when the rail's state came in; 3 since Phase 7b.5).
    assert!(
        text.contains(&format!("\"version\": {SETTINGS_VERSION}")),
        "{text}"
    );
    assert!(!again.set_rail_open(false).unwrap().rail_open);
    assert!(!r.open().settings().rail_open);
}

#[test]
fn a_projects_notes_and_wiki_link_are_kept_across_a_restart() {
    let r = Root::three();
    let mut state = r.open();
    assert!(state.notes().is_empty());
    let kept = state
        .set_notes(
            "E:\\mid",
            "## Next\n- the rail".into(),
            " https://wiki.example/hive ",
        )
        .unwrap();
    assert_eq!(kept.link.as_deref(), Some("https://wiki.example/hive"));
    drop(state);
    let mut again = r.open();
    let notes = again.notes();
    assert_eq!(notes["E:\\mid"].text, "## Next\n- the rail");
    assert_eq!(
        notes["E:\\mid"].link.as_deref(),
        Some("https://wiki.example/hive")
    );
    // Cleared, they leave the file.
    again.set_notes("E:\\mid", String::new(), "").unwrap();
    assert!(r.open().notes().is_empty());
}

#[test]
fn notes_are_refused_for_no_project_a_bad_link_or_past_the_most_kept() {
    let r = Root::three();
    let mut state = r.open();
    assert!(
        state
            .set_notes("E:\\nowhere", "x".into(), "")
            .unwrap_err()
            .contains("no project")
    );
    assert!(
        state
            .set_notes("E:\\old", "x".into(), "wiki/hive")
            .unwrap_err()
            .contains("not an http or https address")
    );
    let long = "a".repeat(hive_core::notes::NOTE_MAX_CHARS + 1);
    assert!(
        state
            .set_notes("E:\\old", long, "")
            .unwrap_err()
            .contains("at most")
    );
    assert!(state.notes().is_empty());
    assert!(!r.dir().join("notes.json").exists(), "nothing written");
    // The most kept is kept.
    let most = "a".repeat(hive_core::notes::NOTE_MAX_CHARS);
    assert!(state.set_notes("E:\\old", most, "").is_ok());
}

#[test]
fn a_notes_file_from_a_newer_hive_is_said_and_never_written() {
    let r = Root::three();
    fs::create_dir_all(r.dir()).unwrap();
    let newer = r#"{"version": 9, "projects": {"E:\\old": {"text": "from later"}}}"#;
    fs::write(r.dir().join("notes.json"), newer).unwrap();
    let mut state = r.open();
    let notice = state.overview().layout_notice.unwrap();
    assert!(notice.contains("notes version 9"), "{notice}");
    assert_eq!(state.notes()["E:\\old"].text, "from later");
    assert!(
        state
            .set_notes("E:\\old", "now".into(), "")
            .unwrap_err()
            .contains("not saved")
    );
    assert_eq!(
        fs::read_to_string(r.dir().join("notes.json")).unwrap(),
        newer
    );
}

/// A session in project E:/p whose lines are `lines`, opened whole in a window.
fn session(dir: &Path, lines: Vec<Value>) -> Window {
    let project = dir.join("claude/projects/E--p");
    fs::create_dir_all(&project).unwrap();
    let text: Vec<String> = lines.iter().map(|v| v.to_string()).collect();
    fs::write(project.join("s1.jsonl"), text.join("\n") + "\n").unwrap();
    let window = Window::new(State::open(
        ClaudeRoot::at(dir.join("claude")),
        &dir.join("Hive"),
    ));
    let (_, shared) = window.open_session("s1").unwrap();
    read_history(&shared).unwrap();
    window
}

fn base(kind: &str, uuid: &str, parent: Option<&str>) -> Value {
    json!({"type": kind, "uuid": uuid, "parentUuid": parent, "isSidechain": false,
           "timestamp": "2026-10-25T10:00:00.000Z", "cwd": "E:/p", "sessionId": "s1"})
}

fn with(mut v: Value, more: Value) -> Value {
    for (k, x) in more.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

fn prompt(uuid: &str, parent: Option<&str>, text: &str) -> Value {
    with(
        base("user", uuid, parent),
        json!({"message": {"role": "user", "content": text}}),
    )
}

#[test]
fn a_search_finds_what_the_chat_shows_without_regard_to_case_and_not_the_thinking() {
    let dir = tempfile::tempdir().unwrap();
    let window = session(
        dir.path(),
        vec![
            prompt("p1", None, "Why does the Stash fail?"),
            with(
                base("assistant", "a1", Some("p1")),
                json!({"message": {"id": "m1", "role": "assistant", "content": [
                    {"type": "thinking", "thinking": "the stash is locked", "signature": "x"},
                    {"type": "text", "text": "Looking at the STASH code."},
                    {"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": "git stash list"}}]}}),
            ),
            with(
                base("user", "r1", Some("a1")),
                json!({"message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1", "content": "stash@{0}: WIP"}]},
                       "sourceToolAssistantUUID": "a1"}),
            ),
            prompt("p2", Some("r1"), "unrelated"),
        ],
    );
    let found = window.search("s1", "stash").unwrap();
    assert!(found.complete);
    let words: Vec<String> = found.hits.iter().map(|h| h.found.clone()).collect();
    // The prompt, the reply's text, the call's subject and input, its result; never the thinking.
    assert_eq!(
        words,
        ["Stash", "STASH", "stash", "stash", "stash"],
        "{found:?}"
    );
    assert_eq!(found.total, 5);
    let first = &found.hits[0];
    assert_eq!(
        (first.before.as_str(), first.after.as_str()),
        ("Why does the ", " fail?")
    );
    assert_eq!(
        found.hits[1].item, found.hits[2].item,
        "the reply's text and its call are one item"
    );
    assert!(
        found.hits.windows(2).all(|w| w[0].pos <= w[1].pos),
        "file order"
    );
    assert!(window.search("s1", "locked").unwrap().hits.is_empty());
    assert!(window.search("s1", "").unwrap().hits.is_empty());
    assert!(
        window.search("nope", "stash").is_err(),
        "only an open session"
    );
}

#[test]
fn a_search_returns_the_most_matches_kept_and_counts_them_all() {
    let dir = tempfile::tempdir().unwrap();
    let mut lines = Vec::new();
    let mut parent: Option<String> = None;
    for i in 0..(SEARCH_HITS_MAX / 2 + 1) {
        let uuid = format!("p{i}");
        lines.push(prompt(&uuid, parent.as_deref(), "needle and needle"));
        parent = Some(uuid);
    }
    let window = session(dir.path(), lines);
    let found = window.search("s1", "NEEDLE").unwrap();
    assert_eq!(found.hits.len(), SEARCH_HITS_MAX);
    assert_eq!(found.total as usize, SEARCH_HITS_MAX + 2);
}

#[test]
fn a_long_texts_match_is_cut_to_its_neighbourhood_on_one_line() {
    let dir = tempfile::tempdir().unwrap();
    let long = format!("{}\nthe needle\n{}", "a".repeat(100), "b".repeat(200));
    let window = session(dir.path(), vec![prompt("p1", None, &long)]);
    let hit = &window.search("s1", "needle").unwrap().hits[0];
    assert_eq!(hit.before, format!("\u{2026}{} the ", "a".repeat(35)));
    assert_eq!(hit.after, format!(" {}\u{2026}", "b".repeat(79)));
}

#[test]
fn a_jump_far_above_loads_from_the_match_to_the_page_shown_with_a_little_above() {
    let dir = tempfile::tempdir().unwrap();
    let mut lines = Vec::new();
    let mut parent: Option<String> = None;
    for i in 0..30 {
        let uuid = format!("p{i}");
        lines.push(prompt(&uuid, parent.as_deref(), &format!("prompt {i}")));
        parent = Some(uuid);
    }
    let window = session(dir.path(), lines);
    let texts = |page: &hive_core::state::SessionPage| -> Vec<String> {
        page.items
            .iter()
            .filter_map(|i| match &i.body {
                ItemBody::Prompt(p) => Some(p.text.clone()),
                _ => None,
            })
            .collect()
    };
    let shown = window.latest("s1", 10).unwrap();
    let first_shown = shown.items[0].pos;
    let hit = &window.search("s1", "prompt 12").unwrap().hits[0];
    let page = window.back_to("s1", hit.pos, first_shown).unwrap();
    let expected: Vec<String> = (7..20).map(|i| format!("prompt {i}")).collect();
    assert_eq!(
        texts(&page),
        expected,
        "five above the match, then up to the first shown"
    );
    assert!(page.more);
    // From the very first item: nothing above, and no more.
    let first = window.search("s1", "prompt 0").unwrap().hits[0].pos;
    let page = window.back_to("s1", first, first_shown).unwrap();
    assert_eq!(texts(&page).len(), 20);
    assert!(!page.more);
    // Nothing between: a match already shown loads only what is above it.
    assert_eq!(
        window
            .back_to("s1", first_shown, first_shown)
            .unwrap()
            .items
            .len(),
        5
    );
}

#[test]
fn a_search_finds_a_notices_text() {
    let dir = tempfile::tempdir().unwrap();
    // A background task's report: a notice of its summary.
    let report =
        "<task-notification><summary>The stash server is overloaded</summary></task-notification>";
    let window = session(
        dir.path(),
        vec![prompt("p1", None, "go"), prompt("n1", Some("p1"), report)],
    );
    let found = window.search("s1", "STASH SERVER").unwrap();
    assert_eq!(found.total, 1, "{found:?}");
    assert_eq!(found.hits[0].found, "stash server");
}
