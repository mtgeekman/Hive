//! Phase 7b.11 in core: following a session whose transcript is not there yet (item 81, R13).

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::state::{State, Window};

/// A prompt line, as a new session's transcript starts.
const LINE: &str = r#"{"type":"user","uuid":"u1","parentUuid":null,"sessionId":"s","timestamp":"2026-10-31T10:00:00.000Z","cwd":"E:\\p","message":{"role":"user","content":"hi"}}
"#;

#[test]
fn following_a_session_with_no_file_does_not_rescan_and_its_file_opens_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("claude");
    let project = root.join("projects").join("E--p");
    fs::create_dir_all(&project).unwrap();
    let window = Window::new(State::open(ClaudeRoot::at(&root), &dir.path().join("hive")));

    // Another session's new file: only a rescan would see it.
    fs::write(project.join("other.jsonl"), LINE).unwrap();
    let grown = window.follow("new").unwrap();
    assert!(grown.opened.is_none());
    assert!(
        grown.overview.is_none(),
        "no rescan while its file is not there"
    );

    fs::write(project.join("new.jsonl"), LINE).unwrap();
    let grown = window.follow("new").unwrap();
    assert!(grown.opened.is_some(), "its file has come");
    assert!(grown.overview.is_some(), "the Hive view hears of it");

    // An id no file could be named for looks nowhere.
    assert!(window.follow("../other").unwrap().opened.is_none());
}
