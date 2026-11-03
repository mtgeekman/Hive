//! Phase 7b.18 in core: the eighteenth dogfooding batch.

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::settings::{PREVIEW_WIDTHS, SETTINGS_VERSION};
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

/// Item 174.
#[test]
fn the_claude_md_width_is_kept_apart_from_the_previews_and_refused_outside_its_range() {
    let r = Root::new();
    let mut state = r.open();
    assert_eq!(state.settings().claude_md_width, None);
    let now = state.set_claude_md_width(Some(620)).unwrap();
    assert_eq!(now.claude_md_width, Some(620));
    assert_eq!(now.preview_width, None, "the preview keeps its own");
    let file: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(r.file("settings.json")).unwrap()).unwrap();
    assert_eq!(file["claudeMdWidth"], 620);
    assert_eq!(file["version"], SETTINGS_VERSION);
    for share in [PREVIEW_WIDTHS.start() - 1, PREVIEW_WIDTHS.end() + 1] {
        assert!(state.set_claude_md_width(Some(share)).is_err(), "{share}");
    }
    assert_eq!(state.settings().claude_md_width, Some(620));
    drop(state);
    let mut again = r.open();
    assert_eq!(again.settings().claude_md_width, Some(620));
    assert_eq!(
        again.set_claude_md_width(None).unwrap().claude_md_width,
        None
    );
}

/// Item 174.
#[test]
fn a_settings_file_from_before_the_claude_md_width_reads_with_its_default() {
    let r = Root::new();
    fs::write(r.file("settings.json"), r#"{"version": 10}"#).unwrap();
    let state = r.open();
    assert_eq!(state.settings().claude_md_width, None);
    assert_eq!(state.overview().layout_notice, None);
}
