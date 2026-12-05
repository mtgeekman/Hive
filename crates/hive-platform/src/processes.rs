//! The processes below a process, read from one process snapshot by parent id.
//!
//! A parent id is only a number: once a process exits its id can be reused, and a process whose
//! parent exited still names that id. So a process counts as a child only when it was created at
//! or after the process that now holds its parent's id. A process that exits while the tree is
//! read is left out.

use std::collections::{HashMap, VecDeque};
use std::io;

/// The running programs below `root` that the end of its console would end: those it started,
/// directly or through a console program of its that still runs. A program built for Windows's GUI
/// subsystem is left out, and what it started with it: those keep running. One whose program cannot
/// be told counts; one that cannot be opened at all, gone by the time it is read, is not there to
/// count. Empty when none runs.
pub fn console_programs(root: u32) -> io::Result<Vec<u32>> {
    imp::console_programs(root)
}

/// The running processes `roots` started directly, read from one snapshot. A process whose parent's
/// id has been reused by one of them, created before it, is left out.
pub fn processes_started_by(roots: &[u32]) -> io::Result<Vec<u32>> {
    imp::processes_started_by(roots)
}

/// The ids of the running processes with one of these program names, without regard to case.
pub fn processes_named(names: &[&str]) -> io::Result<Vec<u32>> {
    imp::processes_named(names)
}

/// Waits up to `within` for process `pid` to end: true once it has (or was never there), false
/// when it still runs at the deadline (7b.46 review finding 1: a Hive started again by Make
/// portable waits for the one that started it).
pub fn wait_for_exit(pid: u32, within: std::time::Duration) -> io::Result<bool> {
    imp::wait_for_exit(pid, within)
}

/// What a walk of the tree below a process found.
// Off Windows there are no process trees to walk; the tests still run.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Walk {
    /// The root, then every process below it, parents before their children.
    pub found: Vec<u32>,
    /// Children left out because their creation time could not be read (gone by then, or not
    /// open to Hive), so whether they are children could not be told.
    pub unreadable: usize,
}

/// The processes below `root`, created at `born`, by parent id (`children`): a process is taken
/// as a child only when created at or after its parent, so an orphan whose parent's id was reused
/// by a process in the tree is left out. `created` reads a creation time; `None` when it cannot.
/// A pid reused in a loop is taken once.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn walk(
    root: u32,
    born: u64,
    children: &HashMap<u32, Vec<u32>>,
    created: impl Fn(u32) -> Option<u64>,
) -> Walk {
    walk_keeping(root, born, children, created, |_| true)
}

/// [`walk`], leaving out each child `keep` refuses, and everything below it.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn walk_keeping(
    root: u32,
    born: u64,
    children: &HashMap<u32, Vec<u32>>,
    created: impl Fn(u32) -> Option<u64>,
    keep: impl Fn(u32) -> bool,
) -> Walk {
    let mut walk = Walk {
        found: vec![root],
        unreadable: 0,
    };
    let mut queue = VecDeque::from([(root, born)]);
    while let Some((pid, parent_born)) = queue.pop_front() {
        for &child in children.get(&pid).map(Vec::as_slice).unwrap_or_default() {
            let Some(child_born) = created(child) else {
                walk.unreadable += 1;
                continue;
            };
            if child_born >= parent_born && !walk.found.contains(&child) && keep(child) {
                walk.found.push(child);
                queue.push_back((child, child_born));
            }
        }
    }
    walk
}

#[cfg(windows)]
pub(crate) mod imp {
    use std::collections::HashMap;
    use std::io;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

    use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessImageInformation};
    use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
    use windows_sys::Win32::Foundation::{FILETIME, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        WaitForSingleObject,
    };

    #[allow(unsafe_code)]
    pub(crate) fn wait_for_exit(pid: u32, within: std::time::Duration) -> io::Result<bool> {
        // SAFETY: opening a process by id takes no pointers.
        let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
        if process.is_null() {
            // Gone already: its id names no process.
            return Ok(true);
        }
        // SAFETY: the handle is open and this is its only owner.
        let process = unsafe { OwnedHandle::from_raw_handle(process) };
        let ms = u32::try_from(within.as_millis()).unwrap_or(u32::MAX - 1);
        // SAFETY: the handle is open, and waiting takes no pointers.
        let waited = unsafe { WaitForSingleObject(process.as_raw_handle() as HANDLE, ms) };
        Ok(waited == WAIT_OBJECT_0)
    }

    /// `root` and every running process below it, each with its program's name, `root` first
    /// (see [`super::walk`]), and how many children could not be read.
    pub(crate) fn tree(root: u32) -> io::Result<(Vec<(u32, String)>, usize)> {
        let born = created(root)?;
        let snapshot = snapshot()?;
        let walk = super::walk(root, born, &snapshot.children, |pid| created(pid).ok());
        let name = |pid: u32| snapshot.names.get(&pid).cloned().unwrap_or_default();
        let found = walk.found.into_iter().map(|pid| (pid, name(pid))).collect();
        Ok((found, walk.unreadable))
    }

    /// See [`super::processes_started_by`].
    pub(crate) fn processes_started_by(roots: &[u32]) -> io::Result<Vec<u32>> {
        let snapshot = snapshot()?;
        let mut found = Vec::new();
        for root in roots {
            let (Ok(born), Some(children)) = (created(*root), snapshot.children.get(root)) else {
                continue;
            };
            found.extend(
                children
                    .iter()
                    .filter(|pid| created(**pid).is_ok_and(|at| at >= born)),
            );
        }
        Ok(found)
    }

    /// See [`super::processes_named`].
    pub(crate) fn processes_named(names: &[&str]) -> io::Result<Vec<u32>> {
        let mut found: Vec<u32> = snapshot()?
            .names
            .iter()
            .filter(|(_, name)| names.iter().any(|n| n.eq_ignore_ascii_case(name)))
            .map(|(pid, _)| *pid)
            .collect();
        found.sort_unstable();
        Ok(found)
    }

    /// See [`super::console_programs`].
    pub(crate) fn console_programs(root: u32) -> io::Result<Vec<u32>> {
        let born = created(root)?;
        let snapshot = snapshot()?;
        let walk = super::walk_keeping(
            root,
            born,
            &snapshot.children,
            |pid| created(pid).ok(),
            |pid| !built_for_gui(pid),
        );
        Ok(walk.found.into_iter().skip(1).collect())
    }

    /// The start of `SECTION_IMAGE_INFORMATION`, which `windows-sys` does not name: what the loader
    /// read from a process's image, so the program's file need not be readable, as a Store app's
    /// is not.
    #[repr(C)]
    struct ImageInformation {
        transfer_address: *mut core::ffi::c_void,
        zero_bits: u32,
        maximum_stack: usize,
        committed_stack: usize,
        subsystem: u32,
        rest: [u32; 7],
    }
    const _: () = assert!(size_of::<ImageInformation>() == 64);

    const IMAGE_SUBSYSTEM_WINDOWS_GUI: u32 = 2;

    /// Whether a process's program is built for the GUI subsystem; `false` when that cannot be read.
    #[allow(unsafe_code)]
    fn built_for_gui(pid: u32) -> bool {
        // SAFETY: opening a process by id takes no pointers.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return false;
        }
        // SAFETY: the handle is open and this is its only owner.
        let process = unsafe { OwnedHandle::from_raw_handle(process) };
        // SAFETY: all zeroes is a valid value of these integers and this null pointer.
        let mut image: ImageInformation = unsafe { std::mem::zeroed() };
        // SAFETY: the handle is open, and the call writes at most the size it is told into `image`.
        let status = unsafe {
            NtQueryInformationProcess(
                process.as_raw_handle() as HANDLE,
                ProcessImageInformation,
                (&raw mut image).cast(),
                size_of::<ImageInformation>() as u32,
                std::ptr::null_mut(),
            )
        };
        status >= 0 && image.subsystem == IMAGE_SUBSYSTEM_WINDOWS_GUI
    }

    /// Every process's children, by parent id, and every process's program name, from one
    /// snapshot.
    struct Snapshot {
        children: HashMap<u32, Vec<u32>>,
        names: HashMap<u32, String>,
    }

    #[allow(unsafe_code)]
    fn snapshot() -> io::Result<Snapshot> {
        // SAFETY: a snapshot of all processes takes no pointers.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the snapshot handle is open and this is its only owner.
        let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot) };
        let handle = snapshot.as_raw_handle() as HANDLE;
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut out = Snapshot {
            children: HashMap::new(),
            names: HashMap::new(),
        };
        // SAFETY: `entry` is a writable PROCESSENTRY32W whose `dwSize` is set, as both calls
        // require.
        let mut more = unsafe { Process32FirstW(handle, &mut entry) } != 0;
        while more {
            if entry.th32ProcessID != entry.th32ParentProcessID {
                out.children
                    .entry(entry.th32ParentProcessID)
                    .or_default()
                    .push(entry.th32ProcessID);
            }
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            out.names.insert(
                entry.th32ProcessID,
                String::from_utf16_lossy(&entry.szExeFile[..len]),
            );
            // SAFETY: as above.
            more = unsafe { Process32NextW(handle, &mut entry) } != 0;
        }
        Ok(out)
    }

    /// When process `pid` was created, in 100 ns units since 1601.
    #[allow(unsafe_code)]
    fn created(pid: u32) -> io::Result<u64> {
        // SAFETY: opening a process by id takes no pointers.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the handle is open and this is its only owner.
        let process = unsafe { OwnedHandle::from_raw_handle(process) };
        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut creation, mut exit, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: the handle is open with PROCESS_QUERY_LIMITED_INFORMATION, which the call
        // needs, and the four FILETIMEs outlive it.
        let ok = unsafe {
            GetProcessTimes(
                process.as_raw_handle() as HANDLE,
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime))
    }
}

#[cfg(not(windows))]
pub(crate) mod imp {
    use std::io;

    pub(crate) fn tree(_root: u32) -> io::Result<(Vec<(u32, String)>, usize)> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "reading a process's descendants is built for Windows only",
        ))
    }

    pub(crate) fn console_programs(root: u32) -> io::Result<Vec<u32>> {
        tree(root).map(|_| Vec::new())
    }

    pub(crate) fn processes_started_by(_roots: &[u32]) -> io::Result<Vec<u32>> {
        tree(0).map(|_| Vec::new())
    }

    pub(crate) fn processes_named(_names: &[&str]) -> io::Result<Vec<u32>> {
        tree(0).map(|_| Vec::new())
    }

    pub(crate) fn wait_for_exit(_pid: u32, _within: std::time::Duration) -> io::Result<bool> {
        tree(0).map(|_| true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 7b.14 review 1: what a batch file started is below the process Hive started.
    #[cfg(windows)]
    #[test]
    fn the_processes_a_batch_file_started_are_its_direct_children() {
        use std::process::{Command, Stdio};

        let dir = std::env::temp_dir().join(format!("hive-below-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cmd = dir.join("waits.cmd");
        std::fs::write(&cmd, "@ping -n 8 127.0.0.1 > nul\r\n").unwrap();
        let mut child = Command::new(&cmd)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let root = child.id();
        let mut below = Vec::new();
        for _ in 0..50 {
            below = processes_started_by(&[root]).unwrap();
            if !below.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(!below.is_empty(), "{below:?}");
        assert!(!below.contains(&root), "{below:?}");
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &root.to_string()])
            .output();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 7b.22 item 213, on real processes (the user's decision, 2026-11-05): an `.exe` between Hive
    /// and the CLI, as a Bun or Volta shim is. PowerShell stands in for the shim, starts the "CLI"
    /// (`ping`) below it and prints its pid; the walk finds that pid below the stand-in. Core's own
    /// pids for a session take what this finds (engine `own_pids`, tested there with a tree).
    #[cfg(windows)]
    #[test]
    fn the_process_a_shim_exe_started_is_below_it() {
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};

        let script = "$p = Start-Process -FilePath ping -ArgumentList '-n','30','127.0.0.1' -PassThru -WindowStyle Hidden; Write-Output $p.Id; Start-Sleep -Seconds 30";
        let mut shim = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(shim.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let cli: u32 = line
            .trim()
            .parse()
            .expect("the stand-in printed its child's pid");
        let below = processes_started_by(&[shim.id()]).unwrap();
        let _ = Command::new("taskkill")
            .args(["/F", "/PID", &cli.to_string()])
            .output();
        let _ = shim.kill();
        let _ = shim.wait();
        assert!(below.contains(&cli), "{cli}: {below:?}");
    }

    #[cfg(windows)]
    #[test]
    fn a_process_is_found_by_its_programs_name_in_any_case() {
        let exe = std::env::current_exe().unwrap();
        let name = exe.file_name().unwrap().to_str().unwrap().to_uppercase();
        let found = processes_named(&[&name]).unwrap();
        assert!(found.contains(&std::process::id()), "{found:?}");
        assert!(
            processes_named(&["no-such-program.exe"])
                .unwrap()
                .is_empty()
        );
    }

    fn children(pairs: &[(u32, &[u32])]) -> HashMap<u32, Vec<u32>> {
        pairs.iter().map(|(p, c)| (*p, c.to_vec())).collect()
    }

    #[test]
    fn a_child_made_before_the_process_holding_its_parents_id_is_not_below_it() {
        // 8 was made at 100, 12 at 150 and 16 at 200 below it; 20 at 50 names 8 as its parent,
        // an earlier process that had 8's id.
        let tree = children(&[(8, &[12, 20]), (12, &[16])]);
        let born = HashMap::from([(12, 150), (16, 200), (20, 50)]);

        let walk = walk(8, 100, &tree, |pid| born.get(&pid).copied());

        assert_eq!(walk.found, [8, 12, 16]);
        assert_eq!(walk.unreadable, 0);
    }

    /// Review R9 (Phase 7a): a child whose creation time cannot be read is counted, not lost.
    #[test]
    fn r9_a_child_that_cannot_be_read_is_counted() {
        let tree = children(&[(8, &[12, 16])]);

        let walk = walk(8, 100, &tree, |pid| (pid == 12).then_some(150));

        assert_eq!(walk.found, [8, 12]);
        assert_eq!(walk.unreadable, 1);
    }

    /// 7b.13, item 107: a program left out takes what it started with it; its neighbour stays.
    #[test]
    fn a_child_refused_is_left_out_with_what_is_below_it() {
        let tree = children(&[(8, &[12, 16]), (12, &[20]), (16, &[24])]);
        let walk = walk_keeping(8, 100, &tree, |_| Some(100), |pid| pid != 12);
        assert_eq!(walk.found, [8, 16, 24]);
    }

    /// 7b.46 review finding 1: a process still running is waited for up to the deadline, and one
    /// that ends (or is gone) answers true.
    #[cfg(windows)]
    #[test]
    fn a_process_is_waited_for_until_it_ends() {
        use std::time::Duration;
        let mut long = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 20"])
            .spawn()
            .unwrap();
        assert!(!wait_for_exit(long.id(), Duration::from_millis(200)).unwrap());
        long.kill().unwrap();
        let _ = long.wait();
        assert!(wait_for_exit(long.id(), Duration::from_secs(5)).unwrap());
        let mut short = std::process::Command::new("cmd")
            .args(["/C", "exit 0"])
            .spawn()
            .unwrap();
        let id = short.id();
        assert!(wait_for_exit(id, Duration::from_secs(10)).unwrap());
        let _ = short.wait();
    }

    #[test]
    fn a_pid_reused_in_a_loop_is_taken_once() {
        let tree = children(&[(8, &[12]), (12, &[8])]);

        let walk = walk(8, 100, &tree, |_| Some(100));

        assert_eq!(walk.found, [8, 12]);
    }
}
