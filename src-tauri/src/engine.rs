//! The shell's side of the session engine: what it says reaches the UI as events, a session it
//! says has grown is read from its transcript, and the taskbar shows when a session needs the
//! user (a flash while the window is in the background, and a badge; decided at the 5b open).

use std::sync::Arc;

use hive_core::engine::{Engine, EngineConfig, Update};
use hive_core::notes::ProjectNotes;
use hive_core::render::Change;
use hive_core::state::SessionPage;
use tauri::{AppHandle, Emitter, Manager, UserAttentionType};
use tokio::sync::mpsc;

use crate::hive::{Hive, OVERVIEW_EVENT, program};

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

/// Forwards the engine's updates until the engine stops.
pub async fn forward(
    app: AppHandle,
    hive: Arc<Hive>,
    mut updates: mpsc::UnboundedReceiver<Update>,
) {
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
            Update::Grew { session } => follow(&app, &hive, session).await,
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
                // Kept for the next run's top bar; this run shows it either way.
                match hive
                    .with_state(move |state| state.set_plan_usage(usage))
                    .await
                {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) | Err(e) => eprintln!("hive: {e}"),
                }
            }
        }
    }
}

/// Reads what the session's transcript gained and sends it to the UI: on the engine's hint for
/// Hive's own sessions, and on the UI's asking for a session live in another window, whose view
/// follows its file (`follow_session`).
pub async fn follow(app: &AppHandle, hive: &Arc<Hive>, session: String) {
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
