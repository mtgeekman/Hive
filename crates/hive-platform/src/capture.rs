//! A picture of a WebView2 page as it is drawn (Phase 7b.6, item 34): the preview tools'
//! screenshot. WebView2's own `CapturePreview`, on the controller Tauri made for the preview page;
//! the shell hands the controller over from the one `cfg(windows)` site the spec allows it outside
//! this crate (decided 2026-10-28).

/// What a capture came to: the PNG's bytes, or why there are none.
pub type Captured = Result<Vec<u8>, String>;

/// The page's controller, as Tauri's `PlatformWebview::controller` gives it.
#[cfg(windows)]
pub type Controller = webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller;

/// Takes a picture of the controller's page as a PNG and calls `done` once with it. Runs on the
/// webview's own thread (Tauri's `with_webview`), where `done` is called too, when WebView2 has
/// drawn the picture.
#[cfg(windows)]
pub fn capture_preview(controller: &Controller, done: Box<dyn FnOnce(Captured)>) {
    imp::capture(controller, done)
}

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::rc::Rc;

    use webview2_com::CapturePreviewCompletedHandler;
    use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG;
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::Com::StructuredStorage::{
        CreateStreamOnHGlobal, GetHGlobalFromStream,
    };
    use windows::Win32::System::Com::{IStream, STATFLAG_NONAME, STATSTG};
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};

    use super::{Captured, Controller};

    /// `done`, until it is called: once, by whichever comes first of a refusal here and
    /// WebView2's completion.
    type Done = Rc<RefCell<Option<Box<dyn FnOnce(Captured)>>>>;

    fn finish(done: &Done, captured: Captured) {
        let taken = done.borrow_mut().take();
        if let Some(done) = taken {
            done(captured);
        }
    }

    pub fn capture(controller: &Controller, done: Box<dyn FnOnce(Captured)>) {
        let done: Done = Rc::new(RefCell::new(Some(done)));
        if let Err(e) = start(controller, &done) {
            finish(&done, Err(format!("the page could not be captured: {e}")));
        }
    }

    fn start(controller: &Controller, done: &Done) -> windows::core::Result<()> {
        // SAFETY: the controller is a live WebView2 controller on this thread (Tauri's
        // `with_webview` runs here); the stream is a fresh in-memory stream that frees its memory
        // when released.
        #[allow(unsafe_code)]
        let (webview, stream) = unsafe {
            (
                controller.CoreWebView2()?,
                CreateStreamOnHGlobal(HGLOBAL::default(), true)?,
            )
        };
        let later = done.clone();
        let written = stream.clone();
        let handler = CapturePreviewCompletedHandler::create(Box::new(move |result| {
            let captured = result
                .and_then(|()| bytes(&written))
                .map_err(|e| format!("the page could not be captured: {e}"));
            finish(&later, captured);
            Ok(())
        }));
        // SAFETY: the webview, the stream and the handler are live COM objects; WebView2 keeps
        // the stream and the handler until it calls the handler.
        #[allow(unsafe_code)]
        unsafe {
            webview.CapturePreview(
                COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                &stream,
                &handler,
            )
        }
    }

    /// What the stream holds, as many bytes as were written to it.
    fn bytes(stream: &IStream) -> windows::core::Result<Vec<u8>> {
        let mut stat = STATSTG::default();
        // SAFETY: the stream is a live in-memory stream; its memory is locked while it is copied
        // and unlocked after, and the copy is no longer than the stream says it holds.
        #[allow(unsafe_code)]
        unsafe {
            stream.Stat(&mut stat, STATFLAG_NONAME)?;
            let memory = GetHGlobalFromStream(stream)?;
            let start = GlobalLock(memory) as *const u8;
            if start.is_null() {
                return Err(windows::core::Error::from_thread());
            }
            let copied = std::slice::from_raw_parts(start, stat.cbSize as usize).to_vec();
            // Unlocking the last lock answers an error whose code is success; there is nothing
            // to act on either way.
            let _ = GlobalUnlock(memory);
            Ok(copied)
        }
    }
}
