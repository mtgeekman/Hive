//! `cargo xtask no-write`: the pillar 1 check (CLI is the engine: Hive never writes Claude
//! Code's files) against a copy of real data, and the corpus check of every transcript in it.
//!
//! It copies `<source>/projects` to a scratch folder, marks every file read-only, records each
//! file's size, modification time and a hash of its bytes, then runs hive-core over the copy
//! the way the app will: the session index, every session opened tail first and read to the
//! start of its history, every preview's payload fetched, every edit's whole patch read back,
//! each session's facts built, growth read once, and a layout saved (to a separate folder); then
//! core's window state as the shell drives it (a tile placed, hidden and shown, a region
//! created, tidy, a rescan, and the newest sessions opened, read and paged back to their start
//! through it, with their facts). It
//! fails if any file changed, appeared or disappeared, if any read failed, or if anything
//! panicked. The corpus report lists every session with lines Hive could not fully read, each
//! under the CLI version that last wrote it, and counts the sessions by that version.
//!
//! The manifest comparison is the check. The read-only marking only makes a write into a file
//! fail at the moment it is tried, where the operating system enforces it: on Windows, and for
//! users other than root elsewhere (root ignores it, as in the Linux CI container). On Unix it
//! does not stop a rename over a file or a new file, which the folder's permissions govern.

use std::collections::BTreeMap;
use std::fs;
use std::hash::{DefaultHasher, Hasher};
use std::io::{self, Read, Seek, SeekFrom};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use hive_core::claude_paths::ClaudeRoot;
use hive_core::index::Index;
use hive_core::layout::{Cell, LayoutStore};
use hive_core::live::Live;
use hive_core::render::{ItemBody, PayloadRef, ReplyBlock, ToolDetail};
use hive_core::state::{State, read_history};
use hive_core::transcript::open::OpenTranscript;

/// One file's identity: size, modification time and a hash of its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    size: u64,
    modified: SystemTime,
    hash: u64,
}

type Manifest = BTreeMap<PathBuf, Entry>;

/// What a run found.
#[derive(Debug, Default)]
pub struct Report {
    pub files: usize,
    pub projects: usize,
    pub sessions: usize,
    pub items: usize,
    pub payloads: usize,
    /// Whole patches read back for the edits' rows.
    pub patches: usize,
    /// Sessions opened through core's window state.
    pub state_sessions: usize,
    /// Files that changed, appeared or disappeared under the copy.
    pub writes: Vec<String>,
    /// Reads that failed and panics, by session.
    pub failures: Vec<String>,
    /// Sessions with lines Hive could not fully read, and what.
    pub corpus: Vec<String>,
    /// By the CLI version that last wrote a session (7b.13, item 119): how many it wrote, and how
    /// many of those have lines Hive could not fully read.
    pub by_version: BTreeMap<String, VersionCount>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct VersionCount {
    pub sessions: usize,
    pub not_fully_read: usize,
}

impl Report {
    pub fn passed(&self) -> bool {
        self.writes.is_empty() && self.failures.is_empty()
    }
}

/// Copies `source/projects` to `copy`, runs the check, and removes the copy unless `keep`.
pub fn run(source: &Path, copy: &Path, keep: bool) -> Result<Report, String> {
    let from = source.join("projects");
    if !from.is_dir() {
        return Err(format!("{} has no projects folder", source.display()));
    }
    if copy.exists() {
        return Err(format!(
            "{} already exists; pass an unused folder",
            copy.display()
        ));
    }
    let to = copy.join("projects");
    let started = Instant::now();
    copy_tree(&from, &to)
        .map_err(|e| format!("cannot copy {} to {}: {e}", from.display(), to.display()))?;
    set_read_only(&to, true).map_err(|e| format!("cannot mark the copy read-only: {e}"))?;
    println!(
        "no-write: copied {} in {:.1} s",
        from.display(),
        started.elapsed().as_secs_f64()
    );
    let result = check(copy);
    if !keep {
        let _ = set_read_only(&to, false);
        if let Err(e) = fs::remove_dir_all(copy) {
            eprintln!("no-write: could not remove {}: {e}", copy.display());
        }
    }
    result
}

/// The check proper, on a Claude data root whose files are already read-only.
pub fn check(root: &Path) -> Result<Report, String> {
    let projects = root.join("projects");
    let before = manifest(&projects).map_err(|e| format!("cannot read the copy: {e}"))?;
    let mut report = exercise(root);
    let after = manifest(&projects).map_err(|e| format!("cannot read the copy again: {e}"))?;
    report.files = before.len();
    report.writes = compare(&before, &after);
    Ok(report)
}

/// Runs hive-core over the root the way the app does.
fn exercise(root: &Path) -> Report {
    let mut report = Report::default();
    let claude = ClaudeRoot::at(root);
    let index = Index::scan(&claude);
    report.projects = index.projects.len();
    report
        .failures
        .extend(index.problems.iter().map(|p| format!("index: {p}")));
    let layout_dir =
        std::env::temp_dir().join(format!("hive-no-write-layout-{}", std::process::id()));
    let mut store = LayoutStore::load(&layout_dir).store;
    for (i, project) in index.projects.iter().enumerate() {
        store.set_cell(project.key(), Some(Cell { q: i as i32, r: 0 }));
        store.set_hidden(project.key(), i % 7 == 0);
    }
    if let Err(e) = store.save() {
        report.failures.push(format!("layout: cannot save: {e}"));
    }
    let _ = fs::remove_dir_all(&layout_dir);
    for project in &index.projects {
        for session in &project.sessions {
            report.sessions += 1;
            let file = session.file.clone();
            let outcome = catch_unwind(AssertUnwindSafe(|| read_session(&file)));
            match outcome {
                Ok(Ok(read)) => {
                    report.items += read.items;
                    report.payloads += read.payloads;
                    report.patches += read.patches;
                    let version = written_by(&file);
                    let count = report.by_version.entry(version.clone()).or_default();
                    count.sessions += 1;
                    if let Some(problems) = read.problems {
                        count.not_fully_read += 1;
                        report
                            .corpus
                            .push(format!("{version} {}: {problems}", file.display()));
                    }
                }
                Ok(Err(e)) => report.failures.push(format!("{}: {e}", file.display())),
                Err(_) => report
                    .failures
                    .push(format!("{}: panicked", file.display())),
            }
        }
    }
    match catch_unwind(AssertUnwindSafe(|| drive_state(&claude, &index))) {
        Ok(Ok(sessions)) => report.state_sessions = sessions,
        Ok(Err(e)) => report.failures.push(format!("state: {e}")),
        Err(_) => report.failures.push("state: panicked".into()),
    }
    report
}

/// Sessions [`drive_state`] opens through core's state: the newest, as a user opens them.
const STATE_SESSIONS: usize = 20;

/// Drives core's window state over the root as the shell does; returns how many sessions it
/// opened.
fn drive_state(claude: &ClaudeRoot, index: &Index) -> Result<usize, String> {
    let layout_dir =
        std::env::temp_dir().join(format!("hive-no-write-state-{}", std::process::id()));
    let result = (|| {
        let mut state = State::open(claude.clone(), &layout_dir);
        let overview = state.overview();
        if let Some(notice) = overview.layout_notice {
            return Err(format!("layout: {notice}"));
        }
        if let Some(first) = overview.tiles.first() {
            let key = first.key.clone();
            state.place(&key, Cell { q: 40, r: 40 });
            state.set_hidden(&key, true);
            state.set_hidden(&key, false);
            state
                .create_region("no-write", &[Cell { q: 40, r: 40 }, Cell { q: 41, r: 40 }])
                .map_err(|e| e.to_string())?;
            state.tidy();
        }
        state.rescan();
        state.set_live(Live::Unavailable("not polled in the no-write check".into()));
        let mut sessions: Vec<_> = index.projects.iter().flat_map(|p| &p.sessions).collect();
        sessions.sort_by_key(|s| std::cmp::Reverse(s.modified_ms));
        for session in sessions.iter().take(STATE_SESSIONS) {
            let (mut page, shared) = state.open_session(&session.id)?;
            read_history(&shared).map_err(|e| format!("{}: {e}", session.id))?;
            let mut source = first_preview(&page.items);
            while let Some(first) = page.items.first().filter(|_| page.more) {
                page = state.earlier(&session.id, first.pos)?;
                source = source.or_else(|| first_preview(&page.items));
            }
            if let Some(source) = source {
                state.payload(&session.id, source)?;
            }
            state.facts(&session.id)?;
        }
        Ok(sessions.len().min(STATE_SESSIONS))
    })();
    let _ = fs::remove_dir_all(&layout_dir);
    result
}

fn first_preview(items: &[hive_core::render::Item]) -> Option<PayloadRef> {
    items.iter().find_map(|item| match &item.body {
        ItemBody::Reply(reply) => reply.blocks.iter().find_map(|block| match block {
            ReplyBlock::Tool(call) => Some(call.input.source),
            _ => None,
        }),
        _ => None,
    })
}

/// What to read of a session's end for the version that wrote it: its lines say, and the last few
/// are small but for a tool's result.
const VERSION_TAIL: u64 = 1 << 20;

/// The CLI version that last wrote a session, as its newest line that names one says; `unknown` when
/// the file's end holds none.
fn written_by(file: &Path) -> String {
    let read = || -> io::Result<Vec<u8>> {
        let mut opened = fs::File::open(file)?;
        let len = opened.metadata()?.len();
        opened.seek(SeekFrom::Start(len.saturating_sub(VERSION_TAIL)))?;
        let mut tail = Vec::new();
        opened.read_to_end(&mut tail)?;
        Ok(tail)
    };
    read()
        .ok()
        .and_then(|tail| version_in(&String::from_utf8_lossy(&tail)))
        .unwrap_or_else(|| "unknown".to_owned())
}

/// The newest line's own `version`: one nested in what a line holds is not the CLI's.
fn version_in(tail: &str) -> Option<String> {
    tail.lines().rev().find_map(|line| {
        let value: serde_json::Value = serde_json::from_str(line).ok()?;
        value["version"].as_str().map(str::to_owned)
    })
}

struct SessionRead {
    items: usize,
    payloads: usize,
    patches: usize,
    problems: Option<String>,
}

fn read_session(file: &Path) -> io::Result<SessionRead> {
    let mut open = OpenTranscript::open(file)?;
    while !open.history_done() {
        open.read_history()?;
    }
    open.read_growth()?;
    let items = open.model().items();
    open.model().facts();
    let mut sources = Vec::new();
    let mut patches = Vec::new();
    for item in &items {
        match &item.body {
            ItemBody::Reply(reply) => {
                for block in &reply.blocks {
                    if let ReplyBlock::Tool(call) = block {
                        sources.push(call.input.source);
                        if let Some(result) = &call.result {
                            sources.push(result.text.source);
                            // Each image alone, as a thumbnail asks for it (Phase 7b.3).
                            sources.extend(result.images.iter().map(|i| i.source));
                            if let Some(ToolDetail::Patch { .. }) = result.detail {
                                patches.push(result.text.source);
                            }
                        }
                    }
                }
            }
            ItemBody::Prompt(prompt) => sources.extend(prompt.attachments.iter().map(|a| a.source)),
            ItemBody::Command(command) => {
                sources.extend(command.output.as_ref().map(|o| o.source));
                sources.extend(command.errors.as_ref().map(|o| o.source));
            }
            _ => {}
        }
    }
    for source in &sources {
        fetch(&open, *source)?;
    }
    for source in &patches {
        open.patch(*source).map_err(|e| {
            io::Error::new(e.kind(), format!("patch at offset {}: {e}", source.offset))
        })?;
    }
    let d = open.model().diagnostics();
    let mut problems = Vec::new();
    for (kind, n) in &d.unknown_types {
        problems.push(format!("{n} line(s) of unknown type {kind:?}"));
    }
    for (what, n) in [
        ("bad shape", d.bad_shapes),
        ("unreadable", d.unreadable),
        ("too long", d.too_long),
        ("repaired", d.repaired),
        ("unknown block", d.unknown_blocks),
    ] {
        if n > 0 {
            problems.push(format!("{n} {what}"));
        }
    }
    Ok(SessionRead {
        items: items.len(),
        payloads: sources.len(),
        patches: patches.len(),
        problems: (!problems.is_empty()).then(|| problems.join(", ")),
    })
}

fn fetch(open: &OpenTranscript, source: PayloadRef) -> io::Result<()> {
    open.payload(source).map(|_| ()).map_err(|e| {
        io::Error::new(
            e.kind(),
            format!(
                "payload at offset {} block {}: {e}",
                source.offset, source.block
            ),
        )
    })
}

fn manifest(root: &Path) -> io::Result<Manifest> {
    let mut out = Manifest::new();
    let mut stack = vec![root.to_owned()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            let meta = entry.metadata()?;
            if meta.is_dir() {
                stack.push(path);
                continue;
            }
            let mut hasher = DefaultHasher::new();
            let mut file = fs::File::open(&path)?;
            let mut buf = vec![0; 1 << 20];
            loop {
                let n = file.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                hasher.write(&buf[..n]);
            }
            let rel = path.strip_prefix(root).unwrap_or(&path).to_owned();
            out.insert(
                rel,
                Entry {
                    size: meta.len(),
                    modified: meta.modified()?,
                    hash: hasher.finish(),
                },
            );
        }
    }
    Ok(out)
}

/// Every difference between two manifests.
fn compare(before: &Manifest, after: &Manifest) -> Vec<String> {
    let mut out = Vec::new();
    for (path, entry) in before {
        match after.get(path) {
            None => out.push(format!("removed: {}", path.display())),
            Some(now) if now != entry => out.push(format!("changed: {}", path.display())),
            Some(_) => {}
        }
    }
    for path in after.keys().filter(|p| !before.contains_key(*p)) {
        out.push(format!("added: {}", path.display()));
    }
    out
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

fn set_read_only(root: &Path, read_only: bool) -> io::Result<()> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            set_read_only(&entry.path(), read_only)?;
        } else {
            let mut perms = entry.metadata()?.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(read_only);
            fs::set_permissions(entry.path(), perms)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth;

    #[test]
    fn a_clean_run_on_a_synthetic_tree_and_the_fixtures_passes() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("source");
        synth::run(&source, &synth::profile("small").unwrap(), 3, false).unwrap();
        // Each probe folder holds `<session>.jsonl` (and its subagents): merge them into one
        // project, as the CLI laid them out.
        let fixtures = crate::testing::repo().join("fixtures/cli-2.1.296/transcripts");
        let sandbox = source.join("projects/E--Development-Hive-sandbox");
        for probe in fs::read_dir(&fixtures).unwrap() {
            copy_tree(&probe.unwrap().path(), &sandbox).unwrap();
        }
        let report = run(&source, &tmp.path().join("copy"), false).unwrap();
        assert!(report.passed(), "{report:?}");
        assert!(report.sessions >= 20 + 15, "{report:?}");
        assert!(report.payloads > 100, "{report:?}");
        assert_eq!(report.state_sessions, STATE_SESSIONS, "{report:?}");
        assert!(report.corpus.is_empty(), "{:?}", report.corpus);
        assert!(!tmp.path().join("copy").exists(), "the copy is removed");
        // Each session under the version that last wrote it, the fixtures' own among them.
        let counted: usize = report.by_version.values().map(|c| c.sessions).sum();
        assert_eq!(counted, report.sessions, "{:?}", report.by_version);
        let recorded = &report.by_version["2.1.296"];
        assert!(recorded.sessions >= 15, "{:?}", report.by_version);
        assert_eq!(recorded.not_fully_read, 0);
    }

    /// 7b.13, item 119.
    #[test]
    fn a_session_goes_under_the_version_its_newest_line_names() {
        let lines = |versions: &[&str]| -> String {
            versions
                .iter()
                .map(|v| format!("{{\"type\":\"user\",\"version\":\"{v}\"}}\n"))
                .collect()
        };
        assert_eq!(
            version_in(&lines(&["2.1.296", "2.1.311"])).as_deref(),
            Some("2.1.311")
        );
        // Lines that name none come after it, as a title does.
        let titled = lines(&["2.1.311"]) + "{\"type\":\"ai-title\",\"aiTitle\":\"x\"}\n";
        assert_eq!(version_in(&titled).as_deref(), Some("2.1.311"));
        // One nested in what a tool returned is not the CLI's.
        let nested = lines(&["2.1.311"]) + r#"{"type":"user","toolUseResult":{"version":"9.9.9"}}"#;
        assert_eq!(version_in(&nested).as_deref(), Some("2.1.311"));
        // The tail's first line, cut, does not read.
        assert_eq!(
            version_in(&format!("{}\n{}", r#"on":"1.0.0"}"#, lines(&["2.1.305"]))).as_deref(),
            Some("2.1.305")
        );
        assert_eq!(version_in("not json\n"), None);
        assert_eq!(version_in(""), None);
    }

    #[test]
    fn a_write_of_any_kind_is_caught() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir_all(root.join("a")).unwrap();
        fs::write(root.join("a/one.jsonl"), "x\n").unwrap();
        fs::write(root.join("a/two.jsonl"), "y\n").unwrap();
        let before = manifest(root).unwrap();
        let file = root.join("a/one.jsonl");
        let modified = fs::metadata(&file).unwrap().modified().unwrap();
        fs::write(&file, "z\n").unwrap();
        fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        fs::remove_file(root.join("a/two.jsonl")).unwrap();
        fs::write(root.join("a/three.jsonl"), "w\n").unwrap();
        let mut found = compare(&before, &manifest(root).unwrap());
        found.sort();
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(found[0].starts_with("added:") && found[0].ends_with("three.jsonl"));
        assert!(
            found[1].starts_with("changed:") && found[1].ends_with("one.jsonl"),
            "same size and time, new bytes"
        );
        assert!(found[2].starts_with("removed:") && found[2].ends_with("two.jsonl"));
    }

    /// F1: asserts the marking itself, not that a write then fails, which root (the Linux CI
    /// container's user) is allowed to do anyway.
    #[test]
    fn f1_every_file_of_the_copy_is_marked_read_only_and_back() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("p/sub")).unwrap();
        let files = [
            tmp.path().join("p/s.jsonl"),
            tmp.path().join("p/sub/t.json"),
        ];
        for file in &files {
            fs::write(file, "x\n").unwrap();
        }
        let read_only = |file: &PathBuf| fs::metadata(file).unwrap().permissions().readonly();
        set_read_only(tmp.path(), true).unwrap();
        assert!(files.iter().all(read_only), "marked");
        set_read_only(tmp.path(), false).unwrap();
        assert!(!files.iter().any(read_only), "unmarked for removal");
    }

    #[test]
    fn a_source_without_projects_or_a_used_copy_folder_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(run(tmp.path(), &tmp.path().join("copy"), false).is_err());
        fs::create_dir_all(tmp.path().join("projects")).unwrap();
        assert!(run(tmp.path(), tmp.path(), false).is_err());
    }
}
