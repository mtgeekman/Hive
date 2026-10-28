//! Phase 7b.6 in core: settings version 4, the terminal's key (item 35), the composer's height
//! (item 36) and where a chat link's plain click opens (item 38), decided 2026-10-28.

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::settings::{LinkClick, SETTINGS_VERSION};
use hive_core::state::State;

struct Root {
    tmp: tempfile::TempDir,
}

impl Root {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("claude").join("projects")).unwrap();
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
fn the_new_choices_are_kept_across_a_restart() {
    let r = Root::new();
    let mut state = r.open();
    state
        .set_terminal_key(Some("Alt+Backquote".into()))
        .unwrap();
    state.set_composer_height(Some(180)).unwrap();
    let shown = state.set_link_click(LinkClick::Preview).unwrap();
    assert_eq!(shown.terminal_key.as_deref(), Some("Alt+Backquote"));
    assert_eq!(SETTINGS_VERSION, 4);
    assert_eq!(r.file()["version"], 4);
    assert_eq!(r.file()["terminalKey"], "Alt+Backquote");
    assert_eq!(r.file()["composerHeight"], 180);
    assert_eq!(r.file()["linkClick"], "preview");
    drop(state);
    let again = r.open().settings();
    assert_eq!(again.terminal_key.as_deref(), Some("Alt+Backquote"));
    assert_eq!(again.composer_height, Some(180));
    assert_eq!(again.link_click, LinkClick::Preview);
}

#[test]
fn none_and_the_default_key_put_each_back() {
    let r = Root::new();
    let mut state = r.open();
    state
        .set_terminal_key(Some("Ctrl+Alt+KeyT".into()))
        .unwrap();
    state.set_composer_height(Some(300)).unwrap();
    assert_eq!(state.set_terminal_key(None).unwrap().terminal_key, None);
    state
        .set_terminal_key(Some("Ctrl+Alt+KeyT".into()))
        .unwrap();
    let back = state
        .set_terminal_key(Some("Ctrl+Backquote".into()))
        .unwrap();
    assert_eq!(
        back.terminal_key, None,
        "Ctrl+` chosen again is kept as the default"
    );
    assert_eq!(
        state.set_composer_height(None).unwrap().composer_height,
        None
    );
    assert_eq!(
        state.set_link_click(LinkClick::Browser).unwrap().link_click,
        LinkClick::Browser
    );
}

#[test]
fn a_sessions_folder_names_its_projects_key() {
    let r = Root::new();
    let folder = r
        .tmp
        .path()
        .join("claude")
        .join("projects")
        .join("E--work-atlas");
    fs::create_dir_all(&folder).unwrap();
    let line = serde_json::json!({"type": "user", "uuid": "u0", "parentUuid": null,
        "isSidechain": false, "cwd": "E:\\work\\atlas", "timestamp": "2026-10-28T10:00:00.000Z",
        "message": {"role": "user", "content": "hello"}});
    fs::write(folder.join("s1.jsonl"), format!("{line}\n")).unwrap();
    let state = r.open();
    assert_eq!(state.project_key_at("E:\\work\\atlas"), "E:\\work\\atlas");
    // A folder no project has yet is its own key, as a new project's tile is.
    assert_eq!(state.project_key_at("E:\\work\\new"), "E:\\work\\new");
}

#[test]
fn a_choice_that_cannot_be_kept_is_refused_and_changes_nothing() {
    let r = Root::new();
    let mut state = r.open();
    state.set_terminal_key(Some("Alt+KeyJ".into())).unwrap();
    state.set_composer_height(Some(200)).unwrap();
    let before = fs::read_to_string(r.tmp.path().join("Hive").join("settings.json")).unwrap();
    let key = state
        .set_terminal_key(Some("Ctrl+KeyC".into()))
        .unwrap_err();
    assert!(key.contains("control character"), "{key}");
    for px in [51, 2001] {
        let height = state.set_composer_height(Some(px)).unwrap_err();
        assert!(height.contains("52 to 2000"), "{height}");
    }
    assert_eq!(state.settings().terminal_key.as_deref(), Some("Alt+KeyJ"));
    assert_eq!(state.settings().composer_height, Some(200));
    let after = fs::read_to_string(r.tmp.path().join("Hive").join("settings.json")).unwrap();
    assert_eq!(before, after);
    // The ends of the range are kept.
    state.set_composer_height(Some(52)).unwrap();
    state.set_composer_height(Some(2000)).unwrap();
}

/// 7b.6 review finding 2: a session's Always allow (its preview may open any host) is kept by the
/// session's id across a restart (decided 2026-10-28), and the right panel's Stop takes it back.
#[test]
fn rv2_a_sessions_always_allow_is_kept_across_a_restart() {
    let r = Root::new();
    let mut state = r.open();
    let shown = state.set_open_site("s1", true).unwrap();
    assert!(shown.open_sites.contains("s1"));
    state.set_open_site("s2", true).unwrap();
    state.set_open_site("s2", true).unwrap();
    assert_eq!(r.file()["openSites"], serde_json::json!(["s1", "s2"]));
    drop(state);
    let mut again = r.open();
    assert_eq!(again.settings().open_sites.len(), 2);
    let off = again.set_open_site("s1", false).unwrap();
    assert_eq!(off.open_sites.iter().collect::<Vec<_>>(), ["s2"]);
    assert_eq!(r.file()["openSites"], serde_json::json!(["s2"]));
}
