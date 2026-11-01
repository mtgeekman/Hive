//! Live-elsewhere detection against fake-claude's `agents --json`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hive_core::live::{Live, LiveWatch, Whereabouts, guess, poll};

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
    let live = poll(fake_claude().as_os_str(), &[]).await;
    let why = live.unavailable().unwrap();
    assert!(
        why.contains("agents --json failed") && why.contains("FAKE_CLAUDE_AGENTS is not set"),
        "{why}"
    );
    let live = poll(
        fake_claude().as_os_str(),
        &listing(tmp.path(), "Usage: claude"),
    )
    .await;
    let why = live.unavailable().unwrap();
    assert!(why.contains("cannot read"), "{why}");
    let missing = tmp.path().join("no-such-claude.exe");
    let live = poll(missing.as_os_str(), &[]).await;
    let why = live.unavailable().unwrap();
    assert!(why.starts_with("cannot run"), "{why}");
}

/// Item 138: what the process list and the transcript's last write can say when the listing fails.
#[test]
fn the_fallback_says_only_what_it_can_tell() {
    use hive_core::live::RECENT_WRITE_MS;
    use std::collections::HashSet;

    let guessed = |runners: &[u32]| Live::Guessed {
        why: "down".into(),
        runners: runners.to_vec(),
    };
    let hive: HashSet<u32> = [7].into();
    let (recent, old) = (Some(1000), Some(RECENT_WRITE_MS + 1));
    let at = |live: &Live, written| live.whereabouts_written("s", &hive, written);

    // Nothing but Hive's own: nothing else can hold it, however recently it was written.
    assert_eq!(at(&guessed(&[]), recent), Whereabouts::NotLive);
    assert_eq!(at(&guessed(&[7]), recent), Whereabouts::NotLive);
    // One elsewhere and a recent write: taken as live there, so read only, with Fork.
    assert_eq!(
        at(&guessed(&[7, 9]), recent),
        Whereabouts::Elsewhere { busy: true }
    );
    assert_eq!(
        at(&guessed(&[9]), Some(RECENT_WRITE_MS)),
        Whereabouts::Elsewhere { busy: true }
    );
    // One elsewhere and no recent write, or no transcript: the user decides, as before.
    assert_eq!(at(&guessed(&[9]), old), Whereabouts::Unknown);
    assert_eq!(at(&guessed(&[9]), None), Whereabouts::Unknown);
    // The list itself failing says nothing.
    let unavailable = Live::Unavailable("down".into());
    assert_eq!(at(&unavailable, recent), Whereabouts::Unknown);
    // The engine, which has no transcript to ask about, keeps to what the list says.
    assert_eq!(guessed(&[9]).whereabouts("s", &hive), Whereabouts::Unknown);
    assert_eq!(guessed(&[7]).whereabouts("s", &hive), Whereabouts::NotLive);
}

/// A listing is left alone, and one that failed keeps why it did. Which processes run here is the
/// machine's, so only the shape is held; off Windows the list itself fails and it stays unavailable.
#[test]
fn a_guess_keeps_a_listing_and_says_why_it_guessed() {
    assert_eq!(guess(Live::Listed(Vec::new())), Live::Listed(Vec::new()));
    let guessed = guess(Live::Unavailable("down".into()));
    assert_eq!(guessed.unavailable(), Some("down"));
    assert_eq!(
        matches!(guessed, Live::Guessed { .. }),
        cfg!(windows),
        "{guessed:?}"
    );
}

/// A listing that works is read as ever, whatever the transcript's write says.
#[test]
fn a_listing_is_not_second_guessed_by_a_recent_write() {
    let none = std::collections::HashSet::new();
    assert_eq!(
        Live::Listed(Vec::new()).whereabouts_written("s", &none, Some(0)),
        Whereabouts::NotLive
    );
}

#[tokio::test]
async fn the_watch_polls_pauses_and_polls_on_demand() {
    let tmp = tempfile::tempdir().unwrap();
    let env = listing(tmp.path(), TWO);
    let mut watch = LiveWatch::start(fake_claude().into(), env, Duration::from_millis(150), false);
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
