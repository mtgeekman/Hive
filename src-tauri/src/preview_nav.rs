//! A preview page's loads as the shell asks for them (Phase 7b.6): who waits for a load to end,
//! kept apart from Tauri's webview so it can be tested. The shell records each navigation it asks
//! for ([`Nav::ask`]), and the page's load events ([`Nav::started`], [`Nav::finished`]).

use tauri::Url;
use tokio::sync::oneshot;

/// One page's loads.
#[derive(Default)]
pub struct Nav {
    /// `navigate` calls waiting for the page to finish loading.
    waiters: Vec<oneshot::Sender<String>>,
}

impl Nav {
    /// The shell asks the page to load `to` from `from` (where it is now, if known); `waiter`,
    /// when a call waits, hears where the load ended.
    pub fn ask(&mut self, _to: Url, _from: Option<Url>, waiter: Option<oneshot::Sender<String>>) {
        self.waiters.extend(waiter);
    }

    /// The page started loading a document.
    pub fn started(&mut self) -> Option<String> {
        None
    }

    /// The page finished a load at `at`: the waiters to tell.
    pub fn finished(&mut self, _at: &str) -> Vec<oneshot::Sender<String>> {
        std::mem::take(&mut self.waiters)
    }

    /// Whether the page is already on its way to `to`.
    pub fn heading_to(&self, _to: &Url) -> bool {
        false
    }
}
