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

/// How long a run of git may take before Hive stops it (7b.43, decided with the user
/// 2026-12-01): a run had no limit, so one that stalled held its thread until Hive closed.
/// A read answers in well under a second. An act on the index alone may walk a large tree.
/// An act that reaches origin waits on a network and may move a great deal, and so may one
/// that runs the repository's own hooks or fills a working tree (a commit, a switch): those
/// had no limit before, and a hook's test run is minutes, so they take the long one (review
/// finding 4).
const READ_LIMIT: Duration = Duration::from_secs(30);
const LOCAL_LIMIT: Duration = Duration::from_secs(120);
const LONG_LIMIT: Duration = Duration::from_secs(600);

/// How long a finished git's pipes are waited on. Something git started may hold them open
/// long after it (a hook's background job): what was read by then is the answer.
const PIPE_GRACE: Duration = Duration::from_secs(2);

/// The limit of the run `args` asks for, by git's own command name.
fn limit_of(args: &[&str]) -> Duration {
    match args.first().copied() {
        Some("fetch" | "pull" | "push" | "commit" | "switch") => LONG_LIMIT,
        Some("add" | "restore" | "rm" | "tag") => LOCAL_LIMIT,
        _ => READ_LIMIT,
    }
}

fn run(dir: &Path, args: &[&str]) -> Result<Run, String> {
    // A read starts nothing and changes nothing, so it needs no tree: only the runs that act.
    let limit = limit_of(args);
    run_within(dir, args, limit, limit > READ_LIMIT)
}

/// Runs git, stopping it when it has not ended within `limit`: the pane is then told so, as it
/// is told any other failure. With `whole`, git runs in a process tree of its own, so stopping
/// it stops what it started too (a fetch under a pull, a transport helper, a hook); a git that
/// ended in good order leaves its tree behind to run on.
fn run_within(dir: &Path, args: &[&str], limit: Duration, whole: bool) -> Result<Run, String> {
    let not_run =
        |e: std::io::Error| format!("Hive could not run git: {e}. Is git installed and on PATH?");
    let mut cmd = git_at(dir);
    cmd.args(args);
    if whole {
        // Last, since it sets the creation flags anew: suspended until adopted, and still with
        // no console window.
        hive_platform::prepare(&mut cmd);
    }
    let mut child = cmd.spawn().map_err(not_run)?;
    let mut tree = if whole {
        match hive_platform::ProcessTree::adopt(child.id()) {
            Ok(tree) => Some(tree),
            // No trees on this system: git runs on by itself, as a read does.
            Err(e) if e.kind() == std::io::ErrorKind::Unsupported => None,
            Err(e) => {
                let _ = child.kill();
                return Err(not_run(e));
            }
        }
    } else {
        None
    };
    // Both pipes are read as git writes, or a long answer would fill one and stop it.
    let stdout = read_pipe(child.stdout.take());
    let stderr = read_pipe(child.stderr.take());
    let started = Instant::now();
    let mut pause = Duration::from_millis(1);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() >= limit => {
                // The whole tree where there is one (dropping it ends every process in it),
                // then git itself either way.
                drop(tree.take());
                let _ = child.kill();
                let _ = child.wait();
                return Err(stopped(dir, args, limit));
            }
            Ok(None) => {
                std::thread::sleep(pause);
                pause = (pause * 2).min(Duration::from_millis(10));
            }
            Err(e) => return Err(format!("Hive lost git's run: {e}")),
        }
    };
    // Ended in good order: what it left running is not Hive's to end. A tree that cannot be
    // let go is dropped, which ends them; nothing more can be done about it here.
    if let Some(tree) = tree {
        let _ = tree.release();
    }
    // One wait for both pipes, not one each.
    let until = Instant::now() + PIPE_GRACE;
    Ok(Run {
        ok: status.success(),
        code: status.code(),
        stdout: stdout.read(until),
        stderr: String::from_utf8_lossy(&stderr.read(until)).into_owned(),
    })
}

/// What the pane is told of a run stopped at its limit. A git stopped mid-act cannot take its
/// lock away, and every later act on the repository is refused while it is there, in the pane
/// and in the user's own terminal: it is named, for the user to delete.
fn stopped(dir: &Path, args: &[&str], limit: Duration) -> String {
    let mut said = format!(
        "git {} did not finish in {} seconds, so Hive stopped it.",
        args.first().copied().unwrap_or_default(),
        limit.as_secs()
    );
    let lock = dir.join(".git").join("index.lock");
    if lock.is_file() {
        said.push_str(&format!(
            " It left its lock behind, {}: delete that file once no git is running here, or \
             git will refuse to work in this repository.",
            lock.display()
        ));
    }
    said
}

/// A pipe of git's being read on a thread of its own.
struct Piped {
    read: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    ended: std::sync::mpsc::Receiver<()>,
}

impl Piped {
    /// What the pipe gave: all of it once it closes, or what came by `until` when something
    /// still holds it open.
    fn read(self, until: Instant) -> Vec<u8> {
        let _ = self
            .ended
            .recv_timeout(until.saturating_duration_since(Instant::now()));
        let read = self.read.lock().unwrap_or_else(|e| e.into_inner());
        read.clone()
    }
}

fn read_pipe(pipe: Option<impl std::io::Read + Send + 'static>) -> Piped {
    let read = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let (tell, ended) = std::sync::mpsc::channel();
    let into = read.clone();
    std::thread::spawn(move || {
        if let Some(mut pipe) = pipe {
            let mut some = [0u8; 16 * 1024];
            while let Ok(n) = pipe.read(&mut some) {
                if n == 0 {
                    break;
                }
                into.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .extend_from_slice(&some[..n]);
            }
        }
        let _ = tell.send(());
    });
    Piped { read, ended }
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
        Ok(Some(Self { root, git_dir }))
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
    pub fn branches(&self) -> Result<Vec<String>, String> {
        Ok(self
            .read(&["for-each-ref", "--format=%(refname:short)", "refs/heads"])?
            .lines()
            .map(str::to_owned)
            .filter(|b| !b.is_empty())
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
        let done = match act {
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

    /// 7b.43: each run of git has a limit by what it does, and one still going at its limit is
    /// stopped and said, in about the limit's time and not the run's.
    #[test]
    fn a_run_of_git_past_its_limit_is_stopped_and_said() {
        assert_eq!(limit_of(&["push", "origin", "main"]), LONG_LIMIT);
        assert_eq!(limit_of(&["fetch"]), LONG_LIMIT);
        assert_eq!(limit_of(&["pull", "--ff-only"]), LONG_LIMIT);
        // A commit runs the repository's hooks and a switch fills a working tree: the long one.
        assert_eq!(limit_of(&["commit", "-m", "x"]), LONG_LIMIT);
        assert_eq!(limit_of(&["switch", "main"]), LONG_LIMIT);
        assert_eq!(limit_of(&["add", "--", "a"]), LOCAL_LIMIT);
        assert_eq!(limit_of(&["status"]), READ_LIMIT);
        assert_eq!(limit_of(&[]), READ_LIMIT);
        let dir = std::env::temp_dir();
        // An alias git runs through its shell: a run that takes five seconds, whatever it is.
        let slow = ["-c", "alias.wait=!sleep 5", "wait"];
        let started = Instant::now();
        let said = match run_within(&dir, &slow, Duration::from_millis(300), false) {
            Err(said) => said,
            Ok(run) => panic!("it ended by itself: {}", run.said()),
        };
        assert!(said.contains("so Hive stopped it"), "{said}");
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "{:?}",
            started.elapsed()
        );
        // A run inside its limit answers as before, in a tree or out of one.
        for whole in [false, true] {
            let version = run_within(&dir, &["--version"], READ_LIMIT, whole).unwrap();
            assert!(
                version.ok && version.text().starts_with("git version"),
                "{}",
                version.said()
            );
        }
    }

    /// 7b.43 review finding 1: stopped in a tree of its own, a git takes what it started with
    /// it. Where the system has no trees (anywhere but Windows) only git itself is stopped,
    /// and the test checks nothing more.
    #[test]
    fn a_stopped_git_takes_what_it_started_with_it() {
        let tmp = tempfile::tempdir().unwrap();
        let mark = tmp.path().join("mark");
        let alias = format!("alias.wait=!sleep 2; touch '{}'", mark.display()).replace('\\', "/");
        let said = run_within(
            tmp.path(),
            &["-c", &alias, "wait"],
            Duration::from_millis(300),
            true,
        )
        .map(|run| run.said())
        .unwrap_err();
        assert!(said.contains("so Hive stopped it"), "{said}");
        std::thread::sleep(Duration::from_secs(4));
        if std::env::consts::OS == "windows" {
            assert!(
                !mark.exists(),
                "what git started outlived the stop and left its mark"
            );
        }
    }

    /// 7b.43 review findings 1 and 5: a git that ended in good order answers though something
    /// it started still holds its pipes, within the grace and not at that thing's end; and
    /// what it started is left to run, not ended with it.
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
        let run = run_within(tmp.path(), &["-c", &alias, "later"], LOCAL_LIMIT, true).unwrap();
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

    /// 7b.43 review finding 1: a stopped git's lock is named in what the pane is told.
    #[test]
    fn a_lock_left_by_a_stopped_git_is_named() {
        let tmp = tempfile::tempdir().unwrap();
        let plain = stopped(tmp.path(), &["add", "-A"], LOCAL_LIMIT);
        assert_eq!(
            plain,
            "git add did not finish in 120 seconds, so Hive stopped it."
        );
        std::fs::create_dir_all(tmp.path().join(".git")).unwrap();
        std::fs::write(tmp.path().join(".git").join("index.lock"), "").unwrap();
        let locked = stopped(tmp.path(), &["add", "-A"], LOCAL_LIMIT);
        assert!(
            locked.contains("index.lock") && locked.contains("delete that file"),
            "{locked}"
        );
    }
}
