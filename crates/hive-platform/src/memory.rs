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
    /// Each process read, root first: its id, program name, private working set and the part it
    /// plays, so a reading far from the usual can be explained.
    pub each: Vec<ProcessMemory>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessMemory {
    pub pid: u32,
    pub name: String,
    pub bytes: u64,
    /// The `--type=` on its command line, the part a WebView2 process plays (`renderer`,
    /// `gpu-process`, `utility`); empty when it names none, as the app and WebView2's browser
    /// process do, or when the line cannot be read.
    pub part: String,
}

/// The value of the `--type=` word in a command line, or nothing.
#[cfg_attr(not(windows), allow(dead_code))]
fn part_in(line: &str) -> &str {
    line.split_whitespace()
        .find_map(|word| word.strip_prefix("--type="))
        .unwrap_or_default()
}

/// The private working set of process `root` and every process below it.
pub fn private_working_set(root: u32) -> io::Result<TreeMemory> {
    imp::private_working_set(root)
}

#[cfg(windows)]
mod imp {
    use std::io;
    use std::os::windows::io::{FromRawHandle, OwnedHandle};

    use windows_sys::Wdk::System::Threading::{
        NtQueryInformationProcess, ProcessCommandLineInformation,
    };
    use windows_sys::Win32::Foundation::{HANDLE, UNICODE_STRING};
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
            match read(pid) {
                Ok((bytes, part)) => {
                    memory.bytes += bytes;
                    memory.processes += 1;
                    if pid == root {
                        memory.root_bytes = bytes;
                    }
                    memory.each.push(ProcessMemory {
                        pid,
                        name,
                        bytes,
                        part,
                    });
                }
                Err(_) if pid != root => memory.gone += 1,
                Err(e) => return Err(e),
            }
        }
        Ok(memory)
    }

    /// One process's private working set, in bytes, and the part it plays.
    #[allow(unsafe_code)]
    fn read(pid: u32) -> io::Result<(u64, String)> {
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
        let part =
            command_line(handle).map_or_else(String::new, |line| super::part_in(&line).to_owned());
        Ok((counters.PrivateWorkingSetSize as u64, part))
    }

    /// A process's command line; `None` when it cannot be read, which only leaves its part
    /// unnamed.
    #[allow(unsafe_code)]
    fn command_line(process: HANDLE) -> Option<String> {
        let mut size = 0u32;
        // SAFETY: with no buffer the call only says how long a one it wants, through `size`.
        unsafe {
            NtQueryInformationProcess(
                process,
                ProcessCommandLineInformation,
                std::ptr::null_mut(),
                0,
                &raw mut size,
            )
        };
        if size == 0 {
            return None;
        }
        // In u64s: the buffer begins with a UNICODE_STRING, which holds a pointer.
        let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
        // SAFETY: the buffer is writable for `size` bytes.
        let status = unsafe {
            NtQueryInformationProcess(
                process,
                ProcessCommandLineInformation,
                buffer.as_mut_ptr().cast(),
                size,
                &raw mut size,
            )
        };
        if status < 0 {
            return None;
        }
        // SAFETY: a call that succeeded left a UNICODE_STRING at the buffer's start, its text
        // later in the same buffer, and `buffer` outlives this read.
        let text = unsafe { &*buffer.as_ptr().cast::<UNICODE_STRING>() };
        if text.Buffer.is_null() {
            return None;
        }
        // SAFETY: as above; `Length` is the text's length in bytes.
        let line = unsafe { std::slice::from_raw_parts(text.Buffer, usize::from(text.Length) / 2) };
        Some(String::from_utf16_lossy(line))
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

#[cfg(test)]
mod tests {
    use super::part_in;

    #[test]
    fn a_process_part_is_the_word_after_type() {
        let renderer = r#""C:/Edge/msedgewebview2.exe" --type=renderer --lang=en-US"#;
        assert_eq!(part_in(renderer), "renderer");
        assert_eq!(
            part_in("msedgewebview2.exe --flag --type=gpu-process"),
            "gpu-process"
        );
        assert_eq!(
            part_in("msedgewebview2.exe --embedded-browser-webview=1"),
            ""
        );
        assert_eq!(part_in("hive-app.exe"), "");
        // Only a word of its own is the flag.
        assert_eq!(part_in("x --not--type=renderer"), "");
        assert_eq!(part_in(""), "");
    }
}
