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

// Tokio's named pipes, which open each instance for overlapped I/O (the user's choice of
// 2026-12-01): Windows runs one operation at a time on a handle opened for synchronous I/O, so a
// read waiting on the next line held back every write on that pipe, Hive's answers and agy's
// requests alike, and agy gave up on Hive's tool servers after about 10 s.
#[cfg(windows)]
mod imp {
    use std::io;
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};

    use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
    use tokio::net::windows::named_pipe::{
        ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
    };
    use windows_sys::Win32::Foundation::ERROR_PIPE_BUSY;

    use super::Connection;

    fn runtime() -> io::Result<tokio::runtime::Runtime> {
        tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
    }

    /// One instance of the pipe: both ways, remote clients refused, Windows' default security
    /// (its creator and administrators may open it).
    fn instance(name: &str) -> io::Result<NamedPipeServer> {
        ServerOptions::new()
            .reject_remote_clients(true)
            .in_buffer_size(64 * 1024)
            .out_buffer_size(64 * 1024)
            .create(name)
    }

    pub fn serve(name: &str, on: Arc<dyn Fn(Connection) + Send + Sync>) -> io::Result<()> {
        let name = name.to_owned();
        let rt = runtime()?;
        // Made here, so a name that cannot be taken fails the call, as before.
        let first = rt.block_on(async { instance(&name) })?;
        std::thread::Builder::new()
            .name("hive-bridge".into())
            .spawn(move || {
                rt.block_on(async move {
                    let mut waiting = first;
                    loop {
                        let connected = waiting.connect().await;
                        let next = match instance(&name) {
                            Ok(next) => next,
                            Err(_) => return,
                        };
                        let pipe = std::mem::replace(&mut waiting, next);
                        if connected.is_ok() {
                            tokio::spawn(connection(pipe, on.clone()));
                        }
                    }
                });
            })?;
        Ok(())
    }

    /// One bridge: its lines go to `on`, which runs on a thread of its own and may block, and
    /// what it writes goes back, each side carried on without waiting on the other.
    async fn connection(pipe: NamedPipeServer, on: Arc<dyn Fn(Connection) + Send + Sync>) {
        let (from_bridge, mut to_bridge) = tokio::io::split(pipe);
        let (lines, taken) = mpsc::channel::<io::Result<String>>();
        let (writer, mut written) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
        let started = std::thread::Builder::new()
            .name("hive-bridge-conn".into())
            .spawn(move || {
                on(Connection {
                    lines: Box::new(taken.into_iter()),
                    writer: Box::new(ToPipe(writer)),
                })
            });
        if started.is_err() {
            return;
        }
        tokio::spawn(async move {
            let mut read = BufReader::new(from_bridge).lines();
            loop {
                let line = read.next_line().await.transpose();
                let end = !matches!(line, Some(Ok(_)));
                if let Some(line) = line
                    && lines.send(line).is_err()
                {
                    break;
                }
                if end {
                    break;
                }
            }
        });
        // Until `on` lets go of its writer, or the bridge is gone.
        while let Some(bytes) = written.recv().await {
            if to_bridge.write_all(&bytes).await.is_err() || to_bridge.flush().await.is_err() {
                break;
            }
        }
    }

    /// A connection's writer: its bytes go to the pipe in order, without waiting on a read.
    struct ToPipe(tokio::sync::mpsc::UnboundedSender<Vec<u8>>);

    impl io::Write for ToPipe {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0
                .send(buf.to_vec())
                .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "the bridge is gone"))?;
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    pub fn relay(name: &str, first: &str) -> io::Result<()> {
        let rt = runtime()?;
        let ended = rt.block_on(relay_with(
            name,
            first,
            tokio::io::stdin(),
            tokio::io::stdout(),
        ));
        // A read of stdin still waiting is not waited for: the bridge has ended.
        rt.shutdown_background();
        ended
    }

    /// Relays `input` to Hive and Hive's lines to `output`, after `first`, until either ends:
    /// agy closing its end is the bridge's end, whatever Hive holds open, and so is Hive's.
    pub async fn relay_with(
        name: &str,
        first: &str,
        input: impl AsyncRead + Unpin,
        mut output: impl AsyncWrite + Unpin,
    ) -> io::Result<()> {
        let pipe = open(name).await?;
        let (from_hive, mut to_hive) = tokio::io::split(pipe);
        to_hive.write_all(format!("{first}\n").as_bytes()).await?;
        to_hive.flush().await?;
        let upstream = async {
            let mut lines = BufReader::new(input).lines();
            while let Some(line) = lines.next_line().await? {
                to_hive.write_all(format!("{line}\n").as_bytes()).await?;
                to_hive.flush().await?;
            }
            Ok::<_, io::Error>(())
        };
        let downstream = async {
            let mut lines = BufReader::new(from_hive).lines();
            while let Some(line) = lines.next_line().await? {
                output.write_all(format!("{line}\n").as_bytes()).await?;
                output.flush().await?;
            }
            Ok::<_, io::Error>(())
        };
        tokio::select! {
            ended = upstream => ended,
            ended = downstream => ended,
        }
    }

    /// Opens the pipe, waiting up to 5 s while every instance is busy (as WaitNamedPipe did).
    async fn open(name: &str) -> io::Result<NamedPipeClient> {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            match ClientOptions::new().open(name) {
                Ok(pipe) => return Ok(pipe),
                Err(e)
                    if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
                        && Instant::now() < until =>
                {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                Err(e) => return Err(e),
            }
        }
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

    /// The user's report, 2026-12-01: an Antigravity session's first message waited about 10 s,
    /// agy giving up on Hive's tool servers. Hive answers a bridge's line from another thread
    /// (the forward) while the connection's own thread waits on its next line; each answer must
    /// get through then, however many come.
    #[cfg(windows)]
    #[test]
    fn an_answer_written_while_the_next_line_is_awaited_gets_through() {
        use std::io::Write;
        use std::sync::{Arc, Mutex};
        let name = format!(r"\\.\pipe\hive-bridge-answer-test-{}", std::process::id());
        serve(&name, move |conn| {
            let Connection { lines, writer } = conn;
            let writer = Arc::new(Mutex::new(writer));
            for line in lines {
                let Ok(line) = line else { break };
                // Answered later, from elsewhere, as the engine's forward answers.
                let writer = writer.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    let mut w = writer.lock().unwrap();
                    writeln!(w, "answer {line}").unwrap();
                    w.flush().unwrap();
                });
            }
        })
        .unwrap();
        // The client opened as agy's bridge opens it, for overlapped I/O: a client on one
        // synchronous handle would hold its own writes behind its reads.
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
            let pipe = tokio::net::windows::named_pipe::ClientOptions::new()
                .open(&name)
                .unwrap();
            let (read, mut write) = tokio::io::split(pipe);
            let mut answers = tokio::io::BufReader::new(read).lines();
            for request in ["one", "two"] {
                write
                    .write_all(format!("{request}\n").as_bytes())
                    .await
                    .unwrap();
                write.flush().await.unwrap();
                let answer =
                    tokio::time::timeout(std::time::Duration::from_secs(5), answers.next_line())
                        .await
                        .expect("the answer got through")
                        .unwrap();
                assert_eq!(
                    answer.as_deref(),
                    Some(format!("answer {request}").as_str())
                );
            }
        });
    }

    /// A server answering each line from another thread, after a pause; its first line is
    /// `first` and is answered `took <first>`.
    #[cfg(windows)]
    fn answering_server(name: &str, hold: bool) {
        use std::io::Write;
        use std::sync::{Arc, Mutex};
        serve(name, move |conn| {
            let Connection { lines, writer } = conn;
            let writer = Arc::new(Mutex::new(writer));
            for line in lines {
                let Ok(line) = line else { break };
                let writer = writer.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    let mut w = writer.lock().unwrap();
                    writeln!(w, "answer {line}").unwrap();
                    w.flush().unwrap();
                });
            }
            // Hive holding the connection open after the bridge has gone.
            if hold {
                std::thread::sleep(std::time::Duration::from_secs(60));
            }
        })
        .unwrap();
    }

    /// The bridge's own side: agy's requests go up one after another, each answered.
    #[cfg(windows)]
    #[test]
    fn the_relay_carries_request_after_request() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
        let name = format!(r"\\.\pipe\hive-bridge-relay-test-{}", std::process::id());
        answering_server(&name, false);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let (mut agy_in, relay_in) = tokio::io::duplex(4096);
            let (relay_out, agy_out) = tokio::io::duplex(4096);
            let relay = tokio::spawn({
                let name = name.clone();
                async move { imp::relay_with(&name, "token", relay_in, relay_out).await }
            });
            let mut answers = tokio::io::BufReader::new(agy_out).lines();
            let within = std::time::Duration::from_secs(5);
            let first = tokio::time::timeout(within, answers.next_line()).await;
            assert_eq!(first.unwrap().unwrap().as_deref(), Some("answer token"));
            for request in ["initialize", "tools/list"] {
                agy_in
                    .write_all(format!("{request}\n").as_bytes())
                    .await
                    .unwrap();
                let answer = tokio::time::timeout(within, answers.next_line()).await;
                assert_eq!(
                    answer.expect("answered in time").unwrap(),
                    Some(format!("answer {request}"))
                );
            }
            drop(agy_in);
            relay.await.unwrap().unwrap();
        });
    }

    /// agy closing the bridge's stdin ends the bridge, though Hive keeps its end open: a bridge
    /// outlived its agy before (seen 2026-12-01).
    #[cfg(windows)]
    #[test]
    fn the_relay_ends_when_agy_closes_its_input() {
        let name = format!(r"\\.\pipe\hive-bridge-end-test-{}", std::process::id());
        answering_server(&name, true);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let (agy_in, relay_in) = tokio::io::duplex(4096);
            let (relay_out, _agy_out) = tokio::io::duplex(4096);
            drop(agy_in);
            let ended = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                imp::relay_with(&name, "token", relay_in, relay_out),
            )
            .await;
            assert!(ended.expect("the relay ended").is_ok());
        });
    }
}
