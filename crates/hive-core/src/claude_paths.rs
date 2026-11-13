//! The only module that names the Claude data directory. Pillar 1 (CLI is the engine): Hive
//! never writes Claude Code's files, and `cargo xtask gates` fails on any other code that
//! spells the directory. Everything here hands out paths to read and read-only handles; the paths
//! the user's own Save or click may write or move (the global `CLAUDE.md`, a skill's folder, a
//! session's files) come from here too, and the code that acts on them is named by pillar 1's
//! amendments. One path
//! is not under that directory: a background task's output, which the CLI writes in the temp
//! folder's `claude` tree ([`task_output`]); the gate does not scan for that name.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

/// The Claude data directory: `%USERPROFILE%\.claude` on Windows, `$HOME/.claude` elsewhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeRoot {
    dir: PathBuf,
}

impl ClaudeRoot {
    /// The current user's directory. `CLAUDE_CONFIG_DIR` is not honored: Hive strips every
    /// `CLAUDE*` variable from the `claude` processes it starts, so they use this directory too.
    pub fn for_current_user() -> Option<Self> {
        std::env::home_dir().map(|home| Self::at(home.join(".claude")))
    }

    /// A directory laid out like the Claude data directory (tests, benches, copies).
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// The CLI's own config file beside its data directory (`~/.claude.json`: the account it signs
    /// in as, MCP servers and their keys), which no session's preview tools open (7b.25 re-review
    /// RR2).
    pub fn config_file(&self) -> Option<PathBuf> {
        Some(self.dir.parent()?.join(".claude.json"))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// `projects/`: one folder per project, holding its session transcripts.
    pub fn projects(&self) -> PathBuf {
        self.dir.join("projects")
    }

    /// Whether some project's folder holds session `id`'s transcript; a look at each folder, not
    /// a read of any. No for an id no file could be named for, and for a `projects/` not there.
    pub fn holds_transcript(&self, id: &str) -> bool {
        plain(id)
            && fs::read_dir(self.projects()).is_ok_and(|folders| {
                folders
                    .flatten()
                    .any(|folder| folder.path().join(format!("{id}.jsonl")).is_file())
            })
    }
}

/// What moving a session away takes (item 169): its transcript and, if there is one, the folder
/// of its own beside it, which holds its subagents' transcripts and its tools' large results.
pub fn session_files(transcript: &Path) -> Vec<PathBuf> {
    let folder = transcript.with_extension("");
    let mut files = vec![transcript.to_path_buf()];
    if folder.is_dir() {
        files.push(folder);
    }
    files
}

/// The global skills' folder: `<data>/skills`, one folder to a skill (item 176).
pub fn skills_folder(data: &Path) -> PathBuf {
    data.join("skills")
}

/// A project's own skills' folder.
pub fn project_skills(project: &Path) -> PathBuf {
    project.join(".claude").join("skills")
}

/// A plugin's skills' folder, under where it is installed.
pub fn plugin_skills(install: &Path) -> PathBuf {
    install.join("skills")
}

/// The global agents' folder (item 206): each agent a `.md` file in it.
pub fn agents_folder(data: &Path) -> PathBuf {
    data.join("agents")
}

/// A project's own agents' folder.
pub fn project_agents(project: &Path) -> PathBuf {
    project.join(".claude").join("agents")
}

/// A plugin's agents' folder, under where it is installed.
pub fn plugin_agents(install: &Path) -> PathBuf {
    install.join("agents")
}

/// Claude Code's own model catalog (7b.31): `cache/model-catalog/<account>-cc.json`, the newest
/// when several accounts left one. The `-ccd.json` files beside it are another app's, and a
/// `tok-` one is a token's, not an account's. Read only, by `model_catalog`.
pub fn model_catalog(data: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(data.join("cache").join("model-catalog")).ok()?;
    entries
        .filter_map(Result::ok)
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.ends_with("-cc.json") && !name.starts_with("tok-")
        })
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, path)| path)
}

/// The CLI's list of the plugins installed.
pub fn plugins_file(data: &Path) -> PathBuf {
    data.join("plugins").join("installed_plugins.json")
}

/// Where a session's subagents' transcripts are: `<session>.jsonl`'s `<session>/subagents/`,
/// each `agent-<id>.jsonl` beside an `agent-<id>.meta.json` that names the Agent call that
/// started it (`toolUseId`; every tested version). A forked skill's names no call (p47, 2.1.318).
pub fn subagents_of(transcript: &Path) -> PathBuf {
    transcript.with_extension("").join("subagents")
}

/// The transcript of subagent `agent` of the session whose transcript is `transcript`, for an id
/// a transcript line names (a forked skill's result, `agentId`, whose meta file names no call):
/// `None` unless the id is a plain file name, as [`task_output`]'s names must be.
pub fn agent_transcript(transcript: &Path, agent: &str) -> Option<PathBuf> {
    plain(agent).then(|| subagents_of(transcript).join(format!("agent-{agent}.jsonl")))
}

/// A name read from a transcript line that stays in the folder it is joined to: letters, digits,
/// `-`, `_` and `.`, and not `.` or `..`.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Where the CLI writes a background task's output (a shell run in the background, a Monitor):
/// `<temp>/claude/<project folder>/<session>/tasks/<task>.output`, as p18's result and p19b's
/// `task_notification` (its `output_file`) named it on 2.1.305. The names come from transcript
/// lines, so each must be a plain file name (letters, digits, `-`, `_` and `.`, and not `.` or
/// `..`): `None` otherwise.
pub fn task_output(project_folder: &str, session: &str, task: &str) -> Option<PathBuf> {
    [project_folder, session, task]
        .into_iter()
        .all(plain)
        .then(|| {
            std::env::temp_dir()
                .join("claude")
                .join(project_folder)
                .join(session)
                .join("tasks")
                .join(format!("{task}.output"))
        })
}

/// Opens a file for reading only. Rust's default share mode on Windows lets the CLI keep
/// writing, renaming and deleting the file while Hive holds the handle.
pub fn open(path: &Path) -> io::Result<File> {
    File::open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sessions_subagents_and_its_tasks_output() {
        let transcript = Path::new("base")
            .join("projects")
            .join("E--p")
            .join("s1.jsonl");
        assert_eq!(
            subagents_of(&transcript),
            Path::new("base")
                .join("projects")
                .join("E--p")
                .join("s1")
                .join("subagents")
        );
        let output = task_output("E--Development-Hive-sandbox", "00b5-f3f5", "bg7sovfgs").unwrap();
        assert_eq!(
            output,
            std::env::temp_dir()
                .join("claude")
                .join("E--Development-Hive-sandbox")
                .join("00b5-f3f5")
                .join("tasks")
                .join("bg7sovfgs.output")
        );
        // A name read from a transcript never leaves the task folder.
        for bad in ["..", ".", "", "a/b", "a\\b", "C:x", "x y"] {
            assert_eq!(task_output("E--p", "s1", bad), None, "{bad:?}");
            assert_eq!(task_output(bad, "s1", "t1"), None, "{bad:?}");
            assert_eq!(task_output("E--p", bad, "t1"), None, "{bad:?}");
        }
    }

    #[test]
    fn a_subagents_transcript_by_an_id_a_line_names() {
        let transcript = Path::new("base").join("E--p").join("s1.jsonl");
        assert_eq!(
            agent_transcript(&transcript, "a9f3"),
            Some(subagents_of(&transcript).join("agent-a9f3.jsonl"))
        );
        for bad in ["..", ".", "", "a/b", "x y", "../../x"] {
            assert_eq!(agent_transcript(&transcript, bad), None, "{bad:?}");
        }
    }

    #[test]
    fn projects_live_under_the_root() {
        let root = ClaudeRoot::at("base");
        assert_eq!(root.projects(), Path::new("base").join("projects"));
        assert_eq!(root.dir(), Path::new("base"));
    }

    #[test]
    fn the_current_users_root_is_in_their_home() {
        let root = ClaudeRoot::for_current_user().expect("a home directory");
        assert_eq!(root.dir().file_name().unwrap(), ".claude");
    }

    #[test]
    fn open_is_read_only() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("t.jsonl");
        std::fs::write(&path, "x\n").unwrap();
        let mut file = open(&path).unwrap();
        let wrote = io::Write::write(&mut file, b"y");
        assert!(wrote.is_err(), "a handle from open() accepted a write");
    }
}
