//! Phase 7b.21 in core: the twenty-first dogfooding batch.

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::settings::SETTINGS_VERSION;
use hive_core::state::State;

struct Root {
    tmp: tempfile::TempDir,
}

impl Root {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("Hive")).unwrap();
        fs::create_dir_all(tmp.path().join("claude/projects")).unwrap();
        Self { tmp }
    }

    fn open(&self) -> State {
        State::open(
            ClaudeRoot::at(self.tmp.path().join("claude")),
            &self.tmp.path().join("Hive"),
        )
    }
}

/// Item 210: the permission mode a new session starts in is Hive's own setting, kept across a
/// restart, one of the composer's four modes or none; the CLI's settings are not touched.
#[test]
fn the_default_permission_mode_is_kept_and_checked() {
    let r = Root::new();
    let mut state = r.open();
    assert_eq!(state.settings().default_mode, None);
    for mode in ["default", "acceptEdits", "plan", "auto"] {
        let now = state.set_default_mode(Some(mode.to_owned())).unwrap();
        assert_eq!(now.default_mode.as_deref(), Some(mode));
    }
    for mode in ["bypassPermissions", "dontAsk", "Auto", "", " "] {
        assert!(
            state.set_default_mode(Some(mode.to_owned())).is_err(),
            "{mode:?}"
        );
    }
    assert_eq!(
        state.settings().default_mode.as_deref(),
        Some("auto"),
        "a refusal keeps it"
    );
    drop(state);
    let mut again = r.open();
    assert_eq!(again.settings().default_mode.as_deref(), Some("auto"));
    assert_eq!(again.settings().version, SETTINGS_VERSION);
    assert_eq!(again.set_default_mode(None).unwrap().default_mode, None);
    assert!(!r.tmp.path().join("claude/settings.json").exists());
}

/// Item 210: a settings file from before reads with no default mode.
#[test]
fn a_settings_file_from_version_15_reads_with_no_default_mode() {
    let r = Root::new();
    fs::write(
        r.tmp.path().join("Hive/settings.json"),
        r#"{"version": 15, "defaultEffort": "high"}"#,
    )
    .unwrap();
    let state = r.open();
    assert_eq!(state.settings().default_mode, None);
    assert_eq!(state.settings().default_effort.as_deref(), Some("high"));
}
