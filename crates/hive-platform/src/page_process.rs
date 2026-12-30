//! A WebView2 page's processes (Phase 7b.53): hearing that one failed, and ending the one a hung
//! page runs in, which loading the page again does not do (measured 2026-12-30: a page stuck in a
//! script ignored `Reload` for as long as it was watched, 55 s).
//!
//! On the controller Tauri made, handed over from the shell's one `cfg(windows)` site, as the
//! screenshot's is (decided 2026-10-28).

/// What failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    /// The page's process ended: WebView2 shows its error page until the app acts.
    PageExited,
    /// The page does not answer input; said again and again while it lasts.
    PageHung,
    /// The browser under every page ended, and each page with it.
    BrowserExited,
    /// Another process, which WebView2 starts again itself (the GPU's, a frame's), by its number.
    Other(i32),
}

/// One failure as WebView2 tells it; what it leaves out is `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageFailure {
    pub kind: FailureKind,
    pub reason: Option<&'static str>,
    pub exit_code: Option<i32>,
}

/// Which process ended, or why none did.
pub type Ended = Result<u32, String>;

#[cfg(windows)]
pub use imp::{end_page_process, on_page_failure};

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::cell::RefCell;
    use std::rc::Rc;

    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    use webview2_com::{GetProcessExtendedInfosCompletedHandler, ProcessFailedEventHandler};
    use windows::core::{BOOL, Interface, Result};
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};

    use super::{Ended, FailureKind, PageFailure};
    use crate::Controller;

    /// Calls `heard` for every process failure of the controller's page, on the webview's own
    /// thread and inside WebView2's event: it hands the work on and returns.
    pub fn on_page_failure(
        controller: &Controller,
        heard: Box<dyn Fn(PageFailure)>,
    ) -> std::result::Result<(), String> {
        let handler = ProcessFailedEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                heard(failure(&args));
            }
            Ok(())
        }));
        let mut token = 0;
        // SAFETY: a live controller on its own thread (Tauri's `with_webview` runs here);
        // WebView2 keeps the handler for the page's life, so the token is not needed.
        unsafe {
            controller
                .CoreWebView2()
                .and_then(|page| page.add_ProcessFailed(&handler, &mut token))
        }
        .map_err(|e| format!("WebView2 does not say when the page fails: {e}"))
    }

    fn failure(args: &ICoreWebView2ProcessFailedEventArgs) -> PageFailure {
        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND(-1);
        let mut reason = COREWEBVIEW2_PROCESS_FAILED_REASON(-1);
        let mut code = 0;
        // SAFETY: the event's live arguments, and out pointers that outlive each call.
        let (kind, reason, exit_code) = unsafe {
            let _ = args.ProcessFailedKind(&mut kind);
            // An older WebView2 has no second part; the failure still counts.
            let more = args.cast::<ICoreWebView2ProcessFailedEventArgs2>().ok();
            let known = more.as_ref().is_some_and(|m| m.Reason(&mut reason).is_ok());
            let coded = more.as_ref().is_some_and(|m| m.ExitCode(&mut code).is_ok());
            (kind, known.then_some(reason), coded.then_some(code))
        };
        PageFailure {
            kind: match kind {
                COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => FailureKind::PageExited,
                COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE => {
                    FailureKind::PageHung
                }
                COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => {
                    FailureKind::BrowserExited
                }
                other => FailureKind::Other(other.0),
            },
            reason: reason.map(|r| match r {
                COREWEBVIEW2_PROCESS_FAILED_REASON_UNRESPONSIVE => "unresponsive",
                COREWEBVIEW2_PROCESS_FAILED_REASON_TERMINATED => "terminated",
                COREWEBVIEW2_PROCESS_FAILED_REASON_CRASHED => "crashed",
                COREWEBVIEW2_PROCESS_FAILED_REASON_LAUNCH_FAILED => "launch failed",
                COREWEBVIEW2_PROCESS_FAILED_REASON_OUT_OF_MEMORY => "out of memory",
                COREWEBVIEW2_PROCESS_FAILED_REASON_PROFILE_DELETED => "profile deleted",
                _ => "unexpected",
            }),
            exit_code,
        }
    }

    type Done = Rc<RefCell<Option<Box<dyn FnOnce(Ended)>>>>;

    /// Ends the process the controller's page runs in and calls `done` once, on the webview's own
    /// thread. WebView2 names the process by the page's own frame, so another page's is never
    /// taken for it; the browser answers for a page that hangs. It may answer late, so `still` is
    /// asked right before the end whether it is wanted yet.
    pub fn end_page_process(
        controller: &Controller,
        still: Box<dyn Fn() -> bool>,
        done: Box<dyn FnOnce(Ended)>,
    ) {
        let done: Done = Rc::new(RefCell::new(Some(done)));
        let finish = |done: &Done, ended: Ended| {
            let taken = done.borrow_mut().take();
            if let Some(done) = taken {
                done(ended);
            }
        };
        let later = done.clone();
        let asked = (|| {
            // SAFETY: a live controller on its own thread; the out pointer outlives the call, and
            // WebView2 keeps the handler until it has called it.
            unsafe {
                let page = controller.CoreWebView2()?;
                let mut frame = 0;
                page.cast::<ICoreWebView2_20>()?.FrameId(&mut frame)?;
                let environment = page.cast::<ICoreWebView2_2>()?.Environment()?;
                let handler =
                    GetProcessExtendedInfosCompletedHandler::create(Box::new(move |said, all| {
                        let found =
                            said.and_then(|()| all.map_or(Ok(None), |a| of_frame(&a, frame)));
                        finish(
                            &later,
                            match found {
                                Ok(Some(_)) if !still() => Err("it was no longer wanted".into()),
                                Ok(Some(pid)) => terminate(pid),
                                Ok(None) => Err("WebView2 names no process for the page".into()),
                                Err(e) => Err(format!("WebView2 did not list its processes: {e}")),
                            },
                        );
                        Ok(())
                    }));
                environment
                    .cast::<ICoreWebView2Environment13>()?
                    .GetProcessExtendedInfos(&handler)
            }
        })();
        if let Err(e) = asked {
            finish(
                &done,
                Err(format!("the page's process could not be asked for: {e}")),
            );
        }
    }

    /// The renderer process that holds `frame`.
    fn of_frame(
        all: &ICoreWebView2ProcessExtendedInfoCollection,
        frame: u32,
    ) -> Result<Option<u32>> {
        // SAFETY: live COM objects on their own thread, and out pointers that outlive each call.
        unsafe {
            let mut count = 0;
            all.Count(&mut count)?;
            for at in 0..count {
                let one = all.GetValueAtIndex(at)?;
                let process = one.ProcessInfo()?;
                let mut kind = COREWEBVIEW2_PROCESS_KIND::default();
                process.Kind(&mut kind)?;
                if kind != COREWEBVIEW2_PROCESS_KIND_RENDERER {
                    continue;
                }
                let frames = one.AssociatedFrameInfos()?.GetIterator()?;
                let mut more = BOOL::default();
                frames.HasCurrent(&mut more)?;
                while more.as_bool() {
                    let mut id = 0;
                    frames
                        .GetCurrent()?
                        .cast::<ICoreWebView2FrameInfo2>()?
                        .FrameId(&mut id)?;
                    if id == frame {
                        let mut pid = 0;
                        process.ProcessId(&mut pid)?;
                        return Ok(u32::try_from(pid).ok());
                    }
                    frames.MoveNext(&mut more)?;
                }
            }
            Ok(None)
        }
    }

    fn terminate(pid: u32) -> Ended {
        // SAFETY: the handle is checked, used here and closed here.
        unsafe {
            let process = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if process.is_null() {
                let e = std::io::Error::last_os_error();
                return Err(format!("the page's process {pid} could not be opened: {e}"));
            }
            let ended = TerminateProcess(process, 1);
            let e = std::io::Error::last_os_error();
            CloseHandle(process);
            if ended == 0 {
                return Err(format!("the page's process {pid} did not end: {e}"));
            }
        }
        Ok(pid)
    }
}
