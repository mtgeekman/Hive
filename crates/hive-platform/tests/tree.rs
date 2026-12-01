//! Process trees on Windows: a child that starts a grandchild, killed as one, and read as one
//! (`console_programs`, which the terminal's quit check uses).
//!
//! The processes are this test binary run again with `ROLE` set (see [`role`]): a parent that
//! starts a sleeper and prints its pid, and the sleeper.

#![cfg(windows)]

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use hive_platform::{ProcessTree, console_programs, prepare};

const ROLE: &str = "HIVE_PLATFORM_TREE_ROLE";
const SLEEP: Duration = Duration::from_secs(60);

/// Not a check on its own: with `ROLE` unset it does nothing. The tests run this binary again
/// filtered to this test with `ROLE` set, to act as one process of the tree.
#[test]
fn role() {
    match std::env::var(ROLE).as_deref() {
        Ok("parent") => {
            let mut sleeper = harness_command()
                .env(ROLE, "sleeper")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let mut out = std::io::stdout();
            writeln!(out, "sleeper {}", sleeper.id()).unwrap();
            out.flush().unwrap();
            sleeper.wait().unwrap();
        }
        Ok("sleeper") => thread::sleep(SLEEP),
        _ => {}
    }
}

/// This binary, filtered to [`role`].
fn harness_command() -> Command {
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args(["role", "--exact", "--nocapture", "--test-threads=1"]);
    cmd
}

/// Spawns a prepared parent, so it is suspended until adopted; returns it and its stdout
/// lines.
fn spawn_parent() -> (Child, Receiver<String>) {
    let mut cmd = harness_command();
    cmd.env(ROLE, "parent")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    prepare(&mut cmd);
    let mut child = cmd.spawn().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    (child, rx)
}

/// The sleeper's pid once the parent prints it, or `None` if it does not within `within`.
fn sleeper_pid(lines: &Receiver<String>, within: Duration) -> Option<u32> {
    let deadline = Instant::now() + within;
    loop {
        let left = deadline.checked_duration_since(Instant::now())?;
        let line = lines.recv_timeout(left).ok()?;
        // The harness prints "test role ... " on the same line first.
        if let Some((_, pid)) = line.split_once("sleeper ") {
            return pid.trim().parse().ok();
        }
    }
}

/// Whether process `pid` is gone within `within`.
#[allow(unsafe_code)]
fn exits_within(pid: u32, within: Duration) -> bool {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::{ERROR_INVALID_PARAMETER, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };

    // SAFETY: opening a process by id takes no pointers.
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        // No such process any more; anything else (access denied) is not proof it exited.
        return std::io::Error::last_os_error().raw_os_error()
            == Some(ERROR_INVALID_PARAMETER as i32);
    }
    // SAFETY: the handle is open and this is its only owner.
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    let ms = within.as_millis() as u32;
    // SAFETY: the handle is open and was opened with PROCESS_SYNCHRONIZE.
    let waited = unsafe { WaitForSingleObject(handle.as_raw_handle(), ms) };
    waited == WAIT_OBJECT_0
}

#[test]
fn kill_ends_every_process_in_the_tree() {
    let (mut child, lines) = spawn_parent();
    let tree = ProcessTree::adopt(child.id()).unwrap();
    let sleeper = sleeper_pid(&lines, Duration::from_secs(20))
        .expect("the adopted child never started its own child");
    assert!(tree.contains(child.id()).unwrap());
    assert!(
        tree.contains(sleeper).unwrap(),
        "the grandchild is outside the tree"
    );

    tree.kill().unwrap();

    assert!(
        exits_within(sleeper, Duration::from_secs(10)),
        "the grandchild outlived the kill"
    );
    assert_eq!(child.wait().unwrap().code(), Some(1));
}

/// 7b.43: a tree let go ends nothing. Its processes run on, and are ended here by the test.
#[test]
fn a_released_tree_leaves_its_processes_running() {
    let (mut child, lines) = spawn_parent();
    let tree = ProcessTree::adopt(child.id()).unwrap();
    let sleeper = sleeper_pid(&lines, Duration::from_secs(20))
        .expect("the adopted child never started its own child");

    tree.release().unwrap();

    assert!(
        !exits_within(sleeper, Duration::from_secs(2)),
        "the grandchild ended with the released tree"
    );
    assert!(child.try_wait().unwrap().is_none(), "the child ended too");
    // Ended by hand, parent and grandchild.
    let pid = child.id().to_string();
    let ended = Command::new("taskkill")
        .args(["/F", "/T", "/PID", pid.as_str()])
        .output()
        .unwrap();
    assert!(ended.status.success(), "{ended:?}");
    assert!(exits_within(sleeper, Duration::from_secs(10)));
    let _ = child.wait();
}

#[test]
fn dropping_the_tree_ends_every_process_in_it() {
    let (mut child, lines) = spawn_parent();
    let tree = ProcessTree::adopt(child.id()).unwrap();
    let sleeper = sleeper_pid(&lines, Duration::from_secs(20))
        .expect("the adopted child never started its own child");

    drop(tree);

    assert!(
        exits_within(sleeper, Duration::from_secs(10)),
        "the grandchild outlived its tree"
    );
    assert!(child.wait().is_ok());
}

#[test]
fn a_prepared_child_runs_only_once_adopted() {
    let (mut child, lines) = spawn_parent();
    assert_eq!(
        sleeper_pid(&lines, Duration::from_millis(1500)),
        None,
        "the child ran before it was adopted"
    );

    let tree = ProcessTree::adopt(child.id()).unwrap();

    assert!(sleeper_pid(&lines, Duration::from_secs(20)).is_some());
    drop(tree);
    assert!(child.wait().is_ok());
}

#[test]
fn a_childs_console_programs_are_the_ones_it_started() {
    let (mut child, lines) = spawn_parent();
    let tree = ProcessTree::adopt(child.id()).unwrap();
    let sleeper = sleeper_pid(&lines, Duration::from_secs(20))
        .expect("the adopted child never started its own child");

    // The child also holds its own console's host, `conhost.exe`, below it; the sleeper shares
    // the child's console and has nothing below it.
    let below = console_programs(child.id()).unwrap();
    assert!(below.contains(&sleeper), "{below:?}");
    assert_eq!(console_programs(sleeper).unwrap(), Vec::<u32>::new());
    let mine = console_programs(std::process::id()).unwrap();
    assert!(
        mine.contains(&child.id()) && mine.contains(&sleeper),
        "{mine:?}"
    );

    drop(tree);
    assert!(child.wait().is_ok());
}

#[test]
fn a_missing_process_has_no_programs_to_read() {
    // Process ids are multiples of 4, so this one cannot exist.
    assert!(console_programs(u32::MAX - 2).is_err());
}

#[test]
fn adopting_a_missing_process_fails() {
    // Process ids are multiples of 4, so this one cannot exist.
    assert!(ProcessTree::adopt(u32::MAX - 2).is_err());
}
