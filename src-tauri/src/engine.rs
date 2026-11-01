//! The shell's side of the session engine: what it says reaches the UI as events, a session it
//! says has grown is read from its transcript, and the taskbar shows when a session needs the
//! user (a flash while the window is in the background, and a badge; decided at the 5b open).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use hive_core::engine::{Engine, EngineConfig, PlanUsage, Update};
use hive_core::notes::ProjectNotes;
use hive_core::render::Change;
use hive_core::state::SessionPage;
use tauri::{AppHandle, Emitter, Manager, UserAttentionType};
use tokio::sync::mpsc;

use crate::hive::{Hive, OVERVIEW_EVENT, lock, program};

/// A session's live state changed.
pub const LIVE_EVENT: &str = "live-state";
/// Text streamed into the reply being written.
pub const TEXT_EVENT: &str = "live-text";
/// Rows read from a session's transcript as it grew.
pub const GREW_EVENT: &str = "session-grew";
/// A process Hive runs reported the plan's usage limits (Phase 7b.3).
pub const USAGE_EVENT: &str = "plan-usage";
/// A session's process said what fills its context, as the UI asked (Phase 7b.3).
pub const CONTEXT_EVENT: &str = "context-usage";
/// A project's notes changed as the user accepted a session's proposal (Phase 7b.7).
pub const NOTES_EVENT: &str = "notes-changed";
/// The user asked to close Hive while a turn ran, a card waited, Remote Control was on or a
/// terminal ran a command (`hive::CloseAsked` says which).
pub const CLOSE_EVENT: &str = "close-asked";

/// The engine for Hive's own processes, and the task that forwards what it says.
pub fn start() -> (Engine, mpsc::UnboundedReceiver<Update>) {
    let mut config = EngineConfig::new(program());
    config.customize = crate::bench::replays();
    // Each process gets the preview pane's tools (Phase 7b.6), which `preview::run` carries out.
    config.host_tools = true;
    config.guess_live = true;
    // The engine's owner task runs on Tauri's runtime.
    tauri::async_runtime::block_on(async move { Engine::start(config) })
}

/// The `notes-changed` event: a project's notes as they now read.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct NotesChanged {
    project: String,
    notes: ProjectNotes,
}

/// The `session-grew` event.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Grew {
    session: String,
    changes: Vec<Change>,
    /// The session's last page, when this read opened it (its transcript had just appeared).
    opened: Option<SessionPage>,
    /// Why the transcript could not be read.
    error: Option<String>,
}

/// Which sessions' growth is being read, and whether another read was asked for during it: one
/// read at a time for each session, so two cannot answer out of order, and none is lost
/// (the engine's hints and the UI's poll both ask, 5b's closing re-review).
#[derive(Default)]
pub struct Follows {
    reading: Mutex<HashMap<String, bool>>,
}

impl Follows {
    /// Whether the caller is to read `session` now; if not, the read under way goes round again.
    fn begin(&self, session: &str) -> bool {
        let mut reading = lock(&self.reading);
        match reading.get_mut(session) {
            Some(again) => {
                *again = true;
                false
            }
            None => {
                reading.insert(session.to_owned(), false);
                true
            }
        }
    }

    /// Whether the caller is to read `session` once more, asked for since it began; if not, it has
    /// let go of the session.
    fn finish(&self, session: &str) -> bool {
        let mut reading = lock(&self.reading);
        if reading.get(session) == Some(&true) {
            reading.insert(session.to_owned(), false);
            true
        } else {
            reading.remove(session);
            false
        }
    }
}

/// Keeps the plan's usage for the next run's top bar, each in the order it came (7b.3 review RV7).
async fn keep_usage(hive: Arc<Hive>, usages: mpsc::UnboundedReceiver<PlanUsage>) {
    one_at_a_time(usages, move |usage| {
        let hive = hive.clone();
        async move {
            match hive
                .with_state(move |state| state.set_plan_usage(usage))
                .await
            {
                Ok(Ok(())) => {}
                Ok(Err(e)) | Err(e) => eprintln!("hive: {e}"),
            }
        }
    })
    .await;
}

/// Does `act` on each thing in the order it came, each done before the next begins, until the
/// sender is gone.
async fn one_at_a_time<T, F: Future<Output = ()>>(
    mut things: mpsc::UnboundedReceiver<T>,
    mut act: impl FnMut(T) -> F,
) {
    while let Some(thing) = things.recv().await {
        act(thing).await;
    }
}

/// Forwards the engine's updates until the engine stops. A read or a save here would hold up what
/// is said after it, a turn's streamed text and its cards among them (5b review R6), so each runs
/// on its own.
pub async fn forward(
    app: AppHandle,
    hive: Arc<Hive>,
    mut updates: mpsc::UnboundedReceiver<Update>,
) {
    let (keep, usages) = mpsc::unbounded_channel();
    tauri::async_runtime::spawn(keep_usage(hive.clone(), usages));
    let mut waiting = 0;
    while let Some(update) = updates.recv().await {
        match update {
            Update::State(state) => {
                let _ = app.emit(LIVE_EVENT, &*state);
                let now = hive.engine().needing_you();
                if now != waiting {
                    attention(&app, waiting, now);
                    waiting = now;
                }
            }
            Update::Text(delta) => {
                let _ = app.emit(TEXT_EVENT, delta);
            }
            Update::Grew { session } => {
                let (app, hive) = (app.clone(), hive.clone());
                tauri::async_runtime::spawn(async move { follow(&app, &hive, session).await });
            }
            Update::Context(breakdown) => {
                let _ = app.emit(CONTEXT_EVENT, &*breakdown);
            }
            Update::Notes { project, notes } => {
                let _ = app.emit(NOTES_EVENT, NotesChanged { project, notes });
            }
            // A call can wait on a page's load for 30 s: it runs on its own.
            Update::Preview(call) => {
                tauri::async_runtime::spawn(crate::preview::run(app.clone(), hive.clone(), *call));
            }
            Update::Usage(usage) => {
                let _ = app.emit(USAGE_EVENT, &usage);
                // This run shows it either way.
                let _ = keep.send(usage);
            }
        }
    }
}

/// Reads what the session's transcript gained and sends it to the UI: on the engine's hint for
/// Hive's own sessions, and on the UI's asking for a session live in another window, whose view
/// follows its file (`follow_session`). One read at a time for each session: asked during one,
/// this says nothing and that read goes round again.
pub async fn follow(app: &AppHandle, hive: &Arc<Hive>, session: String) {
    if !hive.follows().begin(&session) {
        return;
    }
    loop {
        read_growth(app, hive, session.clone()).await;
        if !hive.follows().finish(&session) {
            return;
        }
    }
}

async fn read_growth(app: &AppHandle, hive: &Arc<Hive>, session: String) {
    let id = session.clone();
    let grown = match hive.with_window(move |window| window.follow(&id)).await {
        Ok(Ok(grown)) => grown,
        Ok(Err(error)) | Err(error) => {
            let _ = app.emit(
                GREW_EVENT,
                Grew {
                    session,
                    changes: Vec::new(),
                    opened: None,
                    error: Some(error),
                },
            );
            return;
        }
    };
    if let Some(overview) = grown.overview {
        let _ = app.emit(OVERVIEW_EVENT, overview);
    }
    if grown.changes.is_empty() && grown.opened.is_none() {
        return;
    }
    let _ = app.emit(
        GREW_EVENT,
        Grew {
            session,
            changes: grown.changes,
            opened: grown.opened,
            error: None,
        },
    );
}

/// Flashes the taskbar button when more sessions wait than did and the window is in the
/// background, and keeps the badge on the button while any waits.
fn attention(app: &AppHandle, before: u32, now: u32) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if now > before && !window.is_focused().unwrap_or(false) {
        let _ = window.request_user_attention(Some(UserAttentionType::Informational));
    }
    if now == 0 {
        let _ = window.request_user_attention(None);
    }
    let description = match now {
        0 => String::new(),
        1 => "1 session needs you".to_owned(),
        n => format!("{n} sessions need you"),
    };
    tauri::async_runtime::spawn_blocking(move || {
        // The badge is a convenience; a taskbar that refuses it changes nothing else.
        if let Err(e) = hive_platform::set_badge(&window, now, &description) {
            eprintln!("hive: the taskbar badge was not set: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::Follows;

    /// Item 149: the first takes longest, and the saves still end in the order they came.
    #[tokio::test(start_paused = true)]
    async fn saves_run_in_the_order_they_came_each_done_before_the_next() {
        use std::sync::Arc as Shared;
        use std::time::Duration;

        use super::{Mutex, mpsc, one_at_a_time};

        let (send, things) = mpsc::unbounded_channel();
        for (name, ms) in [("first", 30_u64), ("second", 20), ("third", 10)] {
            send.send((name, ms)).unwrap();
        }
        drop(send);
        let log = Shared::new(Mutex::new(Vec::new()));
        let saw = log.clone();
        one_at_a_time(things, move |(name, ms)| {
            let saw = saw.clone();
            async move {
                saw.lock().unwrap().push(format!("{name} begins"));
                tokio::time::sleep(Duration::from_millis(ms)).await;
                saw.lock().unwrap().push(format!("{name} ends"));
            }
        })
        .await;
        assert_eq!(
            *log.lock().unwrap(),
            [
                "first begins",
                "first ends",
                "second begins",
                "second ends",
                "third begins",
                "third ends"
            ]
        );
    }

    #[test]
    fn one_read_at_a_time_for_a_session_and_others_are_free() {
        let follows = Follows::default();
        assert!(follows.begin("a"));
        assert!(!follows.begin("a"), "a read of it is under way");
        assert!(follows.begin("b"), "another session's is not held up");
    }

    #[test]
    fn a_read_asked_for_during_one_is_read_after_it_once() {
        let follows = Follows::default();
        assert!(follows.begin("a"));
        assert!(!follows.begin("a"));
        assert!(!follows.begin("a"), "two asks come to one more read");
        assert!(follows.finish("a"), "once more");
        assert!(!follows.finish("a"), "and no more");
    }

    #[test]
    fn a_read_asked_for_during_the_read_after_goes_round_again() {
        let follows = Follows::default();
        assert!(follows.begin("a"));
        assert!(!follows.begin("a"));
        assert!(follows.finish("a"));
        assert!(!follows.begin("a"));
        assert!(follows.finish("a"));
        assert!(!follows.finish("a"));
    }

    #[test]
    fn a_read_finished_lets_go_of_the_session() {
        let follows = Follows::default();
        assert!(follows.begin("a"));
        assert!(!follows.finish("a"));
        assert!(follows.begin("a"), "the next read is free to begin");
    }
}
