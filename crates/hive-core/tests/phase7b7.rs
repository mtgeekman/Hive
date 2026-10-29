//! Phase 7b.7 in core: settings version 5, the right panel folded per project (items 39 and 40,
//! decided 2026-10-28: the whole pane and each section, kept per project across restarts).

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::settings::SETTINGS_VERSION;
use hive_core::state::State;
use serde_json::json;

struct Root {
    tmp: tempfile::TempDir,
}

impl Root {
    /// Two projects, at `E:\a` and `E:\b`.
    fn two() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        for (folder, cwd) in [("E--a", "E:\\a"), ("E--b", "E:\\b")] {
            let dir = tmp.path().join("claude").join("projects").join(folder);
            fs::create_dir_all(&dir).unwrap();
            let line = json!({"type": "user", "uuid": "u0", "parentUuid": null, "isSidechain": false,
                              "cwd": cwd, "timestamp": "2026-10-29T10:00:00.000Z",
                              "message": {"role": "user", "content": "hello"}});
            fs::write(dir.join("s1.jsonl"), format!("{line}\n")).unwrap();
        }
        Self { tmp }
    }

    fn open(&self) -> State {
        State::open(
            ClaudeRoot::at(self.tmp.path().join("claude")),
            &self.tmp.path().join("Hive"),
        )
    }

    fn file(&self) -> serde_json::Value {
        let path = self.tmp.path().join("Hive").join("settings.json");
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
    }
}

#[test]
fn what_each_project_folds_is_kept_across_a_restart() {
    let r = Root::two();
    let mut state = r.open();
    state.set_folded("E:\\a", "panel", true).unwrap();
    state.set_folded("E:\\a", "jobs", true).unwrap();
    let s = state.set_folded("E:\\b", "files", true).unwrap();
    assert_eq!(
        s.folded["E:\\a"].iter().collect::<Vec<_>>(),
        ["jobs", "panel"]
    );
    assert_eq!(SETTINGS_VERSION, 5);
    assert_eq!(r.file()["version"], 5);
    assert_eq!(r.file()["folded"]["E:\\b"], json!(["files"]));
    drop(state);
    let mut again = r.open();
    assert_eq!(again.settings().folded, s.folded);
    // Unfolding the last part leaves the project out of the file.
    let s = again.set_folded("E:\\b", "files", false).unwrap();
    assert!(!s.folded.contains_key("E:\\b"));
    assert_eq!(r.file()["folded"].get("E:\\b"), None);
}

#[test]
fn only_a_project_and_a_part_the_panel_has_fold() {
    let r = Root::two();
    let mut state = r.open();
    assert!(state.set_folded("E:\\nowhere", "panel", true).is_err());
    let refused = state.set_folded("E:\\a", "sidebar", true).unwrap_err();
    assert!(refused.contains("sidebar"), "{refused}");
    assert!(state.settings().folded.is_empty());
}
