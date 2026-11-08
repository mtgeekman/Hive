//! The built-in terminal (Phase 7): shells on a pseudoconsole (ConPTY on Windows, through
//! `portable-pty`), one per tab of a project's dock (item 233; a project had one before 7b.23), each
//! running a shell the user picked from those found (item 243; [`hive_platform::shells`]). A terminal starts only when the user asks for one and ends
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

pub use hive_platform::{ClearLine, Shell};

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

/// Which terminal: a project's, and which of its dock's tabs (item 233). A project's name alone
/// is its first tab, 0, the one terminal a project had before tabs.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TermId {
    pub project: String,
    pub tab: u32,
}

impl From<&str> for TermId {
    fn from(project: &str) -> Self {
        Self {
            project: project.to_owned(),
            tab: 0,
        }
    }
}

impl From<&String> for TermId {
    fn from(project: &String) -> Self {
        project.as_str().into()
    }
}

impl From<(&str, u32)> for TermId {
    fn from((project, tab): (&str, u32)) -> Self {
        Self {
            project: project.to_owned(),
            tab,
        }
    }
}

impl From<&TermId> for TermId {
    fn from(id: &TermId) -> Self {
        id.clone()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TerminalInfo {
    /// The project's key ([`crate::index::Project::key`]).
    pub project: String,
    /// Which of the project's tabs (item 233).
    pub tab: u32,
    /// The shell's program name, without its folder (`pwsh.exe`).
    pub shell: String,
    /// Which shell it is, as [`ShellChoice::id`] names it (item 243).
    pub shell_id: String,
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

/// A shell a tab can run, as the UI offers it (item 243).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ShellChoice {
    /// `pwsh`, `powershell`, `bash`, `cmd`, or `sh` off Windows.
    pub id: String,
    /// `PowerShell 7`, `Windows PowerShell`, `Git Bash`, `Command Prompt`.
    pub label: String,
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

/// Between Run's clearing keys and its line. Measured 2026-11-02 on PowerShell, where the keys are
/// Esc: nothing between them fails and 20 ms is enough; this leaves room for a busy machine, and a click cannot feel it.
const RUN_GAP: Duration = Duration::from_millis(50);

/// Every terminal [`Terminals::start`] has started this run: part of the pillar 2 spawn
/// counter.
static STARTED: AtomicU64 = AtomicU64::new(0);

/// How many terminal shells this run has started.
pub fn started() -> u64 {
    STARTED.load(Ordering::Relaxed)
}

/// The terminals of one Hive run, one per tab of a project at most.
pub struct Terminals {
    /// The shells found, the default first; never empty.
    shells: Vec<Shell>,
    on_state: OnState,
    terms: Mutex<HashMap<TermId, Arc<Term>>>,
    /// The terminals on their way. A spawn takes tens of ms, which no other call
    /// should wait for (review R8), so it runs under no lock, and two starts of a project still
    /// make one shell by this.
    starting: Mutex<HashSet<TermId>>,
    /// Runs as a spawn begins, to hold one on its way.
    #[cfg(test)]
    before_spawn: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// Runs in a close between ending the terminal and forgetting it.
    #[cfg(test)]
    before_forget: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// Runs in a close between finding the terminal and ending it.
    #[cfg(test)]
    before_close_end: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

/// A terminal's place in [`Terminals::starting`], given up however its start ends.
struct Starting<'a> {
    of: &'a Mutex<HashSet<TermId>>,
    id: &'a TermId,
}

impl Drop for Starting<'_> {
    fn drop(&mut self) {
        self.of.lock().remove(self.id);
    }
}

struct Term {
    info: Mutex<TerminalInfo>,
    /// The shell's process id, for the commands it runs.
    pid: Option<u32>,
    /// How its prompt drops a line left unsent, for Run.
    clear: ClearLine,
    /// Gone once the shell has ended, which closes the console.
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    out: Mutex<Output>,
}

impl Terminals {
    /// Terminals that all run `shell`.
    pub fn new(shell: Shell, on_state: OnState) -> Self {
        Self::with_shells(vec![shell], on_state)
    }

    /// Terminals that may run any of `shells`, the first by default (item 243). An empty list
    /// is taken as the platform's default shell alone.
    pub fn with_shells(mut shells: Vec<Shell>, on_state: OnState) -> Self {
        if shells.is_empty() {
            shells.push(hive_platform::default_shell());
        }
        Self {
            shells,
            on_state,
            terms: Mutex::new(HashMap::new()),
            starting: Mutex::new(HashSet::new()),
            #[cfg(test)]
            before_spawn: Mutex::new(None),
            #[cfg(test)]
            before_forget: Mutex::new(None),
            #[cfg(test)]
            before_close_end: Mutex::new(None),
        }
    }

    /// The shells a tab may run, the default first.
    pub fn shells(&self) -> Vec<ShellChoice> {
        self.shells
            .iter()
            .map(|s| ShellChoice {
                id: s.id.clone(),
                label: s.label.clone(),
            })
            .collect()
    }

    /// Starts terminal `id` in `cwd` with the default shell, its output going to `sink`.
    pub fn start(
        &self,
        id: impl Into<TermId>,
        cwd: &Path,
        size: Size,
        sink: Sink,
    ) -> io::Result<()> {
        self.start_in(id, None, cwd, size, sink)
    }

    /// Starts terminal `id` in `cwd` with the shell `shell` names, or the default with none, its
    /// output going to `sink`. Refused while it runs or is on its way, and for a shell not found
    /// on this machine; one that has ended is replaced (Restart).
    pub fn start_in(
        &self,
        id: impl Into<TermId>,
        shell: Option<&str>,
        cwd: &Path,
        size: Size,
        sink: Sink,
    ) -> io::Result<()> {
        let id = id.into();
        let shell = match shell {
            None => &self.shells[0],
            Some(name) => self.shells.iter().find(|s| s.id == name).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("the shell {name} is not on this machine"),
                )
            })?,
        };
        let already = || io::Error::new(io::ErrorKind::AlreadyExists, "this terminal already runs");
        // Its place first: a start that has finished put its terminal in `terms` before it gave
        // the place up, so one that gets the place sees that terminal.
        if !self.starting.lock().insert(id.clone()) {
            return Err(already());
        }
        let _place = Starting {
            of: &self.starting,
            id: &id,
        };
        if self.terms.lock().get(&id).is_some_and(|t| t.running()) {
            return Err(already());
        }
        let term = self.spawn(&id, shell, cwd, size, sink)?;
        self.terms.lock().insert(id.clone(), term.clone());
        // Told under the lock its end is set under, so a shell that ends at once is never
        // reported running after it was reported ended.
        let info = term.info.lock();
        (self.on_state)(info.clone());
        Ok(())
    }

    fn spawn(
        &self,
        id: &TermId,
        shell: &Shell,
        cwd: &Path,
        size: Size,
        sink: Sink,
    ) -> io::Result<Arc<Term>> {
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
            .spawn_command(command(shell, cwd, &child_env::host_vars()))
            .map_err(other)?;
        STARTED.fetch_add(1, Ordering::Relaxed);
        // The console stays open while the master holds it; the slave's copy is not needed.
        drop(pair.slave);
        let reader = pair.master.try_clone_reader().map_err(other)?;
        let writer = pair.master.take_writer().map_err(other)?;
        let term = Arc::new(Term {
            info: Mutex::new(TerminalInfo {
                project: id.project.clone(),
                tab: id.tab,
                shell: shell_name(shell),
                shell_id: shell.id.clone(),
                state: TerminalState::Running,
            }),
            pid: child.process_id(),
            clear: shell.clear,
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

    /// Sends terminal `id`'s output, from what is kept onward, to `sink` instead; answers how many
    /// kept bytes it replayed first, so the UI can tell the replay from new output.
    pub fn attach(&self, id: impl Into<TermId>, sink: Sink) -> io::Result<usize> {
        Ok(self.get(id)?.out.lock().attach(sink))
    }

    /// Types `data` into terminal `id`.
    pub fn write(&self, id: impl Into<TermId>, data: &[u8]) -> io::Result<()> {
        let term = self.get(id)?;
        let mut writer = term.writer.lock();
        let writer = writer
            .as_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "the terminal has ended"))?;
        writer.write_all(data)?;
        writer.flush()
    }

    /// Types `data` for the user's Run: in place of a line left unsent at the prompt, which
    /// would run on with it, not after it. The shell's own keys clear its prompt (Esc for
    /// PowerShell and Command Prompt, Ctrl+E and Ctrl+U for bash: [`ClearLine`]), and go alone, a
    /// moment ahead, since the console reads Esc and a key in one write as Alt and that key
    /// (`RUN_GAP`). A program running in the terminal would take the keys itself, so they go only
    /// when the shell is known to run none (`clears`); a program has no prompt to clear.
    pub fn run(&self, id: impl Into<TermId>, data: &[u8]) -> io::Result<()> {
        let id = id.into();
        let term = self.get(&id)?;
        if clears(term.pid.map(hive_platform::console_programs)) {
            self.write(&id, term.clear.bytes())?;
            thread::sleep(RUN_GAP);
        }
        self.write(&id, data)
    }

    pub fn resize(&self, id: impl Into<TermId>, size: Size) -> io::Result<()> {
        let term = self.get(id)?;
        match term.master.lock().as_ref() {
            Some(master) => master.resize(size.pty()).map_err(other),
            None => Ok(()),
        }
    }

    /// Ends terminal `id`: its shell is killed and its console closes, which ends the
    /// console programs attached to it. Nothing to do once it has ended. Returns once the
    /// terminal has ended, or fails when it has not within `END_WAIT` (review R4): what the
    /// killer answers says nothing, since portable-pty 0.9.0's Windows killer reports a kill that
    /// worked as an error and one that failed as success (it tests `TerminateProcess`'s result
    /// the wrong way round), so the terminal's own state is the answer.
    pub fn end(&self, id: impl Into<TermId>) -> io::Result<()> {
        end_term(&*self.get(id)?)
    }

    /// Closes tab `id`: ends its terminal as [`Self::end`] does, then forgets it, so it is no
    /// longer listed (item 233). Nothing to do for one not known.
    pub fn close(&self, id: impl Into<TermId>) -> io::Result<()> {
        let id = id.into();
        let Some(term) = self.terms.lock().get(&id).cloned() else {
            return Ok(());
        };
        #[cfg(test)]
        {
            let hold = self.before_close_end.lock().take();
            if let Some(hold) = hold {
                hold();
            }
        }
        end_term(&term)?;
        #[cfg(test)]
        {
            let hold = self.before_forget.lock().take();
            if let Some(hold) = hold {
                hold();
            }
        }
        // Only the terminal this close ended: a Restart of the tab meanwhile put a new one there,
        // whose shell runs and must stay listed (7b.23 review finding 4).
        let mut terms = self.terms.lock();
        if terms.get(&id).is_some_and(|now| Arc::ptr_eq(now, &term)) {
            terms.remove(&id);
        }
        Ok(())
    }

    /// Whether terminal `id` runs a command, which closing its tab would end: as
    /// [`Self::running_commands`] judges a terminal (item 233: the close asks only then). One not
    /// known, or ended, runs none.
    pub fn runs_command(&self, id: impl Into<TermId>) -> bool {
        let Some(term) = self.terms.lock().get(&id.into()).cloned() else {
            return false;
        };
        term.running() && busy(&term)
    }

    /// Every terminal of this run, running or ended.
    pub fn list(&self) -> Vec<TerminalInfo> {
        let mut list: Vec<_> = self
            .terms
            .lock()
            .values()
            .map(|t| t.info.lock().clone())
            .collect();
        list.sort_by(|a, b| (&a.project, a.tab).cmp(&(&b.project, b.tab)));
        list
    }

    /// The projects with a terminal that runs a command, each once: its shell has a console
    /// program below it, which ending the terminal would end; a GUI program it started keeps running, so it does not count
    /// (7b.13, item 107). A terminal whose processes cannot be read counts, so quitting asks rather
    /// than ending it unasked; off Windows, where they cannot be read at all, none counts.
    pub fn running_commands(&self) -> Vec<String> {
        let terms: Vec<_> = self.terms.lock().values().cloned().collect();
        let mut busy: Vec<_> = terms
            .iter()
            .filter(|t| t.running() && busy(t))
            .map(|t| t.info.lock().project.clone())
            .collect();
        busy.sort();
        busy.dedup();
        busy
    }

    fn get(&self, id: impl Into<TermId>) -> io::Result<Arc<Term>> {
        self.terms.lock().get(&id.into()).cloned().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "this project has no such terminal")
        })
    }
}

/// Whether a terminal's shell has a console program below it: one whose processes cannot be read
/// counts, so a close or a quit asks rather than ending it unasked; off Windows, where they cannot
/// be read at all, none counts.
fn busy(term: &Term) -> bool {
    match term.pid.map(hive_platform::console_programs) {
        Some(Ok(below)) => !below.is_empty(),
        Some(Err(e)) => e.kind() != io::ErrorKind::Unsupported,
        None => false,
    }
}

impl Term {
    fn running(&self) -> bool {
        self.info.lock().state == TerminalState::Running
    }
}

/// Ends `term` as [`Terminals::end`] says: the terminal found, not whatever holds its id by then
/// (7b.23 re-review RR4: a Restart may have put a new one there).
fn end_term(term: &Term) -> io::Result<()> {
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

/// Whether Run sends the shell's clearing keys first: only with the shell's processes read and
/// none below it. One that cannot be read may be running a program, which the keys would reach,
/// and off Windows, where none can be, the shell has no prompt Hive knows how to clear.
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
    for (name, value) in &shell.env {
        cmd.env(name, value);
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

    /// 7b.23 review finding 4: a Restart of the tab between a close's end and its forgetting is
    /// not forgotten with the old one: its shell stays listed, so End and the quit check see it.
    #[test]
    fn a_restart_during_a_close_is_not_forgotten() {
        let terms = terms();
        start(&terms, "a").unwrap();
        let again = terms.clone();
        *terms.before_forget.lock() = Some(Box::new(move || start(&again, "a").unwrap()));
        terms.close("a").unwrap();
        let listed: Vec<_> = terms
            .list()
            .into_iter()
            .map(|i| (i.project, i.state))
            .collect();
        assert_eq!(listed, [("a".to_owned(), TerminalState::Running)]);
        terms.end("a").unwrap();
    }

    /// 7b.23 re-review RR4: a Restart of an ended tab that lands as a close finds it is not ended
    /// by that close: the close ends the terminal it found, and the new one runs on, listed.
    #[test]
    fn a_restart_as_a_close_begins_is_not_ended_by_it() {
        let terms = terms();
        start(&terms, "a").unwrap();
        terms.end("a").unwrap();
        let again = terms.clone();
        *terms.before_close_end.lock() = Some(Box::new(move || start(&again, "a").unwrap()));
        terms.close("a").unwrap();
        let listed: Vec<_> = terms
            .list()
            .into_iter()
            .map(|i| (i.project, i.state))
            .collect();
        assert_eq!(listed, [("a".to_owned(), TerminalState::Running)]);
        terms.end("a").unwrap();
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
                ..hive_platform::default_shell()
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
            env: vec![("MSYSTEM".into(), "MINGW64".into())],
            ..hive_platform::default_shell()
        };
        let strip: Vec<OsString> = vec!["PATH".into()];

        let cmd = command(&shell, Path::new("work"), &strip);

        assert_eq!(cmd.get_env("PATH"), None);
        assert_eq!(
            cmd.get_cwd().map(OsString::as_os_str),
            Some(std::ffi::OsStr::new("work"))
        );
        assert_eq!(cmd.get_argv(), &vec![OsString::from("shell"), "-a".into()]);
        // The shell's own variables (Git Bash's, item 243).
        assert_eq!(
            cmd.get_env("MSYSTEM"),
            Some(std::ffi::OsStr::new("MINGW64"))
        );
    }
}
