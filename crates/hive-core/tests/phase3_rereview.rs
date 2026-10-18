//! Regression tests for the Phase 3 re-review (round two); each names the finding it pins.

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use hive_core::cache::{MemoryCache, TranscriptCache};
use hive_core::render::ItemBody;
use hive_core::transcript::line::{Line, parse};
use hive_core::transcript::open::{OpenTranscript, Payload};
use serde_json::{Value, json};

fn envelope(kind: &str, uuid: &str, parent: Option<&str>) -> Value {
    json!({"type": kind, "uuid": uuid, "parentUuid": parent, "isSidechain": false,
           "timestamp": "2026-10-18T10:00:00.000Z", "sessionId": "s"})
}

fn prompt(uuid: &str, parent: Option<&str>, text: &str) -> Value {
    let mut v = envelope("user", uuid, parent);
    v["message"] = json!({"role": "user", "content": text});
    v
}

fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, text).unwrap();
    path
}

fn session(dir: &Path, name: &str) -> PathBuf {
    write(dir, name, &format!("{}\n", prompt("p1", None, "hi")))
}

/// R2-1 (fails on the old code by chance, not every run: it lost about 1 call in 2,500):
/// a kept session is always listed, whoever else is reading it at that moment.
#[test]
fn r2_1_a_kept_session_is_always_listed() {
    let tmp = tempfile::tempdir().unwrap();
    let path = session(tmp.path(), "a.jsonl");
    let cache = Arc::new(MemoryCache::new());
    cache
        .get_or_open("a", &mut || OpenTranscript::open(&path))
        .unwrap();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let readers: Vec<_> = (0..4)
        .map(|_| {
            let (cache, stop) = (cache.clone(), stop.clone());
            std::thread::spawn(move || {
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    assert!(cache.get("a").is_some());
                }
            })
        })
        .collect();
    let missed = (0..50_000).filter(|_| cache.sessions() != ["a"]).count();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    readers.into_iter().for_each(|r| r.join().unwrap());
    assert_eq!(missed, 0, "sessions() left out a kept session");
}

/// R2-2: a session opened after a failed (panicked) open is listed.
#[test]
fn r2_2_a_session_opened_after_a_panicked_open_is_listed() {
    let tmp = tempfile::tempdir().unwrap();
    let path = session(tmp.path(), "a.jsonl");
    let cache = MemoryCache::new();
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = cache.get_or_open("a", &mut || panic!("the open failed"));
    }));
    assert!(panicked.is_err());
    let (_, opened) = cache
        .get_or_open("a", &mut || OpenTranscript::open(&path))
        .unwrap();
    assert!(opened);
    assert!(cache.get("a").is_some());
    assert_eq!(cache.sessions(), ["a"]);
}

/// R2-3 (rule pin: passes on the code before the fix too, whose remove also waited on the
/// open): removing a session whose open is running waits for it and removes what it opened.
/// The race R2-3 named, a remove landing between an open finding its slot and locking it, is
/// too narrow to hit from a test; get_or_open closes it by checking its slot is still the
/// map's after taking the open lock.
#[test]
fn r2_3_remove_waits_for_an_open_in_flight() {
    let tmp = tempfile::tempdir().unwrap();
    let path = session(tmp.path(), "a.jsonl");
    let cache = Arc::new(MemoryCache::new());
    let (started_tx, started) = mpsc::channel();
    let (release, release_rx) = mpsc::channel::<()>();
    let opener = {
        let cache = cache.clone();
        std::thread::spawn(move || {
            cache
                .get_or_open("a", &mut || {
                    started_tx.send(()).unwrap();
                    release_rx.recv().unwrap();
                    OpenTranscript::open(&path)
                })
                .unwrap();
        })
    };
    started.recv().unwrap();
    let (removed_tx, removed) = mpsc::channel();
    let remover = {
        let cache = cache.clone();
        std::thread::spawn(move || removed_tx.send(cache.remove("a").is_some()).unwrap())
    };
    let early = removed.recv_timeout(Duration::from_millis(300));
    release.send(()).unwrap();
    let result = early.or_else(|_| removed.recv()).unwrap();
    opener.join().unwrap();
    remover.join().unwrap();
    assert!(result, "remove returned nothing while the open was running");
    assert!(cache.get("a").is_none());
    assert!(cache.sessions().is_empty());
}

/// R2-5: `null` content in a tool result, or `null` thinking, reads as empty, not as a block
/// Hive does not model.
#[test]
fn r2_5_null_block_payloads_read_as_empty() {
    let mut result = envelope("user", "r1", Some("a1"));
    result["message"] = json!({"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": "t1", "content": null}
    ]});
    let mut thinking = envelope("assistant", "a2", Some("r1"));
    thinking["message"] = json!({"id": "m2", "role": "assistant", "content": [
        {"type": "thinking", "thinking": null}
    ]});
    for line in [result, thinking] {
        let parsed = parse(serde_json::to_string(&line).unwrap().as_bytes()).line;
        assert!(matches!(parsed, Line::Message(_)), "{parsed:?}");
        assert!(parsed.is_fully_known(), "{parsed:?} from {line}");
    }
}

/// R2-6: command output whose first block is not text points its preview at the text block.
#[test]
fn r2_6_command_output_after_an_image_matches_its_preview() {
    let tmp = tempfile::tempdir().unwrap();
    let mut output = envelope("user", "o1", Some("c1"));
    output["message"] = json!({"role": "user", "content": [
        {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AAAA"}},
        {"type": "text", "text": "<local-command-stdout>Set model</local-command-stdout>"}
    ]});
    let lines = [
        prompt("c1", None, "<command-name>/model</command-name>"),
        output,
    ];
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let open = OpenTranscript::open(&write(tmp.path(), "s.jsonl", &text)).unwrap();
    let items = open.model().items();
    let ItemBody::Command(command) = &items[0].body else {
        panic!("{:?}", items[0])
    };
    let preview = command.output.as_ref().unwrap();
    assert_eq!(preview.text, "Set model");
    assert_eq!(
        open.payload(preview.source).unwrap(),
        Payload::Text {
            text: preview.text.clone()
        }
    );
}

/// R3-2: two removes waiting on the same open: only the one that removed the session returns
/// it.
#[test]
fn r3_2_only_one_of_two_removes_returns_the_session() {
    let tmp = tempfile::tempdir().unwrap();
    let path = session(tmp.path(), "a.jsonl");
    let cache = Arc::new(MemoryCache::new());
    let (started_tx, started) = mpsc::channel();
    let (release, release_rx) = mpsc::channel::<()>();
    let opener = {
        let cache = cache.clone();
        std::thread::spawn(move || {
            cache
                .get_or_open("a", &mut || {
                    started_tx.send(()).unwrap();
                    release_rx.recv().unwrap();
                    OpenTranscript::open(&path)
                })
                .unwrap();
        })
    };
    started.recv().unwrap();
    let removers: Vec<_> = (0..2)
        .map(|_| {
            let cache = cache.clone();
            std::thread::spawn(move || cache.remove("a").is_some())
        })
        .collect();
    std::thread::sleep(Duration::from_millis(300));
    release.send(()).unwrap();
    opener.join().unwrap();
    let returned = removers
        .into_iter()
        .map(|r| r.join().unwrap())
        .filter(|&some| some)
        .count();
    assert_eq!(returned, 1);
}
