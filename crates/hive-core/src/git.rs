//! The git pane in a project's dock (Phase 7b.25, item 255, decided with the user 2026-11-11): the
//! terminal on the left, the repository on the right. Every read and every act is a run of the
//! user's own `git` in the repository that holds a listed project's folder, so the pane does
//! exactly what the user's terminal would; Hive writes nothing in `.git` itself.
//!
//! Pillar 1's amendment of 2026-11-11 lets the acts (stage, unstage, commit, switch or make a
//! branch, pull) write the repository on the user's click; pillar 3's lets fetch, pull and push
//! reach origin on the user's click. Pull is fast-forward only, Push makes a branch's upstream on
//! origin when it has none, and Commit takes only what is staged (decided 2026-11-11).
//!
//! Pillar 1's amendment of 2026-12-22 (7b.50) adds the repository's other worktrees: stage,
//! unstage and commit in one ([`Repo::worktree`]), remove a clean one, and clear the entries of
//! those whose folder is gone. Never with force, and Hive makes none.
//!
//! Each run: no terminal prompt (`GIT_TERMINAL_PROMPT=0`; git's credential manager still signs in
//! in its own window), no stdin (a hook that waits for input ends), no optional index lock (a
//! read writes nothing, `GIT_OPTIONAL_LOCKS=0`), literal pathspecs (a file's name is never a
//! pattern), and no console window.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The most diff lines the pane is given for one file; the rest is cut, and said so.
pub const DIFF_LINES_MAX: usize = 4000;
/// The most commits the history lists.
pub const LOG_MAX: usize = 200;

/// A repository the pane acts on.
#[derive(Debug, Clone)]
pub struct Repo {
    root: PathBuf,
    git_dir: PathBuf,
    /// The Claude data directory, which no act may reach.
    data: PathBuf,
    /// Another worktree than the one holding the project's folder: only stage, unstage and
    /// commit act there (amendment 2026-12-22).
    other: bool,
}

/// A local branch, as the branch menu lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GitBranch {
    pub name: String,
    /// The folder of another worktree that has it checked out; git refuses to switch to it here.
    pub worktree: Option<String>,
}

/// One of the repository's worktrees (7b.50).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GitWorktree {
    /// Its folder, as git names it.
    pub path: String,
    /// The branch checked out; none when the HEAD is detached.
    pub branch: Option<String>,
    /// The commit checked out, shortened.
    pub head: Option<String>,
    /// The repository's own, which git never removes.
    pub main: bool,
    /// The one holding the project's folder.
    pub here: bool,
    pub locked: bool,
    /// Its folder is gone; only git's entry of it is left.
    pub missing: bool,
    /// How many files changed there; none when it could not be read.
    pub changes: Option<u32>,
}

/// What removing a worktree deletes, for the confirmation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GitRemoval {
    /// The ignored files and folders in it, which git deletes without a word; a folder that is
    /// ignored whole is named once, with a `/` at its end.
    pub ignored: Vec<String>,
    /// The sessions running in its folder; none when Hive cannot tell.
    pub running: Option<u32>,
}

/// A file the status, a commit or a diff names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GitFile {
    /// Relative to the repository's root, with `/`.
    pub path: String,
    /// A rename's or a copy's old path.
    pub old_path: Option<String>,
    /// `M` changed, `A` added, `D` deleted, `R` renamed, `C` copied, `T` type changed, `U` in
    /// conflict, `?` untracked.
    pub kind: String,
    /// Lines added and removed; none for a binary file or an untracked one.
    pub added: Option<u32>,
    pub removed: Option<u32>,
}

/// The repository as `git status` reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GitStatus {
    pub root: String,
    /// The branch checked out; none when the HEAD is detached.
    pub branch: Option<String>,
    /// The commit checked out, shortened; none before the first commit.
    pub head: Option<String>,
    pub upstream: Option<String>,
    /// Commits ahead of and behind the upstream, as of the last fetch.
    pub ahead: u32,
    pub behind: u32,
    /// When the user last fetched (or pulled), from `FETCH_HEAD`'s time; none before the first.
    pub fetched_ms: Option<u64>,
    pub staged: Vec<GitFile>,
    pub changed: Vec<GitFile>,
    pub conflicted: Vec<GitFile>,
}

/// One line of a diff as the pane draws it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DiffLine {
    /// `hunk` (an `@@` header), `add`, `del` or `ctx`.
    pub kind: String,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GitDiff {
    pub lines: Vec<DiffLine>,
    pub binary: bool,
    /// More lines than [`DIFF_LINES_MAX`] were cut.
    pub cut: bool,
}

/// A commit in the history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GitCommit {
    pub sha: String,
    pub short: String,
    pub author: String,
    pub time_ms: u64,
    pub subject: String,
    /// Branch and tag names on it (`%D`), as git says them.
    pub refs: String,
}

/// A commit opened in the history: its whole message and its files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitDetail {
    pub commit: GitCommit,
    pub message: String,
    pub files: Vec<GitFile>,
}

/// A tag, as the Tags tab lists it (decided with the user 2026-11-11). Whether origin has it is not
/// known without asking origin, a network call the user did not make, so it is not said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GitTag {
    pub name: String,
    /// The tagged commit, shortened.
    pub commit: String,
    pub annotated: bool,
    /// An annotated tag's message's first line; a lightweight one's commit's subject.
    pub subject: String,
    /// When the tag (annotated) or its commit (lightweight) was made.
    pub time_ms: u64,
}

/// What the user clicked in the pane.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum GitAct {
    Stage {
        paths: Vec<String>,
    },
    Unstage {
        paths: Vec<String>,
    },
    StageAll,
    UnstageAll,
    Commit {
        message: String,
    },
    Switch {
        branch: String,
    },
    CreateBranch {
        name: String,
    },
    Fetch,
    Pull,
    Push,
    /// Tags the commit checked out: annotated with `message`, or lightweight without one.
    Tag {
        name: String,
        message: Option<String>,
    },
    /// Pushes one tag to origin (`git push origin refs/tags/<name>`); Push sends no tags.
    PushTag {
        name: String,
    },
    /// Removes a worktree, folder and all; its branch stays. `ignored` is what the confirmation
    /// listed ([`GitRemoval`]): anything ignored since is not deleted unseen.
    RemoveWorktree {
        path: String,
        ignored: Vec<String>,
    },
    /// Clears git's entries of the worktrees whose folder is gone.
    PruneWorktrees,
}

/// A run of `git`, as it ended.
struct Run {
    ok: bool,
    code: Option<i32>,
    stdout: Vec<u8>,
    stderr: String,
}

impl Run {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    /// What git said, for the pane: its error, else its output.
    fn said(&self) -> String {
        let err = self.stderr.trim();
        if !err.is_empty() {
            return err.to_owned();
        }
        self.text().trim().to_owned()
    }
}

fn git_at(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_LITERAL_PATHSPECS", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hive_platform::no_window(&mut cmd);
    cmd
}

/// How long a finished git's pipes are waited on (7b.43). Something git started may hold them
/// open long after it (a hook's background job), and the run waited on them for as long as
/// that lived: what was read by then is the answer.
///
/// A run of git itself has no limit. One was tried in 7b.43, three ways, and each failed its
/// review: git stopped from outside leaves its lock behind (a status refresh's own diff takes
/// one), leaves what it started running or, stopped with all of that, ends things that were
/// never git's; and `git` on PATH is often a launcher, so the stop reaches no git at all.
/// Ending a stalled run is the user's to ask for, which the pane does not offer yet (decided
/// with the user 2026-12-01).
const PIPE_GRACE: Duration = Duration::from_secs(2);

fn run(dir: &Path, args: &[&str]) -> Result<Run, String> {
    let mut child = git_at(dir)
        .args(args)
        .spawn()
        .map_err(|e| format!("Hive could not run git: {e}. Is git installed and on PATH?"))?;
    // Both pipes are read as git writes, or a long answer would fill one and stop it.
    let stdout = read_pipe(child.stdout.take());
    let stderr = read_pipe(child.stderr.take());
    let status = child
        .wait()
        .map_err(|e| format!("Hive lost git's run: {e}"))?;
    // One wait for both pipes, not one each.
    let until = Instant::now() + PIPE_GRACE;
    Ok(Run {
        ok: status.success(),
        code: status.code(),
        stdout: stdout.read(until),
        stderr: String::from_utf8_lossy(&stderr.read(until)).into_owned(),
    })
}

/// A pipe of git's being read on a thread of its own.
struct Piped {
    read: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    ended: std::sync::mpsc::Receiver<()>,
    /// Set once the answer is taken: the reader keeps nothing more.
    taken: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Piped {
    /// What the pipe gave: all of it once it closes, or what came by `until` when something
    /// still holds it open. Whatever comes after is dropped as it is read, so a holder that
    /// writes on for hours fills nothing; its reader ends when the holder does.
    fn read(self, until: Instant) -> Vec<u8> {
        let _ = self
            .ended
            .recv_timeout(until.saturating_duration_since(Instant::now()));
        self.taken.store(true, std::sync::atomic::Ordering::Relaxed);
        let mut read = self.read.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *read)
    }
}

fn read_pipe(pipe: Option<impl std::io::Read + Send + 'static>) -> Piped {
    let read = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let taken = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (tell, ended) = std::sync::mpsc::channel();
    let (into, done) = (read.clone(), taken.clone());
    std::thread::spawn(move || {
        if let Some(mut pipe) = pipe {
            let mut some = [0u8; 16 * 1024];
            while let Ok(n) = pipe.read(&mut some) {
                if n == 0 {
                    break;
                }
                if !done.load(std::sync::atomic::Ordering::Relaxed) {
                    into.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .extend_from_slice(&some[..n]);
                }
            }
        }
        let _ = tell.send(());
    });
    Piped { read, ended, taken }
}

impl Repo {
    /// The repository holding `folder`, or `None` when it is in none. Refused when the repository
    /// holds `data` (the Claude data directory), so no act of the pane could reach Claude's files.
    pub fn holding(folder: &Path, data: &Path) -> Result<Option<Self>, String> {
        // In no repository: no `.git` in the folder or above it. Told without reading git's
        // message, which is in the user's language (7b.25 review finding 6).
        if !folder.ancestors().any(|a| a.join(".git").exists()) {
            return Ok(None);
        }
        let found = run(
            folder,
            &["rev-parse", "--show-toplevel", "--absolute-git-dir"],
        )?;
        if !found.ok {
            return Err(found.said());
        }
        let text = found.text();
        let mut lines = text.lines();
        let (Some(root), Some(git_dir)) = (lines.next(), lines.next()) else {
            return Err("git did not name the repository's folders".into());
        };
        let root = PathBuf::from(root.trim());
        let git_dir = PathBuf::from(git_dir.trim());
        let resolved = root.canonicalize().unwrap_or_else(|_| root.clone());
        // Neither one holding the Claude data directory nor one inside it (a plugin's clone, a
        // skill's own repository; 7b.25 review finding 3).
        if let Ok(data) = data.canonicalize()
            && (data.starts_with(&resolved) || resolved.starts_with(&data))
        {
            return Err(format!(
                "The repository at {} is in or holds Claude's data folder, so the git pane does not act on it.",
                root.display()
            ));
        }
        Ok(Some(Self {
            root,
            git_dir,
            data: data.to_path_buf(),
            other: false,
        }))
    }

    /// The repository's worktree at `path`, one git itself lists: what the pane shows and acts on
    /// when the user picked it. The Claude data directory's rule holds for it too.
    pub fn worktree(&self, path: &str) -> Result<Self, String> {
        let listed = self.listed(path)?;
        if listed.here {
            return Ok(self.clone());
        }
        if listed.missing {
            return Err(format!("The worktree's folder is gone: {path}"));
        }
        let mut repo = self.sharing(path)?;
        repo.other = true;
        Ok(repo)
    }

    /// The worktree whose folder is `path`, once it is this same repository still: a folder that
    /// lost its `.git` file is only a folder in whatever repository is above it, and one used
    /// again may hold a repository of its own.
    fn sharing(&self, path: &str) -> Result<Self, String> {
        let folder = Path::new(path);
        let common = |repo: &Self| {
            repo.read(&["rev-parse", "--path-format=absolute", "--git-common-dir"])
                .map(|dir| resolved(Path::new(dir.trim())))
        };
        match Self::holding(folder, &self.data)? {
            Some(repo) if same_folder(&repo.root, folder) && common(&repo)? == common(self)? => {
                Ok(repo)
            }
            _ => Err(format!(
                "{path} is not a worktree of this repository any more"
            )),
        }
    }

    /// Every worktree git lists, the main one first, with how much changed in each.
    pub fn worktrees(&self) -> Result<Vec<GitWorktree>, String> {
        let mut all = self.list()?;
        // One `git status` each, side by side: a repository may have many worktrees.
        std::thread::scope(|scope| {
            for tree in all.iter_mut().filter(|t| !t.missing) {
                scope.spawn(move || {
                    let count = self.sharing(&tree.path).and_then(|r| r.changes());
                    tree.changes = count.ok().map(|c| c as u32);
                });
            }
        });
        Ok(all)
    }

    fn list(&self) -> Result<Vec<GitWorktree>, String> {
        let mut all = parse_worktrees(&self.read(&["worktree", "list", "--porcelain", "-z"])?);
        for tree in &mut all {
            let path = Path::new(&tree.path);
            tree.missing = tree.missing || !path.exists();
            tree.here = !tree.missing && same_folder(path, &self.root);
        }
        Ok(all)
    }

    fn listed(&self, path: &str) -> Result<GitWorktree, String> {
        self.list()?
            .into_iter()
            .find(|t| t.path == path)
            .ok_or_else(|| format!("{path} is not a worktree of this repository"))
    }

    /// How many files are staged, changed, untracked or in conflict, whatever the user's
    /// settings say of untracked files.
    fn changes(&self) -> Result<usize, String> {
        let text = self.read(&[
            "status",
            "--porcelain",
            "-z",
            "--no-renames",
            "--untracked-files=all",
        ])?;
        Ok(text.split('\0').filter(|r| !r.is_empty()).count())
    }

    /// What removing the worktree at `path` would delete, or why it may not go. git's own rules
    /// (the main one, a locked one, one with changes) are told here first, so the user reads why;
    /// git still checks them. Two are Hive's, since git deletes both without a word: another
    /// worktree inside an ignored folder of it, and commits no branch or tag holds.
    pub fn removal(&self, path: &str) -> Result<GitRemoval, String> {
        let all = self.list()?;
        let tree = all
            .iter()
            .find(|t| t.path == path)
            .ok_or_else(|| format!("{path} is not a worktree of this repository"))?;
        if tree.main {
            return Err("This is the repository's main worktree, which can't be removed.".into());
        }
        if tree.here {
            return Err(
                "The project's own folder is this worktree, so it can't be removed.".into(),
            );
        }
        if tree.locked {
            return Err("The worktree is locked. Unlock it in a terminal to remove it.".into());
        }
        let repo = self.worktree(path)?;
        let folder = resolved(Path::new(path));
        if all.iter().any(|t| {
            t.path != path && !t.missing && resolved(Path::new(&t.path)).starts_with(&folder)
        }) {
            return Err(
                "Another worktree is inside this one's folder. Remove that one first.".into(),
            );
        }
        let changes = repo.changes()?;
        if changes > 0 {
            return Err(format!(
                "The worktree has {changes} uncommitted {}. Commit or discard first.",
                if changes == 1 { "change" } else { "changes" }
            ));
        }
        if tree.branch.is_none() {
            let head = repo.read(&["rev-parse", "HEAD"])?;
            let held = repo.read(&[
                "for-each-ref",
                "--count=1",
                "--contains",
                head.trim(),
                "refs/heads",
                "refs/tags",
                "refs/remotes",
            ])?;
            if held.trim().is_empty() {
                return Err(
                    "The worktree has commits on no branch, which removing it would lose. Make a branch there first."
                        .into(),
                );
            }
        }
        let ignored = repo.read(&[
            "ls-files",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
            "-z",
        ])?;
        Ok(GitRemoval {
            ignored: ignored
                .split('\0')
                .filter(|p| !p.is_empty())
                .map(str::to_owned)
                .collect(),
            running: None,
        })
    }

    fn remove(&self, path: &str, seen: &[String]) -> Result<String, String> {
        let branch = self.listed(path)?.branch;
        let found = self.removal(path)?;
        if let Some(new) = found.ignored.iter().find(|p| !seen.contains(p)) {
            return Err(format!(
                "Nothing was removed: {new} came into the worktree after the list you saw."
            ));
        }
        let done = self.run(&["worktree", "remove", "--", path])?;
        if !done.ok {
            return Err(done.said());
        }
        let mut said = format!("Removed the worktree at {path}.");
        if let Some(branch) = branch {
            said.push_str(&format!(" The branch {branch} is kept."));
        }
        // git leaves a link to another folder where it is, and so the folder holding it.
        if Path::new(path).exists() {
            said.push_str(" git left something in the folder, so it is still there.");
        }
        Ok(said)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn run(&self, args: &[&str]) -> Result<Run, String> {
        run(&self.root, args)
    }

    /// `args`' output, or what git said when it failed.
    fn read(&self, args: &[&str]) -> Result<String, String> {
        let done = self.run(args)?;
        if done.ok {
            Ok(done.text())
        } else {
            Err(done.said())
        }
    }

    pub fn status(&self) -> Result<GitStatus, String> {
        let text = self.read(&[
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=all",
        ])?;
        let mut status = parse_status(&text);
        status.root = self.root.to_string_lossy().replace('\\', "/");
        // Line counts: the working tree against the index, and the index against HEAD.
        let changed = numstat(&self.read(&["diff", "--numstat", "-z", "--no-ext-diff"])?);
        let staged =
            numstat(&self.read(&["diff", "--cached", "--numstat", "-z", "--no-ext-diff"])?);
        for (files, counts) in [
            (&mut status.changed, &changed),
            (&mut status.staged, &staged),
        ] {
            for file in files.iter_mut() {
                if let Some(&(added, removed)) = counts.get(&file.path) {
                    file.added = added;
                    file.removed = removed;
                }
            }
        }
        status.fetched_ms = std::fs::metadata(self.git_dir.join("FETCH_HEAD"))
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64);
        Ok(status)
    }

    /// A file's diff: the working tree's against the index, or with `staged` the index's
    /// against HEAD; an untracked file whole, as added. `old` is a rename's old path, as the
    /// status gave it: git reads a rename as one change only when asked about both its paths,
    /// and by the new one alone shows a file added whole (7b.42).
    pub fn diff(
        &self,
        path: &str,
        old: Option<&str>,
        staged: bool,
        untracked: bool,
    ) -> Result<GitDiff, String> {
        let path = checked_path(path)?;
        let old = old.map(checked_path).transpose()?;
        if untracked {
            // `--no-index` ends 1 when the two differ, which they do.
            let done = self.run(&[
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--no-index",
                "--",
                "/dev/null",
                path,
            ])?;
            if done.code.is_some_and(|c| c > 1) {
                return Err(done.said());
            }
            return Ok(parse_diff(&done.text()));
        }
        let mut args = vec!["diff", "--no-color", "--no-ext-diff", "-U3"];
        if staged {
            args.push("--cached");
        }
        match old {
            Some(old) => args.extend(["-M", "--", old, path]),
            None => args.extend(["--", path]),
        }
        Ok(parse_diff(&self.read(&args)?))
    }

    /// The newest commits of the branch checked out; none before the first commit.
    pub fn log(&self) -> Result<Vec<GitCommit>, String> {
        // No commit yet: HEAD does not resolve (told without reading git's message, finding 6).
        if !self.run(&["rev-parse", "--verify", "-q", "HEAD"])?.ok {
            return Ok(Vec::new());
        }
        let max = format!("-n{LOG_MAX}");
        let done = self.run(&[
            "log",
            &max,
            "--format=%H%x1f%h%x1f%an%x1f%at%x1f%s%x1f%D%x1e",
        ])?;
        if !done.ok {
            return Err(done.said());
        }
        Ok(done
            .text()
            .split('\u{1e}')
            .filter_map(|record| commit_of(record.trim_start_matches('\n')))
            .collect())
    }

    pub fn commit_detail(&self, sha: &str) -> Result<GitCommitDetail, String> {
        let sha = checked_sha(sha)?;
        let head = self.read(&[
            "show",
            "-s",
            "--format=%H%x1f%h%x1f%an%x1f%at%x1f%s%x1f%D%x1f%B",
            sha,
        ])?;
        let mut parts = head.splitn(7, '\u{1f}');
        let fields: Vec<&str> = parts.by_ref().take(6).collect();
        let message = parts.next().unwrap_or_default().trim_end().to_owned();
        let commit = commit_of(&fields.join("\u{1f}")).ok_or("git did not describe the commit")?;
        let kinds = self.read(&[
            "diff-tree",
            "--no-commit-id",
            "--root",
            "-r",
            "-M",
            "-z",
            "--name-status",
            sha,
        ])?;
        let counts = numstat(&self.read(&[
            "diff-tree",
            "--no-commit-id",
            "--root",
            "-r",
            "-M",
            "-z",
            "--numstat",
            sha,
        ])?);
        let mut files = name_status(&kinds);
        for file in &mut files {
            if let Some(&(added, removed)) = counts.get(&file.path) {
                file.added = added;
                file.removed = removed;
            }
        }
        Ok(GitCommitDetail {
            commit,
            message,
            files,
        })
    }

    /// One file's diff in a commit.
    pub fn commit_diff(&self, sha: &str, path: &str) -> Result<GitDiff, String> {
        let sha = checked_sha(sha)?;
        let path = checked_path(path)?;
        Ok(parse_diff(&self.read(&[
            "show",
            "--no-color",
            "--no-ext-diff",
            "-M",
            "--format=",
            sha,
            "--",
            path,
        ])?))
    }

    /// The local branches, by name.
    pub fn branches(&self) -> Result<Vec<GitBranch>, String> {
        let text = self.read(&[
            "for-each-ref",
            "--format=%(refname:short)%1f%(worktreepath)",
            "refs/heads",
        ])?;
        Ok(text
            .lines()
            .filter_map(|line| {
                let (name, at) = line.split_once('\u{1f}').unwrap_or((line, ""));
                let elsewhere = !at.is_empty() && !same_folder(Path::new(at), &self.root);
                (!name.is_empty()).then(|| GitBranch {
                    name: name.to_owned(),
                    worktree: elsewhere.then(|| at.to_owned()),
                })
            })
            .collect())
    }

    /// The tags, newest first.
    pub fn tags(&self) -> Result<Vec<GitTag>, String> {
        let text = self.read(&[
            "for-each-ref",
            "--sort=-creatordate",
            "--format=%(refname:short)%1f%(objecttype)%1f%(objectname:short)%1f%(*objectname:short)%1f%(creatordate:unix)%1f%(contents:subject)%1e",
            "refs/tags",
        ])?;
        Ok(text
            .split('\u{1e}')
            .filter_map(|record| {
                let mut f = record.trim_start_matches('\n').split('\u{1f}');
                let name = f.next()?.trim();
                if name.is_empty() {
                    return None;
                }
                let annotated = f.next()? == "tag";
                let own = f.next()?;
                let target = f.next()?;
                let time = f.next()?.trim().parse::<u64>().unwrap_or(0) * 1000;
                Some(GitTag {
                    name: name.to_owned(),
                    commit: if annotated { target } else { own }.to_owned(),
                    annotated,
                    subject: f.next().unwrap_or_default().trim().to_owned(),
                    time_ms: time,
                })
            })
            .collect())
    }

    /// Does what the user clicked; answers what git said.
    pub fn act(&self, act: &GitAct) -> Result<String, String> {
        if self.other
            && !matches!(
                act,
                GitAct::Stage { .. }
                    | GitAct::Unstage { .. }
                    | GitAct::StageAll
                    | GitAct::UnstageAll
                    | GitAct::Commit { .. }
            )
        {
            return Err(
                "In another worktree the git pane only stages, unstages and commits.".into(),
            );
        }
        let done = match act {
            GitAct::RemoveWorktree { path, ignored } => return self.remove(path, ignored),
            GitAct::PruneWorktrees => {
                self.run(&["worktree", "prune", "--verbose", "--expire", "now"])?
            }
            GitAct::Stage { paths } => {
                let paths = checked_paths(paths)?;
                let mut args = vec!["add", "--"];
                args.extend(paths);
                self.run(&args)?
            }
            GitAct::Unstage { paths } => {
                let paths = checked_paths(paths)?;
                self.unstage(&paths)?
            }
            GitAct::StageAll => self.run(&["add", "-A"])?,
            GitAct::UnstageAll => self.unstage(&["."])?,
            GitAct::Commit { message } => {
                if message.trim().is_empty() {
                    return Err("A commit needs a message.".into());
                }
                // Only what is staged (decided 2026-11-11): git refuses an empty commit itself.
                self.run(&["commit", "-m", message])?
            }
            GitAct::Switch { branch } => self.run(&["switch", checked_branch(self, branch)?])?,
            GitAct::CreateBranch { name } => {
                self.run(&["switch", "-c", checked_branch(self, name)?])?
            }
            GitAct::Tag { name, message } => {
                let name = checked_tag(self, name)?;
                match message {
                    Some(message) if message.trim().is_empty() => {
                        return Err("An annotated tag needs a message.".into());
                    }
                    Some(message) => self.run(&["tag", "-a", name, "-m", message])?,
                    None => self.run(&["tag", name])?,
                }
            }
            GitAct::PushTag { name } => {
                let refspec = format!("refs/tags/{}", checked_tag(self, name)?);
                self.run(&["push", "origin", &refspec])?
            }
            GitAct::Fetch => self.run(&["fetch"])?,
            GitAct::Pull => self.run(&["pull", "--ff-only"])?,
            GitAct::Push => {
                // Only what Push needs: the branch and its upstream (7b.25 review finding 10).
                let branch = self.run(&["symbolic-ref", "--short", "-q", "HEAD"])?;
                let Some(branch) = branch.ok.then(|| branch.text().trim().to_owned()) else {
                    return Err("No branch is checked out to push.".into());
                };
                // The name is the repository's word, not the user's: one that starts as an
                // option would be one to `git push` (7b.42), so it is checked as a typed one is.
                let branch = checked_branch(self, &branch)?.to_owned();
                // An upstream set up, even one pruned since, keeps its remote (re-review RR6):
                // only a branch with none is made on origin and tracked (2026-11-11).
                let tracked = self.run(&["config", "--get", &format!("branch.{branch}.remote")])?;
                if tracked.ok {
                    self.run(&["push"])?
                } else {
                    self.run(&["push", "-u", "origin", &branch])?
                }
            }
        };
        if done.ok {
            Ok(done.said())
        } else {
            Err(done.said())
        }
    }

    /// Takes `paths` out of the index, back to HEAD's; before the first commit, out of it.
    fn unstage(&self, paths: &[&str]) -> Result<Run, String> {
        let mut args = vec!["restore", "--staged", "--"];
        args.extend(paths);
        let done = self.run(&args)?;
        if done.ok
            || !self
                .read(&["rev-parse", "--verify", "-q", "HEAD"])
                .map_or(true, |h| h.trim().is_empty())
        {
            return Ok(done);
        }
        let mut args = vec!["rm", "-r", "-q", "--cached", "--"];
        args.extend(paths);
        self.run(&args)
    }
}

/// `path` as Windows resolves it, or as it is when it cannot be.
fn resolved(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn same_folder(a: &Path, b: &Path) -> bool {
    resolved(a) == resolved(b)
}

/// `git worktree list --porcelain -z`: a record's lines end in a NUL each, the record in one more.
/// The first is the main worktree; a bare repository's has no files, so it is left out.
fn parse_worktrees(text: &str) -> Vec<GitWorktree> {
    let mut all = Vec::new();
    for (i, record) in text.split("\0\0").enumerate() {
        let mut tree = GitWorktree {
            path: String::new(),
            branch: None,
            head: None,
            main: i == 0,
            here: false,
            locked: false,
            missing: false,
            changes: None,
        };
        let mut bare = false;
        for line in record.split('\0') {
            let (key, value) = line.split_once(' ').unwrap_or((line, ""));
            match key {
                "worktree" => tree.path = value.to_owned(),
                "HEAD" => tree.head = Some(value.chars().take(7).collect()),
                "branch" => {
                    tree.branch = Some(
                        value
                            .strip_prefix("refs/heads/")
                            .unwrap_or(value)
                            .to_owned(),
                    );
                }
                "bare" => bare = true,
                "locked" => tree.locked = true,
                "prunable" => tree.missing = true,
                _ => {}
            }
        }
        if !tree.path.is_empty() && !bare {
            all.push(tree);
        }
    }
    all
}

/// A path the pane names: relative to the repository and inside it, never an option. `..` and a
/// drive (`C:foo`) are refused: an untracked file's diff (`--no-index`) reads any path given
/// (7b.25 review finding 5).
fn checked_path(path: &str) -> Result<&str, String> {
    let drive = path.as_bytes().get(1) == Some(&b':');
    if path.is_empty()
        || path.starts_with(['-', '/', '\\'])
        || drive
        || Path::new(path).is_absolute()
        || path.split(['/', '\\']).any(|part| part == "..")
    {
        return Err(format!("{path} is not a path in the repository"));
    }
    Ok(path)
}

fn checked_paths(paths: &[String]) -> Result<Vec<&str>, String> {
    if paths.is_empty() {
        return Err("No file was named.".into());
    }
    paths.iter().map(|p| checked_path(p)).collect()
}

/// A commit's id: hex only, so it is never an option or a range.
fn checked_sha(sha: &str) -> Result<&str, String> {
    if (4..=64).contains(&sha.len()) && sha.chars().all(|c| c.is_ascii_hexdigit()) {
        Ok(sha)
    } else {
        Err(format!("{sha} is not a commit id"))
    }
}

/// A branch name git accepts, never an option.
fn checked_branch<'a>(repo: &Repo, name: &'a str) -> Result<&'a str, String> {
    if name.is_empty() || name.starts_with('-') {
        return Err(format!("\"{name}\" is not a branch name"));
    }
    let done = repo.run(&["check-ref-format", "--branch", name])?;
    if done.ok {
        Ok(name)
    } else {
        Err(format!("\"{name}\" is not a branch name git takes"))
    }
}

/// A tag name git accepts, never an option.
fn checked_tag<'a>(repo: &Repo, name: &'a str) -> Result<&'a str, String> {
    if name.is_empty() || name.starts_with('-') {
        return Err(format!("\"{name}\" is not a tag name"));
    }
    let full = format!("refs/tags/{name}");
    let done = repo.run(&["check-ref-format", &full])?;
    if done.ok {
        Ok(name)
    } else {
        Err(format!("\"{name}\" is not a tag name git takes"))
    }
}

/// `git status --porcelain=v2 --branch -z`, without line counts.
fn parse_status(text: &str) -> GitStatus {
    let mut status = GitStatus {
        root: String::new(),
        branch: None,
        head: None,
        upstream: None,
        ahead: 0,
        behind: 0,
        fetched_ms: None,
        staged: Vec::new(),
        changed: Vec::new(),
        conflicted: Vec::new(),
    };
    let file = |path: &str, old: Option<&str>, kind: char| GitFile {
        path: path.to_owned(),
        old_path: old.map(str::to_owned),
        kind: kind.to_string(),
        added: None,
        removed: None,
    };
    let mut records = text.split('\0').filter(|r| !r.is_empty());
    while let Some(record) = records.next() {
        if let Some(header) = record.strip_prefix("# ") {
            let (key, value) = header.split_once(' ').unwrap_or((header, ""));
            match key {
                "branch.oid" if value != "(initial)" => {
                    status.head = Some(value.chars().take(7).collect())
                }
                "branch.head" if value != "(detached)" => status.branch = Some(value.to_owned()),
                "branch.upstream" => status.upstream = Some(value.to_owned()),
                "branch.ab" => {
                    for part in value.split(' ') {
                        if let Some(n) = part.strip_prefix('+') {
                            status.ahead = n.parse().unwrap_or(0);
                        } else if let Some(n) = part.strip_prefix('-') {
                            status.behind = n.parse().unwrap_or(0);
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        let kind = record.chars().next().unwrap_or(' ');
        match kind {
            '1' | '2' => {
                let fields = if kind == '1' { 9 } else { 10 };
                let parts: Vec<&str> = record.splitn(fields, ' ').collect();
                let Some(&path) = parts.last() else { continue };
                let xy: Vec<char> = parts
                    .get(1)
                    .map(|s| s.chars().collect())
                    .unwrap_or_default();
                // A rename's or copy's old path is the record after it.
                let old = if kind == '2' { records.next() } else { None };
                if let Some(&x) = xy.first()
                    && x != '.'
                {
                    status.staged.push(file(path, old, x));
                }
                if let Some(&y) = xy.get(1)
                    && y != '.'
                {
                    status.changed.push(file(path, old, y));
                }
            }
            'u' => {
                if let Some(path) = record.splitn(11, ' ').nth(10) {
                    status.conflicted.push(file(path, None, 'U'));
                }
            }
            '?' => {
                if let Some(path) = record.get(2..) {
                    status.changed.push(file(path, None, '?'));
                }
            }
            _ => {}
        }
    }
    status
}

/// `--numstat -z` lines: each path's lines added and removed (`None` for a binary file).
fn numstat(text: &str) -> HashMap<String, (Option<u32>, Option<u32>)> {
    let mut counts = HashMap::new();
    let mut records = text.split('\0');
    while let Some(record) = records.next() {
        let mut fields = record.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let added = added.trim_start_matches('\n');
        // A rename names no path here: its old and new paths are the next two records.
        let path = if path.is_empty() {
            records.next();
            records.next().unwrap_or_default()
        } else {
            path
        };
        counts.insert(path.to_owned(), (added.parse().ok(), removed.parse().ok()));
    }
    counts
}

/// `--name-status -z`: each file and its kind.
fn name_status(text: &str) -> Vec<GitFile> {
    let mut files = Vec::new();
    let mut records = text.split('\0').filter(|r| !r.is_empty());
    while let Some(status) = records.next() {
        let kind = status.chars().next().unwrap_or('M');
        let (old, path) = if matches!(kind, 'R' | 'C') {
            (records.next(), records.next())
        } else {
            (None, records.next())
        };
        let Some(path) = path else { break };
        files.push(GitFile {
            path: path.to_owned(),
            old_path: old.map(str::to_owned),
            kind: kind.to_string(),
            added: None,
            removed: None,
        });
    }
    files
}

/// One `%H%x1f%h%x1f%an%x1f%at%x1f%s%x1f%D` record.
fn commit_of(record: &str) -> Option<GitCommit> {
    let mut f = record.split('\u{1f}');
    let sha = f.next()?.trim();
    if sha.is_empty() {
        return None;
    }
    Some(GitCommit {
        sha: sha.to_owned(),
        short: f.next()?.to_owned(),
        author: f.next()?.to_owned(),
        time_ms: f.next()?.trim().parse::<u64>().ok()? * 1000,
        subject: f.next()?.to_owned(),
        refs: f.next().unwrap_or_default().trim().to_owned(),
    })
}

/// A unified diff as the pane draws it: hunks and their lines, numbered, up to the cap.
fn parse_diff(text: &str) -> GitDiff {
    let mut diff = GitDiff {
        lines: Vec::new(),
        binary: false,
        cut: false,
    };
    let (mut old, mut new) = (0u32, 0u32);
    let mut in_hunk = false;
    // A conflicted file's combined diff (`@@@`): two marks a line, one per side (finding 8).
    let mut combined = false;
    for line in text.lines() {
        if diff.lines.len() >= DIFF_LINES_MAX {
            diff.cut = true;
            break;
        }
        if line.starts_with("Binary files ") || line.starts_with("GIT binary patch") {
            diff.binary = true;
            continue;
        }
        if let Some(rest) = line.strip_prefix("@@@ ") {
            // `@@@ -a,b -c,d +e,f @@@`: the merged file's lines are numbered.
            new = rest.split(' ').find_map(|r| start_of(r, '+')).unwrap_or(0);
            in_hunk = true;
            combined = true;
            diff.lines.push(DiffLine {
                kind: "hunk".into(),
                old: None,
                new: None,
                text: line.to_owned(),
            });
            continue;
        }
        if combined && in_hunk {
            if line.starts_with("\\ ") {
                continue;
            }
            let marks = line.get(..2).unwrap_or_default();
            let kind = if marks.contains('+') {
                "add"
            } else if marks.contains('-') {
                "del"
            } else {
                "ctx"
            };
            let n = (kind != "del").then(|| {
                new += 1;
                new - 1
            });
            diff.lines.push(DiffLine {
                kind: kind.into(),
                old: None,
                new: n,
                text: line.get(2..).unwrap_or_default().to_owned(),
            });
            continue;
        }
        if let Some(rest) = line.strip_prefix("@@ ") {
            // `@@ -a,b +c,d @@ context`
            let mut nums = rest.split(' ');
            old = nums.next().and_then(|o| start_of(o, '-')).unwrap_or(0);
            new = nums.next().and_then(|n| start_of(n, '+')).unwrap_or(0);
            in_hunk = true;
            diff.lines.push(DiffLine {
                kind: "hunk".into(),
                old: None,
                new: None,
                text: line.to_owned(),
            });
            continue;
        }
        if !in_hunk || line.starts_with("\\ ") {
            continue;
        }
        let (kind, o, n) = match line.chars().next() {
            Some('+') => ("add", None, Some(new)),
            Some('-') => ("del", Some(old), None),
            _ => ("ctx", Some(old), Some(new)),
        };
        if o.is_some() {
            old += 1;
        }
        if n.is_some() {
            new += 1;
        }
        diff.lines.push(DiffLine {
            kind: kind.into(),
            old: o,
            new: n,
            text: line.get(1..).unwrap_or_default().to_owned(),
        });
    }
    diff
}

fn start_of(range: &str, sign: char) -> Option<u32> {
    range.strip_prefix(sign)?.split(',').next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_reads_branch_counts_staged_changed_untracked_renamed_and_conflicted() {
        let text = [
            "# branch.oid 1234567890abcdef",
            "# branch.head main",
            "# branch.upstream origin/main",
            "# branch.ab +4 -2",
            "1 M. N... 100644 100644 100644 aaa bbb crates/a.rs",
            "1 .M N... 100644 100644 100644 aaa bbb ui/b c.tsx",
            "1 MM N... 100644 100644 100644 aaa bbb both.rs",
            "2 R. N... 100644 100644 100644 aaa bbb R100 new name.rs",
            "old name.rs",
            "u UU N... 100644 100644 100644 100644 a b c conflict.rs",
            "? fresh.txt",
            "",
        ]
        .join("\0");
        let s = parse_status(&text);
        assert_eq!(s.branch.as_deref(), Some("main"));
        assert_eq!(s.head.as_deref(), Some("1234567"));
        assert_eq!(s.upstream.as_deref(), Some("origin/main"));
        assert_eq!((s.ahead, s.behind), (4, 2));
        let names = |f: &[GitFile]| {
            f.iter()
                .map(|f| format!("{} {}", f.kind, f.path))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(&s.staged),
            ["M crates/a.rs", "M both.rs", "R new name.rs"]
        );
        assert_eq!(s.staged[2].old_path.as_deref(), Some("old name.rs"));
        assert_eq!(
            names(&s.changed),
            ["M ui/b c.tsx", "M both.rs", "? fresh.txt"]
        );
        assert_eq!(names(&s.conflicted), ["U conflict.rs"]);
    }

    #[test]
    fn a_detached_head_or_no_commit_yet_names_no_branch_or_head() {
        let s = parse_status("# branch.oid (initial)\0# branch.head (detached)\0");
        assert_eq!((s.branch, s.head), (None, None));
    }

    #[test]
    fn worktrees_read_their_branch_and_state_and_a_bare_repository_is_none() {
        let text = "worktree C:/r\0bare\0\0worktree C:/w one\0HEAD 1234567890\0branch refs/heads/feature/x\0locked why\0\0worktree C:/gone\0HEAD abcdef0123\0detached\0prunable gone\0\0";
        let got = parse_worktrees(text);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].path, "C:/w one");
        assert_eq!(got[0].branch.as_deref(), Some("feature/x"));
        assert_eq!(got[0].head.as_deref(), Some("1234567"));
        assert!(got[0].locked && !got[0].missing && !got[0].main);
        assert!(got[1].branch.is_none() && got[1].missing && !got[1].locked);
        assert!(parse_worktrees("worktree C:/r\0HEAD 12\0branch refs/heads/main\0\0")[0].main);
    }

    #[test]
    fn numstat_counts_lines_a_binary_file_none_and_a_rename_by_its_new_path() {
        let counts = numstat("3\t1\ta.rs\0-\t-\timg.png\x005\t0\t\0old.rs\0new.rs\0");
        assert_eq!(counts["a.rs"], (Some(3), Some(1)));
        assert_eq!(counts["img.png"], (None, None));
        assert_eq!(counts["new.rs"], (Some(5), Some(0)));
    }

    #[test]
    fn a_diff_is_numbered_by_its_hunks() {
        let text = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -10,3 +10,4 @@ fn f()\n keep\n-gone\n+came\n+also\n keep2\n\\ No newline at end of file\n";
        let d = parse_diff(text);
        let got: Vec<(String, Option<u32>, Option<u32>, String)> = d
            .lines
            .into_iter()
            .map(|l| (l.kind, l.old, l.new, l.text))
            .collect();
        assert_eq!(
            got,
            [
                ("hunk".into(), None, None, "@@ -10,3 +10,4 @@ fn f()".into()),
                ("ctx".into(), Some(10), Some(10), "keep".into()),
                ("del".into(), Some(11), None, "gone".into()),
                ("add".into(), None, Some(11), "came".into()),
                ("add".into(), None, Some(12), "also".into()),
                ("ctx".into(), Some(12), Some(13), "keep2".into()),
            ]
        );
        assert!(parse_diff("Binary files a/x and b/x differ\n").binary);
        // 7b.25 review finding 8: a conflicted file's combined diff (`@@@`, two marks a line).
        let combined =
            "diff --cc x\n@@@ -1,2 -1,2 +1,4 @@@\n  keep\n- ours\n +theirs\n++<<<<<<< HEAD\n";
        let got: Vec<(String, String)> = parse_diff(combined)
            .lines
            .into_iter()
            .map(|l| (l.kind, l.text))
            .collect();
        assert_eq!(
            got,
            [
                ("hunk".into(), "@@@ -1,2 -1,2 +1,4 @@@".into()),
                ("ctx".into(), "keep".into()),
                ("del".into(), "ours".into()),
                ("add".into(), "theirs".into()),
                ("add".into(), "<<<<<<< HEAD".into()),
            ]
        );
    }

    #[test]
    fn a_path_sha_or_branch_that_could_be_an_option_is_refused() {
        assert!(checked_path("--output=x").is_err());
        assert!(checked_path("").is_err());
        assert!(checked_path("src/a b.rs").is_ok());
        // 7b.25 review finding 5: a path out of the repository is refused, `..` or a drive's.
        for out in ["../x", "a/../../x", "..", "C:foo", "c:/abs", "a\\..\\..\\x"] {
            assert!(checked_path(out).is_err(), "{out}");
        }
        assert!(checked_path("a..b/c").is_ok());
        assert!(checked_sha("--all").is_err());
        assert!(checked_sha("HEAD~1").is_err());
        assert!(checked_sha("abc1234").is_ok());
    }

    /// 7b.43: a run of git answers with what it said and how it ended, as `output()` did.
    #[test]
    fn a_run_of_git_answers_with_what_it_said() {
        let dir = std::env::temp_dir();
        let version = run(&dir, &["--version"]).unwrap();
        assert!(
            version.ok && version.text().starts_with("git version"),
            "{}",
            version.said()
        );
        let wrong = run(&dir, &["no-such-command"]).unwrap();
        assert!(!wrong.ok);
        assert!(wrong.said().contains("no-such-command"), "{}", wrong.said());
    }

    /// 7b.43 review finding 5: a git that ended in good order answers though something it
    /// started still holds its pipes, within the grace and not at that thing's end; and what
    /// it started is left to run.
    #[test]
    fn a_finished_git_answers_and_leaves_what_it_started_running() {
        let tmp = tempfile::tempdir().unwrap();
        let mark = tmp.path().join("mark");
        let alias = format!(
            "alias.later=!echo said; (sleep 5; touch '{}') &",
            mark.display()
        )
        .replace('\\', "/");
        let started = Instant::now();
        let run = run(tmp.path(), &["-c", &alias, "later"]).unwrap();
        assert!(run.ok, "{}", run.said());
        assert_eq!(run.text().trim(), "said");
        assert!(
            started.elapsed() < Duration::from_secs(4),
            "{:?}",
            started.elapsed()
        );
        // The job in the background was not ended with git: it leaves its mark in its own time.
        let until = Instant::now() + Duration::from_secs(12);
        while !mark.exists() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(mark.exists(), "the background job was ended with git");
    }
}
