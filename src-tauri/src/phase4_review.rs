//! Regression tests for the Phase 4 code review (the shell); each names the finding it pins.

use std::sync::Arc;
use std::time::Duration;

use crate::ready::{Focus, Ready, rescan_timer};

/// F9: a startup scan that panics must not leave every command waiting forever; waiters get the
/// error instead.
#[tokio::test(flavor = "current_thread")]
async fn f9_a_panicking_startup_scan_gives_waiters_an_error() {
    let ready: Arc<Ready<Result<u32, String>>> = Arc::new(Ready::new());
    let filler = ready.clone();
    let scan = std::thread::spawn(move || {
        filler.fill(|| -> Result<u32, String> { panic!("the scan met a strange file") })
    });
    let got = tokio::time::timeout(Duration::from_secs(5), ready.get()).await;
    let _ = scan.join();
    let got = got.expect("waiters are woken, not left waiting");
    let why = got.as_ref().expect_err("the scan failed");
    assert!(why.contains("the scan met a strange file"), "{why}");
}

/// F9 (rule pin: passes before the fix too): a scan that works is handed to every waiter,
/// including one that started waiting before.
#[tokio::test(flavor = "current_thread")]
async fn f9_a_finished_scan_reaches_every_waiter() {
    let ready: Arc<Ready<Result<u32, String>>> = Arc::new(Ready::new());
    assert!(ready.now().is_none());
    let filler = ready.clone();
    let scan = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        filler.fill(|| Ok(7));
    });
    let got = tokio::time::timeout(Duration::from_secs(5), ready.get()).await;
    scan.join().unwrap();
    assert_eq!(got.unwrap(), &Ok(7));
    assert_eq!(ready.now(), Some(&Ok(7)));
}

/// F11: the rescan timer's first tick comes one interval after the start, not at once; the
/// startup scan has just read everything.
#[tokio::test(start_paused = true)]
async fn f11_the_first_rescan_waits_a_whole_interval() {
    let mut timer = rescan_timer(Duration::from_secs(5));
    let early = tokio::time::timeout(Duration::from_millis(4_900), timer.tick()).await;
    assert!(early.is_err(), "the timer ticked at once");
    let on_time = tokio::time::timeout(Duration::from_millis(200), timer.tick()).await;
    assert!(on_time.is_ok(), "the first tick comes after one interval");
}

/// Found by the real-app bench while fixing F3: with no capability, Tauri refused the window's
/// `listen`, so no overview, CLI status or history event ever reached the UI. Hive's own page may
/// listen and unlisten, and nothing more. Since Phase 7b.5 (review RV1) the grant names the main
/// webview, not the window: a window's grant also reaches its child webviews, and the preview
/// pane is one.
#[test]
fn the_main_window_may_listen_for_hives_events() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/capabilities/default.json");
    let text = std::fs::read_to_string(path).expect("the capability file");
    let capability: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(capability["webviews"], serde_json::json!(["main"]));
    assert!(
        capability.get("windows").is_none(),
        "a window's grant reaches the preview pane"
    );
    assert_eq!(
        capability["permissions"],
        serde_json::json!(["core:event:allow-listen", "core:event:allow-unlisten"])
    );
}

/// F14 (coverage): the tick reacts to a focus change once, and ignores a repeated event.
#[test]
fn f14_focus_changes_are_reported_once() {
    let mut focus = Focus::new();
    assert!(focus.is_active(), "the window starts focused");
    assert_eq!(focus.change(true), None);
    assert_eq!(focus.change(false), Some(false));
    assert!(!focus.is_active());
    assert_eq!(focus.change(false), None);
    assert_eq!(focus.change(true), Some(true));
}
