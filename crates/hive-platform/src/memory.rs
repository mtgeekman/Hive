//! Memory as the spec's target measures it (ratified by the user 2026-10-17): the private
//! working set, as Task Manager's Memory column shows it, summed over a process and every
//! process below it. For Hive that is the host and its WebView2 processes, which the WebView2
//! runtime starts as the host's descendants.
//!
//! The tree is read from one process snapshot by parent id. A process that exits between the
//! snapshot and its reading is left out and counted in [`TreeMemory::gone`], not guessed at.

use std::io;

/// One reading of a process tree's memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeMemory {
    /// Private working set summed over the processes read, in bytes.
    pub bytes: u64,
    /// The root process's own share of `bytes`.
    pub root_bytes: u64,
    /// Processes read, the root included.
    pub processes: usize,
    /// Processes in the snapshot that could not be read (most likely gone by then).
    pub gone: usize,
}

/// The private working set of process `root` and every process below it.
pub fn private_working_set(root: u32) -> io::Result<TreeMemory> {
    imp::private_working_set(root)
}

#[cfg(windows)]
mod imp {
    use std::collections::{HashMap, VecDeque};
    use std::io;
    use std::os::windows::io::{FromRawHandle, OwnedHandle};

    use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    use super::TreeMemory;

    pub fn private_working_set(root: u32) -> io::Result<TreeMemory> {
        let children = children()?;
        let mut tree = vec![root];
        let mut queue = VecDeque::from([root]);
        while let Some(pid) = queue.pop_front() {
            for &child in children.get(&pid).map(Vec::as_slice).unwrap_or_default() {
                // A pid reused for a process whose recorded parent is its own descendant would
                // loop; each process is taken once.
                if !tree.contains(&child) {
                    tree.push(child);
                    queue.push_back(child);
                }
            }
        }
        let mut memory = TreeMemory {
            bytes: 0,
            root_bytes: 0,
            processes: 0,
            gone: 0,
        };
        for pid in tree {
            match private_bytes(pid) {
                Ok(bytes) => {
                    memory.bytes += bytes;
                    memory.processes += 1;
                    if pid == root {
                        memory.root_bytes = bytes;
                    }
                }
                Err(_) if pid != root => memory.gone += 1,
                Err(e) => return Err(e),
            }
        }
        Ok(memory)
    }

    /// Every process's children, by parent id, from one snapshot.
    #[allow(unsafe_code)]
    fn children() -> io::Result<HashMap<u32, Vec<u32>>> {
        // SAFETY: a snapshot of all processes takes no pointers.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the snapshot handle is open and this is its only owner.
        let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot) };
        let handle = std::os::windows::io::AsRawHandle::as_raw_handle(&snapshot) as HANDLE;
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        // SAFETY: `entry` is a writable PROCESSENTRY32W whose `dwSize` is set, as both calls
        // require.
        let mut more = unsafe { Process32FirstW(handle, &mut entry) } != 0;
        while more {
            if entry.th32ProcessID != entry.th32ParentProcessID {
                children
                    .entry(entry.th32ParentProcessID)
                    .or_default()
                    .push(entry.th32ProcessID);
            }
            // SAFETY: as above.
            more = unsafe { Process32NextW(handle, &mut entry) } != 0;
        }
        Ok(children)
    }

    /// One process's private working set, in bytes.
    #[allow(unsafe_code)]
    fn private_bytes(pid: u32) -> io::Result<u64> {
        // SAFETY: opening a process by id takes no pointers.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the handle is open and this is its only owner.
        let process = unsafe { OwnedHandle::from_raw_handle(process) };
        let handle = std::os::windows::io::AsRawHandle::as_raw_handle(&process) as HANDLE;
        let mut counters: PROCESS_MEMORY_COUNTERS_EX2 = unsafe { std::mem::zeroed() };
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
        // SAFETY: the extended counters begin with the basic ones, and `size` tells the call
        // which it was given, so it writes no further than `counters` reaches.
        let ok = unsafe {
            GetProcessMemoryInfo(
                handle,
                (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
                size,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(counters.PrivateWorkingSetSize as u64)
    }
}

#[cfg(not(windows))]
mod imp {
    use std::io;

    use super::TreeMemory;

    pub fn private_working_set(_root: u32) -> io::Result<TreeMemory> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "reading a process tree's memory is built for Windows only",
        ))
    }
}
