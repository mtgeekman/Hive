//! Phase 7b.47 in core: the window state's setters for auto compact (t721) and the rail's recent
//! filter (the user's request of 2026-12-13).

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::settings::{AutoCompact, RAIL_RECENT_DAYS, RailRecent};
use hive_core::state::State;

fn open(tmp: &tempfile::TempDir) -> State {
    State::open(
        ClaudeRoot::at(tmp.path().join("claude")),
        &tmp.path().join("Hive"),
    )
}

fn root() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(tmp.path().join("claude").join("projects")).unwrap();
    fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    tmp
}

/// The rail's recent filter takes each day count it offers, refuses any other and keeps the last
/// one taken across starts.
#[test]
fn the_rails_recent_filter_takes_only_the_days_offered_and_is_kept() {
    let tmp = root();
    let mut state = open(&tmp);
    assert_eq!(
        state.settings().rail_recent,
        RailRecent { on: false, days: 7 }
    );
    for days in RAIL_RECENT_DAYS {
        let set = RailRecent { on: true, days };
        assert_eq!(state.set_rail_recent(set).unwrap().rail_recent, set);
    }
    for days in [0, 2, 31] {
        assert!(
            state
                .set_rail_recent(RailRecent { on: true, days })
                .is_err(),
            "{days}"
        );
    }
    drop(state);
    assert_eq!(
        open(&tmp).settings().rail_recent,
        RailRecent { on: true, days: 30 }
    );
}

/// t721: auto compact is refused out of range, so the engine is never given it, and an automatic
/// compaction's tag is kept across starts.
#[test]
fn t721_auto_compact_is_refused_out_of_range_and_its_tags_are_kept() {
    let tmp = root();
    let mut state = open(&tmp);
    let set = AutoCompact {
        on: true,
        ..AutoCompact::default()
    };
    assert_eq!(state.set_auto_compact(set).unwrap().auto_compact, set);
    assert!(
        state
            .set_auto_compact(AutoCompact {
                idle_minutes: 30,
                ..set
            })
            .is_err()
    );
    assert_eq!(
        state.settings().auto_compact,
        set,
        "a refusal changes nothing"
    );
    state
        .remember_auto_compaction("s1", "compaction:u1", 10)
        .unwrap();
    drop(state);
    let again = open(&tmp);
    assert_eq!(again.settings().auto_compact, set);
    assert_eq!(
        again.settings().auto_compactions["s1"].get("compaction:u1"),
        Some(&10)
    );
}

fn transcript(tmp: &tempfile::TempDir, session: &str) -> std::path::PathBuf {
    let line = serde_json::json!({"type": "user", "uuid": format!("p-{session}"), "parentUuid": null,
        "isSidechain": false, "cwd": "E:\\rig", "timestamp": "2026-12-13T10:00:00.000Z",
        "message": {"role": "user", "content": format!("hi from {session}")}});
    let dir = tmp.path().join("claude").join("projects").join("E--rig");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join(format!("{session}.jsonl"));
    fs::write(&file, format!("{line}\n")).unwrap();
    file
}

/// 7b.47 close (deferred row 2): an automatic compaction's tag goes with its session, when the
/// user deletes it and, at the next start, when it is no longer on disk; another's stays.
#[test]
fn an_automatic_compactions_tag_goes_with_its_session() {
    let tmp = root();
    transcript(&tmp, "kept");
    let moved = transcript(&tmp, "moved");
    let mut state = open(&tmp);
    for session in ["kept", "moved", "gone"] {
        state
            .remember_auto_compaction(session, &format!("compaction:{session}"), 10)
            .unwrap();
    }
    fs::remove_file(moved).unwrap();
    state.sessions_moved("E:\\rig", &["moved".to_owned()]);
    let held = |state: &State| -> Vec<String> {
        state.settings().auto_compactions.keys().cloned().collect()
    };
    assert_eq!(held(&state), ["gone", "kept"]);
    drop(state);
    assert_eq!(held(&open(&tmp)), ["kept"]);
}
