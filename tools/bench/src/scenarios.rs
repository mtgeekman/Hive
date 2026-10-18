//! The timed scenarios. Each maps to one row of the spec's performance targets and carries
//! that row's budget.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub struct Scenario {
    pub name: &'static str,
    pub what: String,
    pub budget_ms: f64,
    pub run: Box<dyn FnMut() -> io::Result<String>>,
}

/// What the session index reads from the start of each transcript (`cwd` is on line 3,
/// never past byte 11.3 KB in the Phase 0 survey).
const HEAD_BYTES: u64 = 16 * 1024;
/// What a cold open reads from the end at least once (one read covered the last 50 messages in
/// at least 90% of sessions in the Phase 0 survey).
const TAIL_BYTES: u64 = 1024 * 1024;

/// Spec budget: launch to an interactive Hive view.
const INDEX_BUDGET_MS: f64 = 800.0;
/// Spec budget: cold open to the last screen, for the p90 and the worst-case transcript.
const OPEN_BUDGET_MS: f64 = 300.0;

pub fn all(root: &Path) -> Result<Vec<Scenario>, String> {
    let projects = root.join("projects");
    let mut sessions = list_sessions(&projects)
        .map_err(|e| format!("cannot list sessions under {}: {e}", projects.display()))?;
    if sessions.is_empty() {
        return Err(format!(
            "no session transcripts under {}",
            projects.display()
        ));
    }
    sessions.sort_by_key(|(_, len)| *len);
    let rank = (0.9 * sessions.len() as f64).ceil() as usize;
    let p90_path = sessions[rank.max(1) - 1].0.clone();
    let max_path = sessions[sessions.len() - 1].0.clone();

    Ok(vec![
        Scenario {
            name: "index-io",
            what:
                "I/O floor of launch to Hive view: list projects, stat sessions, read 16 KiB heads"
                    .into(),
            budget_ms: INDEX_BUDGET_MS,
            run: Box::new(move || index_io(&projects)),
        },
        Scenario {
            name: "cold-open-io-p90",
            what: "I/O floor of a cold open: last MiB of the p90 transcript".into(),
            budget_ms: OPEN_BUDGET_MS,
            run: Box::new(move || tail_io(&p90_path)),
        },
        Scenario {
            name: "cold-open-io-max",
            what: "I/O floor of a cold open: last MiB of the largest transcript".into(),
            budget_ms: OPEN_BUDGET_MS,
            run: Box::new(move || tail_io(&max_path)),
        },
    ])
}

/// Calls `each` for every top-level session transcript, `projects/<folder>/<id>.jsonl`, with
/// its metadata from the listing; returns how many project folders there are.
fn walk_sessions(
    projects: &Path,
    mut each: impl FnMut(PathBuf, fs::Metadata) -> io::Result<()>,
) -> io::Result<usize> {
    let mut folders = 0;
    for project in fs::read_dir(projects)? {
        let project = project?;
        if !project.file_type()?.is_dir() {
            continue;
        }
        folders += 1;
        for entry in fs::read_dir(project.path())? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "jsonl") && entry.file_type()?.is_file() {
                each(path, entry.metadata()?)?;
            }
        }
    }
    Ok(folders)
}

/// Top-level session transcripts with their sizes.
fn list_sessions(projects: &Path) -> io::Result<Vec<(PathBuf, u64)>> {
    let mut out = Vec::new();
    walk_sessions(projects, |path, meta| {
        out.push((path, meta.len()));
        Ok(())
    })?;
    Ok(out)
}

fn index_io(projects: &Path) -> io::Result<String> {
    let mut sessions = 0;
    let mut read = 0u64;
    let mut head = Vec::with_capacity(HEAD_BYTES as usize);
    let folders = walk_sessions(projects, |path, meta| {
        let _modified = meta.modified()?;
        head.clear();
        read += File::open(&path)?.take(HEAD_BYTES).read_to_end(&mut head)? as u64;
        sessions += 1;
        Ok(())
    })?;
    Ok(format!(
        "{folders} folders, {sessions} sessions, {} KiB read",
        read / 1024
    ))
}

/// Reads the last MiB, measured when the file is opened: a live session can grow between the
/// listing and the read, and a length from the listing would read more than the scenario says.
fn tail_io(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let start = len.saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::with_capacity((len - start) as usize);
    // Bounded by the measured length: a write landing after metadata() is not read either.
    let read = (&mut file).take(len - start).read_to_end(&mut buf)?;
    Ok(format!("{read} bytes of a {:.2} MB file", len as f64 / 1e6))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let projects = tmp.path().join("projects");
        for (folder, files) in [
            ("E--a", vec![("s1.jsonl", 10usize), ("s2.jsonl", 40_000)]),
            ("E--b", vec![("s3.jsonl", 2_000_000)]),
        ] {
            let dir = projects.join(folder);
            fs::create_dir_all(dir.join("memory")).unwrap();
            fs::write(dir.join("memory/MEMORY.md"), "x").unwrap();
            for (name, size) in files {
                fs::write(dir.join(name), vec![b'x'; size]).unwrap();
            }
        }
        fs::create_dir_all(projects.join("E--notes-only/memory")).unwrap();
        tmp
    }

    #[test]
    fn index_reads_heads_of_top_level_sessions_only() {
        let t = tree();
        let detail = index_io(&t.path().join("projects")).unwrap();
        // 10 + 16 KiB + 16 KiB = 32,778 bytes -> 32 KiB; memory files are not sessions.
        assert_eq!(detail, "3 folders, 3 sessions, 32 KiB read");
    }

    #[test]
    fn f8_a_file_that_grew_since_listing_still_reads_one_mib() {
        let t = tree();
        let mut scenarios = all(t.path()).unwrap();
        let big = t.path().join("projects/E--b/s3.jsonl");
        let mut f = fs::OpenOptions::new().append(true).open(&big).unwrap();
        std::io::Write::write_all(&mut f, &vec![b'y'; 1_000_000]).unwrap();
        drop(f);
        assert_eq!(
            (scenarios[2].run)().unwrap(),
            "1048576 bytes of a 3.00 MB file"
        );
    }

    #[test]
    fn tail_reads_at_most_one_mib() {
        let t = tree();
        let big = t.path().join("projects/E--b/s3.jsonl");
        assert_eq!(tail_io(&big).unwrap(), "1048576 bytes of a 2.00 MB file");
        let small = t.path().join("projects/E--a/s1.jsonl");
        assert_eq!(tail_io(&small).unwrap(), "10 bytes of a 0.00 MB file");
    }

    #[test]
    fn scenarios_pick_the_p90_and_largest_sessions() {
        let t = tree();
        let mut scenarios = all(t.path()).unwrap();
        let names: Vec<_> = scenarios.iter().map(|s| s.name).collect();
        assert_eq!(names, ["index-io", "cold-open-io-p90", "cold-open-io-max"]);
        // Three sessions: the nearest-rank p90 is the largest one.
        assert_eq!(
            (scenarios[1].run)().unwrap(),
            "1048576 bytes of a 2.00 MB file"
        );
        assert_eq!(
            (scenarios[2].run)().unwrap(),
            "1048576 bytes of a 2.00 MB file"
        );
        assert_eq!(scenarios[0].budget_ms, 800.0);
        assert_eq!(scenarios[1].budget_ms, 300.0);
    }

    #[test]
    fn an_empty_root_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("projects")).unwrap();
        assert!(
            all(tmp.path())
                .err()
                .unwrap()
                .contains("no session transcripts")
        );
        assert!(all(&tmp.path().join("missing")).is_err());
    }
}
