//! Live-elsewhere detection against fake-claude's `agents --json`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hive_core::live::{Live, LiveWatch, poll};

/// fake-claude from the same build. `cargo test --workspace` builds it before any test runs.
fn fake_claude() -> PathBuf {
    let deps = std::env::current_exe().unwrap();
    let dir = deps.parent().unwrap().parent().unwrap();
    let exe = dir.join(format!("fake-claude{}", std::env::consts::EXE_SUFFIX));
    assert!(
        exe.is_file(),
        "{} is missing; run `cargo test --workspace` so it is built",
        exe.display()
    );
    exe
}

fn listing(dir: &Path, text: &str) -> Vec<(OsString, OsString)> {
    let file = dir.join("agents.json");
    std::fs::write(&file, text).unwrap();
    vec![("FAKE_CLAUDE_AGENTS".into(), file.into())]
}

const TWO: &str = r#"[{"pid": 41, "cwd": "E:\\a", "kind": "interactive", "startedAt": 1760000000000,
  "sessionId": "s1", "name": "one", "status": "busy"},
 {"pid": 42, "cwd": "E:\\b", "kind": "interactive", "startedAt": 1760000000001,
  "sessionId": "s2", "name": "two", "status": "idle"}]"#;

#[tokio::test]
async fn a_listing_is_read() {
    let tmp = tempfile::tempdir().unwrap();
    let Live::Listed(agents) = poll(fake_claude().as_os_str(), &listing(tmp.path(), TWO)).await
    else {
        panic!()
    };
    let sessions: Vec<(&str, u32, &str)> = agents
        .iter()
        .map(|a| (a.session_id.as_str(), a.pid, a.status.as_str()))
        .collect();
    assert_eq!(sessions, [("s1", 41, "busy"), ("s2", 42, "idle")]);
}

#[tokio::test]
async fn a_failed_command_or_bad_output_is_unavailable() {
    let tmp = tempfile::tempdir().unwrap();
    let Live::Unavailable(why) = poll(fake_claude().as_os_str(), &[]).await else {
        panic!()
    };
    assert!(
        why.contains("agents --json failed") && why.contains("FAKE_CLAUDE_AGENTS is not set"),
        "{why}"
    );
    let Live::Unavailable(why) = poll(
        fake_claude().as_os_str(),
        &listing(tmp.path(), "Usage: claude"),
    )
    .await
    else {
        panic!()
    };
    assert!(why.contains("cannot read"), "{why}");
    let missing = tmp.path().join("no-such-claude.exe");
    let Live::Unavailable(why) = poll(missing.as_os_str(), &[]).await else {
        panic!()
    };
    assert!(why.starts_with("cannot run"), "{why}");
}

#[tokio::test]
async fn the_watch_polls_pauses_and_polls_on_demand() {
    let tmp = tempfile::tempdir().unwrap();
    let env = listing(tmp.path(), TWO);
    let mut watch = LiveWatch::start(fake_claude().into(), env, Duration::from_millis(150));
    let wait = Duration::from_secs(20);
    let first = tokio::time::timeout(wait, watch.changed()).await.unwrap();
    assert!(
        matches!(first, Some(Live::Listed(ref a)) if a.len() == 2),
        "{first:?}"
    );
    assert_eq!(watch.latest(), first);
    tokio::time::timeout(wait, watch.changed())
        .await
        .expect("polls again after the interval");

    watch.pause();
    // A poll already running when the pause arrived may still report once; then nothing.
    let quiet = Duration::from_millis(1500);
    let mut late = 0;
    while tokio::time::timeout(quiet, watch.changed()).await.is_ok() {
        late += 1;
        assert!(late <= 1, "a paused watch kept polling");
    }

    watch.poll_now();
    tokio::time::timeout(wait, watch.changed())
        .await
        .expect("poll_now polls while paused");
    let again = tokio::time::timeout(quiet, watch.changed()).await;
    assert!(again.is_err(), "poll_now polled more than once");

    watch.resume();
    tokio::time::timeout(wait, watch.changed())
        .await
        .expect("resume polls at once");
    tokio::time::timeout(wait, watch.changed())
        .await
        .expect("and keeps polling");
}
