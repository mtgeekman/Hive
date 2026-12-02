//! The pipe Hive's own tools reach an Antigravity session through (7b.38, the user's choice of
//! 2026-12-01). `agy acp` takes MCP servers only as programs it starts and talks to on stdio, so
//! Hive names its own program in bridge mode (`hive-app.exe --mcp-bridge <pipe> <token>
//! <server>`): that process opens no window, connects to the running Hive over a named pipe and
//! relays its stdin and stdout, a line at a time, while Hive answers the lines as it answers its
//! tool servers' messages for any session.
//!
//! The pipe is named after Hive's data folder, as the one-Hive pipe is, refuses remote clients,
//! and Windows' default security lets only its creator (and administrators) open it. A bridge's
//! first line names its session's token and its server; Hive takes no other line from a bridge
//! whose token it did not give. Off Windows, where v1 does not ship, there is no bridge.

use std::io;
use std::path::Path;

/// The bridge pipe's name for Hive's data folder `data`: the one-Hive pipe's name with `-mcp`.
pub fn bridge_pipe_name(data: &Path) -> String {
    format!("{}-mcp", crate::instance::pipe_name(data))
}

/// One bridge connected to Hive: its lines, and a way to write lines back.
pub struct Connection {
    pub lines: Box<dyn Iterator<Item = io::Result<String>> + Send>,
    pub writer: Box<dyn io::Write + Send>,
}

/// Listens on `name` for bridges, calling `on` with each connection on a thread of its own.
pub fn serve(name: &str, on: impl Fn(Connection) + Send + Sync + 'static) -> io::Result<()> {
    imp::serve(name, std::sync::Arc::new(on))
}

/// Bridge mode: connects to the Hive listening on `name`, sends `first` as its first line, then
/// relays stdin to the pipe and the pipe to stdout until either ends.
pub fn relay(name: &str, first: &str) -> io::Result<()> {
    imp::relay(name, first)
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::fs::{File, OpenOptions};
    use std::io::{self, BufRead, BufReader, Write};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use std::sync::Arc;

    use windows_sys::Win32::Foundation::{
        ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GetLastError, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
        PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, WaitNamedPipeW,
    };

    use super::Connection;

    fn wide(name: &str) -> Vec<u16> {
        std::ffi::OsStr::new(name)
            .encode_wide()
            .chain(Some(0))
            .collect()
    }

    fn instance(name: &[u16]) -> io::Result<File> {
        // SAFETY: `name` is NUL-terminated and outlives the call; null security attributes are
        // Windows' default for a pipe (its creator and administrators may open it).
        let handle = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                64 * 1024,
                64 * 1024,
                0,
                std::ptr::null(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a handle CreateNamedPipeW just made, owned by nothing else; the File closes it.
        Ok(unsafe { File::from_raw_handle(handle) })
    }

    pub fn serve(name: &str, on: Arc<dyn Fn(Connection) + Send + Sync>) -> io::Result<()> {
        let name = wide(name);
        let mut next = instance(&name)?;
        std::thread::Builder::new()
            .name("hive-bridge".into())
            .spawn(move || {
                loop {
                    let pipe = next;
                    // SAFETY: the pipe's handle is open for the call; no OVERLAPPED, so it blocks.
                    let connected =
                        unsafe { ConnectNamedPipe(pipe.as_raw_handle(), std::ptr::null_mut()) }
                            != 0
                            // SAFETY: reads this thread's last error, just set.
                            || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
                    next = match instance(&name) {
                        Ok(pipe) => pipe,
                        Err(_) => return,
                    };
                    if !connected {
                        continue;
                    }
                    let Ok(writer) = pipe.try_clone() else {
                        continue;
                    };
                    let on = on.clone();
                    let _ = std::thread::Builder::new()
                        .name("hive-bridge-conn".into())
                        .spawn(move || {
                            on(Connection {
                                lines: Box::new(BufReader::new(pipe).lines()),
                                writer: Box::new(writer),
                            })
                        });
                }
            })?;
        Ok(())
    }

    pub fn relay(name: &str, first: &str) -> io::Result<()> {
        let pipe = loop {
            match OpenOptions::new().read(true).write(true).open(name) {
                Ok(pipe) => break pipe,
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                    let wide = wide(name);
                    // SAFETY: `wide` is NUL-terminated and outlives the call.
                    if unsafe { WaitNamedPipeW(wide.as_ptr(), 5_000) } == 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                Err(e) => return Err(e),
            }
        };
        let mut to_hive = pipe.try_clone()?;
        writeln!(to_hive, "{first}")?;
        to_hive.flush()?;
        // Hive's lines to stdout, on a thread of its own; stdin's to Hive here.
        let from_hive = pipe;
        let out = std::thread::spawn(move || {
            let stdout = io::stdout();
            for line in BufReader::new(from_hive).lines() {
                let Ok(line) = line else { break };
                let mut out = stdout.lock();
                if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
                    break;
                }
            }
        });
        for line in io::stdin().lock().lines() {
            let line = line?;
            if writeln!(to_hive, "{line}")
                .and_then(|()| to_hive.flush())
                .is_err()
            {
                break;
            }
        }
        drop(to_hive);
        let _ = out.join();
        Ok(())
    }
}

#[cfg(not(windows))]
mod imp {
    use std::io;
    use std::sync::Arc;

    use super::Connection;

    pub fn serve(_name: &str, _on: Arc<dyn Fn(Connection) + Send + Sync>) -> io::Result<()> {
        Ok(())
    }

    pub fn relay(_name: &str, _first: &str) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "no bridge off Windows",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bridge_pipe_is_the_instance_pipe_with_mcp() {
        let name = bridge_pipe_name(Path::new(r"C:\Users\u\AppData\Roaming\Hive"));
        assert!(name.starts_with(r"\\.\pipe\hive-"));
        assert!(name.ends_with("-mcp"));
    }

    /// A connection's lines reach the server, and its writes reach the client.
    #[cfg(windows)]
    #[test]
    fn a_connection_carries_lines_both_ways() {
        use std::io::{BufRead, BufReader, Write};
        let name = format!(r"\\.\pipe\hive-bridge-test-{}", std::process::id());
        let (got, read) = std::sync::mpsc::channel();
        serve(&name, move |mut conn| {
            let first = conn.lines.next().unwrap().unwrap();
            writeln!(conn.writer, "echo {first}").unwrap();
            conn.writer.flush().unwrap();
            let _ = got.send(first);
        })
        .unwrap();
        let mut pipe = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&name)
            .unwrap();
        writeln!(pipe, "hello").unwrap();
        pipe.flush().unwrap();
        assert_eq!(
            read.recv_timeout(std::time::Duration::from_secs(5))
                .unwrap(),
            "hello"
        );
        let mut back = String::new();
        BufReader::new(pipe).read_line(&mut back).unwrap();
        assert_eq!(back.trim_end(), "echo hello");
    }
}
