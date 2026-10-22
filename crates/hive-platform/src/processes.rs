//! The processes below a process, read from one process snapshot by parent id.
//!
//! A parent id is only a number: once a process exits its id can be reused, and a process whose
//! parent exited still names that id. So a process counts as a child only when it was created
//! after the process that now holds its parent's id. A process that exits while the tree is read
//! is left out.

use std::io;

/// The running processes that `root` started, directly or through a child of it that still
/// runs. Empty when it has started nothing still running.
pub fn descendants(root: u32) -> io::Result<Vec<u32>> {
    imp::descendants(root)
}

#[cfg(windows)]
pub(crate) mod imp {
    use std::collections::{HashMap, VecDeque};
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

    pub fn descendants(root: u32) -> io::Result<Vec<u32>> {
        let born = created(root)?;
        let children = children()?;
        let mut found = Vec::new();
        let mut queue = VecDeque::from([(root, born)]);
        while let Some((pid, parent_born)) = queue.pop_front() {
            for &child in children.get(&pid).map(Vec::as_slice).unwrap_or_default() {
                let Ok(child_born) = created(child) else {
                    continue;
                };
                // Created before the process holding its parent's id: an orphan of an earlier
                // process with that id. A pid reused in a loop is taken once.
                if child_born >= parent_born && child != root && !found.contains(&child) {
                    found.push(child);
                    queue.push_back((child, child_born));
                }
            }
        }
        Ok(found)
    }

    /// Every process's children, by parent id, from one snapshot.
    #[allow(unsafe_code)]
    pub(crate) fn children() -> io::Result<HashMap<u32, Vec<u32>>> {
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
mod imp {
    use std::io;

    pub fn descendants(_root: u32) -> io::Result<Vec<u32>> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "reading a process's descendants is built for Windows only",
        ))
    }
}
