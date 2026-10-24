//! Regression tests for what the Phase 5a launch-bench run found (2026-10-19), Phase 4's review
//! finding F6 (one lock around core's state); each names the finding it pins.
//!
//! The bench opened the 276 MB session, then the next session: that open took 1.5 to 1.8 s,
//! against 33 to 90 ms for the others. The big session's history was being read, the facts read
//! for it held the state lock while it waited on that session's transcript, and the history
//! reader took the transcript's lock again after every chunk, so the wait lasted the whole read
//! and every other command queued behind it.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use hive_core::cache::hold;
use hive_core::claude_paths::ClaudeRoot;
use hive_core::render::PayloadRef;
use hive_core::state::{State, Window, read_history};
use hive_core::transcript::open::OpenTranscript;
use serde_json::json;

/// `n` prompts in a chain, in project `cwd`.
fn prompts(cwd: &str, n: usize) -> String {
    (0..n)
        .map(|i| {
            let parent = (i > 0).then(|| format!("u{}", i - 1));
            let line = json!({"type": "user", "uuid": format!("u{i}"), "parentUuid": parent,
                "isSidechain": false, "cwd": cwd, "timestamp": "2026-10-19T10:00:00.000Z",
                "message": {"role": "user", "content": format!("prompt {i} {}", "x".repeat(200))}});
            serde_json::to_string(&line).unwrap() + "\n"
        })
        .collect()
}

fn session(root: &ClaudeRoot, folder: &str, id: &str, text: &str) -> PathBuf {
    let dir = root.projects().join(folder);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{id}.jsonl"));
    fs::write(&path, text).unwrap();
    path
}

fn window(tmp: &Path) -> (Window, ClaudeRoot) {
    let root = ClaudeRoot::at(tmp.join("claude"));
    session(&root, "E--a", "a", &prompts("E:\\a", 10));
    session(&root, "E--b", "b", &prompts("E:\\b", 10));
    let window = Window::new(State::open(root.clone(), &tmp.join("Hive")));
    (window, root)
}

/// Runs `f` on another thread; its answer, or `None` when it has not answered within `within`.
fn answered<T: Send + 'static>(
    within: Duration,
    f: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(within).ok()
}

/// F6, the state lock: each read of a session whose transcript is busy waits for that
/// transcript, and nothing else waits for it. All six reads the shell serves are checked: they
/// share the mechanism.
#[test]
fn f6_a_busy_sessions_read_does_not_hold_up_another_sessions_open() {
    type Read = Box<dyn FnOnce(&Window) -> Result<(), String> + Send>;
    let source = PayloadRef {
        offset: 0,
        len: 1,
        block: 0,
        part: None,
    };
    let reads: Vec<(&str, Read)> = vec![
        ("open_session", Box::new(|w| w.open_session("a").map(drop))),
        ("latest", Box::new(|w| w.latest("a", 5).map(drop))),
        ("earlier", Box::new(|w| w.earlier("a", 1 << 20).map(drop))),
        (
            "payload",
            Box::new(move |w| w.payload("a", source).map(drop)),
        ),
        ("patch", Box::new(move |w| w.patch("a", source).map(drop))),
        ("facts", Box::new(|w| w.facts("a").map(drop))),
    ];
    for (name, read) in reads {
        let tmp = tempfile::tempdir().unwrap();
        let (window, _root) = window(tmp.path());
        let window = Arc::new(window);
        let (_, a) = window.open_session("a").unwrap();
        let busy = hold(&a);
        let reading = {
            let window = window.clone();
            std::thread::spawn(move || read(&window))
        };
        // Long enough for the read to be waiting on session a before b is opened.
        std::thread::sleep(Duration::from_millis(300));
        let opened = {
            let window = window.clone();
            answered(Duration::from_secs(3), move || {
                window.open_session("b").map(|(p, _)| p.items.len())
            })
        };
        drop(busy);
        assert_eq!(
            opened,
            Some(Ok(10)),
            "{name} of session a held up session b's open"
        );
        let _ = reading.join().unwrap();
    }
}

/// F6, the history reader: a reader waiting on a session whose history is being read gets in
/// between chunks, again and again, not only once the whole file is read. In the real app the
/// facts read of the 276 MB session waited 1,482 ms, the whole of its history read; a single
/// early wait is not a reliable reproduction (the lock lets a waiter in now and then), so this
/// counts how often a reader got in while the history was still being read.
#[test]
fn f6_a_reader_gets_in_while_the_history_is_read() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("long.jsonl");
    fs::write(&path, prompts("E:\\long", 20_000)).unwrap();
    // Small chunks: the history behind a short tail takes a few hundred reads.
    let open = OpenTranscript::open_with(&path, 16 << 10, 10, 64 << 10).unwrap();
    let shared = hive_core::cache::share(open);
    let reader = {
        let shared = shared.clone();
        std::thread::spawn(move || read_history(&shared))
    };
    let (mut got_in, mut tries) = (0, 0);
    while !reader.is_finished() {
        tries += 1;
        if !hold(&shared).history_done() {
            got_in += 1;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    reader.join().unwrap().unwrap();
    assert!(
        got_in >= 20,
        "a reader got in {got_in} times in {tries} tries while the history was read"
    );
}
