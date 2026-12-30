//! Hive's own page dying or hanging, as the shell sees it (Phase 7b.53). The rules are core's
//! (`hive_core::page_health`); the box is Windows' own (`hive_platform::ask`), since the page that
//! would draw one is the thing that failed.

use std::sync::{Arc, Mutex, MutexGuard};

use hive_core::page_health::{CLOSE_ANSWER, CloseWatch, Stops, stuck_text};
use hive_platform::Question;
use tauri::{AppHandle, Emitter, Manager};

use crate::hive::{self, CloseAsked, Hive};
use crate::preview::{self, MAIN};

static CLOSE: Mutex<Option<CloseWatch>> = Mutex::new(None);

/// Runs `f` on the close watch, holding its lock no longer.
fn watch<T>(f: impl FnOnce(&mut CloseWatch) -> T) -> T {
    let mut held: MutexGuard<'_, Option<CloseWatch>> =
        CLOSE.lock().unwrap_or_else(|e| e.into_inner());
    f(held.get_or_insert_default())
}

/// The window's X with something running: the page asks, and when it shows nothing in
/// [`CLOSE_ANSWER`], the shell does.
pub fn ask_to_close(app: &AppHandle, asked: CloseAsked) {
    let _ = app.emit(crate::engine::CLOSE_EVENT, asked);
    let Some(wait) = watch(CloseWatch::pressed) else {
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(CLOSE_ANSWER).await;
        if watch(|w| w.time_up(wait)) {
            // A thread of its own: the box holds it until the user answers.
            std::thread::spawn(move || ask_stuck(&app));
        }
    });
}

/// The page shows the close question (`close_shown`).
pub fn close_shown() {
    watch(CloseWatch::shown);
}

fn ask_stuck(app: &AppHandle) {
    // What runs now, 3 s on, not when X was pressed.
    let stops = hive::close_asked(app).map_or_else(Stops::default, |asked| Stops {
        sessions: asked.sessions,
        remote: asked.remote,
        terminals: asked.terminals.len(),
    });
    let clicked = hive_platform::ask(Question {
        title: "Hive",
        heading: "Hive's page isn't answering",
        text: &stuck_text(stops),
        buttons: &["Reload the page", "Close Hive", "Keep waiting"],
    });
    watch(CloseWatch::answered);
    match clicked {
        Ok(0) => reload(app),
        Ok(1) => hive::close(app),
        Ok(_) => {}
        Err(e) => eprintln!("hive: the question about the stuck page did not show: {e}"),
    }
}

/// Loads Hive's page again. What ran goes on: it lives in this process, not the page.
pub fn reload(app: &AppHandle) {
    let Some(page) = app.get_webview(MAIN) else {
        return eprintln!("hive: there is no page to load again");
    };
    if let Err(e) = page.reload() {
        eprintln!("hive: the page did not load again: {e}");
    }
}

/// A new page begins in the main webview, however it came to: the old one is gone with no word,
/// so what it had told the shell goes too. Its editors' unsaved text would have had closing ask
/// for ever, and its open preview page would have lain over the new one. The first page finds
/// neither.
pub fn began(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        preview::stow_all(&app);
        if let Some(hive) = app.try_state::<Arc<Hive>>() {
            hive.page_began();
        }
    });
}
