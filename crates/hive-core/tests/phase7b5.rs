//! Phase 7b.5 in core: pinned projects reordered by hand (decided 2026-10-27: drag in the rail
//! only reorders; a pin moves before another pin or to the end, named by project).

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
                              "cwd": cwd, "timestamp": "2026-10-27T10:00:00.000Z",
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

    fn layout(&self) -> String {
        fs::read_to_string(self.dir().join("layout.json")).unwrap()
    }
}

fn set_mtime(path: &Path, secs_ago: u64) {
    let when = std::time::SystemTime::now() - std::time::Duration::from_secs(secs_ago);
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(when).unwrap();
}

#[test]
fn a_moved_pin_keeps_its_new_place_across_a_restart() {
    let r = Root::three();
    let mut state = r.open();
    for key in ["E:\\old", "E:\\mid", "E:\\new"] {
        state.set_pinned(key, true);
    }
    assert_eq!(
        state.move_pin("E:\\new", Some("E:\\old")).pinned,
        ["E:\\new", "E:\\old", "E:\\mid"]
    );
    assert_eq!(
        state.move_pin("E:\\new", None).pinned,
        ["E:\\old", "E:\\mid", "E:\\new"]
    );
    state.move_pin("E:\\mid", Some("E:\\old"));
    drop(state);
    assert_eq!(
        r.open().overview().pinned,
        ["E:\\mid", "E:\\old", "E:\\new"]
    );
    // A new pin still goes after the others.
    let mut state = r.open();
    state.set_pinned("E:\\new", false);
    assert_eq!(
        state.set_pinned("E:\\new", true).pinned,
        ["E:\\mid", "E:\\old", "E:\\new"]
    );
}

#[test]
fn a_move_that_changes_nothing_writes_nothing() {
    let r = Root::three();
    let mut state = r.open();
    state.set_pinned("E:\\old", true);
    state.set_pinned("E:\\mid", true);
    // Set back in time, so a rewrite of the same text would still show as a new modified time.
    let path = r.dir().join("layout.json");
    set_mtime(&path, 600);
    let written = fs::metadata(&path).unwrap().modified().unwrap();
    let before = r.layout();
    for (key, to) in [
        ("E:\\old", Some("E:\\mid")),
        ("E:\\mid", None),
        ("E:\\new", None),
        ("E:\\old", Some("E:\\new")),
        ("E:\\old", Some("E:\\old")),
    ] {
        assert_eq!(state.move_pin(key, to).pinned, ["E:\\old", "E:\\mid"]);
        assert_eq!(
            fs::metadata(&path).unwrap().modified().unwrap(),
            written,
            "{key} before {to:?}"
        );
        assert_eq!(r.layout(), before, "{key} before {to:?}");
    }
}

#[test]
fn a_hidden_projects_pin_moves_with_the_list_it_is_kept_in() {
    let r = Root::three();
    let mut state = r.open();
    for key in ["E:\\old", "E:\\mid", "E:\\new"] {
        state.set_pinned(key, true);
    }
    // mid is hidden: the rail shows old, new; new moved before old keeps mid's pin after old.
    assert_eq!(
        state.set_hidden("E:\\mid", true).pinned,
        ["E:\\old", "E:\\new"]
    );
    assert_eq!(
        state.move_pin("E:\\new", Some("E:\\old")).pinned,
        ["E:\\new", "E:\\old"]
    );
    assert_eq!(
        state.set_hidden("E:\\mid", false).pinned,
        ["E:\\new", "E:\\old", "E:\\mid"]
    );
}
