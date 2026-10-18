//! Pillar 2, Views are free (spec Verifiers): after each session's first open, 1,000 view and
//! project switches over the recorded fixture transcripts parse nothing and start nothing.
//!
//! This file holds one test so that no other test in its process starts a process while it
//! watches the spawn counter.

use std::fs;
use std::path::Path;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::state::{State, read_history};

/// Each fixture probe folder becomes a project holding its top-level transcripts.
fn fixture_root(dir: &Path) -> ClaudeRoot {
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/cli-2.1.296/transcripts");
    let root = ClaudeRoot::at(dir);
    for probe in fs::read_dir(&fixtures).unwrap() {
        let probe = probe.unwrap().path();
        let project = root.projects().join(probe.file_name().unwrap());
        for file in fs::read_dir(&probe).unwrap() {
            let file = file.unwrap().path();
            if file.extension().is_some_and(|e| e == "jsonl") {
                fs::create_dir_all(&project).unwrap();
                fs::copy(&file, project.join(file.file_name().unwrap())).unwrap();
            }
        }
    }
    root
}

#[test]
fn a_thousand_switches_parse_and_start_nothing_after_the_first_opens() {
    let tmp = tempfile::tempdir().unwrap();
    let state = State::open(
        fixture_root(&tmp.path().join("claude")),
        &tmp.path().join("Hive"),
    );
    let overview = state.overview();
    let sessions: Vec<String> = overview
        .tiles
        .iter()
        .flat_map(|t| t.sessions.iter().map(|s| s.id.clone()))
        .collect();
    assert!(sessions.len() >= 10, "{} fixture sessions", sessions.len());

    for id in &sessions {
        let (_, shared) = state.open_session(id).unwrap();
        read_history(&shared).unwrap();
    }
    let after_first_opens = state.counters();
    assert_eq!(after_first_opens.opened, sessions.len() as u64);

    for i in 0..1_000 {
        let id = &sessions[i % sessions.len()];
        // A project switch, back to the Hive view, and into a session already open.
        let overview = state.overview();
        assert_eq!(overview.tiles.len(), state.overview().tiles.len());
        let (page, _) = state.open_session(id).unwrap();
        if let Some(first) = page.items.first() {
            state.earlier(id, first.pos).unwrap();
        }
    }
    assert_eq!(state.counters(), after_first_opens);
}
