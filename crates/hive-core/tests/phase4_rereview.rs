//! Regression tests for the Phase 4 re-review (round two, hive-core); each names the finding it
//! pins.

use std::fs;

use hive_core::layout::LayoutStore;

/// R2-4: the repair notice stays up all run, so it must not promise a save that may already have
/// happened ("the repair is saved with the next change").
#[test]
fn r2_4_the_repair_notice_says_only_what_stays_true() {
    let tmp = tempfile::tempdir().unwrap();
    let file = r#"{"version": 2, "projects": {}, "regions": [
        {"id": "r1", "name": "A", "tint": 0, "cells": []}
    ]}"#;
    fs::write(tmp.path().join("layout.json"), file).unwrap();
    let notice = LayoutStore::load(tmp.path()).notice.expect("a notice");
    assert!(notice.contains("repaired"), "{notice}");
    assert!(notice.contains("r1 dropped"), "{notice}");
    assert!(!notice.contains("saved"), "{notice}");
}
