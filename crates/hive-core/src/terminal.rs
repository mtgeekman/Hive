//! The built-in terminal (Phase 7): one shell per project on a pseudoconsole (ConPTY on
//! Windows, through `portable-pty`). A terminal starts only when the user asks for one and ends
//! when its shell exits, when the user ends it, or when Hive exits; a view switch never starts or
//! stops one (pillar 2).
//!
//! Ending a terminal closes its console, and closing a console ends every console program
//! attached to it, as Windows Terminal does; a GUI program started from it keeps running. There
//! is no Job Object around a terminal (decided at the Phase 7 open: a job would also end GUI
//! programs started from the shell, and refuse to start a program that asks to leave it). When
//! Hive exits, even by a crash, its end of each console closes the same way.
//!
//! Output goes to the terminal's sink as it is read, and the last [`REPLAY_BYTES`] are kept, so a
//! UI that attaches again (after a reload) can replay them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use hive_protocol::child_env;
use parking_lot::Mutex;
use portable_pty::{Child, ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::Serialize;
use ts_rs::TS;

pub use hive_platform::Shell;

/// How much of a terminal's latest output is kept for a UI that attaches again.
pub const REPLAY_BYTES: usize = 256 * 1024;
/// How far past the cut a kept stream looks for a line end to start at, so a replay does not
/// begin inside an escape sequence or a character.
const REPLAY_ALIGN: usize = 4 * 1024;
/// The reader's buffer.
const READ_BYTES: usize = 64 * 1024;
/// How long a shell's end waits for the last of its output. On Windows the reader ends as soon as
/// the console closes; elsewhere a background program can hold the terminal open after the shell
/// exits, and the end is reported anyway.
const OUTPUT_GRACE: Duration = Duration::from_secs(2);
/// The largest side a terminal is given; a console's size is a 16-bit signed number.
const MAX_SIDE: u16 = 4096;
/// How long End waits for the shell to have ended: past the output grace, as the end is
/// reported only after it.
const END_WAIT: Duration = Duration::from_secs(5);
/// How often End looks.
const END_POLL: Duration = Duration::from_millis(10);

/// Receives a terminal's output as it is read, one call at a time.
pub type Sink = Box<dyn FnMut(&[u8]) + Send>;
/// Told whenever a terminal starts or ends.
pub type OnState = Arc<dyn Fn(TerminalInfo) + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TerminalInfo {
    /// The project's key ([`crate::index::Project::key`]).
    pub project: String,
    /// The shell's program name, without its folder (`pwsh.exe`).
    pub shell: String,
    pub state: TerminalState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TerminalState {
    Running,
    /// The shell ended; `code` is its exit code when one was read.
    Exited {
        code: Option<u32>,
    },
}

/// A terminal's size in character cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

impl Size {
    /// Each side between 1 and [`MAX_SIDE`]: a hidden xterm measures zero.
    fn pty(self) -> PtySize {
        PtySize {
            rows: self.rows.clamp(1, MAX_SIDE),
            cols: self.cols.clamp(1, MAX_SIDE),
            pixel_width: 0,
            pixel_height: 0,
        }
    }
}

/// Between Run's Esc and its line. Measured 2026-11-02 on PowerShell: nothing between them fails
/// and 20 ms is enough; this leaves room for a busy machine, and a click cannot feel it.
const RUN_GAP: Duration = Duration::from_millis(50);

/// Every terminal [`Terminals::start`] has started this run: part of the pillar 2 spawn
/// counter.
static STARTED: AtomicU64 = AtomicU64::new(0);

/// How many terminal shells this run has started.
pub fn started() -> u64 {
    STARTED.load(Ordering::Relaxed)
}

/// The terminals of one Hive run, one per project at most.
pub struct Terminals {
    shell: Shell,
    on_state: OnState,
    terms: Mutex<HashMap<String, Arc<Term>>>,
    /// The projects whose terminal is on its way. A spawn takes tens of ms, which no other call
    /// should wait for (review R8), so it runs under no lock, and two starts of a project still
    /// make one shell by this.
    starting: Mutex<HashSet<String>>,
    /// Runs as a spawn begins, to hold one on its way.
    #[cfg(test)]
    before_spawn: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

/// A project's place in [`Terminals::starting`], given up however its start ends.
struct Starting<'a> {
    of: &'a Mutex<HashSet<String>>,
    project: &'a str,
}

impl Drop for Starting<'_> {
    fn drop(&mut self) {
        self.of.lock().remove(self.project);
    }
}

struct Term {
    info: Mutex<TerminalInfo>,
    /// The shell's process id, for the commands it runs.
    pid: Option<u32>,
    /// Gone once the shell has ended, which closes the console.
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    out: Mutex<Output>,
}

impl Terminals {
    pub fn new(shell: Shell, on_state: OnState) -> Self {
        Self {
            shell,
            on_state,
            terms: Mutex::new(HashMap::new()),
            starting: Mutex::new(HashSet::new()),
            #[cfg(test)]
            before_spawn: Mutex::new(None),
        }
    }

    /// Starts `project`'s terminal in `cwd`, its output going to `sink`. Refused while one runs or
    /// is on its way; a terminal that has ended is replaced (Restart).
    pub fn start(&self, project: &str, cwd: &Path, size: Size, sink: Sink) -> io::Result<()> {
        let already = || {
            io::Error::new(
                io::ErrorKind::AlreadyExists,
                "a terminal already runs in this project",
            )
        };
        // Its place first: a start that has finished put its terminal in `terms` before it gave
        // the place up, so one that gets the place sees that terminal.
        if !self.starting.lock().insert(project.to_owned()) {
            return Err(already());
        }
        let _place = Starting {
            of: &self.starting,
            project,
        };
        if self.terms.lock().get(project).is_some_and(|t| t.running()) {
            return Err(already());
        }
        let term = self.spawn(project, cwd, size, sink)?;
        self.terms.lock().insert(project.to_owned(), term.clone());
        // Told under the lock its end is set under, so a shell that ends at once is never
        // reported running after it was reported ended.
        let info = term.info.lock();
        (self.on_state)(info.clone());
        Ok(())
    }

    fn spawn(&self, project: &str, cwd: &Path, size: Size, sink: Sink) -> io::Result<Arc<Term>> {
        #[cfg(test)]
        {
            let hold = self.before_spawn.lock().take();
            if let Some(hold) = hold {
                hold();
            }
        }
        let pair = native_pty_system().openpty(size.pty()).map_err(other)?;
        let child = pair
            .slave
            .spawn_command(command(&self.shell, cwd, &child_env::host_vars()))
            .map_err(other)?;
        STARTED.fetch_add(1, Ordering::Relaxed);
        // The console stays open while the master holds it; the slave's copy is not needed.
        drop(pair.slave);
        let reader = pair.master.try_clone_reader().map_err(other)?;
        let writer = pair.master.take_writer().map_err(other)?;
        let term = Arc::new(Term {
            info: Mutex::new(TerminalInfo {
                project: project.to_owned(),
                shell: shell_name(&self.shell),
                state: TerminalState::Running,
            }),
            pid: child.process_id(),
            master: Mutex::new(Some(pair.master)),
            writer: Mutex::new(Some(writer)),
            killer: Mutex::new(child.clone_killer()),
            out: Mutex::new(Output {
                kept: VecDeque::new(),
                sink: Some(sink),
            }),
        });
        let (read_done, read_ended) = mpsc::channel();
        let read_term = term.clone();
        thread::Builder::new()
            .name("terminal-read".into())
            .spawn(move || {
                read(&read_term, reader);
                let _ = read_done.send(());
            })?;
        let (life_term, on_state) = (term.clone(), self.on_state.clone());
        thread::Builder::new()
            .name("terminal-life".into())
            .spawn(move || live(&life_term, child, &read_ended, &on_state))?;
        Ok(term)
    }

    /// Sends `project`'s terminal output, from what is kept onward, to `sink` instead; answers
    /// how many kept bytes it replayed first, so the UI can tell the replay from new output.
    pub fn attach(&self, project: &str, sink: Sink) -> io::Result<usize> {
        Ok(self.get(project)?.out.lock().attach(sink))
    }

    /// Types `data` into `project`'s terminal.
    pub fn write(&self, project: &str, data: &[u8]) -> io::Result<()> {
        let term = self.get(project)?;
        let mut writer = term.writer.lock();
        let writer = writer
            .as_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "the terminal has ended"))?;
        writer.write_all(data)?;
        writer.flush()
    }

    /// Types `data` for the user's Run: in place of a line left unsent at the prompt, which
    /// would run on with it, not after it. Esc clears PowerShell's prompt, and goes alone, a
    /// moment ahead, since the console reads Esc and a key in one write as Alt and that key
    /// (`RUN_GAP`). A program running in the terminal would take the Esc itself, so it goes only
    /// when the shell is known to run none (`clears`); a program has no prompt to clear.
    pub fn run(&self, project: &str, data: &[u8]) -> io::Result<()> {
        let pid = self.get(project)?.pid;
        if clears(pid.map(hive_platform::console_programs)) {
            self.write(project, b"\x1b")?;
            thread::sleep(RUN_GAP);
        }
        self.write(project, data)
    }

    pub fn resize(&self, project: &str, size: Size) -> io::Result<()> {
        let term = self.get(project)?;
        match term.master.lock().as_ref() {
            Some(master) => master.resize(size.pty()).map_err(other),
            None => Ok(()),
        }
    }

    /// Ends `project`'s terminal: its shell is killed and its console closes, which ends the
    /// console programs attached to it. Nothing to do once it has ended. Returns once the
    /// terminal has ended, or fails when it has not within `END_WAIT` (review R4): what the
    /// killer answers says nothing, since portable-pty 0.9.0's Windows killer reports a kill that
    /// worked as an error and one that failed as success (it tests `TerminateProcess`'s result
    /// the wrong way round), so the terminal's own state is the answer.
    pub fn end(&self, project: &str) -> io::Result<()> {
        let term = self.get(project)?;
        if !term.running() {
            return Ok(());
        }
        let _ = term.killer.lock().kill();
        let deadline = std::time::Instant::now() + END_WAIT;
        while term.running() {
            if std::time::Instant::now() > deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "the terminal's shell did not end",
                ));
            }
            thread::sleep(END_POLL);
        }
        Ok(())
    }

    /// Every terminal of this run, running or ended.
    pub fn list(&self) -> Vec<TerminalInfo> {
        let mut list: Vec<_> = self
            .terms
            .lock()
            .values()
            .map(|t| t.info.lock().clone())
            .collect();
        list.sort_by(|a, b| a.project.cmp(&b.project));
        list
    }

    /// The projects whose terminal runs a command: its shell has a console program below it, which
    /// ending the terminal would end; a GUI program it started keeps running, so it does not count
    /// (7b.13, item 107). A terminal whose processes cannot be read counts, so quitting asks rather
    /// than ending it unasked; off Windows, where they cannot be read at all, none counts.
    pub fn running_commands(&self) -> Vec<String> {
        let terms: Vec<_> = self.terms.lock().values().cloned().collect();
        let mut busy: Vec<_> = terms
            .iter()
            .filter(|t| t.running())
            .filter(|t| match t.pid.map(hive_platform::console_programs) {
                Some(Ok(below)) => !below.is_empty(),
                Some(Err(e)) => e.kind() != io::ErrorKind::Unsupported,
                None => false,
            })
            .map(|t| t.info.lock().project.clone())
            .collect();
        busy.sort();
        busy
    }

    fn get(&self, project: &str) -> io::Result<Arc<Term>> {
        self.terms
            .lock()
            .get(project)
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "this project has no terminal"))
    }
}

impl Term {
    fn running(&self) -> bool {
        self.info.lock().state == TerminalState::Running
    }
}

/// Whether Run presses Esc first: only with the shell's processes read and none below it. One
/// that cannot be read may be running a program, which the Esc would reach, and off Windows,
/// where none can be, the shell is not PowerShell, which is what Esc clears.
fn clears<T>(below: Option<io::Result<Vec<T>>>) -> bool {
    matches!(below, Some(Ok(programs)) if programs.is_empty())
}

/// The shell's command: Hive's environment minus `strip` (the Claude host's variables, as for
/// `claude` children), in `cwd`.
fn command(shell: &Shell, cwd: &Path, strip: &[std::ffi::OsString]) -> CommandBuilder {
    let mut cmd = CommandBuilder::new(&shell.program);
    cmd.args(&shell.args);
    cmd.cwd(cwd);
    for name in strip {
        cmd.env_remove(name);
    }
    cmd
}

fn shell_name(shell: &Shell) -> String {
    shell
        .program
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| shell.program.to_string_lossy().into_owned())
}

/// Reads the console until it closes.
fn read(term: &Term, mut reader: Box<dyn Read + Send>) {
    let mut buf = vec![0; READ_BYTES];
    loop {
        match reader.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => term.out.lock().push(&buf[..n]),
        }
    }
}

/// Waits for the shell to end, closes its console, and reports the end after the last output.
fn live(
    term: &Term,
    mut child: Box<dyn Child + Send + Sync>,
    read_ended: &mpsc::Receiver<()>,
    on_state: &OnState,
) {
    let code = child.wait().ok().map(|status| status.exit_code());
    // Either closes the console, which ends the console programs still attached to it: conhost
    // exits when its input pipe breaks, and closing the pseudoconsole ends it outright (measured:
    // with neither, a program left running outlives its terminal).
    term.writer.lock().take();
    term.master.lock().take();
    let _ = read_ended.recv_timeout(OUTPUT_GRACE);
    let info = {
        let mut info = term.info.lock();
        info.state = TerminalState::Exited { code };
        info.clone()
    };
    on_state(info);
}

fn other(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

/// A terminal's output: the latest bytes, kept for a replay, and where new ones go.
struct Output {
    kept: VecDeque<u8>,
    sink: Option<Sink>,
}

impl Output {
    fn push(&mut self, bytes: &[u8]) {
        self.kept.extend(bytes);
        if self.kept.len() > REPLAY_BYTES {
            let mut cut = self.kept.len() - REPLAY_BYTES;
            if let Some(line) = self
                .kept
                .range(cut..)
                .take(REPLAY_ALIGN)
                .position(|&b| b == b'\n')
            {
                cut += line + 1;
            }
            self.kept.drain(..cut);
        }
        if let Some(sink) = self.sink.as_mut() {
            sink(bytes);
        }
    }

    /// Replays what is kept to `sink`, which then takes new output; answers how much it replayed.
    fn attach(&mut self, mut sink: Sink) -> usize {
        let (a, b) = self.kept.as_slices();
        for part in [a, b] {
            if !part.is_empty() {
                sink(part);
            }
        }
        self.sink = Some(sink);
        self.kept.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::path::PathBuf;

    fn collecting() -> (Sink, Arc<Mutex<Vec<u8>>>) {
        let got = Arc::new(Mutex::new(Vec::new()));
        let into = got.clone();
        (
            Box::new(move |b: &[u8]| into.lock().extend_from_slice(b)),
            got,
        )
    }

    fn terms() -> Arc<Terminals> {
        Arc::new(Terminals::new(
            hive_platform::default_shell(),
            Arc::new(|_| {}),
        ))
    }

    fn start(terms: &Terminals, project: &str) -> io::Result<()> {
        let (sink, _) = collecting();
        let size = Size { cols: 80, rows: 24 };
        terms.start(project, &std::env::temp_dir(), size, sink)
    }

    /// Item 95, review R8: while a start is on its way no other call waits for it.
    #[test]
    fn run_presses_esc_only_with_no_program_known_to_run() {
        assert!(clears::<u32>(Some(Ok(vec![]))));
        assert!(!clears(Some(Ok(vec![1u32]))));
        assert!(!clears::<u32>(Some(Err(io::ErrorKind::Unsupported.into()))));
        assert!(!clears::<u32>(None));
    }

    #[test]
    fn a_start_on_its_way_holds_up_no_other_call() {
        let terms = terms();
        let (at_spawn, reached) = mpsc::channel();
        let (go, held) = mpsc::channel::<()>();
        *terms.before_spawn.lock() = Some(Box::new(move || {
            at_spawn.send(()).unwrap();
            let _ = held.recv();
        }));
        let first = {
            let terms = terms.clone();
            thread::spawn(move || start(&terms, "a"))
        };
        reached.recv_timeout(Duration::from_secs(10)).unwrap();

        // Each on a thread of its own: if the lock is held across the spawn it never comes back.
        let (said, heard) = mpsc::channel();
        {
            let (terms, said) = (terms.clone(), said.clone());
            thread::spawn(move || {
                let list = terms.list().len();
                let running = terms.running_commands().len();
                let other = start(&terms, "b").is_ok();
                let _ = said.send((list, running, other));
            });
        }
        let (list, running, other) = heard.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(
            (list, running),
            (0, 0),
            "the start on its way is not there yet"
        );
        assert!(other, "another project's terminal starts meanwhile");

        go.send(()).unwrap();
        first.join().unwrap().unwrap();
        terms.end("a").unwrap();
        terms.end("b").unwrap();
    }

    /// Item 95: nor is a second one made by a start that comes while the first is on its way.
    #[test]
    fn a_second_start_while_the_first_is_on_its_way_is_refused() {
        let terms = terms();
        let (at_spawn, reached) = mpsc::channel();
        let (go, held) = mpsc::channel::<()>();
        *terms.before_spawn.lock() = Some(Box::new(move || {
            at_spawn.send(()).unwrap();
            let _ = held.recv();
        }));
        let first = {
            let terms = terms.clone();
            thread::spawn(move || start(&terms, "a"))
        };
        reached.recv_timeout(Duration::from_secs(10)).unwrap();
        let second = start(&terms, "a").unwrap_err();
        assert_eq!(second.kind(), io::ErrorKind::AlreadyExists);
        go.send(()).unwrap();
        first.join().unwrap().unwrap();
        let third = start(&terms, "a").unwrap_err();
        assert_eq!(
            third.kind(),
            io::ErrorKind::AlreadyExists,
            "and it runs now"
        );
        assert_eq!(terms.list().len(), 1);
        terms.end("a").unwrap();
    }

    /// Item 95: starts at once from many threads make one shell.
    #[test]
    fn many_starts_at_once_make_one_shell() {
        let terms = terms();
        let gate = Arc::new(std::sync::Barrier::new(8));
        let runs: Vec<_> = (0..8)
            .map(|_| {
                let (terms, gate) = (terms.clone(), gate.clone());
                thread::spawn(move || {
                    gate.wait();
                    start(&terms, "a")
                })
            })
            .collect();
        let ends: Vec<_> = runs.into_iter().map(|r| r.join().unwrap()).collect();
        assert_eq!(ends.iter().filter(|e| e.is_ok()).count(), 1, "{ends:?}");
        for end in ends.iter().filter_map(|e| e.as_ref().err()) {
            assert_eq!(end.kind(), io::ErrorKind::AlreadyExists);
        }
        terms.end("a").unwrap();
    }

    /// Item 95: a start that fails gives up its place, so the next is not refused.
    #[test]
    fn a_failed_start_leaves_the_project_free() {
        let broken = Arc::new(Terminals::new(
            Shell {
                program: "no-such-shell-for-hive-tests".into(),
                args: Vec::new(),
            },
            Arc::new(|_| {}),
        ));
        let failed = start(&broken, "a").unwrap_err();
        assert_ne!(failed.kind(), io::ErrorKind::AlreadyExists);
        assert_ne!(
            start(&broken, "a").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists,
            "its place is free again"
        );
    }

    /// Item 95: a terminal that has ended is replaced, as Restart asks.
    #[test]
    fn an_ended_terminal_can_start_again_under_the_new_rule() {
        let terms = terms();
        start(&terms, "a").unwrap();
        terms.end("a").unwrap();
        start(&terms, "a").unwrap();
        terms.end("a").unwrap();
    }

    #[test]
    fn kept_output_is_the_latest_and_starts_after_a_line_end() {
        let mut out = Output {
            kept: VecDeque::new(),
            sink: None,
        };
        let line = [b'x'; 99]
            .iter()
            .copied()
            .chain(std::iter::once(b'\n'))
            .collect::<Vec<_>>();
        for _ in 0..3000 {
            out.push(&line);
        }
        out.push(b"last");

        assert!(out.kept.len() <= REPLAY_BYTES, "{}", out.kept.len());
        assert!(out.kept.len() > REPLAY_BYTES - 100, "{}", out.kept.len());
        assert_eq!(out.kept.front(), Some(&b'x'), "a replay starts on a line");
        assert!(out.kept.iter().rev().take(4).eq(b"tsal".iter()));
    }

    #[test]
    fn kept_output_with_no_line_end_near_the_cut_is_cut_exactly() {
        let mut out = Output {
            kept: VecDeque::new(),
            sink: None,
        };
        out.push(&vec![b'y'; REPLAY_BYTES + 10]);

        assert_eq!(out.kept.len(), REPLAY_BYTES);
    }

    #[test]
    fn attaching_replays_what_is_kept_then_takes_new_output() {
        let (first, first_got) = collecting();
        let mut out = Output {
            kept: VecDeque::new(),
            sink: Some(first),
        };
        out.push(b"one ");
        let (second, second_got) = collecting();

        assert_eq!(out.attach(second), 4);
        out.push(b"two");

        assert_eq!(&*first_got.lock(), b"one ");
        assert_eq!(&*second_got.lock(), b"one two");
    }

    #[test]
    fn a_size_of_zero_or_over_the_limit_is_kept_in_range() {
        let size = Size {
            cols: 0,
            rows: u16::MAX,
        }
        .pty();

        assert_eq!((size.cols, size.rows), (1, MAX_SIDE));
    }

    #[test]
    fn the_command_leaves_out_the_stripped_variables_and_runs_in_the_folder() {
        let shell = Shell {
            program: PathBuf::from("shell"),
            args: vec!["-a".into()],
        };
        let strip: Vec<OsString> = vec!["PATH".into()];

        let cmd = command(&shell, Path::new("work"), &strip);

        assert_eq!(cmd.get_env("PATH"), None);
        assert_eq!(
            cmd.get_cwd().map(OsString::as_os_str),
            Some(std::ffi::OsStr::new("work"))
        );
        assert_eq!(cmd.get_argv(), &vec![OsString::from("shell"), "-a".into()]);
    }
}
