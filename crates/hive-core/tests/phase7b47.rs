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
    state.remember_auto_compaction("compaction:u1", 10).unwrap();
    drop(state);
    let again = open(&tmp);
    assert_eq!(again.settings().auto_compact, set);
    assert_eq!(
        again.settings().auto_compactions.get("compaction:u1"),
        Some(&10)
    );
}
