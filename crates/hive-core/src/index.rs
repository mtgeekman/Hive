//! The session index: every project and session under `projects/`, built from directory
//! listings plus a small read at each end of each session, never a whole transcript.
//!
//! Startup cannot parse transcripts (2.9 GB at kickoff), so the Hive view runs on this
//! (spec, Performance targets). From each session: size and modification time from the listing;
//! the working directory, start time and first prompt from its first 16 KiB (the first `cwd`
//! sat on line 3 in 240 of 243 sessions, never past 11.3 KB; reading grows to 1 MiB when it is
//! later); the title and last prompt from its last 64 KiB (the last `custom-title` line was
//! within 30.2 KB of the end in 90% of sessions, the last `last-prompt` line always within
//! 44.5 KB).
//!
//! Codex's threads join it from their rollouts (7b.28, [`codex`]), each project holding the
//! sessions of both engines in its folder.

mod codex;

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use hive_protocol::message::UserContent;
use serde::Serialize;
use ts_rs::TS;

use crate::claude_paths::{self, ClaudeRoot};
use crate::codex_paths::CodexRoot;
use crate::transcript::line::{self, Body, Line};

/// The first read at the start of a session.
const HEAD: usize = 16 << 10;
/// How far the start is read at most, looking for the working directory.
const HEAD_MAX: usize = 1 << 20;
/// The read at the end of a session.
const TAIL: u64 = 64 << 10;
/// The metadata line types the tail read looks for, as they appear in a line.
const META_TYPES: &[&[u8]] = &[b"\"custom-title\"", b"\"ai-title\"", b"\"last-prompt\""];
/// The longest first prompt kept as a fallback title, in characters.
const TITLE_CHARS: usize = 200;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Index {
    /// By folder name.
    pub projects: Vec<Project>,
    /// Folders and files that could not be read, with why.
    pub problems: Vec<String>,
    /// Codex subagents' threads (7b.28): side jobs of their parents, not sessions of a project;
    /// kept so a rescan does not read them again.
    #[serde(skip)]
    #[ts(skip)]
    pub child_threads: Vec<ChildThread>,
}

/// A Codex subagent's thread, and the thread that spawned it (for Codex's own reviewer, the one
/// it reviews).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildThread {
    pub session: Session,
    pub parent: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    /// The folder's name under `projects/`: the CLI's encoding of the working directory.
    pub folder: String,
    /// The working directory, read from a session (the folder name cannot be decoded); `None`
    /// when no session gave one.
    pub path: Option<String>,
    /// Newest first.
    pub sessions: Vec<Session>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    /// The transcript's file name without `.jsonl`: the session id.
    pub id: String,
    #[serde(skip)]
    pub file: PathBuf,
    pub size: u64,
    /// Milliseconds since the Unix epoch.
    pub modified_ms: u64,
    /// The first working directory the session recorded.
    pub cwd: Option<String>,
    /// The first timestamp, as the CLI wrote it.
    pub started: Option<String>,
    pub title: Option<String>,
    pub title_from: TitleFrom,
    pub last_prompt: Option<String>,
    /// The first prompt line's uuid, which a fork's copy of it keeps, so a project can tell a fork
    /// from its parent ([`crate::spend`]).
    pub first_user: Option<String>,
    /// Which CLI's session it is (7b.28): a Claude transcript, or a Codex thread's rollout (or,
    /// 7b.38, an Antigravity session, which has no file Hive reads).
    pub engine: Engine,
}

/// The CLI a session belongs to (7b.28).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, serde::Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Engine {
    #[default]
    Claude,
    Codex,
    /// Google's Antigravity CLI (7b.38): its rows come from the ACP stream ([`crate::agy`]).
    Antigravity,
}

/// Where a session's title came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TitleFrom {
    /// A `custom-title` line near the end of the transcript.
    CustomTitle,
    /// The session folder's `custom-title.json`.
    Sidecar,
    AiTitle,
    FirstPrompt,
    None,
}

/// A rescan, and how many sessions it had to read again.
pub struct Rescan {
    pub index: Index,
    pub reread: usize,
}

impl Project {
    /// What the layout file keys this project by: its path (spec D13) when the path encodes to
    /// the folder's name, else the folder name. A path that does not encode to its folder (a
    /// fallback) could be another project's path too; folder names are unique, and never look
    /// like a path.
    pub fn key(&self) -> &str {
        match &self.path {
            Some(path) if encode(path) == self.folder => path,
            _ => &self.folder,
        }
    }
}

impl Index {
    /// Scans every project under `root`.
    pub fn scan(root: &ClaudeRoot) -> Self {
        Self::rescan(root, &Self::default()).index
    }

    /// Scans again, reusing what `previous` read for every session whose size and modification
    /// time are unchanged.
    pub fn rescan(root: &ClaudeRoot, previous: &Index) -> Rescan {
        Self::rescan_with(root, None, previous)
    }

    /// [`Index::rescan`], with Codex's threads under `codex` too (7b.28).
    pub fn rescan_with(root: &ClaudeRoot, codex: Option<&CodexRoot>, previous: &Index) -> Rescan {
        let known: HashMap<&Path, &Session> = previous
            .projects
            .iter()
            .flat_map(|p| &p.sessions)
            .map(|s| (s.file.as_path(), s))
            .collect();
        let known_children: HashMap<&Path, &ChildThread> = previous
            .child_threads
            .iter()
            .map(|c| (c.session.file.as_path(), c))
            .collect();
        let mut child_threads = Vec::new();
        let mut problems = Vec::new();
        let listed = list(&root.projects(), &mut problems);
        let mut to_read = Vec::new();
        let mut projects = Vec::new();
        for (folder, files) in listed {
            let mut sessions = Vec::new();
            for file in files {
                match known.get(file.path.as_path()) {
                    Some(s) if s.size == file.size && s.modified_ms == file.modified_ms => {
                        sessions.push(Some((*s).clone()));
                    }
                    _ => {
                        to_read.push((projects.len(), sessions.len(), file));
                        sessions.push(None);
                    }
                }
            }
            projects.push((folder, sessions));
        }
        let reread = to_read.len();
        for (p, s, result) in read_all(to_read) {
            match result {
                Ok(session) => projects[p].1[s] = Some(session),
                Err(problem) => problems.push(problem),
            }
        }
        let mut codex_sessions = Vec::new();
        let mut reread = reread;
        if let Some(codex) = codex {
            let names = codex::names(codex);
            let names_read = names.is_some();
            let names = names.unwrap_or_default();
            // What each listed rollout gives, in the list's order. One to read is read after
            // the loop with the others, on a few threads (7b.43): read one by one, Codex's 69
            // rollouts took four times as long as Claude's 537 sessions, at every launch.
            let mut given: Vec<Option<Result<codex::Read, String>>> = Vec::new();
            let mut to_read = Vec::new();
            for file in codex::list(codex, &mut problems) {
                let same = |s: &Session| s.size == file.size && s.modified_ms == file.modified_ms;
                // A name taken away in Codex leaves the title it gave: read again, the first
                // prompt is the title (re-review C). Not when the names file did not read: that
                // is no name taken away (third round).
                let unnamed = |s: &Session| {
                    names_read && s.title_from == TitleFrom::AiTitle && !names.contains_key(&s.id)
                };
                if let Some(s) = known
                    .get(file.path.as_path())
                    .filter(|s| same(s) && !unnamed(s))
                {
                    let mut session = (*s).clone();
                    // Renamed in Codex: its names file changed, its rollout did not (review
                    // finding 8).
                    if let Some(name) = names.get(&session.id) {
                        session.title = Some(name.clone());
                        session.title_from = TitleFrom::AiTitle;
                    }
                    given.push(Some(Ok(codex::Read::Session(session))));
                    continue;
                }
                if let Some(c) = known_children
                    .get(file.path.as_path())
                    .filter(|c| same(&c.session))
                {
                    given.push(Some(Ok(codex::Read::Child((*c).clone()))));
                    continue;
                }
                reread += 1;
                to_read.push((given.len(), file));
                given.push(None);
            }
            let (read, panicked) = codex::read_all(to_read, &names);
            for (at, read) in read {
                given[at] = Some(read);
            }
            if panicked > 0 {
                problems.push(format!(
                    "{panicked} of the Codex rollout readers panicked; some threads are not listed"
                ));
            }
            for read in given.into_iter().flatten() {
                match read {
                    Ok(codex::Read::Session(session)) => codex_sessions.push(session),
                    Ok(codex::Read::Child(child)) => child_threads.push(child),
                    Err(problem) => problems.push(problem),
                }
            }
        }
        for session in codex_sessions {
            let Some(cwd) = session.cwd.as_deref() else {
                problems.push(format!(
                    "{}: names no working directory",
                    session.file.display()
                ));
                continue;
            };
            let folder = encode(cwd);
            match projects.iter_mut().find(|(f, _)| *f == folder) {
                Some((_, sessions)) => sessions.push(Some(session)),
                None => projects.push((folder, vec![Some(session)])),
            }
        }
        projects.sort_by(|a, b| a.0.cmp(&b.0));
        let projects = projects
            .into_iter()
            .filter_map(|(folder, sessions)| {
                let mut sessions: Vec<Session> = sessions.into_iter().flatten().collect();
                if sessions.is_empty() {
                    return None;
                }
                sessions.sort_by(|a, b| b.modified_ms.cmp(&a.modified_ms).then(a.id.cmp(&b.id)));
                let path = project_path(&folder, &sessions);
                Some(Project {
                    folder,
                    path,
                    sessions,
                })
            })
            .collect();
        Rescan {
            index: Index {
                projects,
                problems,
                child_threads,
            },
            reread,
        }
    }
}

impl Index {
    /// Adds sessions no scan finds, each in the project of its folder (one made when none is
    /// listed): an Antigravity session Hive started (7b.38), which has no file. A session already
    /// listed is replaced.
    pub fn add_foreign(&mut self, sessions: Vec<Session>) {
        for session in sessions {
            let Some(cwd) = session.cwd.clone() else {
                continue;
            };
            for project in &mut self.projects {
                project.sessions.retain(|s| s.id != session.id);
            }
            let folder = encode(&cwd);
            let at = match self.projects.iter().position(|p| p.folder == folder) {
                Some(at) => at,
                None => {
                    self.projects.push(Project {
                        folder: folder.clone(),
                        path: Some(cwd),
                        sessions: Vec::new(),
                    });
                    self.projects.sort_by(|a, b| a.folder.cmp(&b.folder));
                    self.projects
                        .iter()
                        .position(|p| p.folder == folder)
                        .expect("just added")
                }
            };
            let sessions = &mut self.projects[at].sessions;
            sessions.push(session);
            sessions.sort_by(|a, b| b.modified_ms.cmp(&a.modified_ms).then(a.id.cmp(&b.id)));
        }
    }
}

/// A transcript as the directory listing shows it.
struct Listed {
    path: PathBuf,
    id: String,
    size: u64,
    modified_ms: u64,
}

/// Every project folder (by name) with its top-level transcripts. Folders holding none are
/// kept here and dropped once reading is done.
fn list(projects: &Path, problems: &mut Vec<String>) -> Vec<(String, Vec<Listed>)> {
    let entries = match fs::read_dir(projects) {
        Ok(entries) => entries,
        Err(e) => {
            problems.push(format!("cannot list {}: {e}", projects.display()));
            return Vec::new();
        }
    };
    let mut out = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let folder = entry.file_name().to_string_lossy().into_owned();
        let files = match fs::read_dir(entry.path()) {
            Ok(files) => files,
            Err(e) => {
                problems.push(format!("cannot list project {folder}: {e}"));
                continue;
            }
        };
        let mut listed = Vec::new();
        for file in files.flatten() {
            let path = file.path();
            if path.extension().is_none_or(|e| e != "jsonl") {
                continue;
            }
            // The listing's own metadata: on Windows this opens no file.
            let Ok(meta) = file.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let modified_ms = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as u64);
            listed.push(Listed {
                id: path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                path,
                size: meta.len(),
                modified_ms,
            });
        }
        out.push((folder, listed));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

type ReadResult = (usize, usize, Result<Session, String>);

/// Reads every listed session, on a few threads.
fn read_all(to_read: Vec<(usize, usize, Listed)>) -> Vec<ReadResult> {
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get().min(16));
    let per = to_read.len().div_ceil(workers).max(1);
    let mut work: Vec<Vec<(usize, usize, Listed)>> = Vec::new();
    let mut iter = to_read.into_iter().peekable();
    while iter.peek().is_some() {
        work.push(iter.by_ref().take(per).collect());
    }
    std::thread::scope(|scope| {
        let handles: Vec<_> = work
            .into_iter()
            .map(|batch| {
                scope.spawn(move || {
                    batch
                        .into_iter()
                        .map(|(p, s, listed)| (p, s, read_session(listed)))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| {
                h.join()
                    .unwrap_or_else(|_| vec![(0, 0, Err("a session reader panicked".to_owned()))])
            })
            .collect()
    })
}

fn read_session(listed: Listed) -> Result<Session, String> {
    let shown = listed.path.display().to_string();
    let mut file =
        claude_paths::open(&listed.path).map_err(|e| format!("cannot open {shown}: {e}"))?;
    let head = read_head(&mut file).map_err(|e| format!("cannot read {shown}: {e}"))?;
    let tail = read_tail(&mut file).map_err(|e| format!("cannot read {shown}: {e}"))?;
    // Each step runs only when the one before found nothing: the sidecar costs an open.
    let (title, title_from) = if let Some(t) = tail.custom_title() {
        (Some(t.to_owned()), TitleFrom::CustomTitle)
    } else if let Some(t) = sidecar_title(&listed.path) {
        (Some(t), TitleFrom::Sidecar)
    } else if let Some(t) = tail.ai_title() {
        (Some(t.to_owned()), TitleFrom::AiTitle)
    } else if let Some(p) = head.first_prompt {
        (Some(p), TitleFrom::FirstPrompt)
    } else {
        (None, TitleFrom::None)
    };
    Ok(Session {
        id: listed.id,
        file: listed.path,
        size: listed.size,
        modified_ms: listed.modified_ms,
        cwd: head.cwd,
        started: head.started,
        title,
        title_from,
        last_prompt: tail.last_prompt().map(str::to_owned),
        first_user: head.first_user,
        engine: Engine::Claude,
    })
}

#[derive(Default)]
struct Head {
    cwd: Option<String>,
    started: Option<String>,
    first_prompt: Option<String>,
    first_user: Option<String>,
}

/// Reads complete lines from the start until the working directory and the first prompt are
/// found, the file ends, or [`HEAD_MAX`] bytes are read.
fn read_head(file: &mut File) -> io::Result<Head> {
    let mut head = Head::default();
    let mut data = Vec::new();
    let mut parsed_to = 0;
    loop {
        let before = data.len();
        file.by_ref().take(HEAD as u64).read_to_end(&mut data)?;
        let at_end = data.len() - before < HEAD;
        let complete = if at_end {
            data.len()
        } else {
            memchr::memrchr(b'\n', &data).map_or(0, |nl| nl + 1)
        };
        for raw in data[parsed_to..complete].split(|&b| b == b'\n') {
            if raw.is_empty() {
                continue;
            }
            if let Line::Message(m) = line::parse(raw).line {
                if head.cwd.is_none() {
                    head.cwd = m.cwd.clone();
                    head.started = head.started.or_else(|| m.timestamp.clone());
                }
                if head.first_prompt.is_none()
                    && let Body::User(user) = &m.body
                    && !m.meta
                    && !user.compact_summary
                {
                    head.first_prompt = prompt_title(&user.content);
                    if head.first_prompt.is_some() {
                        head.first_user = Some(m.uuid.clone());
                    }
                }
            }
            if head.cwd.is_some() && head.first_prompt.is_some() {
                return Ok(head);
            }
        }
        parsed_to = complete;
        if at_end || data.len() >= HEAD_MAX {
            return Ok(head);
        }
    }
}

/// A user message's text as a title: typed text only (not a tool result, not a command or
/// injected text, which start with a tag), on one line, at most [`TITLE_CHARS`] characters.
fn prompt_title(content: &UserContent) -> Option<String> {
    let text = match content {
        UserContent::Text(text) => text.as_str(),
        UserContent::Blocks(blocks) => blocks.iter().find_map(|b| match b {
            hive_protocol::message::ContentBlock::Text(t) => Some(t.text.as_str()),
            _ => None,
        })?,
    };
    let text = text.trim();
    if text.is_empty() || text.starts_with('<') {
        return None;
    }
    let one_line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(one_line.chars().take(TITLE_CHARS).collect())
}

/// Reads the metadata lines in the last [`TAIL`] bytes.
fn read_tail(file: &mut File) -> io::Result<crate::render::SessionMeta> {
    let len = file.metadata()?.len();
    let start = len.saturating_sub(TAIL);
    file.seek(SeekFrom::Start(start))?;
    let mut data = Vec::with_capacity((len - start) as usize);
    file.take(len - start).read_to_end(&mut data)?;
    let first = if start > 0 {
        memchr::memchr(b'\n', &data).map_or(data.len(), |nl| nl + 1)
    } else {
        0
    };
    let last = memchr::memrchr(b'\n', &data).map_or(0, |nl| nl + 1);
    let mut meta = crate::render::SessionMeta::default();
    if first < last {
        let mut pos = start + first as u64;
        for raw in data[first..last].split(|&b| b == b'\n') {
            // Most of the tail is replies and tool results; parse only the lines that can be one
            // of the metadata types read here.
            if META_TYPES
                .iter()
                .any(|t| memchr::memmem::find(raw, t).is_some())
                && let Line::Meta(m) = line::parse(raw).line
            {
                meta.note(pos, m);
            }
            pos += raw.len() as u64 + 1;
        }
    }
    Ok(meta)
}

/// `<session>/custom-title.json`'s `customTitle`, if the file is there.
fn sidecar_title(transcript: &Path) -> Option<String> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Sidecar {
        custom_title: String,
    }
    let path = transcript.with_extension("").join("custom-title.json");
    let mut text = String::new();
    claude_paths::open(&path)
        .ok()?
        .read_to_string(&mut text)
        .ok()?;
    serde_json::from_str::<Sidecar>(&text)
        .ok()
        .map(|s| s.custom_title)
}

/// The project's working directory: the first `cwd` of the newest session whose `cwd` encodes
/// to the folder's name, else the newest session's first `cwd`.
fn project_path(folder: &str, sessions: &[Session]) -> Option<String> {
    sessions
        .iter()
        .filter_map(|s| s.cwd.as_deref())
        .find(|cwd| encode(cwd) == folder)
        .or_else(|| sessions.iter().find_map(|s| s.cwd.as_deref()))
        .map(str::to_owned)
}

/// The CLI's folder name for a working directory: every character that is not an ASCII letter
/// or digit becomes `-`. Not reversible.
pub fn encode(cwd: &str) -> String {
    cwd.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_names_encode_every_non_alphanumeric_character() {
        assert_eq!(encode("E:\\Development\\Hive"), "E--Development-Hive");
        assert_eq!(encode("/home/me/my.app v2"), "-home-me-my-app-v2");
        assert_eq!(encode("C:\\Users\\x\\café"), "C--Users-x-caf-");
    }

    #[test]
    fn titles_come_from_typed_prompts_only() {
        assert_eq!(
            prompt_title(&UserContent::Text("  fix the\n  bug  ".into())),
            Some("fix the bug".into())
        );
        assert_eq!(
            prompt_title(&UserContent::Text("<command-name>/x</command-name>".into())),
            None
        );
        assert_eq!(prompt_title(&UserContent::Text("   ".into())), None);
        let long = "a".repeat(500);
        assert_eq!(
            prompt_title(&UserContent::Text(long))
                .unwrap()
                .chars()
                .count(),
            TITLE_CHARS
        );
    }
}
