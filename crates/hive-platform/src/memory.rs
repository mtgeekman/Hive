//! Memory as the spec's target measures it (ratified by the user 2026-10-17): the private
//! working set, as Task Manager's Memory column shows it, summed over a process and every
//! process below it. For Hive that is the host and its WebView2 processes, which the WebView2
//! runtime starts as the host's descendants.
//!
//! The tree is read from one process snapshot by parent id, a child only when created after its
//! parent (see [`crate::processes`]: since Phase 7, so an orphan whose parent's id was reused
//! inside the tree is not counted). A process that exits between the snapshot and its reading is
//! left out and counted in [`TreeMemory::gone`], not guessed at.

use std::io;

/// One reading of a process tree's memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeMemory {
    /// Private working set summed over the processes read, in bytes.
    pub bytes: u64,
    /// The root process's own share of `bytes`.
    pub root_bytes: u64,
    /// Processes read, the root included.
    pub processes: usize,
    /// Processes in the snapshot that could not be read (most likely gone by then).
    pub gone: usize,
    /// Each process read, root first: its id, program name and private working set, so a
    /// reading far from the usual can be explained.
    pub each: Vec<ProcessMemory>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessMemory {
    pub pid: u32,
    pub name: String,
    pub bytes: u64,
}

/// The private working set of process `root` and every process below it.
pub fn private_working_set(root: u32) -> io::Result<TreeMemory> {
    imp::private_working_set(root)
}

#[cfg(windows)]
mod imp {
    use std::io;
    use std::os::windows::io::{FromRawHandle, OwnedHandle};

    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    use super::{ProcessMemory, TreeMemory};
    use crate::processes::imp::tree;

    pub fn private_working_set(root: u32) -> io::Result<TreeMemory> {
        let mut memory = TreeMemory {
            bytes: 0,
            root_bytes: 0,
            processes: 0,
            gone: 0,
            each: Vec::new(),
        };
        let (tree, unreadable) = tree(root)?;
        // A child that could not be read is counted as one that could not be (review R9).
        memory.gone += unreadable;
        for (pid, name) in tree {
            match private_bytes(pid) {
                Ok(bytes) => {
                    memory.bytes += bytes;
                    memory.processes += 1;
                    if pid == root {
                        memory.root_bytes = bytes;
                    }
                    memory.each.push(ProcessMemory { pid, name, bytes });
                }
                Err(_) if pid != root => memory.gone += 1,
                Err(e) => return Err(e),
            }
        }
        Ok(memory)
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
