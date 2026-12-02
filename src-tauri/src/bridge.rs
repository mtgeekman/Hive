//! Hive's tools for an Antigravity session (7b.38, the user's choice of 2026-12-01): agy starts
//! Hive's own program in bridge mode as a stdio MCP server, which connects here over the bridge
//! pipe (`hive_platform::serve`). Each bridge's first line names its session's token and its tool
//! server; each later line goes to the engine, which answers it as the session's tool servers
//! answer, and the answer comes back through `forward` ([`reply`]) to that bridge.

use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

use hive_core::engine::Engine;

/// Each bridge connected, by its number, with what writes to it.
static WRITERS: LazyLock<Mutex<HashMap<u64, Box<dyn Write + Send>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT: AtomicU64 = AtomicU64::new(0);

/// Bridge mode (`hive-app.exe --mcp-bridge <pipe> <token> <server>`): relays stdin and stdout to
/// the Hive listening on `pipe` and ends. `None` when Hive was not started so.
pub fn run_if_asked() -> Option<std::process::ExitCode> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [flag, pipe, token, server] = args.as_slice() else {
        return None;
    };
    if flag != "--mcp-bridge" {
        return None;
    }
    let first = serde_json::json!({"token": token, "server": server}).to_string();
    Some(match hive_platform::relay(pipe, &first) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("hive bridge: {e}");
            std::process::ExitCode::FAILURE
        }
    })
}

/// Listens on `pipe` for bridges, handing each one's lines to `engine`.
pub fn serve(engine: Engine, pipe: &str) {
    let listened = hive_platform::serve(pipe, move |connection| {
        let conn = NEXT.fetch_add(1, Ordering::Relaxed) + 1;
        let hive_platform::Connection { mut lines, writer } = connection;
        let Some(Ok(first)) = lines.next() else {
            return;
        };
        let first: serde_json::Value = serde_json::from_str(&first).unwrap_or_default();
        let (Some(token), Some(server)) = (first["token"].as_str(), first["server"].as_str())
        else {
            return;
        };
        let (token, server) = (token.to_owned(), server.to_owned());
        lock().insert(conn, writer);
        for line in lines {
            let Ok(line) = line else { break };
            let Ok(message) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            let engine = engine.clone();
            let (token, server) = (token.clone(), server.clone());
            let id = message.get("id").cloned();
            let refused = tauri::async_runtime::block_on(async move {
                engine.bridge(token, server, conn, message).await
            });
            // A line the engine would not take is answered, so the agent waits on nothing.
            if let (Err(why), Some(id)) = (refused, id) {
                reply(
                    conn,
                    serde_json::json!({"jsonrpc": "2.0", "id": id,
                        "error": {"code": -32603, "message": why}}),
                );
            }
        }
        lock().remove(&conn);
    });
    if let Err(e) = listened {
        eprintln!("hive: the bridge for Antigravity sessions' tools did not start: {e}");
    }
}

/// Writes `message` to bridge `conn`, if it is still connected.
pub fn reply(conn: u64, message: serde_json::Value) {
    let mut writers = lock();
    if let Some(writer) = writers.get_mut(&conn) {
        let ok = writeln!(writer, "{message}").and_then(|()| writer.flush());
        if ok.is_err() {
            writers.remove(&conn);
        }
    }
}

fn lock() -> std::sync::MutexGuard<'static, HashMap<u64, Box<dyn Write + Send>>> {
    WRITERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
