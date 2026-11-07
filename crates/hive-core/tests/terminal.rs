//! The projects' terminals on a real shell: PowerShell on Windows (without the user's profile)
//! and `sh` elsewhere, so these run on Linux CI too, and on Windows each other shell found (item
//! 243: Git Bash, Command Prompt). Never the Claude CLI.
//!
//! The console program a terminal runs is this test binary again, filtered to [`role`] with a
//! role named after `--skip` (libtest takes any number of skip filters, and these match no
//! test): a sleeper that appends to a heartbeat file until it is ended, and a host that starts a
//! terminal running a sleeper and is then killed, as Hive could be.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use hive_core::terminal::{self, Shell, Size, TermId, TerminalInfo, TerminalState, Terminals};

const SIZE: Size = Size {
    cols: 160,
    rows: 40,
};
/// PowerShell can take seconds to start on a busy machine.
const START: Duration = Duration::from_secs(30);
/// The question ConPTY asks the terminal when it starts (where the cursor is), and an answer.
const CURSOR_ASKED: &[u8] = b"\x1b[6n";
const CURSOR_AT: &[u8] = b"\x1b[1;1R";

/// Not a check on its own: with no role among the arguments it does nothing.
#[test]
fn role() {
    let args: Vec<String> = std::env::args().collect();
    let value = |key: &str| {
        args.iter()
            .find_map(|a| a.strip_prefix(&format!("hive-{key}=")).map(str::to_owned))
    };
    match value("role").as_deref() {
        Some("sleeper") => {
            let beat = PathBuf::from(value("heartbeat").expect("a sleeper needs a heartbeat"));
            for _ in 0..600 {
                use std::io::Write;
                let mut file = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&beat)
                    .unwrap();
                file.write_all(b".").unwrap();
                drop(file);
                thread::sleep(Duration::from_millis(100));
            }
        }
        Some("host") => {
            let beat = PathBuf::from(value("heartbeat").expect("a host needs a heartbeat"));
            let dir = PathBuf::from(value("dir").expect("a host needs a folder"));
            let (terms, _states) = terminals();
            let mut out = start(&terms, "host", &dir);
            terms.write("host", sleeper_line(&beat).as_bytes()).unwrap();
            out.wait(&terms, |_| grew(&beat), START);
            assert!(grew(&beat), "the host's sleeper never started");
            println!("host ready");
            thread::sleep(Duration::from_secs(60));
        }
        _ => {}
    }
}

/// The shell for these tests: the default one, without a PowerShell profile.
fn test_shell() -> Shell {
    let mut shell = hive_platform::default_shell();
    let stem = shell
        .program
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase());
    if matches!(stem.as_deref(), Some("pwsh" | "powershell")) {
        shell.args.push("-NoProfile".into());
    }
    shell
}

fn terminals() -> (Arc<Terminals>, Receiver<TerminalInfo>) {
    let (tx, rx) = mpsc::channel();
    let on_state = Arc::new(move |info: TerminalInfo| {
        let _ = tx.send(info);
    });
    (Arc::new(Terminals::new(test_shell(), on_state)), rx)
}

/// A terminal's output so far, read from its sink's channel.
struct Seen {
    chunks: Receiver<Vec<u8>>,
    bytes: Vec<u8>,
    answered: usize,
    id: TermId,
}

impl Seen {
    /// Reads output until `done` holds of it or `within` passes, answering ConPTY's cursor
    /// question each time it is asked, as xterm.js does. Returns whether `done` held.
    fn wait(&mut self, terms: &Terminals, done: impl Fn(&[u8]) -> bool, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        loop {
            self.answer(terms);
            if done(&self.bytes) {
                return true;
            }
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            match self
                .chunks
                .recv_timeout(left.min(Duration::from_millis(100)))
            {
                Ok(chunk) => self.bytes.extend(chunk),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return done(&self.bytes),
            }
        }
    }

    fn wait_for(&mut self, terms: &Terminals, text: &str) -> bool {
        self.wait(terms, |b| contains(b, text.as_bytes()), START)
    }

    fn answer(&mut self, terms: &Terminals) {
        let asked = count(&self.bytes, CURSOR_ASKED);
        while self.answered < asked {
            let _ = terms.write(&self.id, CURSOR_AT);
            self.answered += 1;
        }
    }

    /// Everything the sink has been given so far.
    fn drain(&mut self) -> &[u8] {
        while let Ok(chunk) = self.chunks.try_recv() {
            self.bytes.extend(chunk);
        }
        &self.bytes
    }
}

fn start(terms: &Terminals, id: impl Into<TermId>, cwd: &Path) -> Seen {
    let id = id.into();
    let (tx, rx) = mpsc::channel();
    terms
        .start(
            &id,
            cwd,
            SIZE,
            Box::new(move |b: &[u8]| {
                let _ = tx.send(b.to_vec());
            }),
        )
        .unwrap();
    Seen {
        chunks: rx,
        bytes: Vec::new(),
        answered: 0,
        id,
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn count(haystack: &[u8], needle: &[u8]) -> usize {
    haystack
        .windows(needle.len())
        .filter(|w| *w == needle)
        .count()
}

/// A fresh folder for one test, named so its name shows in a path the shell prints; removed
/// when the test is done with it (review R13).
fn folder(tag: &str) -> Folder {
    let dir = std::env::temp_dir().join(format!("hive-term-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Folder(dir)
}

struct Folder(PathBuf);

impl std::ops::Deref for Folder {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // A program still ending may hold a file in it for a moment; a folder left then is
        // left, not a failure.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A line that prints `hive-<word>` when the shell runs it (PowerShell and `sh` both join
/// `hive""-<word>` into one word); the typed line itself, echoed back, does not contain it.
fn say(word: &str) -> String {
    format!("echo hive\"\"-{word}\r")
}

/// The line that runs a sleeper beating into `beat`. Both shells run a program named by a bare
/// path, which must hold no spaces.
fn sleeper_line(beat: &Path) -> String {
    let exe = std::env::current_exe().unwrap();
    for path in [exe.as_path(), beat] {
        assert!(
            !path.to_string_lossy().contains(char::is_whitespace),
            "this test needs paths without spaces: {}",
            path.display()
        );
    }
    format!(
        "{} role --exact --nocapture --skip hive-role=sleeper --skip hive-heartbeat={}\r",
        exe.display(),
        beat.display()
    )
}

fn beat_len(beat: &Path) -> u64 {
    std::fs::metadata(beat).map(|m| m.len()).unwrap_or(0)
}

/// Whether the heartbeat file has begun.
fn grew(beat: &Path) -> bool {
    beat_len(beat) > 0
}

/// Whether the heartbeat stops (no growth over a whole second) within `within`.
fn stops(beat: &Path, within: Duration) -> bool {
    let deadline = Instant::now() + within;
    while Instant::now() < deadline {
        let before = beat_len(beat);
        thread::sleep(Duration::from_secs(1));
        if beat_len(beat) == before {
            return true;
        }
    }
    false
}

fn ended(
    states: &Receiver<TerminalInfo>,
    project: &str,
    within: Duration,
) -> Option<TerminalState> {
    let deadline = Instant::now() + within;
    loop {
        let left = deadline.checked_duration_since(Instant::now())?;
        let info = states.recv_timeout(left).ok()?;
        if info.project == project && info.state != TerminalState::Running {
            return Some(info.state);
        }
    }
}

#[test]
fn typed_input_reaches_the_shell_and_its_output_the_sink() {
    let (terms, states) = terminals();
    let dir = folder("echo");
    let mut out = start(&terms, "p", &dir);
    assert_eq!(
        states.recv_timeout(START).unwrap().state,
        TerminalState::Running
    );

    terms.write("p", say("ok").as_bytes()).unwrap();

    assert!(
        out.wait_for(&terms, "hive-ok"),
        "{}",
        String::from_utf8_lossy(out.drain())
    );
    terms.end("p").unwrap();
}

#[test]
fn the_shell_runs_in_the_projects_folder() {
    let (terms, _states) = terminals();
    let dir = folder("cwd");
    let mut out = start(&terms, "p", &dir);

    terms.write("p", b"pwd\r").unwrap();

    let name = dir.file_name().unwrap().to_string_lossy().into_owned();
    // The typed line does not hold the folder's name; the shell's prompt (PowerShell's) or its
    // answer to `pwd` does.
    assert!(
        out.wait_for(&terms, &name),
        "{}",
        String::from_utf8_lossy(out.drain())
    );
    terms.end("p").unwrap();
}

#[test]
fn the_exit_code_is_reported_after_the_last_output() {
    let (terms, states) = terminals();
    let dir = folder("exit");
    let mut out = start(&terms, "p", &dir);
    assert!(out.wait(&terms, |b| !b.is_empty(), START));

    terms.write("p", b"echo hive\"\"-bye; exit 3\r").unwrap();

    assert_eq!(
        ended(&states, "p", START),
        Some(TerminalState::Exited { code: Some(3) })
    );
    assert!(
        contains(out.drain(), b"hive-bye"),
        "the output before the end was lost"
    );
    let listed = terms.list();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].state, TerminalState::Exited { code: Some(3) });
    assert!(
        terms.write("p", b"echo late\r").is_err(),
        "an ended terminal took input"
    );
}

#[test]
fn a_second_start_is_refused_while_one_runs_and_an_ended_one_restarts() {
    let (terms, states) = terminals();
    let dir = folder("restart");
    let before = terminal::started();
    let mut out = start(&terms, "p", &dir);

    let again = terms.start("p", &dir, SIZE, Box::new(|_: &[u8]| {}));
    assert_eq!(again.unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
    assert!(out.wait(&terms, |b| !b.is_empty(), START));
    terms.end("p").unwrap();
    assert!(ended(&states, "p", START).is_some());

    let mut restarted = start(&terms, "p", &dir);
    terms.write("p", say("again").as_bytes()).unwrap();

    assert!(restarted.wait_for(&terms, "hive-again"));
    // Other tests start terminals at the same time, so this run's two are a lower bound.
    assert!(terminal::started() >= before + 2);
    terms.end("p").unwrap();
}

#[test]
fn a_project_without_a_terminal_is_not_found() {
    let (terms, _states) = terminals();

    for result in [
        terms.write("none", b"x"),
        terms.end("none"),
        terms.resize("none", SIZE),
        terms.attach("none", Box::new(|_: &[u8]| {})).map(|_| ()),
    ] {
        assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::NotFound);
    }
}

#[test]
fn a_resize_to_nothing_is_taken_as_the_smallest_size() {
    let (terms, _states) = terminals();
    let dir = folder("resize");
    let mut out = start(&terms, "p", &dir);
    assert!(out.wait(&terms, |b| !b.is_empty(), START));

    terms.resize("p", Size { cols: 0, rows: 0 }).unwrap();
    terms.resize("p", SIZE).unwrap();
    terms.write("p", say("sized").as_bytes()).unwrap();

    assert!(out.wait_for(&terms, "hive-sized"));
    terms.end("p").unwrap();
}

#[test]
fn attaching_replays_the_kept_output_and_moves_new_output() {
    let (terms, _states) = terminals();
    let dir = folder("attach");
    let mut first = start(&terms, "p", &dir);
    terms.write("p", say("before").as_bytes()).unwrap();
    assert!(first.wait_for(&terms, "hive-before"));

    let (tx, rx) = mpsc::channel();
    terms
        .attach(
            "p",
            Box::new(move |b: &[u8]| {
                let _ = tx.send(b.to_vec());
            }),
        )
        .unwrap();
    let mut second = Seen {
        chunks: rx,
        bytes: Vec::new(),
        answered: count(&first.bytes, CURSOR_ASKED),
        id: "p".into(),
    };
    terms.write("p", say("after").as_bytes()).unwrap();

    assert!(second.wait_for(&terms, "hive-after"));
    assert!(
        contains(&second.bytes, b"hive-before"),
        "the kept output was not replayed"
    );
    assert!(
        !contains(first.drain(), b"hive-after"),
        "the first sink still took output"
    );
    terms.end("p").unwrap();
}

#[test]
fn an_idle_shell_runs_no_command() {
    let (terms, _states) = terminals();
    let dir = folder("idle");
    let mut out = start(&terms, "p", &dir);
    terms.write("p", say("idle").as_bytes()).unwrap();
    assert!(out.wait_for(&terms, "hive-idle"));
    // The echo's own prompt follows it; give the shell a moment to settle at it.
    thread::sleep(Duration::from_millis(500));

    assert_eq!(terms.running_commands(), Vec::<String>::new());
    terms.end("p").unwrap();
}

#[test]
fn ending_a_terminal_ends_the_console_program_running_in_it() {
    let (terms, states) = terminals();
    let dir = folder("end");
    let beat = dir.join("beat");
    let mut out = start(&terms, "p", &dir);
    terms.write("p", sleeper_line(&beat).as_bytes()).unwrap();
    assert!(
        out.wait(&terms, |_| grew(&beat), START),
        "the sleeper never started: {}",
        String::from_utf8_lossy(out.drain())
    );
    // Off Windows a shell's processes cannot be read, and no terminal counts as busy.
    if hive_platform::console_programs(std::process::id()).is_ok() {
        assert_eq!(terms.running_commands(), vec!["p".to_owned()]);
    }

    terms.end("p").unwrap();

    assert!(
        ended(&states, "p", START).is_some(),
        "the shell did not end"
    );
    assert!(
        stops(&beat, Duration::from_secs(15)),
        "the sleeper outlived its terminal"
    );
    assert_eq!(terms.running_commands(), Vec::<String>::new());
}

#[test]
fn a_killed_host_takes_its_terminals_programs_with_it() {
    let dir = folder("host");
    let beat = dir.join("beat");
    let mut host = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "role",
            "--exact",
            "--nocapture",
            "--skip",
            "hive-role=host",
            "--skip",
        ])
        .arg(format!("hive-heartbeat={}", beat.display()))
        .arg("--skip")
        .arg(format!("hive-dir={}", dir.display()))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let stdout = host.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        use std::io::BufRead;
        for line in std::io::BufReader::new(stdout)
            .lines()
            .map_while(Result::ok)
        {
            let _ = tx.send(line);
        }
    });
    let ready = Instant::now() + START * 2;
    while !rx
        .recv_timeout(Duration::from_millis(200))
        .is_ok_and(|l| l.contains("host ready"))
    {
        assert!(
            Instant::now() < ready,
            "the host never got its sleeper going"
        );
    }
    assert!(grew(&beat));

    host.kill().unwrap();
    host.wait().unwrap();

    assert!(
        stops(&beat, Duration::from_secs(15)),
        "the sleeper outlived its host"
    );
}

/// Review R4 (Phase 7a): End returns once the shell has ended, so what it answers is what
/// happened; it no longer returns at once whatever the kill did.
#[test]
fn r4_end_returns_once_the_terminal_has_ended() {
    let (terms, _states) = terminals();
    let dir = folder("r4");
    let mut out = start(&terms, "p", &dir);
    assert!(out.wait(&terms, |b| !b.is_empty(), START));

    terms.end("p").unwrap();

    assert_ne!(terms.list()[0].state, TerminalState::Running);
}

/// Item 152 and deferred 7b.15 items 4 and 5: a line left unsent at the prompt must not run on
/// with Run's line. Measured 2026-11-02: Esc in one write with the line does not clear it, since
/// the console reads the pair as Alt and a key, and the held line then runs; on its own it does.
#[test]
fn run_clears_a_line_left_at_the_prompt() {
    // Off Windows a shell's processes cannot be read, so Run presses no Esc there.
    if hive_platform::console_programs(std::process::id()).is_err() {
        return;
    }
    let (terms, _states) = terminals();
    let dir = folder("run-clears");
    let mut out = start(&terms, "p", &dir);
    terms.write("p", say("ready").as_bytes()).unwrap();
    assert!(out.wait_for(&terms, "hive-ready"));
    thread::sleep(Duration::from_millis(500));
    terms.write("p", b"echo hive\"\"-held").unwrap();
    thread::sleep(Duration::from_millis(500));

    terms.run("p", say("ran").as_bytes()).unwrap();

    assert!(out.wait_for(&terms, "hive-ran"), "Run's line did not run");
    thread::sleep(Duration::from_millis(500));
    assert!(
        !contains(out.drain(), b"hive-held"),
        "the line left at the prompt ran"
    );
    terms.end("p").unwrap();
}

/// Run with no Enter: the line is typed and waits at the prompt, and a second Run replaces it.
#[test]
fn a_run_with_no_enter_is_replaced_by_the_next() {
    if hive_platform::console_programs(std::process::id()).is_err() {
        return;
    }
    let (terms, _states) = terminals();
    let dir = folder("run-twice");
    let mut out = start(&terms, "p", &dir);
    terms.write("p", say("ready").as_bytes()).unwrap();
    assert!(out.wait_for(&terms, "hive-ready"));
    thread::sleep(Duration::from_millis(500));

    terms.run("p", b"echo hive\"\"-first").unwrap();
    thread::sleep(Duration::from_millis(500));
    terms.run("p", say("second").as_bytes()).unwrap();

    assert!(
        out.wait_for(&terms, "hive-second"),
        "the second Run did not run"
    );
    thread::sleep(Duration::from_millis(500));
    assert!(
        !contains(out.drain(), b"hive-first"),
        "the first Run ran on"
    );
    terms.end("p").unwrap();
}

/// Item 233: a project's tabs are terminals of their own, side by side.
#[test]
fn a_projects_tabs_run_shells_of_their_own() {
    let (terms, _states) = terminals();
    let dir = folder("tabs");
    let mut first = start(&terms, ("p", 0), &dir);
    let mut second = start(&terms, ("p", 1), &dir);
    terms.write(("p", 1), say("second").as_bytes()).unwrap();
    assert!(second.wait_for(&terms, "hive-second"));
    terms.write("p", say("first").as_bytes()).unwrap();
    assert!(first.wait_for(&terms, "hive-first"));
    assert!(
        !contains(second.drain(), b"hive-first"),
        "one tab's output reached the other"
    );
    let tabs: Vec<(String, u32)> = terms
        .list()
        .into_iter()
        .map(|i| (i.project, i.tab))
        .collect();
    assert_eq!(tabs, [("p".to_owned(), 0), ("p".to_owned(), 1)]);

    // Closing a tab ends its shell and forgets it; the other runs on.
    terms.close(("p", 1)).unwrap();
    let tabs: Vec<u32> = terms.list().into_iter().map(|i| i.tab).collect();
    assert_eq!(tabs, [0]);
    assert!(terms.write(("p", 1), b"x").is_err());
    terms.write("p", say("still").as_bytes()).unwrap();
    assert!(first.wait_for(&terms, "hive-still"));
    // Closing one not known does nothing.
    terms.close(("p", 7)).unwrap();
    terms.close("p").unwrap();
    assert!(terms.list().is_empty());
}

/// Item 233: a tab's close asks only while its shell runs a command; a quit names the project
/// once however many of its tabs do.
#[test]
fn a_tab_runs_a_command_only_with_a_program_below_its_shell() {
    let (terms, _states) = terminals();
    let dir = folder("tab-busy");
    let beat = dir.join("beat");
    let mut idle = start(&terms, ("p", 0), &dir);
    let mut busy = start(&terms, ("p", 1), &dir);
    terms.write("p", say("idle").as_bytes()).unwrap();
    assert!(idle.wait_for(&terms, "hive-idle"));
    terms
        .write(("p", 1), sleeper_line(&beat).as_bytes())
        .unwrap();
    assert!(
        busy.wait(&terms, |_| grew(&beat), START),
        "the sleeper never started"
    );
    thread::sleep(Duration::from_millis(500));
    // Off Windows a shell's processes cannot be read, and no terminal counts as busy.
    if hive_platform::console_programs(std::process::id()).is_ok() {
        assert!(terms.runs_command(("p", 1)));
        assert!(!terms.runs_command("p"));
        assert_eq!(terms.running_commands(), vec!["p".to_owned()]);
    }
    assert!(!terms.runs_command(("p", 9)));
    terms.close(("p", 1)).unwrap();
    assert!(!terms.runs_command(("p", 1)));
    terms.end("p").unwrap();
}

/// Item 243: each shell found runs in a tab of its own, and Run clears a line left at its prompt
/// with its own keys (Esc for PowerShell and Command Prompt, Ctrl+E and Ctrl+U for bash).
#[test]
fn run_clears_a_line_left_at_the_prompt_in_every_shell_found() {
    if hive_platform::console_programs(std::process::id()).is_err() {
        return;
    }
    let mut shells = hive_platform::shells();
    for shell in &mut shells {
        if matches!(shell.id.as_str(), "pwsh" | "powershell") {
            shell.args.push("-NoProfile".into());
        }
        if shell.id == "bash" {
            // Without the user's own bash profile, as PowerShell runs without theirs.
            shell.args = vec!["--noprofile".into(), "--norc".into(), "-i".into()];
        }
    }
    let ids: Vec<String> = shells.iter().map(|s| s.id.clone()).collect();
    let (tx, _rx) = mpsc::channel();
    let terms = Arc::new(Terminals::with_shells(
        shells,
        Arc::new(move |info: TerminalInfo| {
            let _ = tx.send(info);
        }),
    ));
    let dir = folder("every-shell");
    for (tab, id) in ids.iter().enumerate() {
        let tab = tab as u32;
        // A word Command Prompt prints joined with `^`, and the others with `""`; the line typed,
        // echoed back, holds neither joined.
        let say = |word: &str| {
            if id == "cmd" {
                format!("echo hive^-{word}\r")
            } else {
                format!("echo hive\"\"-{word}\r")
            }
        };
        let (out_tx, out_rx) = mpsc::channel();
        terms
            .start_in(
                ("p", tab),
                Some(id),
                &dir,
                SIZE,
                Box::new(move |b: &[u8]| {
                    let _ = out_tx.send(b.to_vec());
                }),
            )
            .unwrap();
        let info = terms.list().into_iter().find(|t| t.tab == tab).unwrap();
        assert_eq!(&info.shell_id, id);
        let mut out = Seen {
            chunks: out_rx,
            bytes: Vec::new(),
            answered: 0,
            id: TermId::from(("p", tab)),
        };
        terms.write(("p", tab), say("ready").as_bytes()).unwrap();
        assert!(out.wait_for(&terms, "hive-ready"), "{id} did not start");
        thread::sleep(Duration::from_millis(500));
        let held = say("held");
        terms.write(("p", tab), held.trim_end().as_bytes()).unwrap();
        thread::sleep(Duration::from_millis(500));

        terms.run(("p", tab), say("ran").as_bytes()).unwrap();

        assert!(
            out.wait_for(&terms, "hive-ran"),
            "{id}: Run's line did not run"
        );
        thread::sleep(Duration::from_millis(500));
        assert!(
            !contains(out.drain(), b"hive-held"),
            "{id}: the line left at the prompt ran"
        );
        terms.end(("p", tab)).unwrap();
    }
    assert!(
        terms
            .start_in(
                "q",
                Some("no-such-shell"),
                &dir,
                SIZE,
                Box::new(|_: &[u8]| {})
            )
            .is_err(),
        "a shell not found is refused"
    );
}
