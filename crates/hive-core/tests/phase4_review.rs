//! Regression tests for the Phase 4 code review (hive-core); each names the finding it pins.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::layout::{Cell, LayoutStore};
use hive_core::live::Live;
use hive_core::state::{PAGE_ITEMS, State, read_history};
use serde_json::{Value, json};

/// A region as (id, name, cells as (q, r)).
type RegionSummary<'a> = (&'a str, &'a str, Vec<(i32, i32)>);

fn line(value: Value) -> String {
    let mut text = serde_json::to_string(&value).unwrap();
    text.push('\n');
    text
}

fn prompt(uuid: &str, parent: Option<&str>, text: &str) -> String {
    line(
        json!({"type": "user", "uuid": uuid, "parentUuid": parent, "isSidechain": false,
                "cwd": "E:\\p", "timestamp": "2026-10-18T10:00:00.000Z",
                "message": {"role": "user", "content": text}}),
    )
}

fn root_with(folder: &str, id: &str, text: &str) -> (tempfile::TempDir, ClaudeRoot, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let root = ClaudeRoot::at(tmp.path().join("claude"));
    let dir = root.projects().join(folder);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(format!("{id}.jsonl")), text).unwrap();
    let layout = tmp.path().join("Hive");
    (tmp, root, layout)
}

/// F1: the session's history changes items the tail page already showed (here a later copy of
/// the first prompt, dropped once its first copy is read), so the UI refetches its window once
/// the history is read; `latest` gives that window, and pages from it on hold each item once.
#[test]
fn f1_the_window_after_history_holds_each_item_once() {
    // Over 1 MiB, so the first prompt is outside the tail's first read.
    let filler = "x".repeat(10_000);
    let mut text = String::new();
    for i in 0..130 {
        let parent = (i > 0).then(|| format!("u{}", i - 1));
        text += &prompt(
            &format!("u{i}"),
            parent.as_deref(),
            &format!("{i} {filler}"),
        );
    }
    // A re-write of the first prompt late in the file, then the conversation goes on.
    text += &prompt("u0", None, "0 rewritten");
    text += &prompt("u130", Some("u129"), "130");
    let (_tmp, root, layout) = root_with("E--p", "s", &text);
    let state = State::open(root, &layout);
    let (tail, shared) = state.open_session("s").unwrap();
    assert!(!tail.complete, "the history is still to read");
    assert!(
        tail.items.iter().any(|i| i.id == "line:u0"),
        "the tail shows the late copy"
    );
    read_history(&shared).unwrap();

    let window = state.latest("s", tail.items.len()).unwrap();
    assert!(window.complete);
    assert!(
        window.items.iter().all(|i| i.id != "line:u0"),
        "the first copy won, at the start"
    );
    let mut seen: HashSet<String> = window.items.iter().map(|i| i.id.clone()).collect();
    let mut first = window.items[0].pos;
    let mut more = window.more;
    while more {
        let page = state.earlier("s", first).unwrap();
        for item in &page.items {
            assert!(seen.insert(item.id.clone()), "{} shown twice", item.id);
        }
        first = page.items[0].pos;
        more = page.more;
    }
    assert!(seen.contains("line:u0"));
    assert_eq!(seen.len(), 131, "u0 to u130, once each");
    let small = state.latest("s", PAGE_ITEMS).unwrap();
    assert_eq!(small.items, window.items[window.items.len() - PAGE_ITEMS..]);
}

/// F2: overviews carry a revision that grows with each one built, so the UI can drop one that
/// arrives after a newer one; a rescan or listing that changes nothing still reports nothing.
#[test]
fn f2_overviews_carry_a_growing_revision() {
    let (_tmp, root, layout) = root_with("E--p", "s", &prompt("u0", None, "hi"));
    let mut state = State::open(root, &layout);
    let first = state.overview();
    let second = state.overview();
    assert!(
        second.revision > first.revision,
        "{} then {}",
        first.revision,
        second.revision
    );
    assert_eq!(state.rescan(), None, "only the revision would differ");
    let changed = state.set_live(Live::Unavailable("down".into())).unwrap();
    assert!(changed.revision > second.revision);
    assert_eq!(state.set_live(Live::Unavailable("down".into())), None);
    let placed = state.place(&first.tiles[0].key, Cell { q: 3, r: 3 });
    assert!(placed.revision > changed.revision);
}

/// F5: a version 2 file's regions are taken as written; a hand-edited one with an empty region,
/// unsorted or repeated cells, a cell two regions claim, or a repeated id is repaired on load,
/// and the load says so.
#[test]
fn f5_a_v2_files_regions_are_repaired_and_reported() {
    let tmp = tempfile::tempdir().unwrap();
    let file = r#"{"version": 2, "projects": {}, "regions": [
        {"id": "r1", "name": "A", "tint": 0, "cells": [{"q": 2, "r": 0}, {"q": 0, "r": 0}, {"q": 0, "r": 0}]},
        {"id": "r2", "name": "Empty", "tint": 1, "cells": []},
        {"id": "r3", "name": "B", "tint": 2, "cells": [{"q": 0, "r": 0}, {"q": 5, "r": 5}]},
        {"id": "r1", "name": "Again", "tint": 3, "cells": [{"q": 9, "r": 9}]}
    ]}"#;
    fs::write(tmp.path().join("layout.json"), file).unwrap();
    let loaded = LayoutStore::load(tmp.path());
    let regions = loaded.store.regions();
    let summary: Vec<RegionSummary> = regions
        .iter()
        .map(|r| {
            let cells = r.cells.iter().map(|c| (c.q, c.r)).collect();
            (r.id.as_str(), r.name.as_str(), cells)
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("r1", "A", vec![(0, 0), (2, 0)]),
            ("r3", "B", vec![(5, 5)]),
            ("r4", "Again", vec![(9, 9)]),
        ]
    );
    let notice = loaded.notice.expect("the repair is reported");
    assert!(notice.contains("repaired"), "{notice}");
    assert_eq!(
        fs::read_to_string(tmp.path().join("layout.json")).unwrap(),
        file,
        "loading never writes"
    );

    // A file Hive wrote loads untouched and silent.
    let clean = tempfile::tempdir().unwrap();
    let mut store = LayoutStore::load(clean.path()).store;
    store
        .create_region("Tidy", &[Cell { q: 1, r: 0 }, Cell { q: 0, r: 0 }])
        .unwrap();
    store.save().unwrap();
    let again = LayoutStore::load(clean.path());
    assert_eq!(again.notice, None);
    assert_eq!(again.store.layout(), store.layout());
}
