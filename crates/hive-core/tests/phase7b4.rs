//! Phase 7b.4 in core: pinned projects (decided 2026-10-25: kept in the layout, version 4, in the
//! order pinned; a hidden project keeps its pin but is not listed) and the rail's open state kept
//! in the settings (version 2).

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
