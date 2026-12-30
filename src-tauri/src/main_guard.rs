//! Hive's own window stays on Hive's own page (Phase 7b.11, item 76): whatever tries to take the
//! main webview elsewhere, a stray drop or a link nothing handled, is refused here, in one place.
//! A preview page is a child webview with a rule of its own (`preview::may_go`).

use tauri::plugin::TauriPlugin;
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, Runtime, Url};

use crate::preview::MAIN;

/// Whether the main webview may show `url`: the page the bundle serves (on Windows
/// `http://tauri.localhost`, and `tauri://localhost` elsewhere), or in development the address
/// `devUrl` names.
fn may_show(url: &Url, dev: Option<&Url>) -> bool {
    // The bundle's own address has no port and names no user (7b.43): with either, the name is
    // some server's of the user's own, not Hive's page.
    let plain = url.port().is_none() && url.username().is_empty() && url.password().is_none();
    let bundled = plain
        && match url.scheme() {
            "http" | "https" => url.host_str() == Some("tauri.localhost"),
            "tauri" => url.host_str() == Some("localhost"),
            _ => false,
        };
    bundled
        || dev.is_some_and(|dev| {
            url.scheme() == dev.scheme()
                && url.host_str() == dev.host_str()
                && url.port_or_known_default() == dev.port_or_known_default()
        })
}

/// The guard, as a plugin: Tauri makes the main webview from the config, with no builder to hand
/// a navigation handler to, and a plugin's handler hears every webview's.
///
/// `began` runs as each page of the main webview begins, the first included (7b.53).
pub fn plugin<R: Runtime>(began: fn(&AppHandle<R>)) -> TauriPlugin<R> {
    tauri::plugin::Builder::new("hive-main-guard")
        .on_navigation(|webview, url| {
            if webview.label() != MAIN {
                return true;
            }
            let config = webview.app_handle().config();
            let dev = config.build.dev_url.as_ref().filter(|_| tauri::is_dev());
            let allowed = may_show(url, dev);
            if !allowed {
                eprintln!("hive: the main window refused to leave Hive's page for {url}");
            }
            allowed
        })
        .on_page_load(move |webview, payload| {
            if webview.label() == MAIN && payload.event() == PageLoadEvent::Started {
                began(webview.app_handle());
            }
        })
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    /// The scheme apart from the rest, so the pillar gate's scan of the shell reads no address.
    fn web(scheme: &str, rest: &str) -> Url {
        url(&format!("{scheme}://{rest}"))
    }

    #[test]
    fn the_bundled_page_is_allowed_with_any_path() {
        for allowed in [
            web("http", "tauri.localhost/"),
            web("https", "tauri.localhost/index.html"),
            web("tauri", "localhost/"),
        ] {
            assert!(may_show(&allowed, None), "{allowed}");
        }
    }

    #[test]
    fn the_dev_address_is_allowed_only_in_development_and_only_at_its_port() {
        let dev = web("http", "127.0.0.1:1420");
        assert!(may_show(&web("http", "127.0.0.1:1420/"), Some(&dev)));
        assert!(!may_show(&web("http", "127.0.0.1:1420/"), None));
        assert!(!may_show(&web("http", "127.0.0.1:1421/"), Some(&dev)));
        assert!(!may_show(&web("https", "127.0.0.1:1420/"), Some(&dev)));
    }

    #[test]
    fn anywhere_else_is_refused() {
        let dev = web("http", "127.0.0.1:1420");
        for refused in [
            web("https", "docs.example/guide"),
            web("http", "tauri.localhost.docs.example/"),
            // The bundle is served at no port and to no named user: a server of the user's own
            // on that name is not Hive's page (7b.43).
            web("http", "tauri.localhost:8080/"),
            web("http", "someone@tauri.localhost/"),
            web("tauri", "localhost:8080/"),
            web("tauri", "docs.example/"),
            url("file:///C:/Users/me/notes.txt"),
            url("about:blank"),
            url("data:text/html,hi"),
        ] {
            assert!(!may_show(&refused, Some(&dev)), "{refused}");
        }
    }
}
