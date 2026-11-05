//! Phase 7b.20 in core: the twentieth dogfooding batch.

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::settings::{CHAT_WIDTHS, COMPACT_AT_DEFAULT, COMPACT_ATS, SETTINGS_VERSION};
use hive_core::state::State;

struct Root {
    tmp: tempfile::TempDir,
}

impl Root {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("claude").join("projects")).unwrap();
        fs::create_dir_all(tmp.path().join("Hive")).unwrap();
        Self { tmp }
    }

    fn open(&self) -> State {
        State::open(
            ClaudeRoot::at(self.tmp.path().join("claude")),
            &self.tmp.path().join("Hive"),
        )
    }

    fn file(&self, name: &str) -> std::path::PathBuf {
        self.tmp.path().join("Hive").join(name)
    }
}

/// Item 189.
#[test]
fn the_conversation_width_is_kept_across_starts_and_refused_outside_its_range() {
    let r = Root::new();
    let mut state = r.open();
    assert_eq!(state.settings().chat_width, None);
    // Both ends are widths it keeps: the column, and the pane's full width.
    for share in [*CHAT_WIDTHS.start(), *CHAT_WIDTHS.end(), 350] {
        assert_eq!(
            state.set_chat_width(Some(share)).unwrap().chat_width,
            Some(share)
        );
    }
    let file: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(r.file("settings.json")).unwrap()).unwrap();
    assert_eq!(file["version"], SETTINGS_VERSION);
    assert_eq!(file["chatWidth"], 350);
    let past = CHAT_WIDTHS.end() + 1;
    assert!(state.set_chat_width(Some(past)).is_err());
    assert_eq!(state.settings().chat_width, Some(350));
    drop(state);
    let mut again = r.open();
    assert_eq!(again.settings().chat_width, Some(350));
    assert_eq!(again.set_chat_width(None).unwrap().chat_width, None);
}

/// Item 189.
#[test]
fn a_settings_file_from_before_the_conversation_width_reads_with_the_column() {
    let r = Root::new();
    fs::write(r.file("settings.json"), r#"{"version": 13}"#).unwrap();
    let state = r.open();
    assert_eq!(state.settings().chat_width, None);
    assert_eq!(state.overview().layout_notice, None);
}

/// Item 192.
#[test]
fn the_compact_suggestion_is_off_until_set_and_kept_across_starts() {
    let r = Root::new();
    let mut state = r.open();
    assert_eq!(state.settings().compact_at, None, "off by default");
    assert!(COMPACT_ATS.contains(&COMPACT_AT_DEFAULT));
    for tokens in [*COMPACT_ATS.start(), *COMPACT_ATS.end(), COMPACT_AT_DEFAULT] {
        assert_eq!(
            state.set_compact_at(Some(tokens)).unwrap().compact_at,
            Some(tokens)
        );
    }
    for tokens in [COMPACT_ATS.start() - 1, COMPACT_ATS.end() + 1, 0] {
        assert!(state.set_compact_at(Some(tokens)).is_err(), "{tokens}");
    }
    assert_eq!(state.settings().compact_at, Some(COMPACT_AT_DEFAULT));
    let file: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(r.file("settings.json")).unwrap()).unwrap();
    assert_eq!(file["compactAt"], COMPACT_AT_DEFAULT);
    drop(state);
    let mut again = r.open();
    assert_eq!(again.settings().compact_at, Some(COMPACT_AT_DEFAULT));
    assert_eq!(again.set_compact_at(None).unwrap().compact_at, None);
}

/// Item 192.
#[test]
fn a_settings_file_from_before_the_compact_suggestion_reads_with_it_off() {
    let r = Root::new();
    fs::write(
        r.file("settings.json"),
        r#"{"version": 14, "chatWidth": 500}"#,
    )
    .unwrap();
    let state = r.open();
    assert_eq!(state.settings().compact_at, None);
    assert_eq!(state.settings().chat_width, Some(500));
    assert_eq!(state.overview().layout_notice, None);
}
