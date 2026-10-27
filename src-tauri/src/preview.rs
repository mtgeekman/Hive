//! The preview pane (Phase 7b.5, enhancement preview-pane): a second WebView2 inside Hive's
//! window, laid over the rectangle the chat view keeps free beside the conversation. It loads only
//! an http or https address the user gave (the spec's pillar 3 amendment of 2026-10-27), refuses
//! any other scheme a page navigates to, and says each address it loads to the main webview as
//! `preview-url`. A page in it cannot call Hive's commands: the shell's invoke handler refuses a
//! call from any webview but `main` ([`may_invoke`], review RV1), and the capability names the
//! main webview, not the window, so the pane gets no grant either.
//!
//! The pane is a native surface over the page, so nothing the UI draws can cover it; the UI hides
//! it instead whenever something should (another view, a dialog, the settings page).

use serde::Serialize;
use tauri::webview::{PageLoadEvent, WebviewBuilder};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Url, Webview, WebviewUrl};

/// The pane's webview label: unlike `main`, no capability names it.
pub const PREVIEW: &str = "preview";
/// Hive's own page: the one webview whose calls the shell takes.
pub const MAIN: &str = "main";

/// Whether a call from the webview `label` reaches Hive's commands: only Hive's own page's
/// (review RV1). The pane shows pages the user opens, so its calls are refused whatever Tauri's
/// rule for remote origins would allow.
pub fn may_invoke(label: &str) -> bool {
    label == MAIN
}
/// The event that says the address the pane is loading, to the main webview only.
pub const URL_EVENT: &str = "preview-url";

/// Where the pane goes, in the window's logical pixels (CSS pixels at 100% zoom).
#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Serialize)]
struct Loading {
    url: String,
}

/// The address the user gave, if it may load: http or https with something after the scheme.
fn address(url: &str) -> Result<Url, String> {
    let kept = hive_core::notes::check_link(url)?
        .ok_or_else(|| "the preview needs an address".to_owned())?;
    Url::parse(&kept).map_err(|e| format!("{kept} is not an address the preview can open: {e}"))
}

/// Whether a page in the pane may go to `url`: only http and https, so a page cannot take the
/// pane to a file, a script or another app's scheme.
pub fn may_go(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
}

fn pane(app: &AppHandle) -> Option<Webview> {
    app.get_webview(PREVIEW)
}

fn place(webview: &Webview, at: Rect) -> Result<(), String> {
    webview
        .set_position(LogicalPosition::new(at.x, at.y))
        .and_then(|()| webview.set_size(LogicalSize::new(at.width.max(1.0), at.height.max(1.0))))
        .map_err(|e| format!("the preview could not be placed: {e}"))
}

/// Shows the pane at `at` with `url` loaded: made on first use, then navigated only when the
/// address differs from the one it shows (showing it again does not reload the page).
#[tauri::command]
pub async fn preview_show(app: AppHandle, url: String, at: Rect) -> Result<(), String> {
    let url = address(&url)?;
    if let Some(webview) = pane(&app) {
        if webview.url().ok().as_ref() != Some(&url) {
            webview
                .navigate(url)
                .map_err(|e| format!("the preview could not go there: {e}"))?;
        }
        place(&webview, at)?;
        return webview
            .show()
            .map_err(|e| format!("the preview could not be shown: {e}"));
    }
    let window = app
        .get_window("main")
        .ok_or_else(|| "Hive's window is gone".to_owned())?;
    let events = app.clone();
    let builder = WebviewBuilder::new(PREVIEW, WebviewUrl::External(url))
        .on_navigation(may_go)
        .on_page_load(move |_, payload| {
            if payload.event() == PageLoadEvent::Started {
                let loading = Loading {
                    url: payload.url().to_string(),
                };
                let _ = events.emit_to("main", URL_EVENT, loading);
            }
        });
    window
        .add_child(
            builder,
            LogicalPosition::new(at.x, at.y),
            LogicalSize::new(at.width.max(1.0), at.height.max(1.0)),
        )
        .map(|_| ())
        .map_err(|e| format!("the preview could not be opened: {e}"))
}

/// Moves the pane as the chat's layout changes; nothing when it has not been opened.
#[tauri::command]
pub async fn preview_place(app: AppHandle, at: Rect) -> Result<(), String> {
    match pane(&app) {
        Some(webview) => place(&webview, at),
        None => Ok(()),
    }
}

/// Hides the pane, keeping its page for when it shows again.
#[tauri::command]
pub async fn preview_hide(app: AppHandle) -> Result<(), String> {
    match pane(&app) {
        Some(webview) => webview
            .hide()
            .map_err(|e| format!("the preview could not be hidden: {e}")),
        None => Ok(()),
    }
}

/// Back, forward or reload in the pane's own history.
#[tauri::command]
pub async fn preview_go(app: AppHandle, to: String) -> Result<(), String> {
    let script = match to.as_str() {
        "back" => "history.back()",
        "forward" => "history.forward()",
        "reload" => "location.reload()",
        other => return Err(format!("the preview cannot go {other}")),
    };
    match pane(&app) {
        Some(webview) => webview
            .eval(script)
            .map_err(|e| format!("the preview could not go {to}: {e}")),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rv1_only_hives_own_page_may_call_its_commands() {
        assert!(may_invoke("main"));
        for refused in [PREVIEW, "", "Main", "main2", "devtools"] {
            assert!(!may_invoke(refused), "{refused}");
        }
    }

    #[test]
    fn only_an_http_or_https_address_the_user_gave_loads() {
        assert_eq!(
            address(" http://localhost:5173/ ").unwrap().as_str(),
            "http://localhost:5173/"
        );
        assert!(address("https://localhost/docs").is_ok());
        for refused in [
            "",
            "file:///C:/Windows/win.ini",
            "javascript:alert(1)",
            "localhost:5173",
            "http://",
        ] {
            assert!(address(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn a_page_in_the_pane_may_go_only_to_http_or_https() {
        let to = |u: &str| Url::parse(u).unwrap();
        assert!(may_go(&to("http://localhost:3000/next")));
        assert!(may_go(&to("https://localhost/other")));
        for refused in [
            "file:///C:/Windows/win.ini",
            "javascript:alert(1)",
            "ms-settings:privacy",
            "data:text/html,hi",
            "tauri://localhost/",
        ] {
            assert!(!may_go(&to(refused)), "{refused}");
        }
    }
}
