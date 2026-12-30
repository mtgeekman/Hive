//! The preview pane (Phase 7b.5, enhancement preview-pane) and its tools for Hive's own sessions
//! (Phase 7b.6, item 34). Each project's preview tab (Phase 7b.8, item 52: core's `preview_tabs`
//! keeps them) has its own page, a WebView2 inside Hive's window laid over the rectangle the chat
//! view keeps free beside the conversation: made when the tab first shows or a session first calls
//! a tool on it, hidden while another tab or project shows, closed with its tab or when the user
//! closes the pane (decided 2026-10-28). A page loads only http and https (the spec's pillar 3
//! amendments of 2026-10-27 and 2026-10-28), refuses any other scheme it navigates to, opens a
//! new window it asks for as a new tab, and says each address it loads to the main webview as
//! `preview-url` and each title it takes as `preview-title`, with its project and tab. A page cannot
//! call Hive's commands: the shell's invoke handler refuses a call from any webview but `main`
//! ([`may_invoke`], review RV1), and the capability names the main webview, not the window, so a
//! page gets no grant either.
//!
//! The tools ([`run`]) act on a page of the calling session's project's preview, the tab the call
//! names else the one that shows, shown or hidden: navigate, read the page, click, type, the
//! console, a script on a local page, and a screenshot; four more list, open, close and switch the
//! project's tabs (`tab_tool`), which tell the UI as `preview-tabs`. Each page tool runs
//! Hive's own script in the page (`preview_page.js`) through Tauri's `eval_with_callback`, which
//! first checks the page is on a host the session may open (7b.6 review finding 2); the
//! screenshot is WebView2's own, in `hive-platform`, as is the DevTools call for a page's size,
//! both reached from the one `cfg(windows)` site the spec allows outside it (decided 2026-10-28).
//!
//! A page is a native surface over Hive's, so nothing the UI draws can cover it; the UI hides it
//! instead whenever something should (another view, a dialog, the settings page).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use base64::Engine as _;
use hive_core::engine::PreviewCall;
use hive_core::preview_tabs::{self, NewWindow, TabsView};
use hive_core::preview_tools::{self, Hosts, Outcome, PreviewTool, Target, blocked};
use hive_core::state::Aimed;
use hive_platform::Captured;
use serde::Serialize;
use serde_json::{Value, json};
use tauri::webview::{NewWindowResponse, PageLoadEvent, WebviewBuilder};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Url, Webview, WebviewUrl};
use tokio::sync::oneshot;

use crate::hive::Hive;
use crate::preview_nav::{Nav, same_document};

/// Hive's own page: the one webview whose calls the shell takes.
pub const MAIN: &str = "main";
/// A tab's page is `preview-<n>`: unlike `main`, no capability names it.
const PAGE: &str = "preview-";

/// Whether a call from the webview `label` reaches Hive's commands: only Hive's own page's
/// (review RV1). The preview pages show pages the user or a session opens, so their calls are
/// refused whatever Tauri's rule for remote origins would allow.
pub fn may_invoke(label: &str) -> bool {
    label == MAIN
}

/// The event that says the address a tab's page is loading, to the main webview only.
pub const URL_EVENT: &str = "preview-url";
/// A session's call took a tab's page somewhere (Phase 7b.6): the UI keeps the address and
/// opens the pane if that project shows.
pub const DRIVEN_EVENT: &str = "preview-driven";
/// The shell changed a project's tabs (Phase 7b.8: a session's call opened one): the UI takes
/// the project's tabs as they now are.
pub const TABS_EVENT: &str = "preview-tabs";
/// A tab's page's title changed (Phase 7b.8): the strip calls the tab by it.
pub const TITLE_EVENT: &str = "preview-title";
/// A tab's page size a session asked for changed (7b.37): the pane says it, and offers a reset.
pub const VIEWPORT_EVENT: &str = "preview-viewport";

/// How long `navigate` waits for the page to load.
const LOAD_WAIT: Duration = Duration::from_secs(30);
/// How long a script in the page, a session's own included, may take to answer.
const SCRIPT_WAIT: Duration = Duration::from_secs(10);
/// How long WebView2 may take to draw a screenshot.
const CAPTURE_WAIT: Duration = Duration::from_secs(10);
/// How often a session's script is asked whether it has settled, or a page where it is.
const POLL: Duration = Duration::from_millis(50);
/// How long a move within the page may take to show in its address.
const WITHIN_WAIT: Duration = Duration::from_secs(2);
/// How long a click or a typing waits before saying where the page is (7b.35).
const AFTER_ACT: Duration = Duration::from_millis(150);
/// The most of a script's value `run_script` answers.
const VALUE_CHARS: usize = 20_000;

/// Hive's scripts for a page, as one object (see the file).
const PAGE_SCRIPT: &str = include_str!("preview_page.js");

/// Added at the start of every page load: keeps what the page writes to its console (the last
/// 200 lines) and its uncaught errors, for the `console` tool. The page's own console still gets
/// every line.
const CONSOLE_KEEPER: &str = r#"(() => {
  if (window.__hiveConsole) return;
  const kept = [];
  window.__hiveConsole = kept;
  const keep = (level, args) => {
    try {
      const text = args.map((a) => { try { return typeof a === "string" ? a : JSON.stringify(a); } catch (e) { return String(a); } }).join(" ");
      kept.push({ level, text: text.slice(0, 2000) });
      if (kept.length > 200) kept.shift();
    } catch (e) {}
  };
  for (const level of ["log", "info", "warn", "error", "debug"]) {
    const own = console[level];
    console[level] = function (...args) { keep(level, args); return own.apply(this, args); };
  }
  addEventListener("error", (e) => keep("error", [e.message + (e.filename ? " (" + e.filename + ":" + e.lineno + ")" : "")]));
  addEventListener("unhandledrejection", (e) => keep("error", ["Unhandled rejection: " + ((e.reason && e.reason.stack) || e.reason)]));
})();"#;

/// Where a page goes, in the window's logical pixels (CSS pixels at 100% zoom).
#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// The size a page a session opened is drawn at, hidden, before the pane has been placed this run
/// (where: outside the window, `made_at`).
const HIDDEN_AT: Rect = Rect {
    x: 0.0,
    y: 0.0,
    width: 1024.0,
    height: 768.0,
};

/// The projects' pages, kept in Tauri's state.
#[derive(Default)]
pub struct Pages(Mutex<Inner>);

#[derive(Default)]
struct Inner {
    /// Each tab's page's label, by its project and tab id.
    labels: HashMap<(String, u32), String>,
    next: u64,
    /// Where the pane was last placed: a hidden page is drawn the same size.
    placed: Option<Rect>,
    /// The page sizes sessions asked for (`viewport`, 7b.37) and what each page was told.
    fits: Fits,
    /// Each page's loads as the shell asked them, by its label.
    navs: HashMap<String, Nav>,
    /// Each tab's page's title, by its project and tab id, as the page last said it.
    titles: HashMap<(String, u32), String>,
}

fn pages(app: &AppHandle) -> MutexGuard<'_, Inner> {
    // A panic while it was held left nothing half-done that matters more than going on.
    app.state::<Pages>()
        .inner()
        .0
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Debug, Clone, Serialize)]
struct Loading {
    project: String,
    tab: u32,
    url: String,
    /// The address the shell last asked the page to load (7b.6 review finding 5).
    asked: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct Driven {
    project: String,
    tab: u32,
    url: String,
}

#[derive(Debug, Clone, Serialize)]
struct Titled {
    project: String,
    tab: u32,
    title: String,
}

#[derive(Debug, Clone, Serialize)]
struct Tabs {
    project: String,
    tabs: TabsView,
    /// The call was `switch_tab`: the UI opens the pane on the tab, in the project in view.
    reveal: bool,
}

/// The address the user or a session gave, if it may load: http or https with something after
/// the scheme, or a file (item 251), as `preview_tools::preview_address` reads them.
fn address(url: &str) -> Result<Url, String> {
    if url.trim().is_empty() {
        return Err("the preview needs an address".to_owned());
    }
    hive_core::preview_tools::preview_address(url)
}

/// Whether the page `label` may go to `to`, by its loads ([`Nav::may_go`], item 251): a page with
/// no loads recorded may go only to http or https.
fn may_go(app: &AppHandle, label: &str, to: &Url) -> bool {
    // Read before the pages are held: WebView2 answers it on this thread.
    let here = app.get_webview(label).and_then(|w| w.url().ok());
    pages(app)
        .navs
        .get(label)
        .map_or(matches!(to.scheme(), "http" | "https"), |nav| {
            nav.may_go(to, here.as_ref())
        })
}

/// A tab's page, if it has one.
fn page(app: &AppHandle, project: &str, tab: u32) -> Option<Webview> {
    let label = pages(app).labels.get(&(project.to_owned(), tab)).cloned()?;
    app.get_webview(&label)
}

/// Puts a page out of view (7b.37, the user's choice of 2026-11-26): outside the window at the size
/// the pane was last placed, still visible to WebView2, which draws only a visible page, so a
/// session's screenshot, and the page's timers, work while the user has another pane, another
/// project or view up, or Hive down. The page was hidden until then, and a hidden page draws
/// nothing ("WebView2 did not draw the picture in 10 s"). It is hidden for a moment first, which
/// takes the keyboard's focus from it, so it cannot keep the user's keys out of sight.
fn stow(app: &AppHandle, webview: &Webview) -> Result<(), String> {
    let at = made_at(pages(app).placed.unwrap_or(HIDDEN_AT), false);
    webview
        .hide()
        .and_then(|()| webview.set_position(LogicalPosition::new(at.x, at.y)))
        .and_then(|()| webview.set_size(LogicalSize::new(at.width.max(1.0), at.height.max(1.0))))
        .and_then(|()| webview.show())
        .map_err(|e| format!("the preview could not be put out of view: {e}"))?;
    pages(app).fits.framed(webview.label(), at);
    fit(app, webview);
    Ok(())
}

/// Puts a page where the pane is, and tells it its size there (review finding 2: a tab shown
/// again in a pane of another size is drawn to fit it).
fn place(app: &AppHandle, webview: &Webview, at: Rect) -> Result<(), String> {
    webview
        .set_position(LogicalPosition::new(at.x, at.y))
        .and_then(|()| webview.set_size(LogicalSize::new(at.width.max(1.0), at.height.max(1.0))))
        .map_err(|e| format!("the preview could not be placed: {e}"))?;
    pages(app).fits.framed(webview.label(), at);
    fit(app, webview);
    Ok(())
}

/// A label for a new page.
fn new_label(app: &AppHandle) -> String {
    let mut inner = pages(app);
    inner.next += 1;
    format!("{PAGE}{}", inner.next)
}

/// Makes a tab's page as `label` at `url`, shown at `at` or hidden.
fn make(
    app: &AppHandle,
    project: &str,
    tab: u32,
    label: &str,
    url: Url,
    at: Rect,
    shown: bool,
) -> Result<Webview, String> {
    let window = app
        .get_window(MAIN)
        .ok_or_else(|| "Hive's window is gone".to_owned())?;
    let events = app.clone();
    let owner = project.to_owned();
    let loaded = label.to_owned();
    let opener = app.clone();
    let from = project.to_owned();
    let naming = app.clone();
    let named = project.to_owned();
    let guard = app.clone();
    let guarded = label.to_owned();
    let opener_label = label.to_owned();
    let builder = WebviewBuilder::new(label, WebviewUrl::External(url))
        .additional_browser_args(BROWSER_ARGS)
        .on_navigation(move |to| may_go(&guard, &guarded, to))
        // A link or script that opens a new window opens a new tab instead (decided 2026-10-29),
        // the user's clicks and a session's alike; never a window of WebView2's own. A file opens
        // so only from a file this page shows (item 251). A pop-up the page opens at a set size,
        // as a sign-in opens, is a small window of Hive's that keeps its link to this page
        // (`window.opener`), or the sign-in never reaches it (7b.39, decided by the user
        // 2026-12-03, option A).
        .on_new_window(move |to, features| {
            if !may_go(&opener, &opener_label, &to) {
                return NewWindowResponse::Deny;
            }
            if is_popup(features.size()) {
                match popup(&opener, &opener_label, &to, features) {
                    Ok(window) => return NewWindowResponse::Create { window },
                    Err(e) => eprintln!("hive: a preview page's pop-up did not open: {e}"),
                }
                return NewWindowResponse::Deny;
            }
            let app = opener.clone();
            let project = from.clone();
            tauri::async_runtime::spawn(async move { opened(&app, &project, tab, to).await });
            NewWindowResponse::Deny
        })
        .on_document_title_changed(move |_, title| {
            pages(&naming)
                .titles
                .insert((named.clone(), tab), title.clone());
            let titled = Titled {
                project: named.clone(),
                tab,
                title,
            };
            let _ = naming.emit_to(MAIN, TITLE_EVENT, titled);
        })
        .initialization_script(CONSOLE_KEEPER)
        .on_page_load(move |_, payload| match payload.event() {
            PageLoadEvent::Started => {
                let asked = pages(&events)
                    .navs
                    .entry(loaded.clone())
                    .or_default()
                    .started();
                let loading = Loading {
                    project: owner.clone(),
                    tab,
                    url: payload.url().to_string(),
                    asked,
                };
                let _ = events.emit_to(MAIN, URL_EVENT, loading);
            }
            PageLoadEvent::Finished => {
                let at = payload.url().to_string();
                let waiting = {
                    let mut held = pages(&events);
                    let nav = held.navs.entry(loaded.clone()).or_default();
                    nav.showed(payload.url());
                    nav.finished(&at)
                };
                for waiter in waiting {
                    let _ = waiter.send(payload.url().to_string());
                }
            }
        });
    let at = made_at(at, shown);
    let webview = window
        .add_child(
            builder,
            LogicalPosition::new(at.x, at.y),
            LogicalSize::new(at.width.max(1.0), at.height.max(1.0)),
        )
        .map_err(|e| format!("the preview could not be opened: {e}"))?;
    crate::page_health::hear_preview(&webview);
    pages(app)
        .labels
        .insert((project.to_owned(), tab), label.to_owned());
    if shown {
        pages(app).fits.framed(label, at);
        fit(app, &webview);
    } else {
        stow(app, &webview)?;
    }
    Ok(webview)
}

/// Keeps (or with `None` forgets) a tab's page size and tells the UI.
fn set_viewport(app: &AppHandle, project: &str, tab: u32, size: Option<(u32, u32)>) {
    pages(app).fits.keep((project.to_owned(), tab), size);
    let _ = app.emit_to(
        MAIN,
        VIEWPORT_EVENT,
        json!({ "project": project, "tab": tab, "size": size.map(|(w, h)| json!({"width": w, "height": h})) }),
    );
}

/// The page sizes sessions asked for (`viewport`, 7b.37), kept apart from the pages so the rules
/// of when a page is told its size are tested without one.
#[derive(Default)]
struct Fits {
    /// The size each tab's page lays out at, in CSS pixels, by project and tab id: kept until the
    /// session or the user resets it or the tab closes, through its page closing and being made
    /// again (review finding 3).
    kept: HashMap<(String, u32), (u32, u32)>,
    /// What each page was last told, by its label: the size and the scale it is drawn at, or
    /// `None` after a call that failed, when what the page holds is not known. A page with no entry
    /// lays out at its own frame, so it is told nothing (review finding 5).
    sent: HashMap<String, Option<Told>>,
    /// Each page's frame as the shell last set it (shown or out of view), by its label.
    frames: HashMap<String, Rect>,
    /// The tabs that have closed this run (a tab's id is never handed out again), so a failure
    /// that lands after puts no size back for one (third round T1).
    closed: HashSet<(String, u32)>,
}

/// A page size and the scale it is drawn at, as a page was told them.
type Told = ((u32, u32), f64);

/// What a page is told of its size, through WebView2's DevTools protocol.
#[derive(Debug, Clone, PartialEq)]
enum FitCall {
    /// Lay out at `size`, drawn at `scale`.
    Set { size: (u32, u32), scale: f64 },
    /// Lay out at the page's own frame again.
    Clear,
}

impl FitCall {
    /// The DevTools method and its parameters.
    fn devtools(&self) -> (&'static str, Value) {
        match self {
            Self::Set {
                size: (width, height),
                scale,
            } => (
                "Emulation.setDeviceMetricsOverride",
                json!({"width": width, "height": height, "deviceScaleFactor": 0, "mobile": false,
                       "scale": scale}),
            ),
            Self::Clear => ("Emulation.clearDeviceMetricsOverride", json!({})),
        }
    }
}

impl Fits {
    /// The size kept for tab `key`.
    fn kept(&self, key: &(String, u32)) -> Option<(u32, u32)> {
        self.kept.get(key).copied()
    }

    /// Keeps (or with `None` forgets) a tab's page size.
    fn keep(&mut self, key: (String, u32), size: Option<(u32, u32)>) {
        match size {
            Some(size) => self.kept.insert(key, size),
            None => self.kept.remove(&key),
        };
    }

    /// What tells the page `label` of tab `key`, now in `frame`, the size kept for it, taken as
    /// told; none when it was told already. The scale fits the page's own frame, so a page placed
    /// or put out of view at another size is told again (review finding 2).
    fn call(&mut self, key: &(String, u32), label: &str, frame: Rect) -> Option<FitCall> {
        match self.kept.get(key) {
            Some(&size) => {
                let told = (size, fit_scale(frame, size.0, size.1));
                if self.sent.get(label) == Some(&Some(told)) {
                    return None;
                }
                self.sent.insert(label.to_owned(), Some(told));
                Some(FitCall::Set {
                    size,
                    scale: told.1,
                })
            }
            None => self.sent.remove(label).map(|_| FitCall::Clear),
        }
    }

    /// The scale tab `key`'s page is drawn at, as last told: 1 at its own frame.
    fn scale(&self, label: &str) -> f64 {
        self.sent
            .get(label)
            .copied()
            .flatten()
            .map_or(1.0, |(_, scale)| scale)
    }

    /// The page `label` now has `frame`.
    fn framed(&mut self, label: &str, frame: Rect) {
        self.frames.insert(label.to_owned(), frame);
    }

    /// The CSS pixels a picture of the page `label` spans, when it was told a size: its frame at
    /// the scale it is drawn at, from the top left.
    fn span(&self, label: &str) -> Option<(f64, f64)> {
        let (_, scale) = self.sent.get(label).copied().flatten()?;
        let frame = self.frame(label)?;
        Some((frame.width / scale, frame.height / scale))
    }

    /// The page `label`'s frame as last set.
    fn frame(&self, label: &str) -> Option<Rect> {
        self.frames.get(label).copied()
    }

    /// Tab `key`'s page, `label`, has closed; the tab keeps its size for its next page.
    fn page_gone(&mut self, _key: &(String, u32), label: Option<&str>) {
        if let Some(label) = label {
            self.sent.remove(label);
            self.frames.remove(label);
        }
    }

    /// Tab `key` has closed: answers whether it kept a size, which the UI is then told is gone.
    fn tab_gone(&mut self, key: &(String, u32)) -> bool {
        self.closed.insert(key.clone());
        self.kept.remove(key).is_some()
    }

    /// Whether tab `key` is still open, its page made or not.
    fn is_open(&self, key: &(String, u32)) -> bool {
        !self.closed.contains(key)
    }

    /// The last call to `label` failed: it is not taken as told, so the next placement tries again
    /// (review finding 4).
    /// Only what that call told is taken back: a newer call told since stays (re-review RR2), and
    /// a page that has closed keeps nothing (RR3).
    fn unsent(&mut self, label: &str, failed: &FitCall) {
        if !self.frames.contains_key(label) {
            return;
        }
        let still = match failed {
            FitCall::Set { size, scale } => self.sent.get(label) == Some(&Some((*size, *scale))),
            FitCall::Clear => !self.sent.contains_key(label),
        };
        if still {
            self.sent.insert(label.to_owned(), None);
        }
    }
}

/// What scale shows a page `width` x `height` inside `pane`, at most 1.
fn fit_scale(pane: Rect, width: u32, height: u32) -> f64 {
    (pane.width / f64::from(width))
        .min(pane.height / f64::from(height))
        .clamp(0.05, 1.0)
}

/// What the session is told of a size set or reset.
fn viewport_said(size: Option<(u32, u32)>, scale: f64) -> String {
    match size {
        Some((width, height)) => format!(
            "The page lays out at {width} x {height} CSS pixels, shown at {}% to fit the pane, \
             until reset. A screenshot is of what shows.",
            (scale * 100.0).round()
        ),
        None => "The page lays out at the pane's own size again.".to_owned(),
    }
}

/// Tells a page the size kept for its tab, scaled to fit the frame it was last given, or its own
/// frame again after a reset (`Emulation.setDeviceMetricsOverride`, its `scale` the fit), through
/// WebView2's DevTools protocol; nothing when the page was told already (review finding 5). The
/// answer comes on the receiver. A call that could not be made is not taken as told.
fn tell_fit(
    app: &AppHandle,
    webview: &Webview,
) -> Result<Option<(oneshot::Receiver<hive_platform::Called>, FitCall)>, String> {
    let label = webview.label().to_owned();
    let call = {
        let mut inner = pages(app);
        let Some(key) = inner
            .labels
            .iter()
            .find(|(_, l)| **l == label)
            .map(|(key, _)| key.clone())
        else {
            return Ok(None);
        };
        let frame = inner
            .fits
            .frame(&label)
            .unwrap_or(inner.placed.unwrap_or(HIDDEN_AT));
        inner.fits.call(&key, &label, frame)
    };
    let Some(call) = call else { return Ok(None) };
    let (method, params) = call.devtools();
    let failed = call.clone();
    let (tx, rx) = oneshot::channel::<hive_platform::Called>();
    if let Err(e) = by_controller(
        webview,
        ByController::DevTools {
            method: method.to_owned(),
            params: params.to_string(),
            done: tx,
        },
    ) {
        pages(app).fits.unsent(&label, &failed);
        return Err(e);
    }
    Ok(Some((rx, failed)))
}

/// `tell_fit` as a page is made, placed or put out of view. A failure is said on stderr and not
/// taken as told, so the page's next placement tries again (review finding 4).
fn fit(app: &AppHandle, webview: &Webview) {
    let label = webview.label().to_owned();
    match tell_fit(app, webview) {
        Ok(None) => {}
        Ok(Some((rx, call))) => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let failed = match rx.await {
                    Ok(Ok(_)) => return,
                    Ok(Err(e)) => e,
                    Err(_) => "the page went away".to_owned(),
                };
                pages(&app).fits.unsent(&label, &call);
                eprintln!("hive: a preview page's size was not set: {failed}");
            });
        }
        Err(e) => eprintln!("hive: a preview page's size was not set: {e}"),
    }
}

/// `tell_fit` for a session's or the user's change of a page's size, waited for: answers why it
/// failed, which the page is then put back from (review finding 4).
async fn told_fit(app: &AppHandle, webview: &Webview) -> Result<(), String> {
    let Some((rx, call)) = tell_fit(app, webview)? else {
        return Ok(());
    };
    let failed = match tokio::time::timeout(CAPTURE_WAIT, rx).await {
        Ok(Ok(Ok(_))) => return Ok(()),
        Ok(Ok(Err(e))) => e,
        Ok(Err(_)) => "the page went away".to_owned(),
        Err(_) => "WebView2 did not answer in 10 s".to_owned(),
    };
    pages(app).fits.unsent(webview.label(), &call);
    Err(failed)
}

/// The user's reset of a tab's page size, from the pane (7b.37).
#[tauri::command]
pub async fn preview_viewport_reset(
    app: AppHandle,
    project: String,
    tab: u32,
) -> Result<(), String> {
    match page(&app, &project, tab) {
        Some(webview) => set_fit(&app, &project, tab, &webview, None)
            .await
            .map_err(|e| format!("The page size was not reset, and the page keeps it: {e}")),
        None => {
            set_viewport(&app, &project, tab, None);
            Ok(())
        }
    }
}

/// Sets (or with `None` resets) tab `tab`'s page size and waits for the page to take it. On a
/// failure the size it had is put back and the UI told while the tab is open, its page closed
/// during the wait or not (third round T1), and the page told it again while the tab still holds
/// it; a tab closed during the wait keeps nothing (re-review RR1, RR3).
async fn set_fit(
    app: &AppHandle,
    project: &str,
    tab: u32,
    webview: &Webview,
    size: Option<(u32, u32)>,
) -> Result<(), String> {
    let key = (project.to_owned(), tab);
    let before = pages(app).fits.kept(&key);
    set_viewport(app, project, tab, size);
    let Err(e) = told_fit(app, webview).await else {
        return Ok(());
    };
    if pages(app).fits.is_open(&key) {
        set_viewport(app, project, tab, before);
    }
    let held = pages(app).labels.get(&key).map(String::as_str) == Some(webview.label());
    if held {
        fit(app, webview);
    }
    Err(e)
}

/// Where a page is made: at `at` when it shows; when it is made hidden, outside the window at the
/// same size, so it is never drawn over Hive's UI in the moment before it hides (7b.6 review
/// finding 11). `preview_show` places it before it shows.
fn made_at(at: Rect, shown: bool) -> Rect {
    if shown {
        at
    } else {
        Rect {
            x: -(at.width.max(1.0) + OFF_WINDOW),
            ..at
        }
    }
}

/// How far outside the window's left edge a page made hidden sits.
const OFF_WINDOW: f64 = 64.0;

/// What the main window and every preview page start their browser with. One browser process serves
/// them all, and a webview that asks for other arguments cannot be made, so this equals the main
/// window's `additionalBrowserArgs` in `tauri.conf.json` (held by a test in `main.rs`). Naming any
/// arguments replaces Tauri's own, the `--disable-features` part.
///
/// The rest is V8's (7b.13, item 104). Most of the page's memory was memory it had finished with:
/// young objects, and a heap V8 leaves to grow while it is small, which keeps the DOM's heap from
/// being swept too. With these it collects sooner: at the user's 2560 x 1400 the launch bench's
/// readings fell by 60 to 75 MB, and the high ones went, with switches a p90 of 44.4 ms against
/// 40.7 and a budget of 50. A semi-space of 4 MB saved 3 MB more but took switches to 50.4, and
/// `--optimize-for-size` over budget too. The old space's start without the growth's limit kept
/// the high readings.
///
/// Since 7b.37 the browser also stops pausing what it cannot see (Chromium's own switches: no
/// background timer throttling, no renderer backgrounding, no backgrounding of occluded windows,
/// and Windows' occlusion not worked out), so a preview page out of view, or Hive minimized, keeps
/// running and drawing for a session's tools (the user's choice of 2026-11-26).
pub const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion \
     --disable-background-timer-throttling --disable-renderer-backgrounding \
     --disable-backgrounding-occluded-windows \
     --js-flags=\"--max-semi-space-size=8 --initial-old-space-size=16 --heap-growing-percent=30\"";

/// Whether a page's request for a new window is a pop-up (7b.39, decided by the user 2026-12-03,
/// option A): one opened at a set size, as a sign-in window is, which has to keep its link to the
/// page that opened it. Any other new window is a tab.
fn is_popup(size: Option<LogicalSize<f64>>) -> bool {
    size.is_some()
}

/// The pop-ups opened so far, for their labels.
static POPUPS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// A page's pop-up as a small window of Hive's: made in the page's own WebView2 environment
/// (`window_features`), so `window.opener` holds and a sign-in's answer reaches the page. Its
/// addresses are the page's own tab's (`may_go`); its first page is `about:blank`, which WebView2
/// replaces with the pop-up's. It opens no window of its own, and is no webview the invoke handler
/// takes (`may_invoke` lets only `main` call Hive).
fn popup(
    app: &AppHandle,
    opener_label: &str,
    to: &Url,
    features: tauri::webview::NewWindowFeatures,
) -> Result<tauri::WebviewWindow, String> {
    let n = POPUPS.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let guard = app.clone();
    let guarded = opener_label.to_owned();
    tauri::WebviewWindowBuilder::new(
        app,
        format!("preview-popup-{n}"),
        WebviewUrl::External("about:blank".parse().map_err(|e| format!("{e}"))?),
    )
    .window_features(features)
    .additional_browser_args(BROWSER_ARGS)
    .title(to.host_str().unwrap_or("Pop-up"))
    .on_navigation(move |u| u.as_str() == "about:blank" || may_go(&guard, &guarded, u))
    .on_new_window(|_, _| NewWindowResponse::Deny)
    .build()
    .map_err(|e| e.to_string())
}

/// A page asked for a new window at `to`: a new tab there, unless the project holds its cap of
/// tabs, when the page it came from loads it instead, or its tab has closed since, when nothing
/// opens (`preview_tabs::new_window`).
async fn opened(app: &AppHandle, project: &str, from: u32, to: Url) {
    let Some(hive) = app.try_state::<Arc<Hive>>().map(|h| h.inner().clone()) else {
        return;
    };
    let key = project.to_owned();
    let address = to.to_string();
    let made = hive
        .with_state(move |state| {
            let view = state.preview_tabs(&key);
            let asked = preview_tabs::new_window(&view, from);
            let NewWindow::Tab { show } = asked else {
                return Ok((asked, None));
            };
            state
                .open_preview_tab(&key, &address, show)
                .map(|(_, tabs)| (asked, Some(tabs)))
        })
        .await;
    match made {
        Ok(Ok((_, Some(tabs)))) => tabs_changed(app, project, tabs, false),
        Ok(Ok((NewWindow::Itself, _))) => {
            if let Some(webview) = page(app, project, from) {
                let _ = webview.navigate(to);
            }
        }
        Ok(Ok((_, None))) => eprintln!("hive: a closed preview tab's new window was not opened"),
        Ok(Err(e)) | Err(e) => eprintln!("hive: a preview page's new window was not opened: {e}"),
    }
}

/// Puts every page but the tab's out of view: one shows at a time.
fn hide_others(app: &AppHandle, project: &str, tab: u32) {
    let others: Vec<String> = pages(app)
        .labels
        .iter()
        .filter(|((p, t), _)| p.as_str() != project || *t != tab)
        .map(|(_, label)| label.clone())
        .collect();
    for label in others {
        if let Some(webview) = app.get_webview(&label) {
            let _ = stow(app, &webview);
        }
    }
}

/// Puts every page out of view: Hive's own page began again (7b.53), and the one that had shown
/// them is gone.
pub fn stow_all(app: &AppHandle) {
    let labels: Vec<String> = pages(app).labels.values().cloned().collect();
    for label in labels {
        if let Some(webview) = app.get_webview(&label)
            && let Err(e) = stow(app, &webview)
        {
            eprintln!("hive: {e}");
        }
    }
}

/// Shows a tab's page at `at`, made at `url` on first use. With `go` (a new address for the
/// pane), the page is taken to `url` unless it is there or on its way; without, it only shows,
/// where it is: an app's own routes may have moved it with no load, and showing it again after a
/// cover or another project must not take it back (7b.6 re-review RR4). Answers whether a load of
/// `url` is to come, so the UI waits for one only then.
#[tauri::command]
pub async fn preview_show(
    app: AppHandle,
    project: String,
    tab: u32,
    url: String,
    at: Rect,
    go: bool,
) -> Result<bool, String> {
    let url = address(&url)?;
    pages(&app).placed = Some(at);
    hide_others(&app, &project, tab);
    let Some(webview) = page(&app, &project, tab) else {
        let label = new_label(&app);
        pages(&app)
            .navs
            .entry(label.clone())
            .or_default()
            .ask(url.clone(), None, None);
        let made = make(&app, &project, tab, &label, url, at, true).map(|_| true);
        sweep(&app, &project).await;
        return made;
    };
    let here = webview.url().ok();
    let (heading, elsewhere) = pages(&app)
        .navs
        .get(webview.label())
        .map_or((false, false), |nav| {
            (nav.heading_to(&url), nav.bound_elsewhere(&url))
        });
    // At the address with a load to another under way (third round T3), it is asked again.
    let ask = go && !heading && (here.as_ref() != Some(&url) || elsewhere);
    let coming = ask || (go && heading);
    if ask {
        pages(&app)
            .navs
            .entry(webview.label().to_owned())
            .or_default()
            .ask(url.clone(), here, None);
        webview
            .navigate(url)
            .map_err(|e| format!("the preview could not go there: {e}"))?;
    }
    place(&app, &webview, at)?;
    webview
        .show()
        .map_err(|e| format!("the preview could not be shown: {e}"))?;
    Ok(coming)
}

/// Moves a tab's page as the chat's layout changes; nothing when it has none.
#[tauri::command]
pub async fn preview_place(
    app: AppHandle,
    project: String,
    tab: u32,
    at: Rect,
) -> Result<(), String> {
    pages(&app).placed = Some(at);
    match page(&app, &project, tab) {
        Some(webview) => {
            place(&app, &webview, at)?;
            Ok(())
        }
        None => Ok(()),
    }
}

/// The labels of `project`'s pages.
fn labels_of(app: &AppHandle, project: &str) -> Vec<String> {
    pages(app)
        .labels
        .iter()
        .filter(|((p, _), _)| p == project)
        .map(|(_, label)| label.clone())
        .collect()
}

/// Puts `project`'s pages out of view (`stow`), keeping them for when they show again; a session's
/// calls still reach them, a screenshot included (7b.37).
#[tauri::command]
pub async fn preview_hide(app: AppHandle, project: String) -> Result<(), String> {
    for label in labels_of(&app, &project) {
        if let Some(webview) = app.get_webview(&label) {
            stow(&app, &webview)?;
        }
    }
    Ok(())
}

/// Closes a tab's page, if it has one, and forgets its loads.
fn close_page(app: &AppHandle, project: &str, tab: u32) -> Result<(), String> {
    pages(app).titles.remove(&(project.to_owned(), tab));
    let label = pages(app).labels.remove(&(project.to_owned(), tab));
    pages(app)
        .fits
        .page_gone(&(project.to_owned(), tab), label.as_deref());
    let Some(label) = label else { return Ok(()) };
    pages(app).navs.remove(&label);
    match app.get_webview(&label) {
        Some(webview) => webview
            .close()
            .map_err(|e| format!("the preview could not be closed: {e}")),
        None => Ok(()),
    }
}

/// Closes a tab's page as its tab closes, and forgets the tab's page size, telling the UI.
fn close_tab_page(app: &AppHandle, project: &str, tab: u32) -> Result<(), String> {
    let closed = close_page(app, project, tab);
    if pages(app).fits.tab_gone(&(project.to_owned(), tab)) {
        set_viewport(app, project, tab, None);
    }
    closed
}

/// Closes `project`'s pages whose tab core no longer holds: a tab can close while its page is being
/// made, whose close then found no page to close (7b.13, item 114). Run after a page is made: core
/// forgets a tab before its page closes, so whichever comes last, this or that close, sees it gone.
async fn sweep(app: &AppHandle, project: &str) {
    let Some(hive) = app.try_state::<Arc<Hive>>().map(|h| h.inner().clone()) else {
        return;
    };
    // The pages before the tabs: a tab opened between the two reads has no page in this list, where
    // the other way round its new page would read as one with no tab.
    let held: Vec<u32> = pages(app)
        .labels
        .keys()
        .filter(|(p, _)| p == project)
        .map(|(_, t)| *t)
        .collect();
    let key = project.to_owned();
    let Ok(view) = hive.with_state(move |state| state.preview_tabs(&key)).await else {
        return;
    };
    for tab in preview_tabs::without_tab(&view, held) {
        eprintln!("hive: closing the page of preview tab {tab}, which was closed as it was made");
        if let Err(e) = close_tab_page(app, project, tab) {
            eprintln!("hive: {e}");
        }
    }
}

/// Closes `project`'s pages (the pane's close button), keeping its tabs: the next show or call
/// makes a tab's page again.
#[tauri::command]
pub async fn preview_close(app: AppHandle, project: String) -> Result<(), String> {
    let tabs: Vec<u32> = pages(&app)
        .labels
        .keys()
        .filter(|(p, _)| *p == project)
        .map(|(_, t)| *t)
        .collect();
    for tab in tabs {
        close_page(&app, &project, tab)?;
    }
    Ok(())
}

/// Closes a tab (Phase 7b.8, item 52): core forgets it, and its page closes.
#[tauri::command]
pub async fn preview_close_tab(
    app: AppHandle,
    hive: tauri::State<'_, Arc<Hive>>,
    project: String,
    tab: u32,
) -> Result<TabsView, String> {
    let key = project.clone();
    let tabs = hive
        .with_state(move |state| state.close_preview_tab(&key, tab))
        .await??;
    close_tab_page(&app, &project, tab)?;
    Ok(tabs)
}

/// A tab's page as markdown for the user's Markdown view (7b.47, t679): its main content as a
/// session's `read_page` with `format: "markdown"` reads it, and its headings, for the outline.
/// The user's own look at a page they see, so no session's host rule applies.
#[tauri::command]
pub async fn preview_markdown(app: AppHandle, project: String, tab: u32) -> Result<Value, String> {
    let webview = page(&app, &project, tab).ok_or("This tab has no page yet.")?;
    eval(
        &webview,
        format!(
            "(() => {{ const hive = ({PAGE_SCRIPT}); return hive.markdownView({}); }})()",
            preview_tools::PAGE_TEXT_MAX
        ),
    )
    .await
}

/// Back, forward or reload in a tab's page's own history.
#[tauri::command]
pub async fn preview_go(
    app: AppHandle,
    project: String,
    tab: u32,
    to: String,
) -> Result<(), String> {
    let script = match to.as_str() {
        "back" => "history.back()",
        "forward" => "history.forward()",
        "reload" => "location.reload()",
        other => return Err(format!("the preview cannot go {other}")),
    };
    match page(&app, &project, tab) {
        Some(webview) => webview
            .eval(script)
            .map_err(|e| format!("the preview could not go {to}: {e}")),
        None => Ok(()),
    }
}

/// Runs a session's preview tool call on a page of its project's preview and gives the engine
/// what it came to: the call's result, which the session's model reads.
pub async fn run(app: AppHandle, hive: Arc<Hive>, call: PreviewCall) {
    let cwd = call.cwd.clone();
    let project = hive
        .with_state(move |state| state.project_key_at(&cwd))
        .await
        .unwrap_or_else(|_| call.cwd.clone());
    let outcome = if matches!(call.tool, PreviewTool::MayLeave | PreviewTool::MayOpen) {
        let checked = if matches!(call.tool, PreviewTool::MayOpen) {
            let key = project.clone();
            hive.with_state(move |state| preview_tabs::may_open(&state.preview_tabs(&key)))
                .await
                .and_then(|r| r)
        } else {
            can_leave(&app, &hive, &project, call.tab).await
        };
        match checked {
            Ok(()) => Outcome::Text("It may be left.".to_owned()),
            Err(e) => Outcome::Error(e),
        }
    } else {
        match tab_tool(&app, &hive, &project, &call.tool, &call.hosts).await {
            Some(done) => done.unwrap_or_else(Outcome::Error),
            None => {
                let refused =
                    refused_page(&app, &hive, &project, &call.tool, call.tab, &call.hosts).await;
                match refused {
                    Some(address) => Outcome::Refused { address },
                    None => {
                        match aim(&app, &hive, &project, &call.tool, call.tab, &call.hosts).await {
                            Ok(tab) => tool(&app, &project, tab, call.tool, &call.hosts)
                                .await
                                .unwrap_or_else(Outcome::Error),
                            Err(e) => Outcome::Error(e),
                        }
                    }
                }
            }
        }
    };
    if let Err(e) = hive
        .engine()
        .preview_done(&call.session, &call.request_id, outcome)
        .await
    {
        eprintln!("hive: a preview call's outcome was not taken: {e}");
    }
}

/// The page a page tool would act on, when the session may not act there and a site card could let
/// it (item 150).
async fn refused_page(
    app: &AppHandle,
    hive: &Arc<Hive>,
    project: &str,
    tool: &PreviewTool,
    named: Option<u32>,
    hosts: &Hosts,
) -> Option<String> {
    if !tool.acts_on_a_page() {
        return None;
    }
    let key = project.to_owned();
    let view = hive
        .with_state(move |state| state.preview_tabs(&key))
        .await
        .ok()?;
    preview_tabs::refused_page(
        &view,
        named,
        |id| Some(page(app, project, id)?.url().ok()?.to_string()),
        hosts,
    )
}

/// Whether a navigate may take the tab it names, or the one that shows, from what it holds: the
/// shell's own word, by the address core keeps and WebView2's (item 130). Nothing is opened or
/// loaded to say so; `aim` and `tool` ask again when the navigate itself runs.
async fn can_leave(
    app: &AppHandle,
    hive: &Arc<Hive>,
    project: &str,
    named: Option<u32>,
) -> Result<(), String> {
    let key = project.to_owned();
    let view = hive
        .with_state(move |state| state.preview_tabs(&key))
        .await?;
    preview_tabs::may_take(&view, named)?;
    match named.or(view.shown) {
        Some(tab) => may_leave(app, project, tab),
        None => Ok(()),
    }
}

/// Tells the UI a project's tabs changed.
fn tabs_changed(app: &AppHandle, project: &str, tabs: TabsView, reveal: bool) {
    let changed = Tabs {
        project: project.to_owned(),
        tabs,
        reveal,
    };
    let _ = app.emit_to(MAIN, TABS_EVENT, changed);
}

/// The tab a session's call acts on (Phase 7b.8): the one it names, else the one that shows. A
/// navigate in a project with no tabs opens one, showing, and the UI is told; another call there
/// has none to act on. A tab named that has an address and no page yet (one kept from an earlier
/// run, not shown since) loads it out of sight first, so the call has a page to act on.
async fn aim(
    app: &AppHandle,
    hive: &Arc<Hive>,
    project: &str,
    tool: &PreviewTool,
    named: Option<u32>,
    hosts: &Hosts,
) -> Result<Option<u32>, String> {
    let key = project.to_owned();
    let navigate = matches!(tool, PreviewTool::Navigate { .. });
    let Aimed { tab, url, opened } = hive
        .with_state(move |state| state.aim_preview_tab(&key, named, navigate))
        .await??;
    if let Some(tabs) = opened {
        tabs_changed(app, project, tabs, false);
    }
    if let Some(id) = tab
        && !navigate
        && !url.is_empty()
        && page(app, project, id).is_none()
    {
        preview_tabs::may_wake(&url, hosts)?;
        navigate_to(app, project, id, &url, hosts, false).await?;
    }
    Ok(tab)
}

/// The tab tools (Phase 7b.8): list, open, close and switch, each through core's tabs; `None`
/// for a page tool.
async fn tab_tool(
    app: &AppHandle,
    hive: &Arc<Hive>,
    project: &str,
    tool: &PreviewTool,
    hosts: &Hosts,
) -> Option<Result<Outcome, String>> {
    let key = project.to_owned();
    Some(match tool {
        PreviewTool::ListTabs => {
            let view = match hive.with_state(move |state| state.preview_tabs(&key)).await {
                Ok(view) => view,
                Err(e) => return Some(Err(e)),
            };
            let view = preview_tabs::at_pages(view, |id| {
                let at = page(app, project, id).and_then(|w| w.url().ok())?;
                Some(at.to_string())
            });
            let titles = pages(app).titles.clone();
            let title = |id| titles.get(&(project.to_owned(), id)).cloned();
            Ok(Outcome::Text(preview_tabs::listed(&view, title, hosts)))
        }
        PreviewTool::OpenTab { url } => {
            let address = url.clone();
            let opened = hive
                .with_state(move |state| state.open_preview_tab(&key, &address, false))
                .await
                .and_then(|r| r);
            match opened {
                Ok((tab, tabs)) => {
                    tabs_changed(app, project, tabs, false);
                    navigate_to(app, project, tab, url, hosts, false)
                        .await
                        .map(|done| match done {
                            Outcome::Text(text) => Outcome::Text(format!(
                                "Opened tab {tab}, behind the tab the user sees. {text}"
                            )),
                            other => other,
                        })
                }
                Err(e) => Err(e),
            }
        }
        PreviewTool::CloseTab { tab } => {
            let tab = *tab;
            if let Err(why) = may_leave(app, project, tab) {
                return Some(Err(why));
            }
            let may = hosts.clone();
            match hive
                .with_state(move |state| state.close_preview_tab_for(&key, tab, &may))
                .await
                .and_then(|r| r)
            {
                Ok(tabs) => {
                    let text = preview_tabs::closed_text(&tabs, tab);
                    tabs_changed(app, project, tabs, false);
                    close_tab_page(app, project, tab).map(|()| Outcome::Text(text))
                }
                Err(e) => Err(e),
            }
        }
        PreviewTool::SwitchTab { tab } => {
            let tab = *tab;
            let may = hosts.clone();
            match hive
                .with_state(move |state| state.switch_preview_tab_for(&key, tab, &may))
                .await
                .and_then(|r| r)
            {
                Ok(tabs) => {
                    tabs_changed(app, project, tabs, true);
                    Ok(Outcome::Text(format!(
                        "Tab {tab} now shows in this project's preview."
                    )))
                }
                Err(e) => Err(e),
            }
        }
        _ => return None,
    })
}

async fn tool(
    app: &AppHandle,
    project: &str,
    tab: Option<u32>,
    tool: PreviewTool,
    hosts: &Hosts,
) -> Result<Outcome, String> {
    let none = || "This project's preview has no page yet: navigate to one first.".to_owned();
    let existing = || tab.and_then(|t| page(app, project, t)).ok_or_else(none);
    match tool {
        PreviewTool::Navigate { url } => {
            let tab = tab.ok_or_else(none)?;
            may_leave(app, project, tab)?;
            navigate_to(app, project, tab, &url, hosts, true).await
        }
        PreviewTool::ReadPage {
            max_chars,
            selector,
            offset,
            how,
        } => {
            read_page(
                &existing()?,
                hosts,
                max_chars,
                selector.as_deref(),
                offset,
                &how,
            )
            .await
        }
        PreviewTool::Click { target } => {
            let webview = existing()?;
            let answer = call(&webview, hosts, "click", &[target_of(&target)]).await?;
            acted(&webview, hosts, answer).await
        }
        PreviewTool::Type {
            target,
            text,
            submit,
        } => {
            let webview = existing()?;
            let answer = call(
                &webview,
                hosts,
                "type",
                &[target_of(&target), json!(text), json!(submit)],
            )
            .await?;
            acted(&webview, hosts, answer).await
        }
        PreviewTool::Console {
            errors_only,
            lines,
            line_chars,
        } => console(&existing()?, hosts, errors_only, lines, line_chars).await,
        PreviewTool::RunScript { code } => run_script(&existing()?, hosts, &code).await,
        PreviewTool::Screenshot => {
            let webview = existing()?;
            let spans = pages(app).fits.span(webview.label());
            screenshot(&webview, hosts, spans).await
        }
        PreviewTool::Viewport { size } => {
            let tab = tab.ok_or_else(none)?;
            let webview = existing()?;
            // As every other page tool's gate does (review finding 1): never on a page there.
            if let Some(said) = refusal_at(webview.url().ok().as_ref(), hosts) {
                return Err(said);
            }
            if let Err(e) = set_fit(app, project, tab, &webview, size).await {
                return Ok(Outcome::Error(format!(
                    "The page size was not set, and the page keeps the one it had: {e}"
                )));
            }
            let scale = pages(app).fits.scale(webview.label());
            Ok(Outcome::Text(viewport_said(size, scale)))
        }
        PreviewTool::ListTabs
        | PreviewTool::OpenTab { .. }
        | PreviewTool::CloseTab { .. }
        | PreviewTool::SwitchTab { .. } => Err("a tab tool is answered before a page's".into()),
        PreviewTool::MayLeave | PreviewTool::MayOpen => {
            Err("the check on a tab is answered before a page's".into())
        }
    }
}

/// Refuses a session's call that would take a tab from a page on a closed site, by WebView2's own
/// address for it, which can be ahead of what core keeps (`preview_tabs::may_replace`). A tab with
/// no page is judged by what core keeps: `aim`, and `State::close_preview_tab_for`.
fn may_leave(app: &AppHandle, project: &str, tab: u32) -> Result<(), String> {
    match page(app, project, tab).and_then(|webview| webview.url().ok()) {
        Some(here) => preview_tabs::may_replace(here.as_str()),
        None => Ok(()),
    }
}

/// A target as the page's `find` reads it.
fn target_of(target: &Target) -> Value {
    match target {
        Target::Ref(r) => json!({ "ref": r }),
        Target::Selector(s) => json!({ "selector": s }),
        Target::Point { x, y } => json!({ "x": x, "y": y }),
    }
}

/// Runs one of the page script's functions with `args` and answers its value, after the script's
/// `gate` in the same evaluation: on a page on a host `hosts` does not allow, nothing of the call
/// runs and the session is told to ask with navigate (7b.6 review finding 2), or that the site is
/// closed to it (7b.10). The shell checks the page's address too, before and after (re-review
/// RR1).
async fn call(
    webview: &Webview,
    hosts: &Hosts,
    function: &str,
    args: &[Value],
) -> Result<Value, String> {
    if let Some(said) = refusal_at(webview.url().ok().as_ref(), hosts) {
        return Err(said);
    }
    let args: Vec<String> = args.iter().map(Value::to_string).collect();
    let listed = json!(hosts.listed());
    // The account's sites and Hive's own page (7b.42).
    let closed = json!(preview_tools::closed_hosts());
    let answer = eval(
        webview,
        format!(
            "(() => {{ const hive = ({PAGE_SCRIPT}); return hive.gate({listed}, {closed}) || hive.{function}({}); }})()",
            args.join(", ")
        ),
    )
    .await?;
    match answer.get("blocked").and_then(Value::as_str) {
        Some(host) => Err(blocked(host)),
        // A page the call took elsewhere, or that went elsewhere meanwhile: what it answered is
        // not given (re-review RR1).
        None => match refusal_at(webview.url().ok().as_ref(), hosts) {
            Some(said) => Err(said),
            None => Ok(answer),
        },
    }
}

/// The host a page is on, by WebView2's own address for it, when the session may not act there
/// (`Hosts::refuses`, 7b.6 re-review RR1).
fn refused_at(here: Option<&Url>, hosts: &Hosts) -> Option<String> {
    hosts.refuses(here?.as_str())
}

/// What a session is told of that page, worded from its address (`Hosts::refusal`): a closed
/// file is said to be closed, not to be asked about.
fn refusal_at(here: Option<&Url>, hosts: &Hosts) -> Option<String> {
    hosts.refusal(here?.as_str())
}

/// Runs `script` in the page and answers its value, as WebView2 gives it back as JSON.
async fn eval(webview: &Webview, script: String) -> Result<Value, String> {
    let (tx, rx) = oneshot::channel();
    let tx = Mutex::new(Some(tx));
    webview
        .eval_with_callback(script, move |json| {
            let taken = tx.lock().ok().and_then(|mut t| t.take());
            if let Some(tx) = taken {
                let _ = tx.send(json);
            }
        })
        .map_err(|e| format!("the page could not run Hive's script: {e}"))?;
    let json = tokio::time::timeout(SCRIPT_WAIT, rx)
        .await
        .map_err(|_| "the page did not answer in 10 s".to_owned())?
        .map_err(|_| "the page went away before it answered".to_owned())?;
    serde_json::from_str(&json).map_err(|e| format!("the page's answer did not read: {e}"))
}

/// A `{ ok }` or `{ error }` answer as the call's outcome.
fn said(answer: Value) -> Result<Outcome, String> {
    if let Some(error) = answer.get("error").and_then(Value::as_str) {
        return Ok(Outcome::Error(error.to_owned()));
    }
    match answer.get("ok").and_then(Value::as_str) {
        Some(ok) => Ok(Outcome::Text(ok.to_owned())),
        None => Err(format!(
            "the page answered something Hive did not ask for: {answer}"
        )),
    }
}

/// Takes a tab's page to `url`, making it hidden if it has none, and waits for it to load,
/// or, for a move within the page (a fragment), for the page to say it is there. Where it ended is
/// read through the gate, so a page that went on to a host the session may not open says so and
/// nothing of it.
/// With `say`, the UI is told a session took the page there (it keeps the address and opens the
/// pane); without, the tab is loaded behind the user's view (open_tab, a kept tab woken for a
/// call), whose address core has already.
async fn navigate_to(
    app: &AppHandle,
    project: &str,
    tab: u32,
    url: &str,
    hosts: &Hosts,
    say: bool,
) -> Result<Outcome, String> {
    let target = address(url)?;
    let (tx, rx) = oneshot::channel();
    match page(app, project, tab) {
        Some(webview) => {
            let here = webview.url().ok();
            if same_document(here.as_ref(), &target) {
                pages(app)
                    .navs
                    .entry(webview.label().to_owned())
                    .or_default()
                    .ask(target.clone(), here, None);
                webview
                    .navigate(target.clone())
                    .map_err(|e| format!("the preview could not go there: {e}"))?;
                if say {
                    drove(app, project, tab, &target);
                }
                return within(&webview, hosts, &target).await;
            }
            pages(app)
                .navs
                .entry(webview.label().to_owned())
                .or_default()
                .ask(target.clone(), here, Some(tx));
            webview
                .navigate(target.clone())
                .map_err(|e| format!("the preview could not go there: {e}"))?;
        }
        None => {
            let label = new_label(app);
            pages(app)
                .navs
                .entry(label.clone())
                .or_default()
                .ask(target.clone(), None, Some(tx));
            let at = pages(app).placed.unwrap_or(HIDDEN_AT);
            make(app, project, tab, &label, target.clone(), at, false)?;
            sweep(app, project).await;
        }
    }
    if say {
        drove(app, project, tab, &target);
    }
    if !matches!(tokio::time::timeout(LOAD_WAIT, rx).await, Ok(Ok(_))) {
        // A wait ended with no page: the tab closed as it loaded, and no 30 s has passed.
        let webview = page(app, project, tab).ok_or("the preview was closed while it loaded")?;
        let label = webview.label().to_owned();
        if let Some(nav) = pages(app).navs.get_mut(&label) {
            nav.give_up(&target);
        }
        return Ok(Outcome::Error(
            "The page did not finish loading in 30 s; read_page or screenshot shows where it is."
                .into(),
        ));
    }
    let webview = page(app, project, tab).ok_or("the preview was closed while it loaded")?;
    let here = call(&webview, hosts, "where", &[]).await?;
    Ok(Outcome::Text(format!(
        "Loaded {} (title: {})",
        here["url"].as_str().unwrap_or(target.as_str()),
        here["title"]
    )))
}

/// Tells the UI a session's call took a tab's page to `to`.
fn drove(app: &AppHandle, project: &str, tab: u32, to: &Url) {
    let driven = Driven {
        project: project.to_owned(),
        tab,
        url: to.to_string(),
    };
    let _ = app.emit_to(MAIN, DRIVEN_EVENT, driven);
}

/// A move within the page raises no load: the page is asked where it is until it says `to`, for
/// up to `WITHIN_WAIT`, and the call answers where it is then.
async fn within(webview: &Webview, hosts: &Hosts, to: &Url) -> Result<Outcome, String> {
    let deadline = tokio::time::Instant::now() + WITHIN_WAIT;
    loop {
        let here = call(webview, hosts, "where", &[]).await?;
        let at = here["url"].as_str().unwrap_or_default();
        if at == to.as_str() || tokio::time::Instant::now() >= deadline {
            return Ok(Outcome::Text(format!(
                "Moved within the page to {at} (title: {})",
                here["title"]
            )));
        }
        tokio::time::sleep(POLL).await;
    }
}

/// Reads the page, or the part `selector` names, and answers `max_chars` of it from `offset`
/// (7b.35): the page script hands over its text as far as `offset + max_chars` (at most
/// `PAGE_TEXT_MAX`), the text's whole length and its list, and core cuts them
/// (`preview_tools::read_answer`).
async fn read_page(
    webview: &Webview,
    hosts: &Hosts,
    max_chars: u32,
    selector: Option<&str>,
    offset: u32,
    how: &preview_tools::ReadHow,
) -> Result<Outcome, String> {
    // As far into the text as this read goes, and no further (7b.35 review finding 6).
    let needed = offset
        .saturating_add(max_chars)
        .min(preview_tools::PAGE_TEXT_MAX);
    let read = call(
        webview,
        hosts,
        "read",
        &[json!(needed), json!(selector), how.to_json()],
    )
    .await?;
    if let Some(error) = read.get("error").and_then(Value::as_str) {
        return Ok(Outcome::Error(error.to_owned()));
    }
    Ok(Outcome::Text(preview_tools::read_answer(
        &read, selector, max_chars, offset, how,
    )))
}

/// A click's or a typing's answer, then where the page is after it (7b.35), so a click that
/// moves the page needs no read to learn where it went: asked after a short pause, since a load
/// a click starts takes a moment to show.
async fn acted(webview: &Webview, hosts: &Hosts, answer: Value) -> Result<Outcome, String> {
    let outcome = said(answer)?;
    let Outcome::Text(text) = outcome else {
        return Ok(outcome);
    };
    tokio::time::sleep(AFTER_ACT).await;
    // A page that went where the session may not act is said so (7b.35 review finding 9).
    // Its host, and what the session is told of it, worded from the address (7b.43).
    let at = webview.url().ok();
    let refused = refused_at(at.as_ref(), hosts).zip(refusal_at(at.as_ref(), hosts));
    let here = match refused {
        Some(_) => None,
        None => call(webview, hosts, "where", &[]).await.ok(),
    };
    Ok(Outcome::Text(after_act(&text, refused, here.as_ref())))
}

/// What a click or a typing answers, then where the page is: on a host the session may not act
/// on (`refused`: the host, and what is said of it), there (`here`), or still moving.
fn after_act(text: &str, refused: Option<(String, String)>, here: Option<&Value>) -> String {
    match (refused, here) {
        (Some((host, said)), _) => format!("{text}\nThe page went to {host}: {said}"),
        (None, Some(here)) => format!(
            "{text}\nNow at {} (title: {})",
            here["url"].as_str().unwrap_or_default(),
            here["title"]
        ),
        (None, None) => format!("{text}\nThe page is changing; read_page shows where it lands."),
    }
}

/// The page's kept console lines, the last `lines` of them each cut to `line_chars`
/// (`preview_tools::console_answer`, 7b.35).
async fn console(
    webview: &Webview,
    hosts: &Hosts,
    errors_only: bool,
    lines: u32,
    line_chars: u32,
) -> Result<Outcome, String> {
    let answer = call(webview, hosts, "console", &[json!(errors_only)]).await?;
    let kept: Option<Vec<String>> = answer["ok"].as_array().map(|lines| {
        lines
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    });
    Ok(Outcome::Text(preview_tools::console_answer(
        kept.as_deref(),
        lines,
        line_chars,
    )))
}

/// Runs the session's own script, on a local page only (decided 2026-10-28: elsewhere it could
/// send the page's data anywhere, past the host rule), waiting for a promise it gives. The page
/// script's `start` checks the page in the document the script would run in (review finding 8).
async fn run_script(webview: &Webview, hosts: &Hosts, code: &str) -> Result<Outcome, String> {
    static JOBS: AtomicU64 = AtomicU64::new(0);
    let id = JOBS.fetch_add(1, Ordering::Relaxed);
    let started = call(webview, hosts, "start", &[json!(id), json!(code)]).await?;
    if let Some(error) = started.get("error").and_then(Value::as_str) {
        return Ok(Outcome::Error(error.to_owned()));
    }
    let deadline = tokio::time::Instant::now() + SCRIPT_WAIT;
    loop {
        let job = call(webview, hosts, "poll", &[json!(id)]).await?;
        if !job.is_null() {
            if let Some(error) = job.get("error").and_then(Value::as_str) {
                return Ok(Outcome::Error(error.to_owned()));
            }
            let mut value =
                serde_json::to_string_pretty(&job["value"]).unwrap_or_else(|_| "null".into());
            if value.chars().count() > VALUE_CHARS {
                value = value.chars().take(VALUE_CHARS).collect::<String>()
                    + &format!("\n[cut at {VALUE_CHARS} characters]");
            }
            return Ok(Outcome::Text(value));
        }
        if tokio::time::Instant::now() >= deadline {
            return Ok(Outcome::Error("The script did not finish in 10 s.".into()));
        }
        tokio::time::sleep(POLL).await;
    }
}

/// The page as drawn, read through the gate before and after: a page that is, or went, on a host
/// the session may not open gives no picture.
async fn screenshot(
    webview: &Webview,
    hosts: &Hosts,
    spans: Option<(f64, f64)>,
) -> Result<Outcome, String> {
    call(webview, hosts, "where", &[]).await?;
    let (tx, rx) = oneshot::channel::<Captured>();
    by_controller(webview, ByController::Capture(tx))?;
    let png = tokio::time::timeout(CAPTURE_WAIT, rx)
        .await
        .map_err(|_| "WebView2 did not draw the picture in 10 s".to_owned())?
        .map_err(|_| "the page went away before it was drawn".to_owned())??;
    let here = call(webview, hosts, "where", &[]).await?;
    let text = drawn(&here, png_size(&png), spans);
    Ok(Outcome::Image {
        png_base64: base64::engine::general_purpose::STANDARD.encode(png),
        text,
    })
}

/// A PNG's width and height, from its header (the IHDR chunk, first after the signature).
fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    if !png.starts_with(SIGNATURE) || png.get(12..16) != Some(b"IHDR".as_slice()) {
        return None;
    }
    let word = |at: usize| {
        png.get(at..at + 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    Some((word(16)?, word(20)?))
}

/// What a screenshot says with its picture (7b.6 review finding 10): the page's size in CSS
/// pixels, which click and type take from the top left of what shows, the CSS pixels the picture
/// spans when the page was told a size (`spans`, a page at a size a session asked for), and the
/// picture's own. How
/// a point read off the picture becomes CSS pixels (a share of its width and height, since the
/// model may see the picture at another size than WebView2 drew it: re-review RR5) is said once,
/// in the tool's description, not with every picture (7b.35, sub-phase D).
fn drawn(here: &Value, picture: Option<(u32, u32)>, spans: Option<(f64, f64)>) -> String {
    let (width, height) = (&here["width"], &here["height"]);
    let size = picture
        .map(|(wide, high)| format!(", in a {wide} x {high} picture"))
        .unwrap_or_default();
    // A page laid out at a size a session asked for is drawn from the top left at its scale, the
    // rest of the picture empty: the picture spans more CSS pixels than the page has (review
    // finding 6), which the description's rule multiplies by.
    let spanned = spans
        .map(|(wide, high)| {
            format!(
                ", drawn from the top left of a picture that spans {} x {} of them",
                wide.round(),
                high.round()
            )
        })
        .unwrap_or_default();
    format!(
        "The page at {}: {width} x {height} CSS pixels{spanned}{size}.",
        here["url"].as_str().unwrap_or("its address"),
    )
}

/// What the shell asks of a page's WebView2 controller, a preview page's or Hive's own.
pub(crate) enum ByController {
    /// WebView2's own picture of the page.
    Capture(oneshot::Sender<Captured>),
    /// A DevTools protocol method on the page (7b.37: the page size a session asked for).
    DevTools {
        method: String,
        params: String,
        done: oneshot::Sender<hive_platform::Called>,
    },
    /// Hears each time a process of the page fails (7b.53).
    Failures(Box<dyn Fn(hive_platform::PageFailure) + Send>),
    /// Ends the process a hung page runs in, if `still` says so when it comes to it (7b.53).
    EndPage {
        still: Box<dyn Fn() -> bool + Send>,
        done: oneshot::Sender<hive_platform::Ended>,
    },
}

/// Hands the page's controller to `hive-platform` for `asked`: the one `cfg(windows)` site in the
/// shell (spec decision 2026-10-28; a DevTools call since 7b.37 goes the same way, and since 7b.53
/// the main page's failures and the end of a hung page's process, decided 2026-12-30).
#[cfg(windows)]
pub(crate) fn by_controller(webview: &Webview, asked: ByController) -> Result<(), String> {
    webview
        .with_webview(move |platform| {
            let controller = platform.controller();
            match asked {
                ByController::Capture(done) => hive_platform::capture_preview(
                    &controller,
                    Box::new(move |captured| {
                        let _ = done.send(captured);
                    }),
                ),
                ByController::DevTools {
                    method,
                    params,
                    done,
                } => hive_platform::devtools_call(
                    &controller,
                    &method,
                    &params,
                    Box::new(move |called| {
                        let _ = done.send(called);
                    }),
                ),
                ByController::Failures(heard) => {
                    if let Err(e) = hive_platform::on_page_failure(&controller, heard) {
                        eprintln!("hive: {e}");
                    }
                }
                ByController::EndPage { still, done } => hive_platform::end_page_process(
                    &controller,
                    still,
                    Box::new(move |ended| {
                        let _ = done.send(ended);
                    }),
                ),
            }
        })
        .map_err(|e| format!("the page's WebView2 could not be reached: {e}"))
}

#[cfg(not(windows))]
pub(crate) fn by_controller(_: &Webview, _: ByController) -> Result<(), String> {
    Err("this needs WebView2, on Windows".into())
}

#[cfg(test)]
mod tests {
    /// 7b.39 (option A, 2026-12-03): a sized request is a pop-up, any other a tab.
    #[test]
    fn a_sized_new_window_is_a_popup_and_any_other_a_tab() {
        assert!(super::is_popup(Some(LogicalSize::new(500.0, 600.0))));
        assert!(!super::is_popup(None));
    }

    use super::*;

    /// Item 149: `reveal` on the wire, which the store reads by these names.
    #[test]
    fn the_tabs_event_says_its_project_its_tabs_and_reveal() {
        let view = hive_core::preview_tabs::TabsView {
            tabs: Vec::new(),
            shown: None,
            revision: 0,
            cap: 8,
            unsaved: None,
        };
        let said = serde_json::to_value(Tabs {
            project: "E:\\p".into(),
            tabs: view,
            reveal: true,
        })
        .unwrap();
        assert_eq!(said["project"], "E:\\p");
        assert_eq!(said["reveal"], true);
        assert!(said["tabs"]["tabs"].is_array());
    }

    #[test]
    fn rv1_only_hives_own_page_may_call_its_commands() {
        assert!(may_invoke("main"));
        for refused in ["preview-1", "preview", "", "Main", "main2", "devtools"] {
            assert!(!may_invoke(refused), "{refused}");
        }
    }

    #[test]
    fn an_http_or_https_address_or_a_file_loads() {
        assert_eq!(
            address(" http://localhost:5173/ ").unwrap().as_str(),
            "http://localhost:5173/"
        );
        assert!(address("https://localhost/docs").is_ok());
        // Item 251: a file, as a path or a file: address.
        assert_eq!(
            address(r"F:\jobs\a.html").unwrap().as_str(),
            "file:///F:/jobs/a.html"
        );
        assert!(address("file:///C:/Windows/win.ini").is_ok());
        for refused in ["", "javascript:alert(1)", "localhost:5173", "http://"] {
            assert!(address(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn a_page_scripts_answer_is_the_calls_outcome() {
        assert_eq!(
            said(json!({"ok": "Clicked button \"Save\""})),
            Ok(Outcome::Text("Clicked button \"Save\"".into()))
        );
        assert_eq!(
            said(json!({"error": "ref 3 is gone: read the page again"})),
            Ok(Outcome::Error("ref 3 is gone: read the page again".into()))
        );
        assert!(said(json!(null)).is_err());
    }

    #[test]
    fn targets_reach_the_page_as_its_find_reads_them() {
        assert_eq!(target_of(&Target::Ref(4)), json!({"ref": 4}));
        assert_eq!(
            target_of(&Target::Selector("#go".into())),
            json!({"selector": "#go"})
        );
        assert_eq!(
            target_of(&Target::Point { x: 1.5, y: 2.0 }),
            json!({"x": 1.5, "y": 2.0})
        );
    }

    /// Review finding 10, as re-review RR5 corrected it: the picture is WebView2's, in its own
    /// pixels, and the model may see it smaller still (a large picture is scaled down before it
    /// reads it), while click and type take CSS pixels from the top left of what shows. So the
    /// screenshot gives both sizes, and the tool's description (since 7b.35, sub-phase D: core's
    /// `a_screenshots_description_says_how_its_pixels_meet_the_pages`) says to take a point as a
    /// share of the picture's width and height, which holds at any size.
    #[test]
    fn rv10_a_screenshot_says_how_its_pixels_meet_the_pages() {
        let here = json!({"url": "http://localhost:3000/", "width": 800, "height": 600});
        for picture in [Some((1200, 900)), Some((800, 600)), None] {
            let said = drawn(&here, picture, None);
            assert!(said.contains("800 x 600 CSS pixels"), "{said}");
            assert!(!said.contains("0.667"), "no factor of pixels: {said}");
            // 7b.35: the caption holds the address and sizes only.
            assert!(
                !said.contains("share of"),
                "the rule is the description's: {said}"
            );
        }
        assert_eq!(
            drawn(&here, Some((1200, 900)), None),
            "The page at http://localhost:3000/: 800 x 600 CSS pixels, in a 1200 x 900 picture."
        );
    }

    /// Review finding 6: with a size kept, the page is drawn from the top left of its frame at its
    /// scale, and the rest of the picture is empty, so the picture spans more CSS pixels than the
    /// page has. The screenshot says how many, and a point's share of the picture times those is
    /// where the click lands.
    #[test]
    fn rf6_a_scaled_pages_picture_says_the_css_pixels_it_spans() {
        let mut fits = Fits::default();
        fits.keep(tab(1), Some((1440, 900)));
        fits.framed("p1", frame(720.0, 900.0));
        fits.call(&tab(1), "p1", frame(720.0, 900.0));
        let spans = fits.span("p1");
        assert_eq!(spans, Some((1440.0, 1800.0)));
        // The element at the middle of the page (720, 450) is drawn at (360, 225) in the picture:
        // its share of the picture's 720 x 900, times the span, is where it is.
        let (wide, high) = spans.unwrap();
        assert_eq!((360.0 / 720.0 * wide, 225.0 / 900.0 * high), (720.0, 450.0));
        let here = json!({"url": "http://localhost:3000/", "width": 1440, "height": 900});
        assert_eq!(
            drawn(&here, Some((720, 900)), spans),
            "The page at http://localhost:3000/: 1440 x 900 CSS pixels, drawn from the top left \
             of a picture that spans 1440 x 1800 of them, in a 720 x 900 picture."
        );
        // A small size at its own scale spans the frame.
        fits.keep(tab(2), Some((390, 844)));
        fits.framed("p2", frame(720.0, 900.0));
        fits.call(&tab(2), "p2", frame(720.0, 900.0));
        assert_eq!(fits.span("p2"), Some((720.0, 900.0)));
        // A page told no size spans its own.
        assert_eq!(fits.span("p3"), None);
        fits.keep(tab(1), None);
        fits.call(&tab(1), "p1", frame(720.0, 900.0));
        assert_eq!(fits.span("p1"), None);
    }

    #[test]
    fn rv10_a_pngs_size_is_read_from_its_header() {
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13];
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&1200u32.to_be_bytes());
        png.extend_from_slice(&900u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);
        assert_eq!(png_size(&png), Some((1200, 900)));
        assert_eq!(png_size(&png[..20]), None, "cut short");
        let mut unsigned = png.clone();
        unsigned[1] = b'X';
        assert_eq!(
            png_size(&unsigned),
            None,
            "a header without PNG's signature"
        );
        assert_eq!(png_size(b"GIF89a, not a png at all"), None);
    }

    /// 7b.37: a page size shows scaled to fit the pane, never above its own size, and the session
    /// is told the scale.
    #[test]
    fn a_page_size_fits_the_pane() {
        let pane = Rect {
            x: 0.0,
            y: 0.0,
            width: 720.0,
            height: 900.0,
        };
        assert_eq!(fit_scale(pane, 1440, 900), 0.5);
        assert_eq!(fit_scale(pane, 390, 1800), 0.5);
        assert_eq!(
            fit_scale(pane, 390, 844),
            1.0,
            "a small size shows at its own"
        );
        assert!(
            viewport_said(Some((1440, 900)), 0.5).contains("1440 x 900 CSS pixels, shown at 50%")
        );
        assert!(viewport_said(None, 1.0).contains("pane's own size"));
    }

    fn frame(width: f64, height: f64) -> Rect {
        Rect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        }
    }

    fn tab(t: u32) -> (String, u32) {
        ("E:/dev/cinder".to_owned(), t)
    }

    /// Review finding 5: a page with no size kept is told nothing as the pane moves, so a divider's
    /// drag sends no DevTools call per frame.
    #[test]
    fn rf5_a_page_with_no_size_is_told_nothing() {
        let mut fits = Fits::default();
        assert_eq!(fits.call(&tab(1), "p1", frame(720.0, 900.0)), None);
        assert_eq!(fits.call(&tab(1), "p1", frame(700.0, 900.0)), None);
    }

    /// Review finding 2: the scale follows the page's own frame, sent again only when it changes, so a
    /// tab shown again in a wider pane is drawn to fill it.
    #[test]
    fn rf2_a_page_is_told_its_scale_again_when_its_frame_changes() {
        let mut fits = Fits::default();
        fits.keep(tab(1), Some((1440, 900)));
        let set = |scale| {
            Some(FitCall::Set {
                size: (1440, 900),
                scale,
            })
        };
        assert_eq!(fits.call(&tab(1), "p1", frame(720.0, 900.0)), set(0.5));
        assert_eq!(fits.call(&tab(1), "p1", frame(720.0, 900.0)), None);
        assert_eq!(fits.call(&tab(1), "p1", frame(1440.0, 900.0)), set(1.0));
        // A reset clears the page once.
        fits.keep(tab(1), None);
        assert_eq!(
            fits.call(&tab(1), "p1", frame(1440.0, 900.0)),
            Some(FitCall::Clear)
        );
        assert_eq!(fits.call(&tab(1), "p1", frame(1440.0, 900.0)), None);
    }

    /// Review finding 3: the pane's close button closes the pages but keeps the tabs, and each
    /// tab's size with them: its page made again lays out at it, as the bar still says.
    #[test]
    fn rf3_a_tabs_size_outlives_its_page_until_the_tab_closes() {
        let mut fits = Fits::default();
        fits.keep(tab(1), Some((1440, 900)));
        assert!(fits.call(&tab(1), "p1", frame(720.0, 900.0)).is_some());
        fits.page_gone(&tab(1), Some("p1"));
        assert_eq!(
            fits.call(&tab(1), "p2", frame(720.0, 900.0)),
            Some(FitCall::Set {
                size: (1440, 900),
                scale: 0.5
            })
        );
        assert!(fits.tab_gone(&tab(1)), "a size was kept, so the UI is told");
        assert!(!fits.tab_gone(&tab(1)));
        // Another tab's size stays as one with a size closes.
        fits.keep(tab(1), Some((1440, 900)));
        fits.keep(tab(2), Some((390, 844)));
        assert!(fits.tab_gone(&tab(1)));
        assert_eq!(fits.kept(&tab(2)), Some((390, 844)));
    }

    /// Review finding 4: a call that failed is not taken as told, so the next placement tries again.
    #[test]
    fn rf4_a_failed_call_is_sent_again() {
        let mut fits = Fits::default();
        fits.keep(tab(1), Some((1440, 900)));
        let first = fits.call(&tab(1), "p1", frame(720.0, 900.0));
        fits.framed("p1", frame(720.0, 900.0));
        assert!(first.is_some());
        fits.unsent("p1", first.as_ref().unwrap());
        assert_eq!(fits.call(&tab(1), "p1", frame(720.0, 900.0)), first);
        // A reset whose clear failed is cleared again.
        fits.keep(tab(1), None);
        assert_eq!(
            fits.call(&tab(1), "p1", frame(720.0, 900.0)),
            Some(FitCall::Clear)
        );
        fits.unsent("p1", &FitCall::Clear);
        assert_eq!(
            fits.call(&tab(1), "p1", frame(720.0, 900.0)),
            Some(FitCall::Clear)
        );
        assert_eq!(fits.call(&tab(1), "p1", frame(720.0, 900.0)), None);
    }

    /// Re-review RR2: a call's failure that lands after a newer call was told takes back only what
    /// that call told, never the newer one, so the scale and the span stay right.
    #[test]
    fn rr2_a_late_failure_leaves_a_newer_call_told() {
        let mut fits = Fits::default();
        fits.keep(tab(1), Some((1440, 900)));
        fits.framed("p1", frame(720.0, 900.0));
        let older = fits.call(&tab(1), "p1", frame(720.0, 900.0)).unwrap();
        fits.framed("p1", frame(1440.0, 900.0));
        assert!(fits.call(&tab(1), "p1", frame(1440.0, 900.0)).is_some());
        fits.unsent("p1", &older);
        assert_eq!(fits.scale("p1"), 1.0);
        assert_eq!(fits.span("p1"), Some((1440.0, 900.0)));
        assert_eq!(fits.call(&tab(1), "p1", frame(1440.0, 900.0)), None);
    }

    /// Third round T1: a tab whose page closed is still open, so a failed call puts its size back;
    /// a tab that closed is said so, and gets none back.
    #[test]
    fn t1_only_a_closed_tab_is_closed() {
        let mut fits = Fits::default();
        fits.keep(tab(1), Some((390, 844)));
        fits.page_gone(&tab(1), Some("p1"));
        assert!(fits.is_open(&tab(1)));
        fits.tab_gone(&tab(1));
        assert!(!fits.is_open(&tab(1)));
        assert!(fits.is_open(&tab(2)));
    }

    /// Re-review RR3: a failure that lands after the page closed leaves nothing behind for it.
    #[test]
    fn rr3_a_failure_after_the_page_closed_keeps_nothing() {
        let mut fits = Fits::default();
        fits.keep(tab(1), Some((1440, 900)));
        fits.framed("p1", frame(720.0, 900.0));
        let told = fits.call(&tab(1), "p1", frame(720.0, 900.0)).unwrap();
        fits.page_gone(&tab(1), Some("p1"));
        fits.unsent("p1", &told);
        fits.unsent("p1", &FitCall::Clear);
        assert!(fits.sent.is_empty(), "{:?}", fits.sent);
    }

    /// 7b.37: the shared browser keeps drawing and running what it cannot see, so a page out of
    /// view, or Hive minimized, still takes a session's screenshot and runs its timers.
    #[test]
    fn the_browser_pauses_no_page_it_cannot_see() {
        for flag in [
            "CalculateNativeWinOcclusion",
            "--disable-background-timer-throttling",
            "--disable-renderer-backgrounding",
            "--disable-backgrounding-occluded-windows",
        ] {
            assert!(BROWSER_ARGS.contains(flag), "{flag}");
        }
    }

    /// Review finding 11: a page made hidden (a session's first call, another project in view) is
    /// made outside the window, at its size, so it is never drawn over Hive's UI before it hides.
    #[test]
    fn rv11_a_page_made_hidden_is_made_outside_the_window() {
        let at = Rect {
            x: 600.0,
            y: 80.0,
            width: 400.0,
            height: 500.0,
        };
        let hidden = made_at(at, false);
        assert!(hidden.x + hidden.width <= 0.0, "{hidden:?}");
        assert_eq!(
            (hidden.width, hidden.height),
            (400.0, 500.0),
            "drawn at its size, for a screenshot"
        );
        let shown = made_at(at, true);
        assert_eq!((shown.x, shown.y, shown.width), (600.0, 80.0, 400.0));
    }

    /// 7b.35 review finding 9: a click that took the page to a host the session may not act on
    /// says so, not that the page is changing.
    #[test]
    fn rv9_a_click_that_lands_where_the_session_may_not_act_says_so() {
        let refused = after_act(
            "Clicked a \"Sign in\"",
            Some(("claude.ai".into(), blocked("claude.ai"))),
            None,
        );
        assert!(refused.contains("closed to the preview tools"), "{refused}");
        let moving = after_act("Clicked a \"Next\"", None, None);
        assert!(moving.contains("The page is changing"), "{moving}");
        let here = json!({"url": "http://localhost:5173/next", "title": "Next"});
        let at = after_act("Clicked a \"Next\"", None, Some(&here));
        assert!(
            at.ends_with("Now at http://localhost:5173/next (title: \"Next\")"),
            "{at}"
        );
    }
}
