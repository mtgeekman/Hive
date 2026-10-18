//! Reading the recorded fixtures under `fixtures/cli-<version>/`.

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

pub fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every `fixtures/cli-<version>` folder, sorted.
pub fn fixture_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(repo().join("fixtures"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("cli-"))
        })
        .collect();
    dirs.sort();
    assert!(!dirs.is_empty(), "no fixtures/cli-* folders");
    dirs
}

/// One recorded line of one process.
pub struct Row {
    /// `<version folder>/<probe>`, for messages.
    pub probe: String,
    pub proc_name: String,
    /// `in` (Hive to CLI) or `out` (CLI to Hive).
    pub dir: String,
    pub msg: Value,
}

/// Every row of every stream fixture in `dir`, in file order.
pub fn rows(dir: &Path) -> Vec<Row> {
    let mut paths: Vec<PathBuf> = fs::read_dir(dir.join("stream"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    paths.sort();
    let version = dir.file_name().unwrap().to_string_lossy().into_owned();
    let mut out = Vec::new();
    for path in paths {
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        for line in fs::read_to_string(&path).unwrap().lines() {
            let mut row: Value = serde_json::from_str(line).unwrap();
            out.push(Row {
                probe: format!("{version}/{stem}"),
                proc_name: row["proc"].as_str().unwrap().to_owned(),
                dir: row["dir"].as_str().unwrap().to_owned(),
                msg: row["msg"].take(),
            });
        }
    }
    out
}

/// The stream fixture of `probe` for the version tested at kickoff.
pub fn stream_fixture(probe: &str) -> PathBuf {
    repo().join(format!("fixtures/cli-2.1.296/stream/{probe}.jsonl"))
}
