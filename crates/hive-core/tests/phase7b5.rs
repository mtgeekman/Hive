//! Phase 7b.5 in core: pinned projects reordered by hand (decided 2026-10-27: drag in the rail
//! only reorders; a pin moves before another pin or to the end, named by project).

use std::fs;
use std::path::{Path, PathBuf};

use hive_core::claude_paths::ClaudeRoot;
use hive_core::settings::SETTINGS_VERSION;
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

// The settings page (item 32, decided 2026-10-27): the conversation's font and size, its
// background, and the folder Add project opens in, in settings version 3.

fn settings_file(r: &Root) -> serde_json::Value {
    serde_json::from_str(&fs::read_to_string(r.dir().join("settings.json")).unwrap()).unwrap()
}

#[test]
fn the_settings_pages_choices_are_kept_across_a_restart() {
    let r = Root::three();
    let mut state = r.open();
    state
        .set_chat_font(Some(" IBM Plex Sans ".into()), Some(17))
        .unwrap();
    state.set_chat_ground(Some("#1A2B3C".into())).unwrap();
    state
        .set_project_folder(Some(r"E:\Development".into()))
        .unwrap();
    drop(state);
    let s = r.open().settings();
    assert_eq!(s.chat_font.as_deref(), Some("IBM Plex Sans"));
    assert_eq!(s.chat_font_size, Some(17));
    assert_eq!(s.chat_ground.as_deref(), Some("#1a2b3c"));
    assert_eq!(s.project_folder.as_deref(), Some(r"E:\Development"));
    let file = settings_file(&r);
    assert_eq!(file["version"], SETTINGS_VERSION);
    assert_eq!(file["chatFont"], "IBM Plex Sans");
    assert_eq!(file["chatGround"], "#1a2b3c");
}

#[test]
fn none_puts_each_back_to_the_default() {
    let r = Root::three();
    let mut state = r.open();
    state.set_chat_font(Some("Arial".into()), Some(20)).unwrap();
    state.set_chat_ground(Some("#000000".into())).unwrap();
    state.set_project_folder(Some(r"E:\x".into())).unwrap();
    state.set_chat_font(None, None).unwrap();
    state.set_chat_ground(None).unwrap();
    let s = state.set_project_folder(None).unwrap();
    assert_eq!(
        (
            s.chat_font,
            s.chat_font_size,
            s.chat_ground,
            s.project_folder
        ),
        (None, None, None, None)
    );
}

#[test]
fn a_choice_that_cannot_be_kept_is_refused_and_changes_nothing() {
    let r = Root::three();
    let mut state = r.open();
    state.set_chat_font(Some("Arial".into()), Some(15)).unwrap();
    state.set_chat_ground(Some("#101010".into())).unwrap();
    let before = state.settings();
    for (family, size) in [
        (Some("   ".to_owned()), None),
        (Some("Bad\"Name".to_owned()), None),
        (Some(r"Bad\Name".to_owned()), None),
        (Some("Bad\nName".to_owned()), None),
        (Some("x".repeat(201)), None),
        (Some("Arial".to_owned()), Some(10)),
        (Some("Arial".to_owned()), Some(25)),
    ] {
        assert!(
            state.set_chat_font(family.clone(), size).is_err(),
            "{family:?} {size:?}"
        );
    }
    // Exactly 200 characters, and the ends of the size range, are kept.
    assert!(state.set_chat_font(Some("y".repeat(200)), Some(11)).is_ok());
    assert!(state.set_chat_font(Some("Arial".into()), Some(24)).is_ok());
    state.set_chat_font(Some("Arial".into()), Some(15)).unwrap();
    for colour in ["101010", "a101010", "#10101", "#1010100", "#10101g", "red"] {
        assert!(
            state.set_chat_ground(Some(colour.into())).is_err(),
            "{colour}"
        );
    }
    assert!(state.set_project_folder(Some("  ".into())).is_err());
    assert_eq!(state.settings(), before);
}

#[test]
fn a_version_2_settings_file_reads_with_the_new_choices_at_their_defaults() {
    let r = Root::three();
    fs::create_dir_all(r.dir()).unwrap();
    fs::write(
        r.dir().join("settings.json"),
        r#"{"version": 2, "timelineZoom": 40, "railOpen": true}"#,
    )
    .unwrap();
    let mut state = r.open();
    let s = state.settings();
    assert_eq!((s.timeline_zoom, s.rail_open), (Some(40), true));
    assert_eq!(s.chat_font, None);
    // The next change writes today's version and keeps what version 2 held.
    state.set_chat_ground(Some("#202020".into())).unwrap();
    let file = settings_file(&r);
    assert_eq!(file["version"], SETTINGS_VERSION);
    assert_eq!(file["timelineZoom"], 40);
    assert_eq!(file["railOpen"], true);
}

// The preview pane (item 33, decided 2026-10-27): each project's addresses, http or https; since
// Phase 7b.8 (item 52) a project's tabs, which replaced its one address.

#[test]
fn each_projects_preview_address_is_kept_across_a_restart() {
    let r = Root::three();
    let mut state = r.open();
    state
        .open_preview_tab(r"E:\new", " http://localhost:5173/ ", true)
        .unwrap();
    state
        .open_preview_tab(r"E:\old", "https://docs.example.org/guide", true)
        .unwrap();
    drop(state);
    let mut again = r.open();
    let urls = |state: &mut hive_core::state::State, key: &str| -> Vec<String> {
        state
            .preview_tabs(key)
            .tabs
            .into_iter()
            .map(|t| t.url)
            .collect()
    };
    assert_eq!(urls(&mut again, r"E:\new"), ["http://localhost:5173/"]);
    assert_eq!(
        urls(&mut again, r"E:\old"),
        ["https://docs.example.org/guide"]
    );
    assert_eq!(again.settings().preview_tabs.len(), 2);
    let file = settings_file(&r);
    assert_eq!(
        file["previewTabs"][r"E:\new"]["pages"][0],
        "http://localhost:5173/"
    );
}

#[test]
fn closing_a_projects_last_tab_forgets_it_and_no_other() {
    let r = Root::three();
    let mut state = r.open();
    let (new, _) = state
        .open_preview_tab(r"E:\new", "http://localhost:3000", true)
        .unwrap();
    state
        .open_preview_tab(r"E:\mid", "http://localhost:4000", true)
        .unwrap();
    state.close_preview_tab(r"E:\new", new).unwrap();
    let s = state.settings();
    assert!(!s.preview_tabs.contains_key(r"E:\new"));
    assert_eq!(s.preview_tabs[r"E:\mid"].pages, ["http://localhost:4000"]);
}

#[test]
fn a_preview_address_that_cannot_be_kept_is_refused_and_changes_nothing() {
    let r = Root::three();
    let mut state = r.open();
    let (tab, _) = state
        .open_preview_tab(r"E:\new", "http://localhost:3000", true)
        .unwrap();
    let before = state.settings();
    // A file is kept since item 251 (decided 2026-11-10), so it is no longer on this list.
    for address in [
        "javascript:alert(1)",
        "localhost:3000",
        "http://",
        "http://local host",
        "ftp://example.org",
    ] {
        assert!(
            state.set_preview_tab_url(r"E:\new", tab, address).is_err(),
            "{address}"
        );
        assert!(
            state.open_preview_tab(r"E:\new", address, true).is_err(),
            "{address}"
        );
    }
    assert!(
        state
            .open_preview_tab(r"E:\nowhere", "http://localhost:1", true)
            .is_err()
    );
    assert_eq!(state.settings(), before);
}
