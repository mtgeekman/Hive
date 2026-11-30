//! A preview page's loads as the shell asks for them (Phase 7b.6): who waits for a load to end,
//! kept apart from Tauri's webview so it can be tested. The shell records each navigation it asks
//! for ([`Nav::ask`]), and the page's load events ([`Nav::started`], [`Nav::finished`]): WebView2's
//! `ContentLoading` and `NavigationCompleted`, as wry raises them.

use std::collections::HashSet;

use tauri::Url;
use tokio::sync::oneshot;

/// One page's loads.
#[derive(Default)]
pub struct Nav {
    /// The load the shell asked for, until it ends.
    pending: Option<Pending>,
    /// The address the shell last asked the page to load, kept after the load: each start says
    /// it (7b.6 review finding 5).
    asked: Option<Url>,
    /// The files this page has shown (item 251), without their fragments: Back from a web page
    /// it went on to may return to one.
    files: HashSet<String>,
}

struct Pending {
    to: Url,
    /// Where the page was when the shell asked, if known.
    from: Option<Url>,
    /// The page started loading a document since the ask.
    started: bool,
    /// `navigate` calls waiting for the load to end.
    waiters: Vec<oneshot::Sender<String>>,
}

impl Nav {
    /// The shell asks the page to load `to` from `from` (where it is now, if known); `waiter`,
    /// when a call waits, hears where the load ended. A load still under way is overtaken by the
    /// new one, and whoever waited for it hears where the new one ends.
    pub fn ask(&mut self, to: Url, from: Option<Url>, waiter: Option<oneshot::Sender<String>>) {
        let mut waiters = self.pending.take().map(|p| p.waiters).unwrap_or_default();
        waiters.extend(waiter);
        self.asked = Some(to.clone());
        self.pending = Some(Pending {
            to,
            from,
            started: false,
            waiters,
        });
    }

    /// The page started loading a document: the address the shell last asked, which the start
    /// says to the UI. WebView2 names a start by where the load went, a redirect's end included,
    /// so the UI tells by this which ask a start came of (review finding 5).
    pub fn started(&mut self) -> Option<String> {
        if let Some(pending) = &mut self.pending {
            pending.started = true;
        }
        self.asked.as_ref().map(Url::to_string)
    }

    /// The page finished a load at `at`: the waiters to tell. A load that ends where the page was
    /// when the shell asked, having started no document, is the one before, which the ask
    /// cancelled: it answers nobody (7b.6 review finding 4). A redirect or a failure still ends
    /// the asked load.
    pub fn finished(&mut self, at: &str) -> Vec<oneshot::Sender<String>> {
        let asked = self
            .pending
            .as_ref()
            .is_some_and(|p| p.started || p.from.as_ref().map(Url::as_str) != Some(at));
        if !asked {
            return Vec::new();
        }
        self.pending.take().map(|p| p.waiters).unwrap_or_default()
    }

    /// Gives up the ask for `to`, when a navigate's wait for it ran out (its receiver dropped): a load that commits no
    /// document (a download, a 204, a redirect the page may not follow) never ends as asked, and
    /// would leave the page "on its way" for good (7b.6 re-review RR2).
    /// Only the waits whose calls have run out are dropped: another navigate on the same load
    /// still waits for it, and it stays on its way (third round T2).
    pub fn give_up(&mut self, to: &Url) {
        if !self.heading_to(to) {
            return;
        }
        if let Some(pending) = &mut self.pending {
            pending.waiters.retain(|w| !w.is_closed());
            if pending.waiters.is_empty() {
                self.pending = None;
            }
        }
    }

    /// Whether a load the shell asked for another address than `to` is under way: the pane asked
    /// for `to` while the page is there must then ask again, or the load would take the page
    /// away from it (third round T3).
    pub fn bound_elsewhere(&self, to: &Url) -> bool {
        self.pending.as_ref().is_some_and(|p| &p.to != to)
    }

    /// Whether the page is already on its way to `to`: WebView2 says the page's old address until
    /// the new document starts, so the pane showing it there must not send it again (review
    /// finding 3).
    pub fn heading_to(&self, to: &Url) -> bool {
        self.pending.as_ref().is_some_and(|p| &p.to == to)
    }

    /// The page finished a load at `at`: a file it showed is one it may go back to.
    pub fn showed(&mut self, at: &Url) {
        if at.scheme() == "file" {
            self.files.insert(unfragmented(at));
        }
    }

    /// Whether the page may go to `to` from `here` (where it is, if known): any http or https
    /// address; a file only when the shell asked for it (the user's address, a session's
    /// navigate), when the page is a file following its own link, or when it is a file the page
    /// showed before (Back); never a file a web page sends it to, and no other scheme (a script,
    /// another app's). Item 251, decided with the user 2026-11-10.
    pub fn may_go(&self, to: &Url, here: Option<&Url>) -> bool {
        match to.scheme() {
            "http" | "https" => true,
            "file" => {
                // A file page's own link, to a file on its own host only: a link to a network
                // share's file would connect to that server unasked (7b.25 review finding 1).
                let same_host = |h: &Url| {
                    h.scheme() == "file"
                        && h.host_str().unwrap_or("") == to.host_str().unwrap_or("")
                };
                // And only to an address the preview opens (7b.42 review finding 9): a file's
                // own link to one naming no drive and no server goes nowhere.
                hive_core::preview_tools::preview_address(to.as_str()).is_ok()
                    && (self.heading_to(to)
                        || here.is_some_and(same_host)
                        || self.files.contains(&unfragmented(to)))
            }
            _ => false,
        }
    }
}

/// `url` without its fragment, as text.
fn unfragmented(url: &Url) -> String {
    let mut url = url.clone();
    url.set_fragment(None);
    url.to_string()
}

/// Whether loading `to` on a page at `here` is a move within the same document: `to` names a
/// fragment and differs from `here` in nothing else. WebView2 raises no load for one, so a
/// navigate there waits for none (review finding 6).
pub fn same_document(here: Option<&Url>, to: &Url) -> bool {
    let without = |u: &Url| {
        let mut u = u.clone();
        u.set_fragment(None);
        u
    };
    to.fragment().is_some() && here.is_some_and(|here| without(here) == without(to))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    /// 7b.25 review finding 1: a page showing a file follows its own links to files on its own
    /// host only (this machine's drives, or its own share): a link to a network share's file
    /// would open a connection to that server, unasked.
    #[test]
    fn a_file_page_follows_its_links_only_on_its_own_host() {
        let nav = Nav::default();
        let local = url("file:///C:/jobs/a.html");
        let share = url("file://nas/jobs/a.html");
        assert!(nav.may_go(&url("file:///C:/jobs/b.html"), Some(&local)));
        assert!(!nav.may_go(&url("file://evil.example/s/a"), Some(&local)));
        assert!(!nav.may_go(&url("file://claude.ai/x"), Some(&local)));
        assert!(nav.may_go(&url("file://nas/jobs/b.html"), Some(&share)));
        assert!(!nav.may_go(&url("file://other/jobs/b.html"), Some(&share)));
        assert!(!nav.may_go(&url("file:///C:/Windows/win.ini"), Some(&share)));
        // 7b.42 review finding 9: not to a file naming no drive and no server, its own host or not.
        assert!(!nav.may_go(&url("file:///Users/me/secrets.json"), Some(&local)));
        assert!(!nav.may_go(&url("file:///c$/Windows/win.ini"), Some(&local)));
    }

    /// Item 251: a web address always; a file only as the shell asked for it, from a file, or
    /// back to one the page showed; never another scheme.
    #[test]
    fn a_page_goes_to_a_file_only_as_asked_from_a_file_or_back_to_one_it_showed() {
        let web = url("http://localhost:3000/a");
        let job = url("file:///F:/jobs/a.html");
        let other = url("file:///C:/Windows/win.ini");
        let mut nav = Nav::default();
        assert!(nav.may_go(&url("http://localhost:3000/next"), Some(&web)));
        assert!(nav.may_go(&url("https://localhost/other"), None));
        // A web page, or a page not yet anywhere, does not reach a file the shell did not ask for.
        assert!(!nav.may_go(&job, Some(&web)));
        assert!(!nav.may_go(&job, None));
        // Asked: the user's address or a session's navigate.
        nav.ask(job.clone(), Some(web.clone()), None);
        assert!(nav.may_go(&job, Some(&web)));
        assert!(!nav.may_go(&other, Some(&web)));
        nav.started();
        assert!(nav.finished(job.as_str()).is_empty());
        nav.showed(&job);
        // A file's own link to another file.
        assert!(nav.may_go(&other, Some(&job)));
        // Back to the file from a web page it went on to, a fragment of it included.
        assert!(nav.may_go(&job, Some(&web)));
        assert!(nav.may_go(&url("file:///F:/jobs/a.html#step-3"), Some(&web)));
        assert!(!nav.may_go(&other, Some(&web)));
        for refused in [
            "javascript:alert(1)",
            "ms-settings:privacy",
            "data:text/html,hi",
            "tauri://localhost/",
        ] {
            assert!(!nav.may_go(&url(refused), Some(&job)), "{refused}");
        }
    }

    /// A navigate call's wait on `nav` for `to`, asked from `from`.
    fn waiter(nav: &mut Nav, to: &str, from: Option<&str>) -> oneshot::Receiver<String> {
        let (tx, rx) = oneshot::channel();
        nav.ask(url(to), from.map(url), Some(tx));
        rx
    }

    /// How many waiters a load's end at `at` told.
    fn told(nav: &mut Nav, at: &str) -> usize {
        nav.finished(at)
            .into_iter()
            .map(|w| w.send(at.to_owned()))
            .filter(Result::is_ok)
            .count()
    }

    /// Review finding 4: the load before, which the asked one cancels, ends where the page was
    /// and never started a document: its end does not answer the navigate.
    #[test]
    fn rv4_the_end_of_the_load_before_does_not_answer_a_navigate() {
        let mut nav = Nav::default();
        let mut rx = waiter(
            &mut nav,
            "http://localhost:3000/b",
            Some("http://localhost:3000/a"),
        );
        assert_eq!(told(&mut nav, "http://localhost:3000/a"), 0);
        assert!(rx.try_recv().is_err());
        nav.started();
        assert_eq!(told(&mut nav, "http://localhost:3000/b"), 1);
        assert_eq!(rx.try_recv().unwrap(), "http://localhost:3000/b");
    }

    /// Review finding 4, the loads that still end a navigate: one redirected elsewhere, one that
    /// failed without a document (a pin: it passed before the fix too); after them, a load the
    /// user starts finds no waiter.
    #[test]
    fn rv4_the_asked_load_ends_after_a_redirect_or_a_failure() {
        let mut nav = Nav::default();
        let _redirected = waiter(
            &mut nav,
            "http://localhost:3000/",
            Some("http://localhost:3000/x"),
        );
        nav.started();
        assert_eq!(told(&mut nav, "http://localhost:3000/login"), 1);
        let _failed = waiter(
            &mut nav,
            "http://localhost:9/",
            Some("http://localhost:3000/login"),
        );
        assert_eq!(told(&mut nav, "http://localhost:9/"), 1);
        assert_eq!(told(&mut nav, "http://localhost:3000/other"), 0);
    }

    /// Review finding 4's limit: a reload ends where it began, as the load before does, but it
    /// started a document, so it answers its navigate. A pin on the started flag (it passed before
    /// the fix, when every end answered).
    #[test]
    fn rv4_a_reload_answers_its_navigate_once_it_started_a_document() {
        let mut nav = Nav::default();
        let page = "http://localhost:3000/a";
        let mut rx = waiter(&mut nav, page, Some(page));
        nav.started();
        assert_eq!(told(&mut nav, page), 1);
        assert_eq!(rx.try_recv().unwrap(), page);
    }

    /// Review finding 5: each start says the address last asked, so the UI tells a load that came
    /// of an ask, redirected or not, from a load before it.
    #[test]
    fn rv5_each_start_says_the_address_last_asked() {
        let mut nav = Nav::default();
        assert_eq!(nav.started(), None, "a page nothing was asked of");
        nav.ask(url("http://localhost:3000/"), None, None);
        assert_eq!(nav.started().as_deref(), Some("http://localhost:3000/"));
        nav.finished("http://localhost:3000/login");
        // A link followed later: the last ask is still the one said.
        assert_eq!(nav.started().as_deref(), Some("http://localhost:3000/"));
    }

    /// Review finding 3: while the page is on its way to an address, showing the pane there does
    /// not send it again; once the load has ended, the page's own address answers.
    #[test]
    fn rv3_a_page_on_its_way_is_not_sent_again() {
        let mut nav = Nav::default();
        nav.ask(
            url("http://localhost:4000/a"),
            Some(url("http://localhost:3000/")),
            None,
        );
        assert!(nav.heading_to(&url("http://localhost:4000/a")));
        assert!(!nav.heading_to(&url("http://localhost:4000/b")));
        nav.started();
        nav.finished("http://localhost:4000/a");
        assert!(!nav.heading_to(&url("http://localhost:4000/a")));
    }

    /// Re-review RR2: a load that never ends as asked (a download, a 204, a redirect the page may
    /// not follow) runs its navigate out of time; the ask is then given up, so the pane may send
    /// the page there again.
    #[test]
    fn rr2_a_load_given_up_is_no_longer_on_its_way() {
        let mut nav = Nav::default();
        let to = url("http://localhost:3000/file.zip");
        nav.ask(to.clone(), Some(url("http://localhost:3000/")), None);
        nav.give_up(&url("http://localhost:3000/other"));
        assert!(nav.heading_to(&to), "another address's give-up leaves it");
        nav.give_up(&to);
        assert!(!nav.heading_to(&to));
    }

    /// Third round T2: two navigates on one load (two sessions, or a retry): the first running
    /// out of time gives up only its own wait; the load is still on its way and answers the other.
    #[test]
    fn t2_a_give_up_leaves_the_other_waits_on_the_load() {
        let mut nav = Nav::default();
        let slow = "http://localhost:3000/slow";
        let first = waiter(&mut nav, slow, Some("http://localhost:3000/"));
        let mut second = waiter(&mut nav, slow, Some("http://localhost:3000/"));
        drop(first);
        nav.give_up(&url(slow));
        assert!(nav.heading_to(&url(slow)), "the second still waits");
        nav.started();
        assert_eq!(told(&mut nav, slow), 1);
        assert_eq!(second.try_recv().unwrap(), slow);
    }

    /// Third round T3: the user gives X, then W, where the page is, before X loads: X's load is
    /// under way, so W is asked again, or the page would end on X.
    #[test]
    fn t3_a_load_to_another_address_under_way_is_seen() {
        let mut nav = Nav::default();
        let (w, x) = (
            url("http://localhost:3000/w"),
            url("http://localhost:3000/x"),
        );
        assert!(!nav.bound_elsewhere(&w));
        nav.ask(x.clone(), Some(w.clone()), None);
        assert!(nav.bound_elsewhere(&w));
        assert!(!nav.bound_elsewhere(&x), "on its way there is heading_to's");
        nav.started();
        nav.finished("http://localhost:3000/x");
        assert!(!nav.bound_elsewhere(&w));
    }

    /// Review finding 6: an address that differs from the page's only in its fragment is a move
    /// within the page, which raises no load to wait for.
    #[test]
    fn rv6_a_fragment_is_a_move_within_the_page() {
        let same = |a: &str, b: &str| same_document(Some(&url(a)), &url(b));
        assert!(same(
            "http://localhost:5173/",
            "http://localhost:5173/#/settings"
        ));
        assert!(same(
            "http://localhost:5173/#/a",
            "http://localhost:5173/#/b"
        ));
        assert!(same(
            "http://localhost:5173/#/a",
            "http://localhost:5173/#/a"
        ));
        // A reload, another path or another query loads a document.
        assert!(!same("http://localhost:5173/", "http://localhost:5173/"));
        assert!(!same(
            "http://localhost:5173/a#x",
            "http://localhost:5173/b#x"
        ));
        assert!(!same(
            "http://localhost:5173/?q=1",
            "http://localhost:5173/?q=2#x"
        ));
        assert!(!same_document(None, &url("http://localhost:5173/#x")));
    }
}
