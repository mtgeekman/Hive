//! Hive's own page dying or hanging, as the shell sees it (Phase 7b.53). The rules are core's
//! (`hive_core::page_health`); the box is Windows' own (`hive_platform::ask`), since the page that
//! would draw one is the thing that failed.

use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use hive_core::page_health::{
    Act, CLOSE_ANSWER, CloseWatch, Failures, Pick, RELOADS, Recovery, Stops, Why, note, question,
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
        // The box may lie behind the window whose X was pressed.
        if watch(|w| w.asking()) {
            hive_platform::raise_box();
        }
        return;
    };
    let seen = recovery(|r| r.begun());
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(CLOSE_ANSWER).await;
        if recovery(|r| r.begun_since(seen)) {
            // The page that was told is gone; the one that began since can ask.
            if watch(|w| w.told_an_old_page(wait)) && !hive::closing() {
                match hive::close_asked(&app) {
                    Some(asked) => ask_to_close(&app, asked),
                    None => hive::close(&app),
                }
            }
            return;
        }
        if watch(|w| w.time_up(wait)) {
            // A thread of its own: the box holds it until the user answers.
            std::thread::spawn(move || ask(&app, Why::Stuck, seen));
        }
    });
}

/// The page shows the close question (`close_shown`).
pub fn close_shown() {
    watch(CloseWatch::shown);
}

/// Asks in a box of Windows' own and does what the user picks. Holds its thread; the watch has
/// said that no other box is up. The box goes by itself once a page has begun since `seen`.
fn ask(app: &AppHandle, why: Why, seen: u64) {
    // A page that began meanwhile leaves nothing to ask, nor does a Hive that is closing.
    let over = || hive::closing() || recovery(|r| r.begun_since(seen));
    if over() {
        return watch(CloseWatch::answered);
    }
    let why = recovery(|r| r.asks(why));
    // What runs now, not when the page failed.
    let stops = hive::close_asked(app).map_or_else(Stops::default, |asked| Stops {
        sessions: asked.sessions,
        remote: asked.remote,
        terminals: asked.terminals.len(),
        unsaved: asked.unsaved,
    });
    let asked = question(why, stops);
    let buttons: Vec<&str> = asked.buttons.iter().map(|(label, _)| *label).collect();
    let clicked = std::thread::scope(|scope| {
        let (answered, up) = std::sync::mpsc::channel::<()>();
        // Looks again and again, since a page can begin before the box is there to take away.
        scope.spawn(move || {
            while up.recv_timeout(LOOKS_EVERY) == Err(RecvTimeoutError::Timeout) {
                if over() {
                    hive_platform::dismiss_box();
                }
            }
        });
        let clicked = hive_platform::ask(Question {
            title: "Hive",
            heading: asked.heading,
            text: &asked.text,
            buttons: &buttons,
        });
        drop(answered);
        clicked
    });
    watch(CloseWatch::answered);
    let pick = match clicked {
        Ok(at) => asked.buttons.get(at).map_or(Pick::Nothing, |b| b.1),
        Err(e) => return write(&format!("{why:?}: the question did not show: {e}")),
    };
    write(&format!("{why:?}: asked, answered {pick:?}"));
    match pick {
        Pick::Reload => revive(app),
        Pick::Close => hive::close(app),
        Pick::Nothing => {}
    }
}

/// Asks on a thread of its own, unless a box is up. `seen`: the pages begun as the need arose.
fn ask_apart(app: &AppHandle, why: Why, seen: u64) {
    if watch(CloseWatch::may_ask) {
        let app = app.clone();
        std::thread::spawn(move || ask(&app, why, seen));
    }
}

/// How often a box that is up looks whether what it asks about is over.
const LOOKS_EVERY: Duration = Duration::from_millis(250);
/// How long a page has to begin when it loads again; past it a hung one's process is ended.
const BEGINS_IN: Duration = Duration::from_secs(3);
/// How long one has after that: a PC out of memory starts a process slowly.
const BEGINS_ANEW_IN: Duration = Duration::from_secs(15);
/// How long WebView2 has to name and end the page's process.
const ENDS_IN: Duration = Duration::from_secs(5);

/// Whether a page has begun since `seen`, waiting `most` for one.
fn begins_after(seen: u64, most: Duration) -> bool {
    let until = Instant::now() + most;
    loop {
        if recovery(|r| r.begun_since(seen)) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The user's Reload: the page loads again, its process ended first when it hangs and takes no
/// notice. Holds its thread.
fn revive(app: &AppHandle) {
    let seen = recovery(Recovery::reviving);
    reload(app);
    if begins_after(seen, BEGINS_IN) {
        return write("the page began again");
    }
    let ended = end_page(app, seen);
    if let Err(e) = &ended {
        recovery(Recovery::not_ended);
        write(&format!("the page's process was not ended: {e}"));
    }
    // Its end is heard as a failure, which loads the page (`heard`).
    if begins_after(seen, BEGINS_ANEW_IN) {
        return write(match ended {
            Ok(_) => "the page hung; its process was ended and it began again",
            Err(_) => "the page began again",
        });
    }
    recovery(Recovery::not_ended);
    write("no page has begun");
    ask_apart(app, Why::NotBack, seen);
}

/// Ends the main page's process, unless a page has begun since `seen` or WebView2 took too long.
fn end_page(app: &AppHandle, seen: u64) -> hive_platform::Ended {
    let page = app.get_webview(MAIN).ok_or("there is no page")?;
    let given_up = Arc::new(AtomicBool::new(false));
    let gave_up = given_up.clone();
    let still = move || !gave_up.load(SeqCst) && recovery(|r| r.may_end(seen));
    let (done, ended) = oneshot::channel();
    preview::by_controller(
        &page,
        ByController::EndPage {
            still: Box::new(still),
            done,
        },
    )?;
    tauri::async_runtime::block_on(async { tokio::time::timeout(ENDS_IN, ended).await })
        .map_err(|_| {
            given_up.store(true, SeqCst);
            "WebView2 did not answer".to_owned()
        })?
        .map_err(|e| e.to_string())?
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
    let hangs = Mutex::new(Failures::default());
    let heard = move |failure: PageFailure| {
        // Every page hears the browser's end and what WebView2 mends; Hive's own says those.
        let noted = match failure.kind {
            FailureKind::PageExited => true,
            FailureKind::PageHung => {
                hive::lock(&hangs).heard(failure.kind, Instant::now()) == Act::Note
            }
            _ => false,
        };
        if noted {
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
    let (act, seen) = recovery(|r| (r.heard(failure.kind, Instant::now()), r.begun()));
    let what = said(&failure);
    match act {
        Act::Reload(nth) => {
            reload(app);
            write(&format!("{what}; loaded again ({nth} of {RELOADS})"));
        }
        Act::LoadEnded => reload(app),
        Act::AskFailing => {
            write(&format!("{what}; not loaded again by itself"));
            ask_apart(app, Why::Failing, seen);
        }
        Act::AskGone => {
            write(&what);
            ask_apart(app, Why::Gone, seen);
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
    // A page that hangs has not exited: WebView2 gives 259 there, "still active".
    if failure.kind != FailureKind::PageHung
        && let Some(code) = failure.exit_code
    {
        text.push_str(&format!(", exit code {code:#x}"));
    }
    text
}

static RECOVERY: Mutex<Option<Recovery>> = Mutex::new(None);

/// Runs `f` on what is known of the page's state, holding its lock no longer.
fn recovery<T>(f: impl FnOnce(&mut Recovery) -> T) -> T {
    f(hive::lock(&RECOVERY).get_or_insert_default())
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
    recovery(Recovery::began);
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        preview::stow_all(&app);
        if let Some(hive) = app.try_state::<Arc<Hive>>() {
            hive.page_began();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hung_page_is_not_said_to_have_exited() {
        let failure = |kind| PageFailure {
            kind,
            reason: Some("unresponsive"),
            exit_code: Some(259),
        };
        assert_eq!(
            said(&failure(FailureKind::PageHung)),
            "the page does not answer, unresponsive"
        );
        assert!(said(&failure(FailureKind::PageExited)).ends_with("exit code 0x103"));
    }
}
