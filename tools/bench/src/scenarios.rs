//! The timed scenarios. Each maps to one row of the spec's performance targets and carries
//! the share of that row's budget that core's work gets, or no budget when the spec sets none
//! (the history, the two rescans, which the live tick runs, the two Focus view reads, and what a
//! session's sheets and right panel fetch have no row).
//!
//! Core's shares, set at the Phase 3 open (2026-10-18; the spec states only the whole budgets):
//! 100 ms of the 800 ms launch budget for the index and the layout (the empty Tauri shell took
//! 413 to 488 ms to first paint in Phase 0), and 100 ms of each 300 ms cold-open budget for the
//! tail and its items as JSON (IPC and painting the last 50 lines took 17 to 30 ms in Phase 0).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use hive_core::claude_paths::ClaudeRoot;
use hive_core::index::Index;
use hive_core::layout::{Cell, LayoutStore};
use hive_core::render::{AttachmentRef, Transcript};
use hive_core::state::State;
use hive_core::transcript::open::{OpenTranscript, Payload};

use crate::alloc;

pub struct Scenario {
    pub name: &'static str,
    pub what: String,
    /// `None`: reported, never over budget.
    pub budget_ms: Option<f64>,
    /// Run once before the timed runs: what it times needs something read first, whose cost is not
    /// the one measured.
    pub warm_up: bool,
    pub run: Box<dyn FnMut() -> io::Result<String>>,
}

/// Core's share of the launch-to-Hive-view budget.
const INDEX_BUDGET_MS: f64 = 100.0;
/// Core's share of the cold-open budget, for the p90 and the worst-case transcript.
const OPEN_BUDGET_MS: f64 = 100.0;
/// Sessions `rescan-grown` treats as grown: a busy day's live sessions.
const GROWN: usize = 5;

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
    let claude = ClaudeRoot::at(root);
    let scanned = Index::scan(&claude);
    let layout = LayoutDir::new(&scanned)?;
    let grown = grow_newest(&scanned, GROWN);
    let busiest = scanned
        .projects
        .iter()
        .max_by_key(|p| p.sessions.len())
        .map(|p| p.key().to_owned());
    let largest = scanned
        .projects
        .iter()
        .find(|p| {
            p.sessions
                .iter()
                .any(|s| max_path.ends_with(format!("{}.jsonl", s.id)))
        })
        .map(|p| p.key().to_owned());
    let busiest_layout = LayoutDir::new(&scanned)?;
    let largest_layout = LayoutDir::new(&scanned)?;
    let whole_path = max_path.clone();
    let every_path: Vec<PathBuf> = sessions.iter().map(|(path, _)| path.clone()).collect();

    let beside_codex = claude.clone();
    Ok(vec![
        Scenario {
            name: "index",
            what: "launch, core's share: scan every project and session, load the layout".into(),
            budget_ms: Some(INDEX_BUDGET_MS),
            warm_up: false,
            run: Box::new({
                let claude = claude.clone();
                move || index(&claude, &layout)
            }),
        },
        Scenario {
            name: "cold-open-p90",
            what: "cold open, core's share: the p90 transcript's tail and its items as JSON".into(),
            budget_ms: Some(OPEN_BUDGET_MS),
            warm_up: false,
            run: Box::new(move || cold_open(&p90_path)),
        },
        Scenario {
            name: "cold-open-max",
            what: "cold open, core's share: the largest transcript's tail and its items as JSON"
                .into(),
            budget_ms: Some(OPEN_BUDGET_MS),
            warm_up: false,
            run: Box::new({
                let path = max_path.clone();
                move || cold_open(&path)
            }),
        },
        Scenario {
            name: "history-max",
            what: "the largest transcript's whole history behind its tail (off the UI thread)"
                .into(),
            budget_ms: None,
            warm_up: false,
            run: Box::new(move || history(&max_path)),
        },
        Scenario {
            name: "rescan",
            what: "the live tick: scan again, re-reading only sessions that changed since".into(),
            budget_ms: None,
            warm_up: false,
            run: Box::new({
                let claude = claude.clone();
                move || rescan(&claude, &scanned)
            }),
        },
        Scenario {
            name: "focus-busiest",
            what: "a project's Focus view, first read: the project with the most sessions, its \
                   shown sessions' tails read side by side (with the index the state needs)"
                .into(),
            budget_ms: None,
            warm_up: false,
            run: Box::new({
                let claude = claude.clone();
                move || focus(&claude, &busiest_layout, busiest.as_deref())
            }),
        },
        Scenario {
            name: "focus-largest",
            what: "a project's Focus view, first read: the project holding the largest \
                   transcript (with the index the state needs)"
                .into(),
            budget_ms: None,
            warm_up: false,
            run: Box::new({
                let claude = claude.clone();
                move || focus(&claude, &largest_layout, largest.as_deref())
            }),
        },
        Scenario {
            name: "rescan-grown",
            what: format!(
                "the live tick with the {GROWN} newest sessions grown: their heads and tails read again"
            ),
            budget_ms: None,
            warm_up: false,
            run: Box::new(move || rescan(&claude, &grown)),
        },
        Scenario {
            name: "calls-max",
            what:
                "a session's calls sheet, at each growth: the largest transcript's list of calls \
                   as JSON (with the session read whole)"
                    .into(),
            budget_ms: None,
            warm_up: true,
            run: on_whole(whole_path.clone(), calls),
        },
        Scenario {
            name: "facts-max",
            what: "the right panel, at each growth: the largest transcript's facts as JSON (with \
                   the session read whole)"
                .into(),
            budget_ms: None,
            warm_up: true,
            run: on_whole(whole_path, facts),
        },
        Scenario {
            name: "images-heaviest",
            what: "a tool result's thumbnails as they load: each image read from disk, in the \
                   result that costs the most, of the session with the most images and some in tool results"
                .into(),
            budget_ms: None,
            warm_up: true,
            run: images(every_path),
        },
        // Last, so the scenarios before it keep their places.
        Scenario {
            name: "index-codex",
            what: "the same scan with Codex's threads listed too, as the app scans at launch"
                .into(),
            budget_ms: None,
            warm_up: false,
            run: Box::new(move || index_with_codex(&beside_codex)),
        },
    ])
}

/// A layout file listing every project, in a temporary folder of its own, removed when the
/// bench ends.
struct LayoutDir(PathBuf);

impl LayoutDir {
    fn new(index: &Index) -> Result<Self, String> {
        // One folder per value: tests build several in one process, in parallel.
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("hive-bench-layout-{}-{n}", std::process::id()));
        let mut store = LayoutStore::load(&dir).store;
        for (i, project) in index.projects.iter().enumerate() {
            store.set_cell(project.key(), Some(Cell { q: i as i32, r: 0 }));
        }
        store
            .save()
            .map_err(|e| format!("cannot write the bench's layout in {}: {e}", dir.display()))?;
        Ok(Self(dir))
    }
}

impl Drop for LayoutDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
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

/// The scan as the app runs it at launch where Codex keeps its data: Claude's sessions and
/// Codex's threads together (7b.28). Reported with no budget of its own. Until 7b.43 nothing
/// timed it, and the app's launch waited on a scan four times as long as `index` said.
/// Codex's data is the user's own, so only the user's own Claude root has it beside it; a
/// synthetic root has none, and says so.
fn index_with_codex(claude: &ClaudeRoot) -> io::Result<String> {
    let own = ClaudeRoot::for_current_user()
        .and_then(|own| Some(own.dir().canonicalize().ok()? == claude.dir().canonicalize().ok()?));
    let codex = match own {
        Some(true) => hive_core::codex_paths::CodexRoot::for_current_user(),
        _ => None,
    };
    let Some(codex) = codex else {
        return Ok("no Codex data beside this root, so nothing was scanned".into());
    };
    let both = Index::rescan_with(claude, Some(&codex), &Index::default()).index;
    let count = |engine: hive_core::index::Engine| {
        both.projects
            .iter()
            .flat_map(|p| p.sessions.iter())
            .filter(|s| s.engine == engine)
            .count()
    };
    Ok(format!(
        "{} Claude sessions, {} Codex threads, {} problems",
        count(hive_core::index::Engine::Claude),
        count(hive_core::index::Engine::Codex),
        both.problems.len()
    ))
}

fn index(claude: &ClaudeRoot, layout: &LayoutDir) -> io::Result<String> {
    let index = Index::scan(claude);
    let loaded = LayoutStore::load(&layout.0);
    if let Some(notice) = loaded.notice {
        return Err(io::Error::other(notice));
    }
    let sessions: usize = index.projects.iter().map(|p| p.sessions.len()).sum();
    Ok(format!(
        "{} projects, {sessions} sessions, {} placed, {} problems",
        index.projects.len(),
        loaded.store.layout().projects.len(),
        index.problems.len()
    ))
}

/// A fresh state (so every transcript is read cold) and project `key`'s Focus view; the detail
/// says how long the Focus read alone took.
fn focus(claude: &ClaudeRoot, layout: &LayoutDir, key: Option<&str>) -> io::Result<String> {
    let key = key.ok_or_else(|| io::Error::other("no project to focus"))?;
    let mut state = State::open(claude.clone(), &layout.0);
    let start = std::time::Instant::now();
    let focus = state.focus(key).map_err(io::Error::other)?;
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    let unread = focus.sessions.iter().filter(|s| s.facts.is_none()).count();
    let jobs: usize = focus
        .sessions
        .iter()
        .filter_map(|s| s.facts.as_ref())
        .map(|f| f.jobs.len())
        .sum();
    Ok(format!(
        "{} shown, {} older, {jobs} side jobs, {unread} unreadable; the Focus read {ms:.1} ms",
        focus.sessions.len(),
        focus.older.len()
    ))
}

/// `index` with the `n` most recently modified sessions recorded one byte shorter, so a rescan
/// reads them again as it would sessions that grew. The bench never writes the files.
fn grow_newest(index: &Index, n: usize) -> Index {
    let mut index = index.clone();
    let mut sessions: Vec<_> = index
        .projects
        .iter_mut()
        .flat_map(|p| p.sessions.iter_mut())
        .collect();
    sessions.sort_by_key(|s| std::cmp::Reverse(s.modified_ms));
    for session in sessions.into_iter().take(n) {
        session.size = session.size.saturating_sub(1);
    }
    index
}

fn rescan(claude: &ClaudeRoot, previous: &Index) -> io::Result<String> {
    let rescan = Index::rescan(claude, previous);
    let sessions: usize = rescan.index.projects.iter().map(|p| p.sessions.len()).sum();
    Ok(format!(
        "{sessions} sessions listed, {} read again",
        rescan.reread
    ))
}

/// Reads the transcript at `path` to its start.
fn whole(path: &Path) -> io::Result<OpenTranscript> {
    let mut open = OpenTranscript::open(path)?;
    while !open.history_done() {
        open.read_history()?;
    }
    Ok(open)
}

/// `measure` on the transcript at `path`, read whole on the first run.
fn on_whole(
    path: PathBuf,
    measure: fn(&Transcript) -> io::Result<String>,
) -> Box<dyn FnMut() -> io::Result<String>> {
    let mut read: Option<OpenTranscript> = None;
    Box::new(move || {
        let open = match &read {
            Some(open) => open,
            None => read.insert(whole(&path)?),
        };
        measure(open.model())
    })
}

fn calls(model: &Transcript) -> io::Result<String> {
    let calls = model.calls();
    let json = serde_json::to_vec(&calls).map_err(io::Error::other)?;
    Ok(format!(
        "{} calls, {:.0} KiB of JSON",
        calls.len(),
        json.len() as f64 / 1024.0
    ))
}

fn facts(model: &Transcript) -> io::Result<String> {
    let facts = model.facts();
    let json = serde_json::to_vec(&facts).map_err(io::Error::other)?;
    Ok(format!(
        "{} changed files, {} side jobs, {:.0} KiB of JSON",
        facts.files.len(),
        facts.jobs.len(),
        json.len() as f64 / 1024.0
    ))
}

/// How many images a transcript's bytes hold, each a block of this type.
fn images_in(bytes: &[u8]) -> usize {
    const IMAGE: &[u8] = b"\"type\":\"image\"";
    bytes.windows(IMAGE.len()).filter(|w| *w == IMAGE).count()
}

/// The tool result an image's thumbnails cost the most in, of the session with the most images
/// that has any in a tool result. The most is by count of every image, a pasted one's too, which
/// is cheap to take from the file.
struct HeaviestImages {
    open: OpenTranscript,
    images: Vec<AttachmentRef>,
    in_session: usize,
}

impl HeaviestImages {
    fn find(sessions: &[PathBuf]) -> io::Result<Option<Self>> {
        let mut counted = Vec::new();
        for path in sessions {
            let count = images_in(&fs::read(path)?);
            if count > 0 {
                counted.push((count, path));
            }
        }
        counted.sort_by_key(|(count, _)| std::cmp::Reverse(*count));
        // The count takes in images pasted into a message, which are no tool's: the most may be
        // all those, and then the next is the one to measure.
        for (_, path) in counted {
            let open = whole(path)?;
            let results: Vec<Vec<AttachmentRef>> = open
                .model()
                .calls()
                .iter()
                .filter_map(|call| open.model().call(&call.id)?.result)
                .map(|result| result.images)
                .filter(|images| !images.is_empty())
                .collect();
            let in_session = results.iter().map(Vec::len).sum();
            // Each image reads and parses its whole line: the count times the line's length.
            let cost = |images: &Vec<AttachmentRef>| images.len() as u64 * images[0].source.len;
            if let Some(images) = results.into_iter().max_by_key(cost) {
                return Ok(Some(Self {
                    open,
                    images,
                    in_session,
                }));
            }
        }
        Ok(None)
    }
}

fn images(sessions: Vec<PathBuf>) -> Box<dyn FnMut() -> io::Result<String>> {
    let mut found: Option<Option<HeaviestImages>> = None;
    Box::new(move || {
        let heaviest = match &found {
            Some(heaviest) => heaviest,
            None => found.insert(HeaviestImages::find(&sessions)?),
        };
        let Some(heaviest) = heaviest else {
            return Ok("no tool result holds an image".to_owned());
        };
        let mut base64_bytes = 0;
        for image in &heaviest.images {
            if let Payload::Data { base64, .. } = heaviest.open.payload(image.source)? {
                base64_bytes += base64.len();
            }
        }
        Ok(format!(
            "{} images from a line of {:.0} KiB, {:.0} KiB of base64; {} images in tool results \
             in the session",
            heaviest.images.len(),
            heaviest.images[0].source.len as f64 / 1024.0,
            base64_bytes as f64 / 1024.0,
            heaviest.in_session
        ))
    })
}

fn cold_open(path: &Path) -> io::Result<String> {
    let open = OpenTranscript::open(path)?;
    let items = open.model().items();
    let json = serde_json::to_vec(&items).map_err(io::Error::other)?;
    let len = fs::metadata(path)?.len();
    Ok(format!(
        "{} items, {} messages, {:.0} KiB of JSON, from a {:.2} MB file",
        items.len(),
        open.model().messages(),
        json.len() as f64 / 1024.0,
        len as f64 / 1e6
    ))
}

fn history(path: &Path) -> io::Result<String> {
    // From before the open, so the tail's share of the model counts too.
    let before = alloc::current();
    let mut open = OpenTranscript::open(path)?;
    while !open.history_done() {
        open.read_history()?;
    }
    let kept = alloc::current().saturating_sub(before);
    let len = fs::metadata(path)?.len();
    Ok(format!(
        "{} items, the model holds {:.1} MB, from a {:.2} MB file",
        open.model().len(),
        kept as f64 / 1e6,
        len as f64 / 1e6
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The scenario tests run one at a time: they read the process-wide heap counter (F8) and
    /// would disturb each other's reading.
    fn serial() -> std::sync::MutexGuard<'static, ()> {
        static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
        SERIAL
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn line(cwd: &str, uuid: &str, parent: Option<&str>, kind: &str, content: &str) -> String {
        let message = match kind {
            "user" => serde_json::json!({"role": "user", "content": content}),
            _ => serde_json::json!({"id": format!("m-{uuid}"), "role": "assistant",
                                    "content": [{"type": "text", "text": content}]}),
        };
        let mut text = serde_json::json!({
            "type": kind, "uuid": uuid, "parentUuid": parent, "isSidechain": false,
            "cwd": cwd, "timestamp": "2026-10-18T10:00:00.000Z", "message": message
        })
        .to_string();
        text.push('\n');
        text
    }

    /// A session of `turns` prompt and reply pairs, each reply 4,000 bytes of text.
    fn session(cwd: &str, turns: usize) -> String {
        let mut text = String::new();
        let mut parent: Option<String> = None;
        for t in 0..turns {
            let p = format!("p{t}");
            let a = format!("a{t}");
            text += &line(cwd, &p, parent.as_deref(), "user", "go");
            text += &line(cwd, &a, Some(&p), "assistant", &"x".repeat(4_000));
            parent = Some(a);
        }
        text
    }

    /// Two projects; the largest session (1.7 MB) is bigger than one read.
    fn tree() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let projects = tmp.path().join("projects");
        for (folder, cwd, files) in [
            (
                "E--a",
                "E:\\a",
                vec![("s1.jsonl", 1usize), ("s2.jsonl", 20)],
            ),
            ("E--b", "E:\\b", vec![("s3.jsonl", 400)]),
        ] {
            let dir = projects.join(folder);
            fs::create_dir_all(dir.join("memory")).unwrap();
            fs::write(dir.join("memory/MEMORY.md"), "x").unwrap();
            for (name, turns) in files {
                fs::write(dir.join(name), session(cwd, turns)).unwrap();
            }
        }
        fs::create_dir_all(projects.join("E--notes-only/memory")).unwrap();
        tmp
    }

    /// A session whose tool results hold `counts` images each.
    fn with_images(dir: &Path, name: &str, counts: &[usize]) -> PathBuf {
        let mut text = line("E:/p", "p1", None, "user", "take them");
        let mut parent = "p1".to_owned();
        for (n, count) in counts.iter().enumerate() {
            let image = serde_json::json!({"type": "image", "source": {"type": "base64",
                "media_type": "image/png", "data": "iVBORw0KGgo="}});
            let reply = format!("a{n}");
            let call = serde_json::json!({"type": "assistant", "uuid": reply, "parentUuid": parent,
                "timestamp": "2026-10-18T10:00:00.000Z", "cwd": "E:/p",
                "message": {"id": format!("m{n}"), "role": "assistant", "content": [
                    {"type": "tool_use", "id": format!("t{n}"), "name": "shot", "input": {}}]}});
            let result = serde_json::json!({"type": "user", "uuid": format!("r{n}"), "parentUuid": reply,
                "timestamp": "2026-10-18T10:00:01.000Z", "cwd": "E:/p",
                "sourceToolAssistantUUID": reply,
                "message": {"role": "user", "content": [{"type": "tool_result",
                    "tool_use_id": format!("t{n}"), "content": vec![image; *count]}]}});
            text += &format!("{call}\n{result}\n");
            parent = format!("r{n}");
        }
        let path = dir.join(name);
        fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn the_calls_and_the_facts_are_measured_on_a_session_read_whole() {
        let _serial = serial();
        let dir = tempfile::tempdir().unwrap();
        let path = with_images(dir.path(), "s.jsonl", &[1, 2]);
        let mut calling = on_whole(path.clone(), calls);
        let said = calling().unwrap();
        assert!(said.starts_with("2 calls, "), "{said}");
        assert_eq!(calling().unwrap(), said, "read once, the same each run");
        let said = on_whole(path, facts)().unwrap();
        assert!(said.starts_with("0 changed files, 0 side jobs, "), "{said}");
    }

    #[test]
    fn the_images_are_those_of_the_costliest_result_of_the_session_with_the_most() {
        let _serial = serial();
        let dir = tempfile::tempdir().unwrap();
        let few = with_images(dir.path(), "few.jsonl", &[2]);
        let most = with_images(dir.path(), "most.jsonl", &[1, 3, 2]);
        let said = images(vec![few, most])().unwrap();
        assert!(said.starts_with("3 images from a line of "), "{said}");
        assert!(
            said.ends_with("6 images in tool results in the session"),
            "{said}"
        );
        // A result with none is no result to read.
        let some = with_images(dir.path(), "some.jsonl", &[0, 2]);
        let said = images(vec![some])().unwrap();
        assert!(said.starts_with("2 images from a line of "), "{said}");
    }

    #[test]
    fn with_no_image_anywhere_it_says_so() {
        let _serial = serial();
        let dir = tempfile::tempdir().unwrap();
        let none = with_images(dir.path(), "none.jsonl", &[]);
        assert_eq!(
            images(vec![none])().unwrap(),
            "no tool result holds an image"
        );
    }

    #[test]
    fn a_session_with_more_images_none_in_a_result_gives_way_to_one_with_them() {
        let _serial = serial();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pasted.jsonl");
        let image = serde_json::json!({"type": "image", "source": {"type": "base64",
            "media_type": "image/png", "data": "iVBORw0KGgo="}});
        let line = serde_json::json!({"type": "user", "uuid": "p1", "parentUuid": null,
            "timestamp": "2026-10-18T10:00:00.000Z", "cwd": "E:/p",
            "message": {"role": "user", "content": vec![image; 5]}});
        fs::write(&path, format!("{line}\n")).unwrap();
        let results = with_images(dir.path(), "results.jsonl", &[2]);
        let said = images(vec![path, results])().unwrap();
        assert!(said.starts_with("2 images from a line of "), "{said}");
    }

    #[test]
    fn a_session_found_for_its_images_with_none_in_a_result_says_so() {
        let _serial = serial();
        let dir = tempfile::tempdir().unwrap();
        // An image a message carries is no thumbnail of a tool's.
        let path = dir.path().join("prompted.jsonl");
        let line = serde_json::json!({"type": "user", "uuid": "p1", "parentUuid": null,
            "timestamp": "2026-10-18T10:00:00.000Z", "cwd": "E:/p",
            "message": {"role": "user", "content": [{"type": "image", "source": {"type": "base64",
                "media_type": "image/png", "data": "iVBORw0KGgo="}}]}});
        fs::write(&path, format!("{line}\n")).unwrap();
        assert_eq!(
            images(vec![path])().unwrap(),
            "no tool result holds an image"
        );
    }

    #[test]
    fn scenarios_pick_the_p90_and_largest_sessions() {
        let _serial = serial();
        let t = tree();
        let mut scenarios = all(t.path()).unwrap();
        let names: Vec<_> = scenarios.iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            [
                "index",
                "cold-open-p90",
                "cold-open-max",
                "history-max",
                "rescan",
                "focus-busiest",
                "focus-largest",
                "rescan-grown",
                "calls-max",
                "facts-max",
                "images-heaviest",
                "index-codex"
            ]
        );
        let budgets: Vec<_> = scenarios.iter().map(|s| s.budget_ms).collect();
        assert_eq!(
            budgets,
            [
                Some(100.0),
                Some(100.0),
                Some(100.0),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None
            ]
        );
        let warmed: Vec<_> = scenarios
            .iter()
            .filter(|s| s.warm_up)
            .map(|s| s.name)
            .collect();
        assert_eq!(warmed, ["calls-max", "facts-max", "images-heaviest"]);
        // Three sessions: the nearest-rank p90 is the largest one.
        let p90 = (scenarios[1].run)().unwrap();
        let max = (scenarios[2].run)().unwrap();
        assert_eq!(p90, max);
        assert!(p90.contains("messages"), "{p90}");
    }

    #[test]
    fn rescans_read_again_only_what_changed() {
        let _serial = serial();
        let t = tree();
        let mut scenarios = all(t.path()).unwrap();
        assert_eq!(
            (scenarios[4].run)().unwrap(),
            "3 sessions listed, 0 read again"
        );
        assert_eq!(
            (scenarios[7].run)().unwrap(),
            "3 sessions listed, 3 read again",
            "fewer sessions than GROWN: all of them"
        );
    }

    #[test]
    fn the_focus_scenarios_read_a_projects_shown_sessions() {
        let _serial = serial();
        let t = tree();
        let mut scenarios = all(t.path()).unwrap();
        for at in [5, 6] {
            let detail = (scenarios[at].run)().unwrap();
            assert!(detail.contains(" shown, 0 older,"), "{detail}");
            assert!(detail.contains("0 unreadable"), "{detail}");
        }
    }

    #[test]
    fn the_index_scenario_scans_and_loads_the_layout() {
        let _serial = serial();
        let t = tree();
        let mut scenarios = all(t.path()).unwrap();
        assert_eq!(
            (scenarios[0].run)().unwrap(),
            "2 projects, 3 sessions, 2 placed, 0 problems"
        );
    }

    #[test]
    fn a_cold_open_stops_at_the_tail_and_history_reads_the_rest() {
        let _serial = serial();
        let t = tree();
        let mut scenarios = all(t.path()).unwrap();
        let tail = (scenarios[2].run)().unwrap();
        let items: usize = tail.split(' ').next().unwrap().parse().unwrap();
        assert!(
            (50..800).contains(&items),
            "one read holds the tail: {tail}"
        );
        let history = (scenarios[3].run)().unwrap();
        assert!(history.starts_with("800 items"), "{history}");
    }

    /// F8: the size history-max reports is the whole model's, tail included; a session read
    /// whole by its cold open still holds something.
    #[test]
    fn f8_history_reports_the_whole_models_size() {
        let _serial = serial();
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("small.jsonl");
        fs::write(&path, session("E:\\a", 20)).unwrap();
        let detail = history(&path).unwrap();
        let held: f64 = detail
            .split("holds ")
            .nth(1)
            .and_then(|rest| rest.split(' ').next())
            .and_then(|mb| mb.parse().ok())
            .unwrap_or_else(|| panic!("{detail}"));
        assert!(held > 0.0, "{detail}");
    }

    /// Re-review (bench flake): parallel tests each build a LayoutDir; one dropping its folder
    /// must not delete another's.
    #[test]
    fn two_layout_dirs_in_one_process_do_not_share_a_folder() {
        let _serial = serial();
        let index = Index::default();
        let first = LayoutDir::new(&index).unwrap();
        let second = LayoutDir::new(&index).unwrap();
        assert_ne!(first.0, second.0);
        drop(first);
        assert!(second.0.join("layout.json").is_file());
    }

    #[test]
    fn an_empty_root_is_an_error() {
        let _serial = serial();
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
