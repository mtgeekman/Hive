//! Phase 7b.3 in core: Hive's settings through the window state (decided 2026-10-24: what the UI
//! asks Hive to remember across restarts lives in `settings.json` beside the layout).

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::state::State;

#[test]
fn the_timeline_zoom_is_remembered_across_a_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let root = ClaudeRoot::at(tmp.path().join("claude"));
    fs::create_dir_all(tmp.path().join("claude").join("projects")).unwrap();
    let dir = tmp.path().join("Hive");
    let mut state = State::open(root.clone(), &dir);
    assert_eq!(state.settings().timeline_zoom, None);
    assert_eq!(state.set_timeline_zoom(50).unwrap().timeline_zoom, Some(50));
    assert!(dir.join("settings.json").is_file());
    let again = State::open(root, &dir);
    assert_eq!(again.settings().timeline_zoom, Some(50));
}

#[test]
fn a_zoom_the_timeline_cannot_draw_is_refused_and_not_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let root = ClaudeRoot::at(tmp.path().join("claude"));
    fs::create_dir_all(tmp.path().join("claude").join("projects")).unwrap();
    let mut state = State::open(root, &tmp.path().join("Hive"));
    assert!(state.set_timeline_zoom(0).is_err());
    assert!(state.set_timeline_zoom(1001).is_err());
    assert_eq!(state.settings().timeline_zoom, None);
    assert_eq!(
        state.set_timeline_zoom(1000).unwrap().timeline_zoom,
        Some(1000)
    );
}
