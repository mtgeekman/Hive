//! Hive's own page dying or hanging, as the shell sees it (Phase 7b.53). The rules are core's
//! (`hive_core::page_health`); the box is Windows' own (`hive_platform::ask`), since the page that
//! would draw one is the thing that failed.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use hive_core::page_health::{
    Act, CLOSE_ANSWER, CloseWatch, Failures, Pick, RELOADS, Stops, Why, note, question,
};
use hive_platform::{FailureKind, PageFailure, Question};
use tauri::{AppHandle, Emitter, Manager, Webview};
use tokio::sync::oneshot;

use crate::hive::{self, CloseAsked, Hive};
use crate::home;
use crate::preview::{self, ByController, MAIN};

static CLOSE: Mutex<Option<CloseWatch>> = Mutex::new(None);

/// Runs `f` on the close watch, holding its lock no longer.
fn watch<T>(f: impl FnOnce(&mut CloseWatch) -> T) -> T {
    f(hive::lock(&CLOSE).get_or_insert_default())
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
            std::thread::spawn(move || ask(&app, Why::Stuck));
        }
    });
}

/// The page shows the close question (`close_shown`).
pub fn close_shown() {
    watch(CloseWatch::shown);
}

/// Asks in a box of Windows' own and does what the user picks. Holds its thread; the watch has
/// said that no other box is up.
fn ask(app: &AppHandle, why: Why) {
    // With WebView2 gone there is nothing to load the page again with.
    let why = if GONE.load(SeqCst) { Why::Gone } else { why };
    // What runs now, not when the page failed.
    let stops = hive::close_asked(app).map_or_else(Stops::default, |asked| Stops {
        sessions: asked.sessions,
        remote: asked.remote,
        terminals: asked.terminals.len(),
    });
    let asked = question(why, stops);
    let buttons: Vec<&str> = asked.buttons.iter().map(|(label, _)| *label).collect();
    let clicked = hive_platform::ask(Question {
        title: "Hive",
        heading: asked.heading,
        text: &asked.text,
        buttons: &buttons,
    });
    watch(CloseWatch::answered);
    let pick = match clicked {
        Ok(at) => asked.buttons.get(at).map_or(Pick::Nothing, |b| b.1),
        Err(e) => return write(&format!("{why:?}: the question did not show: {e}")),
    };
    write(&format!("{why:?}: asked, the user picked {pick:?}"));
    match pick {
        Pick::Reload => revive(app),
        Pick::Close => hive::close(app),
        Pick::Nothing => {}
    }
}

/// Asks on a thread of its own, unless a box is up.
fn ask_apart(app: &AppHandle, why: Why) {
    if watch(CloseWatch::may_ask) {
        let app = app.clone();
        std::thread::spawn(move || ask(&app, why));
    }
}

/// Set once WebView2's browser process ended: no page comes back in this run.
static GONE: AtomicBool = AtomicBool::new(false);
/// Set while Hive ends the page's process itself, so its end is no crash.
static ENDING: AtomicBool = AtomicBool::new(false);
/// How many pages the main webview has begun.
static BEGUN: AtomicU64 = AtomicU64::new(0);

/// How long a page has to begin again: past it a hung one's process is ended, and past it again
/// Hive says it cannot be brought back.
const BEGINS_IN: Duration = Duration::from_secs(3);

/// Whether a page has begun since `seen`, waiting [`BEGINS_IN`] for one.
fn begins_after(seen: u64) -> bool {
    let until = Instant::now() + BEGINS_IN;
    while Instant::now() < until {
        if BEGUN.load(SeqCst) != seen {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

/// The user's Reload: the page loads again, its process ended first when it hangs and takes no
/// notice. Holds its thread.
fn revive(app: &AppHandle) {
    failures(Failures::forget);
    let seen = BEGUN.load(SeqCst);
    reload(app);
    if begins_after(seen) {
        return write("the page began again");
    }
    let Some(page) = app.get_webview(MAIN) else {
        return;
    };
    ENDING.store(true, SeqCst);
    let (done, ended) = oneshot::channel();
    let ended = preview::by_controller(&page, ByController::EndPage(done))
        .and_then(|()| ended.blocking_recv().map_err(|e| e.to_string())?);
    match ended {
        // Its end is heard as a failure, which loads the page (`heard`).
        Ok(_) if begins_after(seen) => {
            write("the page hung; its process was ended and it began again")
        }
        Ok(_) => cannot(app, "the page's process was ended and no page began"),
        Err(e) => cannot(app, &e),
    }
}

fn cannot(app: &AppHandle, why: &str) {
    ENDING.store(false, SeqCst);
    write(&format!("the page was not brought back: {why}"));
    GONE.store(true, SeqCst);
    ask_apart(app, Why::Gone);
}

/// Hears each failure of Hive's own page from now on.
pub fn hear(app: &AppHandle) {
    let Some(page) = app.get_webview(MAIN) else {
        return eprintln!("hive: there is no page to watch");
    };
    let app = app.clone();
    let heard = move |failure| {
        // Off WebView2's event, which must return before the page is touched.
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || heard(&app, failure));
    };
    if let Err(e) = preview::by_controller(&page, ByController::Failures(Box::new(heard))) {
        eprintln!("hive: {e}");
    }
}

/// Notes each failure of a preview page. WebView2 shows its own error page there, with a refresh,
/// and Hive's page has nothing to do with it.
pub fn hear_preview(page: &Webview) {
    let heard = |failure: PageFailure| {
        // Every page hears the browser's end and what WebView2 mends; Hive's own says those.
        if matches!(
            failure.kind,
            FailureKind::PageExited | FailureKind::PageHung
        ) {
            tauri::async_runtime::spawn_blocking(move || {
                write(&format!("a preview page: {}", said(&failure)))
            });
        }
    };
    if let Err(e) = preview::by_controller(page, ByController::Failures(Box::new(heard))) {
        eprintln!("hive: {e}");
    }
}

fn heard(app: &AppHandle, failure: PageFailure) {
    // The pages end with Hive.
    if hive::closing() {
        return;
    }
    if failure.kind == FailureKind::PageExited && ENDING.swap(false, SeqCst) {
        return reload(app);
    }
    let act = failures(|f| f.heard(failure.kind, Instant::now()));
    let what = said(&failure);
    match act {
        Act::Reload(nth) => {
            reload(app);
            write(&format!("{what}; loaded again ({nth} of {RELOADS})"));
        }
        Act::AskFailing => {
            write(&format!("{what}; not loaded again by itself"));
            ask_apart(app, Why::Failing);
        }
        Act::AskGone => {
            GONE.store(true, SeqCst);
            write(&what);
            ask_apart(app, Why::Gone);
        }
        Act::Note => write(&what),
        Act::Nothing => {}
    }
}

/// A failure in the log's words.
fn said(failure: &PageFailure) -> String {
    let mut text = match failure.kind {
        FailureKind::PageExited => "the page's process ended".to_owned(),
        FailureKind::PageHung => "the page does not answer".to_owned(),
        FailureKind::BrowserExited => "WebView2's browser process ended".to_owned(),
        FailureKind::Other(kind) => format!("a WebView2 process ended (kind {kind})"),
    };
    if let Some(reason) = failure.reason {
        text.push_str(&format!(", {reason}"));
    }
    if let Some(code) = failure.exit_code {
        text.push_str(&format!(", exit code {code:#x}"));
    }
    text
}

static FAILURES: Mutex<Option<Failures>> = Mutex::new(None);

fn failures<T>(f: impl FnOnce(&mut Failures) -> T) -> T {
    f(hive::lock(&FAILURES).get_or_insert_default())
}

/// A line in the log of page failures.
fn write(what: &str) {
    let noted = home::get()
        .ok_or_else(|| "Hive has no folder".to_owned())
        .and_then(|home| note(&home.data, SystemTime::now(), what).map_err(|e| e.to_string()));
    if let Err(e) = noted {
        eprintln!("hive: {what} (not in the log: {e})");
    }
}

/// Loads Hive's page again. What ran goes on: it lives in this process, not the page.
fn reload(app: &AppHandle) {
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
    BEGUN.fetch_add(1, SeqCst);
    // A page that begins late, after Hive gave it up, is back all the same.
    GONE.store(false, SeqCst);
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        preview::stow_all(&app);
        if let Some(hive) = app.try_state::<Arc<Hive>>() {
            hive.page_began();
        }
    });
}
