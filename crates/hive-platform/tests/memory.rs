//! A process tree's private working set on Windows: a child holding memory counts toward its
//! parent's tree.
//!
//! The child is this test binary run again with `ROLE` set (see [`role`]): it touches
//! `HELD` bytes so they are in its private working set, says so, and waits.

#![cfg(windows)]

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

use hive_platform::private_working_set;

const ROLE: &str = "HIVE_PLATFORM_MEMORY_ROLE";
const HELD: usize = 64 << 20;

/// Not a check on its own: with `ROLE` unset it does nothing.
#[test]
fn role() {
    if std::env::var(ROLE).as_deref() == Ok("holder") {
        let held = vec![1u8; HELD];
        let mut out = std::io::stdout();
        writeln!(
            out,
            "holding {}",
            held.iter().map(|&b| b as usize).sum::<usize>()
        )
        .unwrap();
        out.flush().unwrap();
        std::thread::sleep(Duration::from_secs(60));
    }
}

#[test]
fn a_childs_memory_counts_toward_its_parents_tree() {
    let alone = private_working_set(std::process::id()).unwrap();
    assert!(alone.processes >= 1 && alone.bytes > 0, "{alone:?}");

    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["role", "--exact", "--nocapture", "--test-threads=1"])
        .env(ROLE, "holder")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    let mut lines = BufReader::new(child.stdout.take().unwrap());
    while !line.contains("holding") {
        line.clear();
        assert!(
            lines.read_line(&mut line).unwrap() > 0,
            "the child ended early"
        );
    }
    let tree = private_working_set(std::process::id()).unwrap();
    let own = private_working_set(child.id()).unwrap();
    child.kill().unwrap();
    child.wait().unwrap();

    assert!(
        own.bytes >= HELD as u64,
        "the child holds {HELD} bytes: {own:?}"
    );
    assert_eq!(own.root_bytes, own.bytes, "a tree of one is its root");
    assert!(tree.root_bytes < tree.bytes, "{tree:?}");
    assert!(
        tree.processes > alone.processes,
        "{tree:?} against {alone:?}"
    );
    assert!(
        tree.bytes >= alone.bytes + HELD as u64 / 2,
        "{tree:?} against {alone:?}"
    );
    // Each process read is listed, root first, with its program's name, and they sum to the
    // total.
    assert_eq!(tree.each[0].pid, std::process::id());
    assert_eq!(tree.each.iter().map(|p| p.bytes).sum::<u64>(), tree.bytes);
    let exe = std::env::current_exe().unwrap();
    let name = exe.file_name().unwrap().to_string_lossy();
    let held = tree.each.iter().find(|p| p.pid == child.id());
    assert_eq!(
        held.map(|p| p.name.as_str()),
        Some(name.as_ref()),
        "{tree:?}"
    );
}

#[test]
fn a_process_that_is_not_there_is_an_error() {
    // Process ids are multiples of 4 on Windows, so this one never exists.
    assert!(private_working_set(4_294_967_293).is_err());
}
