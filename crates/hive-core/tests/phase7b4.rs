//! Phase 7b.4 in core: pinned projects (decided 2026-10-25: kept in the layout, version 4, in the
//! order pinned; a hidden project keeps its pin but is not listed) and the rail's open state kept
//! in the settings (version 2); each project's notes and wiki link, kept in a notes file of their
//! own (decided 2026-10-25).

use std::fs;
use std::path::{Path, PathBuf};

use hive_core::claude_paths::ClaudeRoot;
use hive_core::state::State;
use serde_json::json;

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
    assert!(text.contains("\"version\": 4"), "{text}");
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
    assert!(text.contains("\"version\": 2"), "{text}");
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
