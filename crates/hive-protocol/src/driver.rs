//! Runs `claude` child processes and funnels everything they say into one channel.
//!
//! The owner (one task that holds all session state) creates a [`Driver`], spawns children
//! through it, and reads every child's [`ChildEvent`]s from the single receiver
//! [`Driver::new`] returns. Each child gets four tasks:
//!
//! - a stdout reader that parses each line into an [`Event`] (lines over 16 MiB are skipped
//!   and reported) and answers the CLI's unsupported control requests itself;
//! - a stdin writer fed by [`Child::send`], never blocking the owner;
//! - a stderr reader keeping the last 64 KiB;
//! - a supervisor that handles kills and, once the process has exited, kills what it left
//!   behind, waits for the reader, and sends [`ChildEventKind::Exited`] as the child's last
//!   event.
//!
//! On Windows every child runs in its own process tree (`hive_platform::ProcessTree`), so a
//! kill takes its MCP servers and shells with it, and everything dies with Hive. Elsewhere there
//! is no tree and a kill reaches only the child itself. Call [`Driver::spawn`] from inside a
//! tokio runtime.

use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::process::{Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use hive_platform::ProcessTree;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, Command};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::child_env;
use crate::event::{Event, parse_counted};
use crate::lines::{Line, LineReader};
use crate::outbound::Outbound;

/// How many events may wait for the owner before the children's readers pause.
const CHANNEL_CAPACITY: usize = 1024;
/// The longest stdout line kept; a longer one becomes [`ChildEventKind::Oversize`].
const MAX_LINE: usize = 16 * 1024 * 1024;
/// How much of the end of stderr is kept for the exit event.
const STDERR_TAIL: usize = 64 * 1024;
/// How long, in all, stdout may keep the reader waiting after the process exits before the
/// reader stops. Time spent waiting for the owner to take events does not count.
const READER_GRACE: Duration = Duration::from_secs(5);

/// The flags every child gets: stream-json both ways, partial messages, and permission
/// requests over the control channel (the set Phase 0 ran on 2.1.296).
const BASE_ARGS: &[&str] = &[
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--include-partial-messages",
    "--permission-prompt-tool",
    "stdio",
];

/// Which session a child runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionStart {
    /// A new session with the id Hive chose (`--session-id`). The CLI refuses an id it has
    /// seen before.
    New(String),
    /// Continue a session, appending to its transcript (`--resume`).
    Resume(String),
    /// Copy a session into a new one with a new id (`--resume <id> --fork-session`).
    Fork(String),
    /// Copy session `from` into a new one with the id Hive chose (`--resume <from>
    /// --fork-session --session-id <id>`; the CLI used that id on 2.1.296, checked 2026-10-20).
    ForkAs { from: String, id: String },
}

impl SessionStart {
    /// A new session with a fresh random id.
    pub fn new_session() -> Self {
        Self::New(uuid::Uuid::new_v4().to_string())
    }
}

/// How to start one child.
#[derive(Debug, Clone)]
pub struct SpawnOptions {
    /// `claude` (found on PATH) unless set; tests point it at fake-claude.
    pub program: OsString,
    pub cwd: PathBuf,
    /// `None` lets the CLI pick a new session id.
    pub session: Option<SessionStart>,
    pub model: Option<String>,
    /// `--effort`: low, medium, high, xhigh or max (probe p30, 2.1.305).
    pub effort: Option<String>,
    pub permission_mode: Option<String>,
    /// Passed after the model, effort and permission mode, before the session flags.
    pub extra_args: Vec<String>,
    /// Set in the child after the host variables are removed, so these win.
    pub env: Vec<(OsString, OsString)>,
}

impl SpawnOptions {
    pub fn new(cwd: impl Into<PathBuf>, session: Option<SessionStart>) -> Self {
        Self {
            program: "claude".into(),
            cwd: cwd.into(),
            session,
            model: None,
            effort: None,
            permission_mode: None,
            extra_args: Vec::new(),
            env: Vec::new(),
        }
    }

    /// The child's arguments, in the order the Phase 0 recordings ran them.
    pub fn args(&self) -> Vec<String> {
        let mut args: Vec<String> = BASE_ARGS.iter().map(|&a| a.to_owned()).collect();
        if let Some(model) = &self.model {
            args.extend(["--model".to_owned(), model.clone()]);
        }
        if let Some(effort) = &self.effort {
            args.extend(["--effort".to_owned(), effort.clone()]);
        }
        if let Some(mode) = &self.permission_mode {
            args.extend(["--permission-mode".to_owned(), mode.clone()]);
        }
        args.extend(self.extra_args.iter().cloned());
        match &self.session {
            None => {}
            Some(SessionStart::New(id)) => args.extend(["--session-id".to_owned(), id.clone()]),
            Some(SessionStart::Resume(id)) => args.extend(["--resume".to_owned(), id.clone()]),
            Some(SessionStart::Fork(id)) => args.extend([
                "--resume".to_owned(),
                id.clone(),
                "--fork-session".to_owned(),
            ]),
            Some(SessionStart::ForkAs { from, id }) => args.extend([
                "--resume".to_owned(),
                from.clone(),
                "--fork-session".to_owned(),
                "--session-id".to_owned(),
                id.clone(),
            ]),
        }
        args
    }
}

/// Identifies a child for the life of its [`Driver`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ChildId(pub u64);

impl fmt::Display for ChildId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "child {}", self.0)
    }
}

/// Something one child did.
#[derive(Debug)]
pub struct ChildEvent {
    pub child: ChildId,
    pub kind: ChildEventKind,
}

#[derive(Debug)]
pub enum ChildEventKind {
    /// One stdout line.
    Event(Event),
    /// One stdout line of a `codex app-server` child (Phase 7b.27).
    Codex(crate::codex::Message),
    /// The next `Event` was read only after this many lone-surrogate escapes in its line were
    /// replaced (see [`crate::json`]).
    Repaired(usize),
    /// A stdout line longer than 16 MiB, skipped. Holds its length in bytes.
    Oversize(usize),
    /// Reading stdout failed; no more lines come from this child.
    ReadError(String),
    /// The child's last event.
    Exited(Exit),
}

/// How a child ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exit {
    /// `None` when the process ended without a code (killed by a signal, off Windows).
    pub code: Option<i32>,
    /// Whether [`Child::kill`] or a shutdown's grace period ended it.
    pub killed: bool,
    /// The last 64 KiB of stderr, lossily decoded.
    pub stderr_tail: String,
    /// Whether earlier stderr output was dropped to keep the tail.
    pub stderr_truncated: bool,
    /// Things that went wrong around the exit (a failed kill, stdout left open, a failed
    /// stdin write), so none of them is silent.
    pub problems: Vec<String>,
}

/// The stdin writer has stopped: stdin was closed, or the child is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Closed;

impl fmt::Display for Closed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the child's stdin is closed")
    }
}

impl std::error::Error for Closed {}

/// Spawns children; its receiver gets every child's events.
pub struct Driver {
    events: mpsc::Sender<ChildEvent>,
    next: u64,
}

impl Driver {
    pub fn new() -> (Self, mpsc::Receiver<ChildEvent>) {
        let (events, receiver) = mpsc::channel(CHANNEL_CAPACITY);
        (Self { events, next: 0 }, receiver)
    }

    /// Starts a child. An error means it is not running.
    pub fn spawn(&mut self, options: &SpawnOptions) -> io::Result<Child> {
        let mut cmd = command(&options.program, &options.env);
        cmd.args(options.args()).current_dir(&options.cwd);
        self.run(cmd, Lines::Claude)
    }

    /// Starts a `codex app-server` child (Phase 7b.27), in its own process tree as a `claude`
    /// child is, its lines read as [`crate::codex::Message`]s.
    pub fn spawn_codex(&mut self, options: &CodexSpawn) -> io::Result<Child> {
        let mut cmd = command(&options.program, &options.env);
        cmd.args(options.args()).current_dir(&options.cwd);
        self.run(cmd, Lines::Codex)
    }

    fn run(&mut self, mut cmd: Command, kind: Lines) -> io::Result<Child> {
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let (mut process, tree, pid) = start(cmd)?;

        self.next += 1;
        let id = ChildId(self.next);
        let (Some(stdin), Some(stdout), Some(stderr)) = (
            process.stdin.take(),
            process.stdout.take(),
            process.stderr.take(),
        ) else {
            unreachable!("all three pipes were requested");
        };
        let (input, owner_lines) = mpsc::unbounded_channel();
        let (answers, automatic_lines) = mpsc::unbounded_channel();
        let (kill, kill_requests) = mpsc::unbounded_channel();

        let (exited, exit_seen) = oneshot::channel();
        let writer = tokio::spawn(write_stdin(stdin, owner_lines, automatic_lines));
        let reader = tokio::spawn(read_stdout(
            id,
            stdout,
            self.events.clone(),
            answers,
            exit_seen,
            READER_GRACE,
            kind,
        ));
        let stderr = tokio::spawn(read_stderr(stderr));
        tokio::spawn(supervise(Supervised {
            id,
            process,
            tree,
            kill_requests,
            reader,
            exited,
            writer,
            stderr,
            events: self.events.clone(),
        }));
        Ok(Child {
            id,
            pid,
            input: Some(input),
            kill,
        })
    }
}

/// How a child's stdout lines read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lines {
    /// stream-json events, some of whose control requests are answered automatically.
    Claude,
    /// `codex app-server`'s JSON-RPC, every request of which Hive's owner answers.
    Codex,
}

/// How to start a `codex app-server` child (Phase 7b.27): the program, its folder, its
/// environment, and the session's settings as `-c key=value` overrides, never written to
/// Codex's config (the spec's pillar 1 amendment of 2026-11-11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexSpawn {
    pub program: OsString,
    pub cwd: PathBuf,
    pub env: Vec<(OsString, OsString)>,
    /// Each a `key=value` for `-c`, the value TOML.
    pub config: Vec<String>,
}

impl CodexSpawn {
    pub fn new(program: impl Into<OsString>, cwd: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            cwd: cwd.into(),
            env: Vec::new(),
            config: Vec::new(),
        }
    }

    pub fn args(&self) -> Vec<String> {
        let mut args = vec!["app-server".to_owned()];
        for setting in &self.config {
            args.extend(["-c".to_owned(), setting.clone()]);
        }
        args
    }
}

/// A `claude` command with the child environment: Hive's own minus the host variables, plus
/// `env`.
fn command(program: &OsStr, env: &[(OsString, OsString)]) -> Command {
    let mut cmd = Command::new(program);
    for name in child_env::host_vars() {
        cmd.env_remove(name);
    }
    for (name, value) in env {
        cmd.env(name, value);
    }
    cmd
}

/// Every process [`start`] has started this run.
static STARTED: AtomicU64 = AtomicU64::new(0);

/// How many `claude` processes this run has started, sessions and short commands alike: the
/// `claude` half of the pillar 2 spawn counter (spec Verifiers; `hive-core`'s `Counters` adds the
/// terminals' shells). Every spawn goes through `start`.
pub fn started() -> u64 {
    STARTED.load(Ordering::Relaxed)
}

/// Spawns `cmd` suspended and lets it run inside its own process tree.
fn start(mut cmd: Command) -> io::Result<(tokio::process::Child, ProcessTree, u32)> {
    hive_platform::prepare(cmd.as_std_mut());
    let mut process = cmd.spawn()?;
    STARTED.fetch_add(1, Ordering::Relaxed);
    let pid = process
        .id()
        .ok_or_else(|| io::Error::other("the child exited before it started"))?;
    match ProcessTree::adopt(pid) {
        Ok(tree) => Ok((process, tree, pid)),
        Err(e) => {
            // A prepared child is still suspended; it must not be left behind.
            let _ = process.start_kill();
            Err(e)
        }
    }
}

/// Runs a short-lived `claude` command (`--version`, `auth status`, and `agents --json` for
/// hive-core's live poll) to its end, with a session child's environment and process tree. A
/// command still running after `timeout` is killed, tree and all (the command alone where there
/// are no trees), and the result is a `TimedOut` error.
pub async fn run_cli(
    program: &OsStr,
    args: &[&str],
    env: &[(OsString, OsString)],
    timeout: Duration,
) -> io::Result<Output> {
    let mut cmd = command(program, env);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let (process, tree, _) = start(cmd)?;
    let output = {
        // Leaving this block drops the tree, which (on Windows) kills anything the command
        // left running.
        let _tree = tree;
        tokio::time::timeout(timeout, process.wait_with_output()).await
    };
    output.unwrap_or_else(|_| {
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!(
                "{} {} did not finish within {} s",
                program.to_string_lossy(),
                args.join(" "),
                timeout.as_secs_f32()
            ),
        ))
    })
}

/// What [`codex_models`] read: the models, and how many entries did not read (left out, and
/// counted so the leaving out shows).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexModels {
    pub models: Vec<crate::codex::CodexModel>,
    pub unread: usize,
    /// `windowsSandbox/readiness`'s status (`ready`, `notConfigured`, `updateRequired`); `None`
    /// when Codex gave none (7b.29). Not ready, the default preset's turns run read-only (c04,
    /// c10).
    pub sandbox: Option<String>,
}

/// The most pages of `model/list` read; a server that keeps naming another is cut there.
const MODEL_PAGES: usize = 10;

/// Asks a short-lived `codex app-server` in `cwd` for the models a session may run on (7b.29):
/// `initialize`, `initialized`, then `model/list` page by page. It starts no thread and runs no
/// turn, so nothing of the plan is spent (probe c09). The process runs in its own tree, as a
/// session's does, and is ended, tree and all, once read or after `timeout`.
pub async fn codex_models(
    program: &OsStr,
    env: &[(OsString, OsString)],
    cwd: &std::path::Path,
    timeout: Duration,
) -> Result<CodexModels, String> {
    use crate::codex::{Message, Outbound as CodexOut, models_page, parse};
    let mut cmd = command(program, env);
    cmd.arg("app-server")
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let (mut process, tree, _) = start(cmd).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => "Codex is not installed (no codex on PATH).".to_owned(),
        _ => format!("Hive could not start codex: {e}"),
    })?;
    // Dropping the tree at the end (on Windows) ends anything the process left running.
    let _tree = tree;
    let (Some(mut stdin), Some(stdout)) = (process.stdin.take(), process.stdout.take()) else {
        unreachable!("both pipes were requested");
    };
    let talk = async move {
        let mut lines = LineReader::new(BufReader::new(stdout), MAX_LINE);
        let mut write = async |line: CodexOut| {
            let text = format!("{}\n", line.to_line());
            stdin
                .write_all(text.as_bytes())
                .await
                .map_err(|e| format!("codex stopped taking input: {e}"))
        };
        // The answer to request `id`, the notifications before it passed over.
        let mut answer = async |id: u64| -> Result<serde_json::Value, String> {
            loop {
                match lines.next().await {
                    Ok(Line::Complete) => {}
                    Ok(Line::TooLong(_)) => continue,
                    Ok(Line::End) => return Err("codex ended before it answered.".into()),
                    Err(e) => return Err(format!("reading codex failed: {e}")),
                }
                let text = String::from_utf8_lossy(lines.line()).into_owned();
                if let Message::Response {
                    id: got,
                    result,
                    error,
                } = parse(&text)
                    && got.as_u64() == Some(id)
                {
                    return match (result, error) {
                        (_, Some(e)) => Err(e.message),
                        (Some(result), None) => Ok(result),
                        (None, None) => Err("codex answered with nothing.".into()),
                    };
                }
            }
        };
        write(CodexOut::initialize(1, env!("CARGO_PKG_VERSION"))).await?;
        answer(1)
            .await
            .map_err(|e| format!("Codex refused to start: {e}"))?;
        write(CodexOut::initialized()).await?;
        let mut out = CodexModels {
            models: Vec::new(),
            unread: 0,
            sandbox: None,
        };
        let mut id = 1;
        let mut cursor: Option<String> = None;
        for _ in 0..MODEL_PAGES {
            id += 1;
            write(CodexOut::model_list(id, cursor.as_deref())).await?;
            let result = answer(id)
                .await
                .map_err(|e| format!("Codex did not list its models: {e}"))?;
            let (models, unread, next) = models_page(&result);
            out.models.extend(models);
            out.unread += unread;
            cursor = next;
            if cursor.is_none() {
                break;
            }
        }
        // A Codex that does not answer it (another platform, an older version) says nothing of
        // its sandbox: the list stands without it.
        id += 1;
        write(CodexOut::sandbox_readiness(id)).await?;
        out.sandbox = answer(id).await.ok().and_then(|r| {
            r.get("status")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        });
        Ok(out)
    };
    let result = tokio::time::timeout(timeout, talk)
        .await
        .unwrap_or_else(|_| {
            Err(format!(
                "Codex did not list its models within {} s.",
                timeout.as_secs()
            ))
        });
    let _ = process.start_kill();
    result
}

/// The owner's handle on one child. Dropping it closes the child's stdin: an idle CLI exits
/// about half a second later (Phase 0), but one in the middle of a turn may keep working, so
/// stop a busy child with [`Child::kill`] or [`Child::shutdown`]. Drop the handle once its
/// `Exited` event arrives; until then its stdin writer stays waiting for lines.
#[derive(Debug)]
pub struct Child {
    id: ChildId,
    pid: u32,
    input: Option<mpsc::UnboundedSender<String>>,
    kill: mpsc::UnboundedSender<()>,
}

impl Child {
    pub fn id(&self) -> ChildId {
        self.id
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Queues one line for the child's stdin; never waits.
    pub fn send(&self, message: &Outbound) -> Result<(), Closed> {
        let input = self.input.as_ref().ok_or(Closed)?;
        input.send(message.to_line()).map_err(|_| Closed)
    }

    /// Queues one line for a `codex app-server` child's stdin; never waits.
    pub fn send_codex(&self, message: &crate::codex::Outbound) -> Result<(), Closed> {
        let input = self.input.as_ref().ok_or(Closed)?;
        input.send(message.to_line()).map_err(|_| Closed)
    }

    /// Closes stdin once the queued lines are written. The CLI exits when it sees that.
    pub fn close_stdin(&mut self) {
        self.input = None;
    }

    /// Kills the child's whole process tree now (only the child where there are no trees). Its
    /// `Exited` event follows.
    pub fn kill(&self) {
        // An error means the child is already gone, and its Exited event is on its way.
        let _ = self.kill.send(());
    }

    /// Closes stdin, then kills the tree if the child is still running after `grace`.
    pub fn shutdown(&mut self, grace: Duration) {
        self.close_stdin();
        let kill = self.kill.clone();
        tokio::spawn(async move {
            tokio::time::sleep(grace).await;
            let _ = kill.send(());
        });
    }
}

async fn write_stdin(
    mut stdin: ChildStdin,
    mut owner: mpsc::UnboundedReceiver<String>,
    mut automatic: mpsc::UnboundedReceiver<String>,
) -> Option<String> {
    loop {
        let line = tokio::select! {
            biased;
            line = owner.recv() => match line {
                Some(line) => line,
                // The owner closed stdin; dropping the pipe tells the CLI.
                None => return None,
            },
            Some(line) = automatic.recv() => line,
        };
        let written = async {
            stdin.write_all(line.as_bytes()).await?;
            stdin.write_all(b"\n").await?;
            stdin.flush().await
        };
        if let Err(e) = written.await {
            return Some(format!("writing stdin failed: {e}"));
        }
    }
}

/// Reads stdout to its end and returns a problem if it had to stop early.
///
/// Once `exited` fires (the process is gone), stdout may keep the reader waiting for at most
/// `grace_after_exit` in all ([`READER_GRACE`] for a child); then a descendant is holding it
/// open and reading stops. Only waits on stdout count: time spent waiting for the owner to take
/// events does not, so a slow owner loses no lines. This bound is what guarantees the child's
/// Exited event: the supervisor waits for the reader without a timer of its own.
async fn read_stdout<R: AsyncRead + Unpin>(
    id: ChildId,
    stdout: R,
    events: mpsc::Sender<ChildEvent>,
    answers: mpsc::UnboundedSender<String>,
    mut exited: oneshot::Receiver<()>,
    grace_after_exit: Duration,
    kind: Lines,
) -> Option<String> {
    let mut lines = LineReader::new(BufReader::with_capacity(64 * 1024, stdout), MAX_LINE);
    let mut grace: Option<Duration> = None;
    loop {
        let read = match grace {
            // LineReader::next is cancel-safe, so the exit can interrupt a read.
            None => tokio::select! {
                read = lines.next() => read,
                _ = &mut exited => {
                    grace = Some(grace_after_exit);
                    continue;
                }
            },
            Some(left) => {
                let started = Instant::now();
                match tokio::time::timeout(left, lines.next()).await {
                    Ok(read) => {
                        grace = Some(left.saturating_sub(started.elapsed()));
                        read
                    }
                    Err(_) => {
                        return Some(format!(
                            "stdout stayed open {} ms after the child exited; stopped reading it",
                            grace_after_exit.as_millis()
                        ));
                    }
                }
            }
        };
        let kind = match read {
            Ok(Line::Complete) if kind == Lines::Codex => {
                let Some(message) = decode_codex(lines.line()) else {
                    continue;
                };
                ChildEventKind::Codex(message)
            }
            Ok(Line::Complete) => {
                let Some((event, repaired)) = decode(lines.line()) else {
                    continue;
                };
                if repaired > 0 {
                    let kind = ChildEventKind::Repaired(repaired);
                    if events.send(ChildEvent { child: id, kind }).await.is_err() {
                        return None;
                    }
                }
                if let Event::ControlRequest(request) = &event
                    && let Some(answer) = request.automatic_answer()
                {
                    // Fails only once the writer has stopped, and then nobody can answer.
                    let _ = answers.send(Outbound::Answer(answer).to_line());
                }
                ChildEventKind::Event(event)
            }
            Ok(Line::TooLong(len)) => ChildEventKind::Oversize(len),
            Ok(Line::End) => return None,
            Err(e) => ChildEventKind::ReadError(e.to_string()),
        };
        let stop = matches!(kind, ChildEventKind::ReadError(_));
        if events.send(ChildEvent { child: id, kind }).await.is_err() || stop {
            return None;
        }
    }
}

/// One stdout line as an event, with the number of lone-surrogate escapes repaired to read it;
/// `None` for a blank line.
fn decode(bytes: &[u8]) -> Option<(Event, usize)> {
    let bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return None;
    }
    Some(match std::str::from_utf8(bytes) {
        Ok(line) => parse_counted(line),
        Err(e) => (
            Event::NotJson {
                line: String::from_utf8_lossy(bytes).into_owned(),
                error: format!("not UTF-8: {e}"),
            },
            0,
        ),
    })
}

/// One stdout line of a Codex child as a message; `None` for a blank line.
fn decode_codex(bytes: &[u8]) -> Option<crate::codex::Message> {
    let bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return None;
    }
    Some(match std::str::from_utf8(bytes) {
        Ok(line) => crate::codex::parse(line),
        Err(e) => crate::codex::Message::Unreadable {
            line: String::from_utf8_lossy(bytes).into_owned(),
            why: format!("not UTF-8: {e}"),
        },
    })
}

/// What [`read_stderr`] kept.
#[derive(Debug, Default, PartialEq, Eq)]
struct StderrTail {
    /// The last [`STDERR_TAIL`] bytes, lossily decoded.
    text: String,
    /// Whether anything before them was dropped.
    truncated: bool,
    /// The read error that ended reading early, if one did.
    error: Option<String>,
}

async fn read_stderr<R: AsyncRead + Unpin>(mut stderr: R) -> StderrTail {
    let mut tail: VecDeque<u8> = VecDeque::new();
    let mut truncated = false;
    let mut chunk = vec![0u8; 8 * 1024];
    let error = loop {
        let n = match stderr.read(&mut chunk).await {
            Ok(0) => break None,
            Ok(n) => n,
            Err(e) => break Some(format!("reading stderr failed: {e}")),
        };
        tail.extend(&chunk[..n]);
        if tail.len() > STDERR_TAIL {
            tail.drain(..tail.len() - STDERR_TAIL);
            truncated = true;
        }
    };
    let bytes: Vec<u8> = tail.into();
    StderrTail {
        text: String::from_utf8_lossy(&bytes).into_owned(),
        truncated,
        error,
    }
}

struct Supervised {
    id: ChildId,
    process: tokio::process::Child,
    tree: ProcessTree,
    kill_requests: mpsc::UnboundedReceiver<()>,
    reader: JoinHandle<Option<String>>,
    /// Tells the reader the process is gone, which starts its grace for stdout.
    exited: oneshot::Sender<()>,
    writer: JoinHandle<Option<String>>,
    stderr: JoinHandle<StderrTail>,
    events: mpsc::Sender<ChildEvent>,
}

async fn supervise(mut s: Supervised) {
    let mut problems = Vec::new();
    let mut killed = false;
    let mut handle_gone = false;
    let status = loop {
        tokio::select! {
            status = s.process.wait() => break status,
            request = s.kill_requests.recv(), if !handle_gone => match request {
                Some(()) => {
                    killed = true;
                    if let Err(e) = kill_tree(&s.tree, &mut s.process) {
                        problems.push(e);
                    }
                }
                // The handle was dropped: stdin is closing and the CLI ends on its own.
                None => handle_gone = true,
            },
        }
    };
    // The child is gone. Whatever it left running dies now, which also closes any copy of its
    // stdout a descendant held.
    if let Err(e) = s.tree.kill()
        && e.kind() != io::ErrorKind::Unsupported
    {
        problems.push(format!("killing what the child left behind failed: {e}"));
    }
    // The reader times stdout from here (see read_stdout), so waiting for it never drops a line
    // the owner has yet to take, and Exited stays the last event.
    let _ = s.exited.send(());
    match (&mut s.reader).await {
        Ok(None) => {}
        Ok(Some(problem)) => problems.push(problem),
        Err(e) => problems.push(format!("the stdout reader failed: {e}")),
    }
    // The supervisor holds no sender to the writer, so it ends once the owner's handle closes
    // stdin; a write that failed before then is reported.
    if s.writer.is_finished()
        && let Ok(Some(e)) = (&mut s.writer).await
    {
        problems.push(e);
    }
    let stderr = match tokio::time::timeout(READER_GRACE, &mut s.stderr).await {
        Ok(Ok(tail)) => {
            problems.extend(tail.error.clone());
            tail
        }
        Ok(Err(e)) => {
            problems.push(format!("the stderr reader failed: {e}"));
            StderrTail::default()
        }
        Err(_) => {
            s.stderr.abort();
            problems.push(format!(
                "stderr stayed open {}s after the child exited; stopped reading it",
                READER_GRACE.as_secs()
            ));
            StderrTail::default()
        }
    };
    let code = match status {
        Ok(status) => status.code(),
        Err(e) => {
            problems.push(format!("waiting for the child failed: {e}"));
            None
        }
    };
    let exit = Exit {
        code,
        killed,
        stderr_tail: stderr.text,
        stderr_truncated: stderr.truncated,
        problems,
    };
    let _ = s
        .events
        .send(ChildEvent {
            child: s.id,
            kind: ChildEventKind::Exited(exit),
        })
        .await;
}

/// Kills the tree, or the direct child where there are no trees.
fn kill_tree(tree: &ProcessTree, process: &mut tokio::process::Child) -> Result<(), String> {
    match tree.kill() {
        Ok(()) => Ok(()),
        Err(tree_error) => process
            .start_kill()
            .map_err(|e| format!("killing the child failed: {e} (process tree: {tree_error})")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::pin::Pin;
    use std::task::{Context, Poll};
    use tokio::io::ReadBuf;

    /// Yields its data once, then fails.
    struct FailsAfter(Option<&'static [u8]>);

    impl AsyncRead for FailsAfter {
        fn poll_read(
            mut self: Pin<&mut Self>,
            _: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            match self.0.take() {
                Some(data) => {
                    buf.put_slice(data);
                    Poll::Ready(Ok(()))
                }
                None => Poll::Ready(Err(io::Error::other("pipe broke"))),
            }
        }
    }

    /// Review finding F4: a stderr read error was dropped without a trace.
    #[tokio::test]
    async fn f4_a_stderr_read_error_is_reported() {
        let tail = read_stderr(FailsAfter(Some(b"partial"))).await;
        assert_eq!(tail.text, "partial");
        assert_eq!(
            tail.error.as_deref(),
            Some("reading stderr failed: pipe broke")
        );
    }

    #[tokio::test]
    async fn stderr_keeps_only_its_tail() {
        let long = vec![b'x'; STDERR_TAIL + 10];
        let tail = read_stderr(&long[..]).await;
        assert_eq!(tail.text.len(), STDERR_TAIL);
        assert!(tail.truncated);
        assert_eq!(tail.error, None);
    }

    /// Review R2-2: with stdout held open after the exit (a descendant has it), the reader
    /// stops once its grace is spent; the child's Exited event depends on this.
    #[tokio::test]
    async fn r2_2_stdout_held_open_after_exit_stops_the_reader() {
        let (_held_open, stdout) = tokio::io::duplex(64);
        let (events, _events) = mpsc::channel(8);
        let (answers, _answers) = mpsc::unbounded_channel();
        let (exited, exit_seen) = oneshot::channel();
        exited.send(()).unwrap();
        let grace = Duration::from_millis(200);
        let started = Instant::now();
        let reading = read_stdout(
            ChildId(1),
            stdout,
            events,
            answers,
            exit_seen,
            grace,
            Lines::Claude,
        );
        let problem = tokio::time::timeout(Duration::from_secs(10), reading)
            .await
            .expect("the reader never stopped");
        assert_eq!(
            problem.as_deref(),
            Some("stdout stayed open 200 ms after the child exited; stopped reading it")
        );
        assert!(started.elapsed() >= grace);
    }

    /// Review R2-2: the grace is spent across reads, so a descendant trickling output cannot
    /// keep the reader going forever.
    #[tokio::test]
    async fn r2_2_the_grace_after_exit_is_spent_across_reads() {
        let (mut write, stdout) = tokio::io::duplex(1024);
        let (events, mut received) = mpsc::channel(64);
        let (answers, _answers) = mpsc::unbounded_channel();
        let (exited, exit_seen) = oneshot::channel();
        exited.send(()).unwrap();
        // Each line comes 150 ms after the last: every read waits less than the 400 ms grace,
        // but together they spend it.
        let writer = tokio::spawn(async move {
            for _ in 0..10 {
                tokio::time::sleep(Duration::from_millis(150)).await;
                if write.write_all(b"{\"type\":\"result\"}\n").await.is_err() {
                    break;
                }
            }
        });
        let grace = Duration::from_millis(400);
        let reading = read_stdout(
            ChildId(1),
            stdout,
            events,
            answers,
            exit_seen,
            grace,
            Lines::Claude,
        );
        let problem = tokio::time::timeout(Duration::from_secs(10), reading)
            .await
            .expect("the reader never stopped");
        writer.abort();
        assert!(problem.is_some(), "the trickle outlasted the grace");
        let mut lines = 0;
        while received.try_recv().is_ok() {
            lines += 1;
        }
        assert!(lines < 10, "read {lines} lines");
    }

    /// Review R2-1: a line read only after a lone-surrogate repair is reported, never silent.
    #[tokio::test]
    async fn r2_1_a_repaired_line_is_reported_before_its_event() {
        let stdout: &[u8] =
            b"{\"type\":\"result\",\"result\":\"cut \\ud83d\"}\n{\"type\":\"result\"}\n";
        let (events, mut received) = mpsc::channel(8);
        let (answers, _answers) = mpsc::unbounded_channel();
        let (_exited, exit_seen) = oneshot::channel();
        let problem = read_stdout(
            ChildId(1),
            stdout,
            events,
            answers,
            exit_seen,
            READER_GRACE,
            Lines::Claude,
        )
        .await;
        assert_eq!(problem, None);
        let mut kinds = Vec::new();
        while let Ok(event) = received.try_recv() {
            kinds.push(match event.kind {
                ChildEventKind::Repaired(n) => format!("repaired {n}"),
                ChildEventKind::Event(e) => e.kind().to_owned(),
                other => format!("{other:?}"),
            });
        }
        assert_eq!(kinds, ["repaired 1", "result", "result"]);
    }

    #[test]
    fn args_follow_the_recorded_order() {
        let mut options = SpawnOptions::new(".", Some(SessionStart::Fork("abc".into())));
        options.model = Some("haiku".into());
        options.extra_args = vec!["--strict-mcp-config".into()];
        let args = options.args();
        assert_eq!(&args[..BASE_ARGS.len()], BASE_ARGS);
        assert_eq!(
            &args[BASE_ARGS.len()..],
            [
                "--model",
                "haiku",
                "--strict-mcp-config",
                "--resume",
                "abc",
                "--fork-session"
            ]
        );
        options.session = None;
        options.permission_mode = Some("plan".into());
        assert!(args_tail(&options).ends_with(&[
            "--permission-mode".into(),
            "plan".into(),
            "--strict-mcp-config".into()
        ]));
    }

    fn args_tail(options: &SpawnOptions) -> Vec<String> {
        options.args()[BASE_ARGS.len()..].to_vec()
    }

    #[test]
    fn a_fork_can_name_its_new_session() {
        let options = SpawnOptions::new(
            ".",
            Some(SessionStart::ForkAs {
                from: "old".into(),
                id: "new".into(),
            }),
        );
        assert_eq!(
            args_tail(&options),
            ["--resume", "old", "--fork-session", "--session-id", "new"]
        );
    }

    #[test]
    fn new_sessions_get_distinct_uuids() {
        let (SessionStart::New(a), SessionStart::New(b)) =
            (SessionStart::new_session(), SessionStart::new_session())
        else {
            panic!()
        };
        assert_ne!(a, b);
        assert!(uuid::Uuid::parse_str(&a).is_ok());
    }

    #[test]
    fn decode_skips_blank_lines_and_flags_bad_bytes() {
        assert_eq!(decode(b""), None);
        assert_eq!(decode(b"  \r"), None);
        assert!(matches!(
            decode(b"{\"type\":\"result\"}\r"),
            Some((Event::Result(_), 0))
        ));
        let Some((Event::NotJson { error, .. }, 0)) = decode(b"{\"type\":\"x\xff\"}") else {
            panic!()
        };
        assert!(error.starts_with("not UTF-8"));
    }
}
