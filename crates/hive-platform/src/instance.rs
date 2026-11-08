//! One Hive per data folder (Phase 7b.24, item 244, decided with the user 2026-11-07). The first
//! Hive on a data folder listens on a named pipe named after that folder; a later start on the
//! same folder hands what it was started with (a `hive://` link, or nothing) to the first and
//! exits, so a followed link opens in the Hive already running and a second plain start brings
//! its window forward. A Hive on another data folder (`cargo xtask try`, the benches) has a pipe
//! of its own and runs beside the user's, as before.
//!
//! The pipe takes one short message per connection, written by the later start and read by the
//! first; it refuses remote clients, and Windows' default security lets only the user who made it
//! (and administrators) write to it. Off Windows, where v1 does not ship, there is no hand-off:
//! every start runs.

use std::io;
use std::path::Path;

/// The longest message a later start hands over: a link and its word, with room to spare.
pub const MESSAGE_MAX: usize = 8 * 1024;

/// The pipe's name for Hive's data folder `data`: `\\.\pipe\hive-` and a hash of the folder,
/// lowercased as Windows compares paths. The hash is FNV-1a, fixed, so two builds of Hive (the
/// one running and one just promoted) name the same pipe for the same folder.
pub fn pipe_name(data: &Path) -> String {
    let text = data.to_string_lossy().to_lowercase();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.trim_end_matches(['\\', '/']).bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!(r"\\.\pipe\hive-{hash:016x}")
}

/// Whether a later start can hand over here: on Windows; off it every start runs.
pub fn hands_over() -> bool {
    cfg!(windows)
}

/// Hands `message` to the Hive listening on `name`. `NotFound` when none listens.
pub fn hand_over(name: &str, message: &str) -> io::Result<()> {
    if message.len() > MESSAGE_MAX {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the message is too long to hand over",
        ));
    }
    imp::hand_over(name, message)
}

/// Listens on `name` for later starts, calling `on` with each message on a thread of its own.
/// `AlreadyExists` when another Hive listens on it already (two starts at once: the later one then
/// hands over and exits).
pub fn listen(name: &str, on: impl Fn(String) + Send + 'static) -> io::Result<()> {
    imp::listen(name, Box::new(on))
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::fs::{File, OpenOptions};
    use std::io::{self, Read, Write};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;

    use windows_sys::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GetLastError,
        INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
        PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, WaitNamedPipeW,
    };

    use super::MESSAGE_MAX;

    /// How long a later start's message may take to arrive: it writes a few hundred bytes at once.
    const READ_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

    fn wide(name: &str) -> Vec<u16> {
        std::ffi::OsStr::new(name)
            .encode_wide()
            .chain(Some(0))
            .collect()
    }

    pub fn hand_over(name: &str, message: &str) -> io::Result<()> {
        let mut pipe = loop {
            match OpenOptions::new().write(true).open(name) {
                Ok(pipe) => break pipe,
                // Every instance is taken (the first Hive is between two reads): wait a moment.
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                    let name = wide(name);
                    // SAFETY: `name` is NUL-terminated and outlives the call.
                    // Longer than the listener's READ_WAIT, so a stuck client's wait is over
                    // and its next instance made before this one gives up (re-review RR5).
                    if unsafe { WaitNamedPipeW(name.as_ptr(), 5_000) } == 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                Err(e) => return Err(e),
            }
        };
        pipe.write_all(message.as_bytes())?;
        pipe.flush()
    }

    /// One instance of the pipe, waiting for a later start; `first` makes it the first, refused
    /// when another Hive holds the name.
    fn instance(name: &[u16], first: bool) -> io::Result<File> {
        let open = PIPE_ACCESS_INBOUND
            | if first {
                FILE_FLAG_FIRST_PIPE_INSTANCE
            } else {
                0
            };
        // SAFETY: `name` is NUL-terminated and outlives the call; the security attributes are
        // null, Windows' default for a pipe (its creator and administrators may write).
        let handle = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                open,
                PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                0,
                MESSAGE_MAX as u32,
                0,
                std::ptr::null(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            // SAFETY: reads this thread's last error, just set.
            let code = unsafe { GetLastError() };
            return Err(if code == ERROR_ACCESS_DENIED {
                io::Error::new(io::ErrorKind::AlreadyExists, "another Hive listens here")
            } else {
                io::Error::from_raw_os_error(code as i32)
            });
        }
        // SAFETY: a handle CreateNamedPipeW just made, owned by nothing else; the File closes it.
        Ok(unsafe { File::from_raw_handle(handle) })
    }

    /// What a later start wrote, up to [`MESSAGE_MAX`]. A pipe whose writer has closed reads as
    /// broken, not as an end, once its bytes are read: that is the end here. `None` for text that
    /// is not UTF-8 or a read that failed before the end.
    fn read_all(mut pipe: File) -> Option<String> {
        let mut bytes = Vec::new();
        let mut buf = [0u8; 1024];
        while bytes.len() <= MESSAGE_MAX {
            match pipe.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => bytes.extend_from_slice(&buf[..n]),
                Err(e) if e.kind() == io::ErrorKind::BrokenPipe => break,
                Err(_) => return None,
            }
        }
        bytes.truncate(MESSAGE_MAX);
        String::from_utf8(bytes).ok()
    }

    pub fn listen(name: &str, on: Box<dyn Fn(String) + Send>) -> io::Result<()> {
        let name = wide(name);
        let mut next = instance(&name, true)?;
        std::thread::Builder::new()
            .name("hive-instance".into())
            .spawn(move || {
                loop {
                    let pipe = next;
                    use std::os::windows::io::AsRawHandle;
                    // SAFETY: the pipe's handle is open for the call; no OVERLAPPED, so it blocks.
                    let connected =
                        unsafe { ConnectNamedPipe(pipe.as_raw_handle(), std::ptr::null_mut()) }
                            != 0
                            // A start that connected before this call (and maybe wrote and closed
                            // already: no data left to wait for) is connected too; its bytes are
                            // still there to read.
                            // SAFETY: reads this thread's last error, just set.
                            || matches!(unsafe { GetLastError() }, ERROR_PIPE_CONNECTED | ERROR_NO_DATA);
                    // The next instance first, so a start in between finds the pipe.
                    next = match instance(&name, false) {
                        Ok(pipe) => pipe,
                        Err(_) => return,
                    };
                    if !connected {
                        continue;
                    }
                    // Read on a thread of its own, waited for a moment: a client that connects
                    // and never closes (review finding 8) holds up no later start, only that
                    // thread, until it closes.
                    let (got, read) = std::sync::mpsc::channel();
                    let reader = std::thread::Builder::new()
                        .name("hive-instance-read".into())
                        .spawn(move || {
                            let _ = got.send(read_all(pipe));
                        });
                    if reader.is_ok()
                        && let Ok(Some(text)) = read.recv_timeout(READ_WAIT)
                    {
                        on(text);
                    }
                }
            })?;
        Ok(())
    }
}

#[cfg(not(windows))]
mod imp {
    use std::io;

    pub fn hand_over(_name: &str, _message: &str) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "no hand-off off Windows",
        ))
    }

    pub fn listen(_name: &str, _on: Box<dyn Fn(String) + Send>) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    // Only the Windows tests hand over: off Windows these would go unused (CI's check:rust).
    #[cfg(windows)]
    use std::sync::mpsc;
    #[cfg(windows)]
    use std::time::Duration;

    #[test]
    fn a_data_folder_names_one_pipe_whatever_its_case_or_trailing_slash() {
        let a = pipe_name(&PathBuf::from(r"C:\Users\me\AppData\Roaming\Hive"));
        assert_eq!(
            a,
            pipe_name(&PathBuf::from(r"c:\users\ME\AppData\Roaming\Hive\"))
        );
        assert_ne!(
            a,
            pipe_name(&PathBuf::from(r"C:\Users\me\AppData\Local\Hive\try"))
        );
        assert!(a.starts_with(r"\\.\pipe\hive-"), "{a}");
        // Fixed across builds: the value for this folder never changes.
        assert_eq!(
            pipe_name(&PathBuf::from("x")),
            r"\\.\pipe\hive-af63f54c86021707"
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_later_start_hands_its_message_to_the_first_and_a_second_first_is_refused() {
        let name =
            pipe_name(&std::env::temp_dir().join(format!("hive-instance-{}", std::process::id())));
        assert_eq!(
            hand_over(&name, "show").unwrap_err().kind(),
            io::ErrorKind::NotFound,
            "none listens yet"
        );
        let (tx, rx) = mpsc::channel();
        listen(&name, move |m| {
            let _ = tx.send(m);
        })
        .unwrap();
        assert_eq!(
            listen(&name, |_| {}).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        hand_over(&name, "show").unwrap();
        hand_over(&name, "open hive://session/abc?uuid=u1").unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "show");
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            "open hive://session/abc?uuid=u1"
        );
        assert!(hand_over(&name, &"x".repeat(MESSAGE_MAX + 1)).is_err());
    }

    /// 7b.24 review finding 8: a client that connects and never closes holds up no later start's
    /// message.
    #[cfg(windows)]
    #[test]
    fn a_client_that_never_closes_holds_up_no_later_start() {
        let name = pipe_name(
            &std::env::temp_dir().join(format!("hive-instance-stuck-{}", std::process::id())),
        );
        let (tx, rx) = mpsc::channel();
        listen(&name, move |m| {
            let _ = tx.send(m);
        })
        .unwrap();
        let stuck = std::fs::OpenOptions::new().write(true).open(&name).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        hand_over(&name, "open hive://session/abc").unwrap();
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            "open hive://session/abc"
        );
        drop(stuck);
    }
}
