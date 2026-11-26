//! A DevTools protocol method on a WebView2 page (7b.37): the preview's page size for a session
//! (`viewport`, `Emulation.setDeviceMetricsOverride`). WebView2's own `CallDevToolsProtocolMethod`,
//! on the controller Tauri made for the preview page, handed over from the shell's one
//! `cfg(windows)` site, as the screenshot's is (decided 2026-10-28).

/// What a DevTools method came to: its answer as JSON text, or why there is none.
pub type Called = Result<String, String>;

/// Calls the DevTools protocol's `method` with `params` (a JSON object as text) on the controller's
/// page and calls `done` once with its answer. Runs on the webview's own thread (Tauri's
/// `with_webview`), where `done` is called too.
#[cfg(windows)]
pub fn devtools_call(
    controller: &crate::Controller,
    method: &str,
    params: &str,
    done: Box<dyn FnOnce(Called)>,
) {
    imp::call(controller, method, params, done)
}

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::rc::Rc;

    use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
    use windows::core::{HSTRING, PCWSTR};

    use super::Called;
    use crate::Controller;

    /// `done`, until it is called: once, by whichever comes first of a refusal here and
    /// WebView2's completion.
    type Done = Rc<RefCell<Option<Box<dyn FnOnce(Called)>>>>;

    fn finish(done: &Done, called: Called) {
        let taken = done.borrow_mut().take();
        if let Some(done) = taken {
            done(called);
        }
    }

    pub fn call(
        controller: &Controller,
        method: &str,
        params: &str,
        done: Box<dyn FnOnce(Called)>,
    ) {
        let done: Done = Rc::new(RefCell::new(Some(done)));
        if let Err(e) = start(controller, method, params, &done) {
            finish(
                &done,
                Err(format!("the page's DevTools call {method} failed: {e}")),
            );
        }
    }

    fn start(
        controller: &Controller,
        method: &str,
        params: &str,
        done: &Done,
    ) -> windows::core::Result<()> {
        let (name, args) = (HSTRING::from(method), HSTRING::from(params));
        // SAFETY: the controller is a live WebView2 controller on this thread (Tauri's
        // `with_webview` runs here).
        #[allow(unsafe_code)]
        let webview = unsafe { controller.CoreWebView2()? };
        let later = done.clone();
        let what = method.to_owned();
        let handler =
            CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, json| {
                let called = result
                    .map(|()| json)
                    .map_err(|e| format!("the page's DevTools call {what} failed: {e}"));
                finish(&later, called);
                Ok(())
            }));
        // SAFETY: the webview and the handler are live COM objects, and the two strings outlive
        // the call, which copies them; WebView2 keeps the handler until it calls it.
        #[allow(unsafe_code)]
        unsafe {
            webview.CallDevToolsProtocolMethod(
                PCWSTR(name.as_ptr()),
                PCWSTR(args.as_ptr()),
                &handler,
            )
        }
    }
}
