//! Which programs below a process a console's end would end: a GUI program is left running, so the
//! quit dialog does not ask about it (7b.13, item 107).
//!
//! The GUI program is this test binary too: a copy with its image's subsystem set to GUI, which
//! is all that tells the two apart. In a test binary of its own, as the children it starts would
//! be counted in the trees the other tests compare.

#![cfg(windows)]

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use hive_platform::{console_programs, private_working_set};

const ROLE: &str = "HIVE_PLATFORM_CONSOLE_ROLE";
const BELOW: &str = "HIVE_PLATFORM_CONSOLE_BELOW";

/// Not a check on its own: with `ROLE` unset it does nothing. A holder says it is up and waits; a
/// parent starts the program `BELOW` names as a holder first, and says that one's id.
#[test]
fn role() {
    let Ok(role) = std::env::var(ROLE) else {
        return;
    };
    let mut out = std::io::stdout();
    let mut child = None;
    if role == "parent" {
        let (holder, _) = holding(Path::new(&std::env::var(BELOW).unwrap()));
        writeln!(out, "below {}", holder.id()).unwrap();
        child = Some(holder);
    }
    writeln!(out, "holding").unwrap();
    out.flush().unwrap();
    std::thread::sleep(Duration::from_secs(60));
    drop(child);
}

fn started(program: &Path, role: &str) -> Child {
    Command::new(program)
        .args(["role", "--exact", "--nocapture", "--test-threads=1"])
        .env(ROLE, role)
        .env(BELOW, std::env::current_exe().unwrap())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

/// `program` as a holder, once it has said so, with what it said on the way.
fn holding(program: &Path) -> (Child, Vec<String>) {
    let mut child = started(program, "holder");
    let said = until_held(&mut child);
    (child, said)
}

fn until_held(child: &mut Child) -> Vec<String> {
    let mut lines = BufReader::new(child.stdout.take().unwrap());
    let mut said = Vec::new();
    let mut line = String::new();
    while !line.contains("holding") {
        line.clear();
        assert!(
            lines.read_line(&mut line).unwrap() > 0,
            "the child ended early"
        );
        said.push(line.trim().to_owned());
    }
    said
}

/// A copy of this test binary whose image says it runs under the GUI subsystem.
fn gui_copy(name: &str) -> PathBuf {
    const WINDOWS_GUI: u8 = 2;
    const WINDOWS_CUI: u8 = 3;
    let mut image = std::fs::read(std::env::current_exe().unwrap()).unwrap();
    // The PE header's place is at 0x3C; past its 4-byte signature and 20-byte file header, the
    // optional header holds the subsystem at 68.
    let at = u32::from_le_bytes(image[0x3C..0x40].try_into().unwrap()) as usize + 4 + 20 + 68;
    assert_eq!(
        image[at], WINDOWS_CUI,
        "this test binary is a console program"
    );
    image[at] = WINDOWS_GUI;
    let folder = std::env::temp_dir().join(format!("hive-console-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(format!("{name}.exe"));
    std::fs::write(&path, image).unwrap();
    path
}

/// Whether the walk of everything below this process sees `pid`: it is there to be left out.
fn below_me(pid: u32) -> bool {
    private_working_set(std::process::id())
        .unwrap()
        .each
        .iter()
        .any(|p| p.pid == pid)
}

#[test]
fn a_console_program_counts_and_a_gui_program_does_not() {
    let (mut console, _) = holding(&std::env::current_exe().unwrap());
    let path = gui_copy("gui-alone");
    let (mut gui, _) = holding(&path);

    let counted = console_programs(std::process::id()).unwrap();
    let (console_there, gui_there) = (below_me(console.id()), below_me(gui.id()));
    let (console_id, gui_id) = (console.id(), gui.id());
    for child in [&mut console, &mut gui] {
        child.kill().unwrap();
        child.wait().unwrap();
    }
    let _ = std::fs::remove_file(&path);

    assert!(console_there && gui_there, "both are below this process");
    assert!(counted.contains(&console_id), "{counted:?}");
    assert!(!counted.contains(&gui_id), "{counted:?}");
}

#[test]
fn a_console_program_a_gui_program_started_does_not_count() {
    // It has a console of its own, not the terminal's, so the terminal's end leaves it running.
    let path = gui_copy("gui-parent");
    let mut gui = started(&path, "parent");
    let said = until_held(&mut gui);
    let below: u32 = said
        .iter()
        .find_map(|line| line.split_once("below ").map(|(_, id)| id))
        .expect("the parent says what it started")
        .parse()
        .unwrap();

    let counted = console_programs(std::process::id()).unwrap();
    let there = below_me(below);
    let gui_id = gui.id();
    gui.kill().unwrap();
    gui.wait().unwrap();
    // Its child outlives it; it holds for a minute at most, and is nobody's but this test's.
    let _ = std::process::Command::new("taskkill")
        .args(["/PID", &below.to_string(), "/F"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = std::fs::remove_file(&path);

    assert!(there, "the program below it is below this process too");
    assert!(!counted.contains(&gui_id), "{counted:?}");
    assert!(!counted.contains(&below), "{counted:?}");
}

#[test]
fn a_console_program_a_console_program_started_counts() {
    let mut parent = started(&std::env::current_exe().unwrap(), "parent");
    let said = until_held(&mut parent);
    let below: u32 = said
        .iter()
        .find_map(|line| line.split_once("below ").map(|(_, id)| id))
        .unwrap()
        .parse()
        .unwrap();

    let counted = console_programs(std::process::id()).unwrap();
    let parent_id = parent.id();
    parent.kill().unwrap();
    parent.wait().unwrap();
    let _ = std::process::Command::new("taskkill")
        .args(["/PID", &below.to_string(), "/F"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    assert!(counted.contains(&parent_id), "{counted:?}");
    assert!(counted.contains(&below), "{counted:?}");
}
