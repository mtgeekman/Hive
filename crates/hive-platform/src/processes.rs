//! The processes below a process, read from one process snapshot by parent id.
//!
//! A parent id is only a number: once a process exits its id can be reused, and a process whose
//! parent exited still names that id. So a process counts as a child only when it was created at
//! or after the process that now holds its parent's id. A process that exits while the tree is
//! read is left out.

use std::collections::{HashMap, VecDeque};
use std::io;

/// The running processes that `root` started, directly or through a child of it that still
/// runs. Empty when it has started nothing still running.
pub fn descendants(root: u32) -> io::Result<Vec<u32>> {
    imp::tree(root).map(|(tree, _)| tree.into_iter().skip(1).map(|(pid, _)| pid).collect())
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
            if child_born >= parent_born && !walk.found.contains(&child) {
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

    use windows_sys::Win32::Foundation::{FILETIME, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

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
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn a_pid_reused_in_a_loop_is_taken_once() {
        let tree = children(&[(8, &[12]), (12, &[8])]);

        let walk = walk(8, 100, &tree, |_| Some(100));

        assert_eq!(walk.found, [8, 12]);
    }
}
