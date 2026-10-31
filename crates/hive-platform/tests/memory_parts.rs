//! The part each process in a tree plays, from its command line. In a test binary of its own: the
//! child it starts would be counted in the tree `tests/memory.rs` compares with itself.

#![cfg(windows)]

use std::process::{Command, Stdio};

use hive_platform::private_working_set;

#[test]
fn each_process_says_the_part_its_command_line_names() {
    // `rem` takes the flag, so the shell stays up for the sleep and says it on its command line,
    // as a word of its own.
    let mut child = Command::new("cmd")
        .args(["/c", "ping -n 30 127.0.0.1 >nul & rem", "--type=renderer"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let tree = private_working_set(std::process::id()).unwrap();
    child.kill().unwrap();
    child.wait().unwrap();

    assert_eq!(tree.each[0].part, "", "{tree:?}");
    let shell = tree.each.iter().find(|p| p.pid == child.id());
    assert_eq!(shell.map(|p| p.part.as_str()), Some("renderer"), "{tree:?}");
}
