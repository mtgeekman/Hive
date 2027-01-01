//! Codex sessions in the index (7b.28): each thread's rollout under Codex's sessions folder
//! (`codex_paths`), plain or compressed, read only at its start.
//!
//! A thread joins the project whose folder name is its working directory's encoding
//! ([`super::encode`]), the rule the Claude CLI's own folders follow, so a Codex session and a
//! Claude session in the same folder share a tile; a folder with only Codex sessions gets a project
//! of its own. A subagent's thread (one whose `session_meta` names a parent) is not a session of
//! the list: one a call spawned is its parent's side job, and Codex's own reviewer's (0.180.0),
//! which no call spawned, is not shown.
//!
//! From each rollout: its first line (`session_meta`: the thread id, the folder, when it started)
//! and its first prompt, which sits after the model's instructions and the tool lists (about
//! 390 KB into a 0.167.2 rollout, so the read goes to [`HEAD_MAX`]). Codex's own name for the
//! thread, from its `session_index.jsonl`, is the title when there is one.

use std::collections::HashMap;
use std::time::UNIX_EPOCH;

use hive_protocol::codex::ThreadItem;
use hive_protocol::codex::rollout::{self, Line};

use super::{ChildThread, Engine, Listed, Session, TITLE_CHARS, TitleFrom};
use crate::codex_paths::{self, CodexRoot};

/// How far a rollout's start is read at most, looking for the first prompt.
const HEAD_MAX: usize = 4 << 20;

/// Every rollout under `root`, as the listing shows it.
pub(super) fn list(root: &CodexRoot, problems: &mut Vec<String>) -> Vec<Listed> {
    codex_paths::rollout_files(&root.sessions(), problems)
        .into_iter()
        .filter_map(|path| {
            let name = path.file_name()?.to_str()?;
            let name = name.strip_suffix(".zst").unwrap_or(name);
            let id = rollout::thread_id_of(name)?.to_owned();
            let meta = std::fs::metadata(&path).ok()?;
            let modified_ms = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as u64);
            Some(Listed {
                path,
                id,
                size: meta.len(),
                modified_ms,
            })
        })
        .collect()
}

/// Codex's own thread names, by thread id: the newest line for each.
/// `None` when the file is there but did not read (Codex rewriting it, say): then no title is
/// taken back for want of a name (7b.28 third round). No file is no names.
pub(super) fn names(root: &CodexRoot) -> Option<HashMap<String, String>> {
    let bytes = match codex_paths::read_rollout(&codex_paths::session_index(root), None) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(HashMap::new()),
        Err(_) => return None,
    };
    let mut names = HashMap::new();
    for raw in bytes.split(|&b| b == b'\n') {
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(raw) else {
            continue;
        };
        if let (Some(id), Some(name)) = (
            v.get("id").and_then(|i| i.as_str()),
            v.get("thread_name").and_then(|n| n.as_str()),
        ) && !name.trim().is_empty()
        {
            names.insert(id.to_owned(), name.trim().to_owned());
        }
    }
    Some(names)
}

/// A rollout read: a session of the list, or a subagent's thread.
pub(super) enum Read {
    Session(Session),
    Child(ChildThread),
}

/// A rollout read, with the place in the list it came with.
pub(super) type Placed = (usize, Result<Read, String>);

/// Reads every rollout of `to_read` on a few threads, each answered with the place it came
/// with. The readers take them one at a time from one queue, not a share each: a compressed
/// rollout costs ten times a plain one to begin reading, and a share of them would hold its
/// reader long after the others had finished (7b.43). A reader that panicked answers nothing,
/// and the count of those is the second answer, for the caller to say.
pub(super) fn read_all(
    to_read: Vec<(usize, Listed)>,
    names: &HashMap<String, String>,
) -> (Vec<Placed>, usize) {
    let workers = std::thread::available_parallelism()
        .map_or(4, |n| n.get().min(16))
        .min(to_read.len());
    let queue = std::sync::Mutex::new(to_read.into_iter());
    let take = || queue.lock().ok().and_then(|mut queue| queue.next());
    std::thread::scope(|scope| {
        let readers: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut read = Vec::new();
                    while let Some((at, listed)) = take() {
                        read.push((at, read_session(listed, names)));
                    }
                    read
                })
            })
            .collect();
        let mut panicked = 0;
        let read = readers
            .into_iter()
            .flat_map(|reader| {
                reader.join().unwrap_or_else(|_| {
                    panicked += 1;
                    Vec::new()
                })
            })
            .collect();
        (read, panicked)
    })
}

/// What a rollout's start says.
pub(super) fn read_session(
    listed: Listed,
    names: &HashMap<String, String>,
) -> Result<Read, String> {
    let shown = listed.path.display().to_string();
    let mut meta = None;
    let mut started = None;
    let mut first_prompt = None;
    // Line by line, only until what it needs is read (review finding 9).
    codex_paths::read_rollout_lines(&listed.path, HEAD_MAX, |raw| {
        let Ok(text) = std::str::from_utf8(raw) else {
            return true;
        };
        if text.is_empty() {
            return true;
        }
        let entry = rollout::read(text);
        match entry.line {
            Line::Meta(m) if meta.is_none() => {
                started = entry.time;
                // A subagent's thread needs no prompt read: it is listed by its parent.
                let child = m.parent.is_some();
                meta = Some(m);
                !child
            }
            Line::Item {
                item: ThreadItem::UserMessage { text, .. },
                ..
            } => {
                first_prompt = prompt_title(&text);
                first_prompt.is_none()
            }
            _ => true,
        }
    })
    .map_err(|e| format!("cannot read {shown}: {e}"))?;
    let Some(meta) = meta else {
        return Err(format!("{shown}: no session_meta line at its start"));
    };
    if meta.id != listed.id {
        return Err(format!(
            "{shown}: its session_meta names thread {}, not the file's",
            meta.id
        ));
    }
    let (title, title_from) = match names.get(&listed.id) {
        _ if meta.parent.is_some() => (None, TitleFrom::None),
        Some(name) => (Some(name.clone()), TitleFrom::AiTitle),
        None => match first_prompt {
            Some(p) => (Some(p), TitleFrom::FirstPrompt),
            None => (None, TitleFrom::None),
        },
    };
    let session = Session {
        id: listed.id,
        file: listed.path,
        size: listed.size,
        modified_ms: listed.modified_ms,
        cwd: meta.cwd,
        started,
        title,
        title_from,
        last_prompt: None,
        first_user: None,
        engine: Engine::Codex,
    };
    Ok(match meta.parent {
        Some(parent) => Read::Child(ChildThread { session, parent }),
        None => Read::Session(session),
    })
}

/// A prompt's text as a title, on one line, at most [`TITLE_CHARS`] characters; Codex's own
/// injected blocks (`<environment_context>`...) are not a title.
fn prompt_title(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() || text.starts_with('<') {
        return None;
    }
    let one_line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(one_line.chars().take(TITLE_CHARS).collect())
}

/// The thread's file, for a test.
#[cfg(test)]
pub(super) fn fixture_rollouts() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/codex-0.167.2/rollout")
}

#[cfg(test)]
mod tests {
    use super::super::{Engine, Index, TitleFrom};
    use super::fixture_rollouts;
    use crate::claude_paths::ClaudeRoot;
    use crate::codex_paths::CodexRoot;
    use std::path::{Path, PathBuf};

    /// The recorded rollouts of `probes` under a Codex data directory of their own, and a Claude
    /// data directory with one session in the folder the recordings ran in.
    struct Rig {
        _tmp: tempfile::TempDir,
        claude: ClaudeRoot,
        codex: CodexRoot,
        day: PathBuf,
    }

    const SANDBOX: &str = "E--Development-Hive-codex-sandbox";

    fn rig(probes: &[&str]) -> Rig {
        let tmp = tempfile::tempdir().unwrap();
        let codex = tmp.path().join("codex-data");
        let day = codex.join("sessions").join("2026").join("11").join("12");
        std::fs::create_dir_all(&day).unwrap();
        for probe in probes {
            for file in std::fs::read_dir(fixture_rollouts().join(probe)).unwrap() {
                let file = file.unwrap().path();
                std::fs::copy(&file, day.join(file.file_name().unwrap())).unwrap();
            }
        }
        let claude = tmp.path().join("claude-data");
        let folder = claude.join("projects").join(SANDBOX);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("c1.jsonl"),
            r#"{"type":"user","uuid":"u1","cwd":"E:\\Development\\Hive-codex-sandbox","timestamp":"2026-11-12T00:00:00Z","message":{"role":"user","content":"a claude prompt"}}"#,
        )
        .unwrap();
        Rig {
            claude: ClaudeRoot::at(&claude),
            codex: CodexRoot::at(&codex),
            day,
            _tmp: tmp,
        }
    }

    fn scan(rig: &Rig) -> Index {
        Index::rescan_with(&rig.claude, Some(&rig.codex), &Index::default()).index
    }

    #[test]
    fn a_codex_thread_joins_the_claude_project_of_its_folder() {
        let rig = rig(&["c01-text", "c02-command-approval"]);
        let index = scan(&rig);
        assert!(index.problems.is_empty(), "{:?}", index.problems);
        assert_eq!(index.projects.len(), 1, "one folder, one project");
        let project = &index.projects[0];
        assert_eq!(project.folder, SANDBOX);
        let engines: Vec<(&str, Engine)> = project
            .sessions
            .iter()
            .map(|s| (s.id.as_str(), s.engine))
            .collect();
        assert!(engines.contains(&("c1", Engine::Claude)), "{engines:?}");
        assert!(
            engines.contains(&("01a1d04b-f7dd-7913-81b3-7030f6da6ff3", Engine::Codex)),
            "{engines:?}"
        );
        let c01 = project
            .sessions
            .iter()
            .find(|s| s.id == "01a1d04b-f7dd-7913-81b3-7030f6da6ff3")
            .unwrap();
        assert_eq!(c01.title.as_deref(), Some("Reply with the single word ok."));
        assert_eq!(c01.title_from, TitleFrom::FirstPrompt);
        assert_eq!(
            c01.cwd.as_deref(),
            Some(r"E:\Development\Hive-codex-sandbox")
        );
        assert!(c01.started.is_some());
        assert_eq!(c01.last_prompt, None);
    }

    #[test]
    fn a_folder_with_only_codex_threads_is_a_project_of_its_own() {
        let rig = rig(&["c01-text"]);
        let none = rig._tmp.path().join("no-claude");
        let index =
            Index::rescan_with(&ClaudeRoot::at(&none), Some(&rig.codex), &Index::default()).index;
        assert_eq!(index.projects.len(), 1);
        assert_eq!(index.projects[0].folder, SANDBOX);
        assert_eq!(
            index.projects[0].key(),
            r"E:\Development\Hive-codex-sandbox",
            "keyed by its path, as a Claude project is"
        );
    }

    #[test]
    fn a_subagents_thread_is_its_parents_not_a_session() {
        let rig = rig(&["c07-subagent"]);
        let index = scan(&rig);
        let codex: Vec<&str> = index.projects[0]
            .sessions
            .iter()
            .filter(|s| s.engine == Engine::Codex)
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(codex, ["01a1d04e-66af-70a0-a52e-fb19f76ed5d1"]);
        assert_eq!(index.child_threads.len(), 1);
        assert_eq!(
            index.child_threads[0].parent,
            "01a1d04e-66af-70a0-a52e-fb19f76ed5d1"
        );
        assert_eq!(
            index.child_threads[0].session.id,
            "01a1d04e-80c0-7cb0-b930-2a48181f8ec9"
        );
    }

    #[test]
    fn a_rescan_reads_no_unchanged_rollout_again() {
        let rig = rig(&["c01-text", "c07-subagent"]);
        let first = scan(&rig);
        let again = Index::rescan_with(&rig.claude, Some(&rig.codex), &first);
        assert_eq!(again.reread, 0, "the child thread is not read again either");
        assert_eq!(again.index, first);
    }

    #[test]
    fn codexs_own_name_is_the_title_and_a_compressed_rollout_is_listed() {
        let rig = rig(&[]);
        let source = std::fs::read_dir(fixture_rollouts().join("c08-resume"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let plain = std::fs::read(&source).unwrap();
        let packed = ruzstd::encoding::compress_to_vec(
            plain.as_slice(),
            ruzstd::encoding::CompressionLevel::Fastest,
        );
        let name = format!("{}.zst", source.file_name().unwrap().to_string_lossy());
        std::fs::write(rig.day.join(&name), packed).unwrap();
        std::fs::write(
            crate::codex_paths::session_index(&rig.codex),
            "{\"id\":\"01a1d04d-2e76-7d11-8677-0ca95f8c29e7\",\"thread_name\":\"Old name\"}\n{\"id\":\"01a1d04d-2e76-7d11-8677-0ca95f8c29e7\",\"thread_name\":\"Remember a word\"}\n",
        )
        .unwrap();
        let index = scan(&rig);
        let thread = index
            .projects
            .iter()
            .flat_map(|p| &p.sessions)
            .find(|s| s.engine == Engine::Codex)
            .unwrap();
        assert_eq!(thread.id, "01a1d04d-2e76-7d11-8677-0ca95f8c29e7");
        assert_eq!(
            thread.title.as_deref(),
            Some("Remember a word"),
            "the newest name"
        );
        assert_eq!(thread.title_from, TitleFrom::AiTitle);
        assert!(Path::new(&thread.file).to_string_lossy().ends_with(".zst"));
    }

    #[test]
    fn a_rollout_that_does_not_read_is_a_problem_not_a_session() {
        let rig = rig(&[]);
        std::fs::write(
            rig.day
                .join("rollout-2026-11-12T08-06-42-01a1d04b-f7dd-7913-81b3-7030f6da6ff3.jsonl"),
            "not json\n",
        )
        .unwrap();
        std::fs::write(
            rig.day
                .join("rollout-2026-11-12T08-06-43-01a1d04b-f7dd-7913-81b3-7030f6da6ff4.jsonl.zst"),
            "not zstd",
        )
        .unwrap();
        let index = scan(&rig);
        assert!(
            index
                .projects
                .iter()
                .flat_map(|p| &p.sessions)
                .all(|s| s.engine == Engine::Claude)
        );
        assert_eq!(index.problems.len(), 2, "{:?}", index.problems);
    }

    /// A rollout whose first line names another thread than its file is not believed; Codex's own
    /// injected context (`<environment_context>`) is no title, the prompt after it is.
    #[test]
    fn a_mismatched_thread_is_a_problem_and_injected_context_is_no_title() {
        let rig = rig(&[]);
        let line = |v: serde_json::Value| format!("{v}\n");
        let meta = |id: &str| {
            line(
                serde_json::json!({"timestamp": "t", "type": "session_meta", "payload": {"id": id, "cwd": "E:\\p"}}),
            )
        };
        let prompt = |text: &str| {
            line(
                serde_json::json!({"timestamp": "t", "type": "event_msg", "payload": {"type": "item_completed", "turn_id": "u",
                "item": {"type": "UserMessage", "id": "m", "content": [{"type": "text", "text": text}]}}}),
            )
        };
        let a = "01a1d04b-f7dd-7913-81b3-7030f6da6ff3";
        let b = "01a1d04b-f7dd-7913-81b3-7030f6da6ff4";
        std::fs::write(
            rig.day
                .join(format!("rollout-2026-11-12T08-06-42-{a}.jsonl")),
            meta(b),
        )
        .unwrap();
        std::fs::write(
            rig.day
                .join(format!("rollout-2026-11-12T08-06-43-{b}.jsonl")),
            meta(b)
                + &prompt("<environment_context>cwd</environment_context>")
                + &prompt("the real one"),
        )
        .unwrap();
        let index = scan(&rig);
        let codex: Vec<(&str, Option<&str>)> = index
            .projects
            .iter()
            .flat_map(|p| &p.sessions)
            .filter(|s| s.engine == Engine::Codex)
            .map(|s| (s.id.as_str(), s.title.as_deref()))
            .collect();
        assert_eq!(codex, [(b, Some("the real one"))]);
        assert!(
            index.problems.iter().any(|p| p.contains("names thread")),
            "{:?}",
            index.problems
        );
    }

    #[test]
    fn without_a_codex_root_the_index_is_claudes_alone() {
        let rig = rig(&["c01-text"]);
        let index = Index::scan(&rig.claude);
        assert!(
            index.projects[0]
                .sessions
                .iter()
                .all(|s| s.engine == Engine::Claude)
        );
    }
}

#[cfg(test)]
mod review_tests {
    use super::super::Index;
    use crate::claude_paths::ClaudeRoot;
    use crate::codex_paths::{self, CodexRoot};

    const ID: &str = "01a1d04b-f7dd-7913-81b3-7030f6da6ff3";

    fn rollout(day: &std::path::Path, extra: usize) {
        let mut text = format!(
            "{}\n{}\n",
            serde_json::json!({"timestamp": "t", "type": "session_meta", "payload": {"id": ID, "cwd": "E:/p"}}),
            serde_json::json!({"timestamp": "t", "type": "event_msg", "payload": {"type": "item_completed", "turn_id": "u",
                "item": {"type": "UserMessage", "id": "m", "content": [{"type": "text", "text": "the prompt"}]}}}),
        );
        text.push_str(&"x".repeat(extra));
        std::fs::write(
            day.join(format!("rollout-2026-11-12T08-06-42-{ID}.jsonl")),
            text,
        )
        .unwrap();
    }

    /// 7b.28 review finding 8: a thread renamed in Codex (its names file changes, its rollout
    /// does not) takes the new name at the next rescan, with nothing read again.
    #[test]
    fn a_thread_renamed_in_codex_takes_its_new_name() {
        let tmp = tempfile::tempdir().unwrap();
        let codex = CodexRoot::at(tmp.path().join("codex-data"));
        let day = codex.sessions().join("2026").join("11").join("12");
        std::fs::create_dir_all(&day).unwrap();
        rollout(&day, 0);
        let claude = ClaudeRoot::at(tmp.path().join("claude-data"));
        let first = Index::rescan_with(&claude, Some(&codex), &Index::default()).index;
        let title = |i: &Index| i.projects[0].sessions[0].title.clone();
        assert_eq!(title(&first).as_deref(), Some("the prompt"));
        std::fs::write(
            codex_paths::session_index(&codex),
            format!("{{\"id\":\"{ID}\",\"thread_name\":\"Renamed\"}}\n"),
        )
        .unwrap();
        let again = Index::rescan_with(&claude, Some(&codex), &first);
        assert_eq!(again.reread, 0, "the rollout is not read again");
        assert_eq!(title(&again.index).as_deref(), Some("Renamed"));
        // Re-review C: the name taken away, the first prompt is the title again.
        std::fs::write(codex_paths::session_index(&codex), "").unwrap();
        // Third round: a names file that does not read (here a folder in its place) takes no
        // title back and reads nothing again.
        let names_file = codex_paths::session_index(&codex);
        std::fs::remove_file(&names_file).unwrap();
        std::fs::create_dir(&names_file).unwrap();
        let unreadable = Index::rescan_with(&claude, Some(&codex), &again.index);
        assert_eq!(unreadable.reread, 0);
        assert_eq!(title(&unreadable.index).as_deref(), Some("Renamed"));
        std::fs::remove_dir(&names_file).unwrap();
        std::fs::write(&names_file, "").unwrap();
        let unnamed = Index::rescan_with(&claude, Some(&codex), &again.index);
        assert_eq!(title(&unnamed.index).as_deref(), Some("the prompt"));
    }

    /// 7b.28 review finding 9: a rollout's start is read only until its first prompt, not to
    /// the head's 4 MiB.
    #[test]
    fn the_head_read_stops_at_the_first_prompt() {
        let tmp = tempfile::tempdir().unwrap();
        rollout(tmp.path(), 3 << 20);
        let path = tmp
            .path()
            .join(format!("rollout-2026-11-12T08-06-42-{ID}.jsonl"));
        let mut lines = 0;
        let read = codex_paths::read_rollout_lines(&path, 4 << 20, |_| {
            lines += 1;
            lines < 2
        })
        .unwrap();
        assert_eq!(lines, 2);
        assert!(read < 64 << 10, "read {read} bytes of a 3 MiB file");
    }
}

#[cfg(test)]
mod head_tests {
    use super::super::Index;
    use crate::claude_paths::ClaudeRoot;
    use crate::codex_paths::CodexRoot;

    /// Review finding 9, through the index: its read stops at the first prompt, so a later one
    /// (and the megabytes after it) is never read, nor taken for the title.
    #[test]
    fn the_index_reads_a_rollout_only_to_its_first_prompt() {
        let id = "01a1d04b-f7dd-7913-81b3-7030f6da6ff3";
        let tmp = tempfile::tempdir().unwrap();
        let codex = CodexRoot::at(tmp.path().join("codex-data"));
        let day = codex.sessions().join("2026").join("11").join("12");
        std::fs::create_dir_all(&day).unwrap();
        let prompt = |text: &str| {
            serde_json::json!({"timestamp": "t", "type": "event_msg", "payload": {"type": "item_completed", "turn_id": "u",
                "item": {"type": "UserMessage", "id": text, "content": [{"type": "text", "text": text}]}}})
        };
        let text = format!(
            "{}\n{}\n{}\n",
            serde_json::json!({"timestamp": "t", "type": "session_meta", "payload": {"id": id, "cwd": "E:/p"}}),
            prompt("the first"),
            prompt("a later one"),
        );
        std::fs::write(
            day.join(format!("rollout-2026-11-12T08-06-42-{id}.jsonl")),
            text,
        )
        .unwrap();
        let index = Index::rescan_with(
            &ClaudeRoot::at(tmp.path().join("claude-data")),
            Some(&codex),
            &Index::default(),
        )
        .index;
        assert_eq!(
            index.projects[0].sessions[0].title.as_deref(),
            Some("the first")
        );
    }
}
