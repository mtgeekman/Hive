//! A child's process tree, killable as one.
//!
//! On Windows the tree is a Job Object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`. The child
//! starts suspended (see [`prepare`]) and joins the job before its first instruction runs, so
//! nothing it starts can be outside the job, and the job does not permit breakaway, so nothing
//! can leave it. Closing the job's last handle kills every process in it: the tree dies with
//! Hive even when Hive crashes.
//!
//! On other platforms there is no tree. v1 ships on Windows only, so [`prepare`] changes
//! nothing there and [`ProcessTree::kill`] fails with `Unsupported`: the caller kills its
//! direct child instead, and that is all there is.

use std::io;
use std::process::Command;

/// Sets up `cmd` so the child it spawns can be adopted by [`ProcessTree::adopt`].
///
/// On Windows the child starts suspended and without a console window (Hive is a GUI app). It
/// does not run until `adopt` resumes it, so a caller whose `adopt` fails must kill the child.
/// This replaces any creation flags set on `cmd` before (the standard library cannot read them
/// back to add to them), so call it last.
pub fn prepare(cmd: &mut Command) {
    imp::prepare(cmd);
}

/// Sets up `cmd` so the short-lived child it spawns (a `git` the git pane runs, item 255) opens no
/// console window: Hive is a GUI app, so Windows would give each one a window of its own. The
/// child runs at once, in no tree of Hive's. Replaces any creation flags set on `cmd` before.
pub fn no_window(cmd: &mut Command) {
    imp::no_window(cmd);
}

/// The process tree of one child. Dropping it kills every process in the tree.
#[derive(Debug)]
pub struct ProcessTree {
    inner: imp::Tree,
}

impl ProcessTree {
    /// Puts the child `pid`, spawned from a [`prepare`]d command and still suspended, into a
    /// new tree and lets it run.
    pub fn adopt(pid: u32) -> io::Result<Self> {
        imp::Tree::adopt(pid).map(|inner| Self { inner })
    }

    /// Kills every process in the tree now. Fails with `Unsupported` on platforms without
    /// process trees.
    pub fn kill(&self) -> io::Result<()> {
        self.inner.kill()
    }

    /// Whether process `pid` is in this tree. Fails for a process that no longer exists, and
    /// on platforms without process trees.
    pub fn contains(&self, pid: u32) -> io::Result<bool> {
        self.inner.contains(pid)
    }

    /// Ends the tree without ending its processes: whatever is still running in it runs on by
    /// itself (7b.43). For a child that ended in good order, whose own helpers are not Hive's
    /// to stop; a tree that could not be released is dropped, which kills them, and the error
    /// says so.
    pub fn release(self) -> io::Result<()> {
        self.inner.release()
    }
}

#[cfg(windows)]
mod imp {
    use std::io;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    use std::ptr;

    use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Threading::{
        CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenProcess, OpenThread,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, PROCESS_TERMINATE, ResumeThread,
        THREAD_SUSPEND_RESUME,
    };
    use windows_sys::core::BOOL;

    /// Exit code of every process ended by `kill`.
    const KILLED_EXIT_CODE: u32 = 1;

    pub fn prepare(cmd: &mut Command) {
        cmd.creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW);
    }

    pub fn no_window(cmd: &mut Command) {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    #[derive(Debug)]
    pub struct Tree {
        job: OwnedHandle,
    }

    impl Tree {
        #[allow(unsafe_code)]
        pub fn adopt(pid: u32) -> io::Result<Self> {
            let job = new_job()?;
            let process = open_process(pid, PROCESS_SET_QUOTA | PROCESS_TERMINATE)?;
            // SAFETY: both handles are open and owned for the duration of the call.
            check(unsafe { AssignProcessToJobObject(raw(&job), raw(&process)) })?;
            resume(pid)?;
            Ok(Self { job })
        }

        #[allow(unsafe_code)]
        pub fn kill(&self) -> io::Result<()> {
            // SAFETY: the job handle is open and owned by `self`.
            check(unsafe { TerminateJobObject(raw(&self.job), KILLED_EXIT_CODE) })
        }

        /// Takes the kill-on-close limit off the job, so closing its handle (as this does, by
        /// dropping it) ends nothing.
        #[allow(unsafe_code)]
        pub fn release(self) -> io::Result<()> {
            let limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            let size = size_of_val(&limits) as u32;
            // SAFETY: `limits` is the struct this information class expects, `size` is its
            // size, and it outlives the call; the job handle is open and owned by `self`.
            check(unsafe {
                SetInformationJobObject(
                    raw(&self.job),
                    JobObjectExtendedLimitInformation,
                    (&raw const limits).cast(),
                    size,
                )
            })
        }

        #[allow(unsafe_code)]
        pub fn contains(&self, pid: u32) -> io::Result<bool> {
            let process = open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
            let mut result: BOOL = 0;
            // SAFETY: both handles are open and `result` outlives the call.
            check(unsafe { IsProcessInJob(raw(&process), raw(&self.job), &mut result) })?;
            Ok(result != 0)
        }
    }

    /// A job whose processes all die when its last handle closes. No breakaway limit is set,
    /// so a process in it cannot start a child outside it.
    #[allow(unsafe_code)]
    fn new_job() -> io::Result<OwnedHandle> {
        // SAFETY: null attributes (not inheritable) and a null name (anonymous) are valid.
        let job = owned(unsafe { CreateJobObjectW(ptr::null(), ptr::null()) })?;
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = size_of_val(&limits) as u32;
        // SAFETY: `limits` is the struct this information class expects, `size` is its size,
        // and it outlives the call.
        check(unsafe {
            SetInformationJobObject(
                raw(&job),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size,
            )
        })?;
        Ok(job)
    }

    /// Resumes every thread of `pid`. A process created suspended has exactly one, its main
    /// thread; the process handle from spawning does not reach it, so it is found by id.
    #[allow(unsafe_code)]
    fn resume(pid: u32) -> io::Result<()> {
        // SAFETY: a snapshot of every thread on the system takes no pointers.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let snapshot = owned(snapshot)?;
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut resumed = 0;
        // SAFETY: the snapshot is open and `entry` is a THREADENTRY32 with `dwSize` set.
        let mut more = unsafe { Thread32First(raw(&snapshot), &mut entry) } != 0;
        while more {
            if entry.th32OwnerProcessID == pid {
                // SAFETY: opening a thread by id takes no pointers.
                let thread =
                    owned(unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) })?;
                // SAFETY: the thread handle is open and was opened with THREAD_SUSPEND_RESUME.
                if unsafe { ResumeThread(raw(&thread)) } == u32::MAX {
                    return Err(io::Error::last_os_error());
                }
                resumed += 1;
            }
            // SAFETY: as for Thread32First.
            more = unsafe { Thread32Next(raw(&snapshot), &mut entry) } != 0;
        }
        if resumed == 0 {
            return Err(io::Error::other(format!(
                "process {pid} has no thread to resume"
            )));
        }
        Ok(())
    }

    #[allow(unsafe_code)]
    fn open_process(pid: u32, access: u32) -> io::Result<OwnedHandle> {
        // SAFETY: opening a process by id takes no pointers.
        owned(unsafe { OpenProcess(access, 0, pid) })
    }

    /// Takes ownership of a handle returned by a call that signals failure with null.
    #[allow(unsafe_code)]
    fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the handle is open, and the caller hands over its only copy.
        Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
    }

    fn raw(handle: &OwnedHandle) -> HANDLE {
        handle.as_raw_handle()
    }

    fn check(ok: BOOL) -> io::Result<()> {
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::io;
    use std::process::Command;

    pub fn prepare(_cmd: &mut Command) {}

    pub fn no_window(_cmd: &mut Command) {}

    #[derive(Debug)]
    pub struct Tree;

    impl Tree {
        pub fn adopt(_pid: u32) -> io::Result<Self> {
            Ok(Self)
        }

        pub fn kill(&self) -> io::Result<()> {
            Err(unsupported())
        }

        pub fn contains(&self, _pid: u32) -> io::Result<bool> {
            Err(unsupported())
        }

        /// There is no tree to end, so nothing in it is ended.
        pub fn release(self) -> io::Result<()> {
            Ok(())
        }
    }

    fn unsupported() -> io::Error {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "process trees exist on Windows only",
        )
    }
}
