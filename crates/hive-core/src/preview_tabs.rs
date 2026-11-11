//! Each project's preview tabs (Phase 7b.8, item 52, decided 2026-10-29): the addresses kept in
//! the settings (`Settings::preview_tabs`, version 6), and an id for each tab, handed out this run.
//! The UI's strip and a session's preview tools change them through the same calls here; the
//! shell keeps a page for a tab once it shows or a session acts on it.
//!
//! A tab's id is a small number, unique among the run's tabs, that the user's strip and a
//! session's `list_tabs` name it by; it is not kept across a restart. A tab with no address yet
//! (the strip's "+") holds the empty string. Opening a tab at the cap ([`Settings::preview_tab_cap`])
//! is refused; lowering the cap below the tabs open closes none (decided 2026-10-29).

use std::collections::HashMap;

use serde::Serialize;
use ts_rs::TS;

use crate::preview_tools::{self, Hosts};
use crate::settings::{PREVIEW_TAB_CAP, PREVIEW_TAB_CAPS, PreviewTabs, Settings};

/// A project's tabs as the UI and the tools see them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TabsView {
    /// Left to right.
    pub tabs: Vec<TabView>,
    /// The tab that shows; `None` with no tabs.
    pub shown: Option<u32>,
    /// How many tabs a project may hold.
    pub cap: u32,
    /// How many tab changes this run came before this view: each call runs as a task of its own,
    /// so an answer can land after a newer one, and the UI keeps the highest (review F4).
    pub revision: u32,
    /// Why the change this view answers holds only for this run, when the settings file could not
    /// be written (review F3).
    pub unsaved: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TabView {
    pub id: u32,
    /// Its address, empty for a tab not given one yet.
    pub url: String,
}

/// The tabs' ids this run, beside the addresses the settings keep.
#[derive(Debug, Default)]
pub struct Ids {
    by_project: HashMap<String, Vec<u32>>,
    next: u32,
    revision: u32,
}

/// The cap the settings give.
pub fn cap(settings: &Settings) -> u32 {
    settings
        .preview_tab_cap
        .filter(|c| PREVIEW_TAB_CAPS.contains(c))
        .unwrap_or(PREVIEW_TAB_CAP)
}

/// Why `cap` cannot be the tab cap; `None` when it can.
pub fn cap_problem(cap: u32) -> Option<String> {
    (!PREVIEW_TAB_CAPS.contains(&cap)).then(|| {
        format!(
            "a project's preview holds {} to {} tabs",
            PREVIEW_TAB_CAPS.start(),
            PREVIEW_TAB_CAPS.end()
        )
    })
}

/// An address a tab may take: http or https, or a file (item 251), as
/// [`preview_tools::kept_address`] keeps it; or empty for a tab not given one.
pub fn checked(url: &str) -> Result<String, String> {
    if url.trim().is_empty() {
        return Ok(String::new());
    }
    crate::preview_tools::kept_address(url)
}

/// The tabs with each address replaced by where its page is, as WebView2 says through `page_at`:
/// that can be ahead of what core keeps, and a title or a gate must read the same page as the
/// address beside it (7b.8 re-review RR3). A tab with no page keeps what core keeps.
pub fn at_pages(mut view: TabsView, page_at: impl Fn(u32) -> Option<String>) -> TabsView {
    for tab in &mut view.tabs {
        if let Some(at) = page_at(tab.id) {
            tab.url = at;
        }
    }
    view
}

/// What a session is told of its `close_tab`: when what the user now sees holds nothing, that too.
pub fn closed_text(after: &TabsView, closed: u32) -> String {
    let empty = after
        .tabs
        .iter()
        .find(|t| Some(t.id) == after.shown && t.url.is_empty());
    match empty {
        Some(shown) => format!("Closed tab {closed}. Tab {}, empty, shows.", shown.id),
        None => format!("Closed tab {closed}."),
    }
}

/// `list_tabs`'s answer: a line a tab, its id, title and address, the one the user sees marked,
/// and the count against the cap. Of a tab on a host the session may not open it says only the
/// host, as a page tool refused there does (7b.6 review finding 2): its address and title are the
/// user's browsing.
pub fn listed(view: &TabsView, title: impl Fn(u32) -> Option<String>, hosts: &Hosts) -> String {
    if view.tabs.is_empty() {
        return "This project's preview has no tabs.".to_owned();
    }
    let mut lines: Vec<String> = view
        .tabs
        .iter()
        .map(|t| {
            let seen = if view.shown == Some(t.id) {
                " (the user sees this one)"
            } else {
                ""
            };
            if let Some(host) = hosts.refuses(&t.url) {
                return format!(
                    "tab {}: on {host}, which this session may not open{seen}",
                    t.id
                );
            }
            let name = title(t.id).unwrap_or_else(|| "(no title yet)".to_owned());
            let url = if t.url.is_empty() {
                "(no address yet)"
            } else {
                &t.url
            };
            format!("tab {}: {name} {url}{seen}", t.id)
        })
        .collect();
    lines.push(format!("{} of at most {} tabs.", view.tabs.len(), view.cap));
    lines.join("\n")
}

/// Whether a session's call may load a kept tab's page at `url`, one with no page yet: not on a
/// host the session may not open, which would be a load of that host with no site card (pillar
/// 3, amendment 2026-10-28). What it is told is what a page tool refused there is told.
pub fn may_wake(url: &str, hosts: &Hosts) -> Result<(), String> {
    match hosts.refuses(url) {
        Some(host) => Err(preview_tools::blocked(&host)),
        None => Ok(()),
    }
}

/// Of the tabs with a page, those core no longer holds: a page made while its tab was being closed
/// (7b.13, item 114).
pub fn without_tab(view: &TabsView, pages: impl IntoIterator<Item = u32>) -> Vec<u32> {
    pages
        .into_iter()
        .filter(|page| !view.tabs.iter().any(|t| t.id == *page))
        .collect()
}

/// The tab nearest tab `id` that a session may wake, those on its right first; `None` when it may
/// wake none of the others.
pub fn nearest_open(view: &TabsView, id: u32, hosts: &Hosts) -> Option<u32> {
    let at = view.tabs.iter().position(|t| t.id == id)?;
    let (left, right) = view.tabs.split_at(at);
    right[1..]
        .iter()
        .chain(left.iter().rev())
        .find(|t| may_wake(&t.url, hosts).is_ok())
        .map(|t| t.id)
}

/// Whether a session's call may take a tab from the page at `url`, by navigating it or closing it:
/// not from a page on a closed site, which is the user's, with what they have not saved (7b.10
/// review finding 1). Any other page, as before.
pub fn may_replace(url: &str) -> Result<(), String> {
    let url = preview_tools::page_address(url);
    match preview_tools::host(url) {
        Some(host) if preview_tools::is_closed(url) => Err(format!(
            "That tab is on {host}, where the user's Anthropic account signs in, and the preview \
             tools leave it as it is, so this call changed nothing. open_tab opens another page \
             behind it, and switch_tab shows that one. If the project's tabs are full, ask the \
             user to close one."
        )),
        _ => Ok(()),
    }
}

/// Whether a navigate may take the tab it names, or the one that shows, from the address core keeps
/// (item 130): before a site card asks, so no card asks for a page that could never open. A tab it
/// names that is not there is refused as `aim` refuses it; with no tab, a new one takes nothing.
pub fn may_take(view: &TabsView, named: Option<u32>) -> Result<(), String> {
    let Some(tab) = named.or(view.shown) else {
        return Ok(());
    };
    match view.tabs.iter().find(|t| t.id == tab) {
        Some(kept) => may_replace(&kept.url),
        None if named.is_some() => Err(format!(
            "This project's preview has no tab {tab}: list_tabs names them."
        )),
        None => Ok(()),
    }
}

/// The address of the page a page tool would act on, when a site card could let the session act
/// there (item 150): the tab it names, else the one that shows, by where its page is (`page_at`),
/// else what core keeps. `None` where the session may act, where no card could allow it (a closed
/// site, which keeps its own word), and for a tab with no address.
pub fn refused_page(
    view: &TabsView,
    named: Option<u32>,
    page_at: impl Fn(u32) -> Option<String>,
    hosts: &Hosts,
) -> Option<String> {
    let id = named.or(view.shown)?;
    let kept = view.tabs.iter().find(|tab| tab.id == id)?;
    let at = page_at(id).unwrap_or_else(|| kept.url.clone());
    let address = preview_tools::page_address(&at);
    hosts.refuses(address)?;
    (!preview_tools::is_closed(address)).then(|| address.to_owned())
}

/// Whether an `open_tab` has room, before a site card asks (7b.14 re-review 4).
pub fn may_open(view: &TabsView) -> Result<(), String> {
    if view.tabs.len() < view.cap as usize {
        Ok(())
    } else {
        Err(format!(
            "This project's preview holds {} tabs, its most: close one first.",
            view.cap
        ))
    }
}

/// What a page's request for a new window comes to (decided 2026-10-29).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewWindow {
    /// A new tab, showing only when the page that asked is the tab that shows, so a hidden page
    /// never changes the tab the user sees. A session's click on the tab that shows opens its tab
    /// showing too: WebView2 does not tell it from the user's own (re-review RR5).
    Tab { show: bool },
    /// At the cap: the page that asked loads the address itself.
    Itself,
    /// The page's tab has closed since it asked: nothing opens (item 135).
    Gone,
}

pub fn new_window(view: &TabsView, from: u32) -> NewWindow {
    if !view.tabs.iter().any(|t| t.id == from) {
        return NewWindow::Gone;
    }
    if view.tabs.len() < view.cap as usize {
        NewWindow::Tab {
            show: view.shown == Some(from),
        }
    } else {
        NewWindow::Itself
    }
}

impl Ids {
    /// `project`'s ids, one for each tab the settings keep: ids handed out before stay, a tab the
    /// settings gained since (a restart, the upgrade from version 5) is given a new one.
    fn of(&mut self, project: &str, kept: usize) -> &mut Vec<u32> {
        let ids = self.by_project.entry(project.to_owned()).or_default();
        ids.truncate(kept);
        while ids.len() < kept {
            self.next += 1;
            ids.push(self.next);
        }
        ids
    }

    /// A change was made: answers after it are newer than those before.
    pub fn changed(&mut self) {
        self.revision += 1;
    }

    fn fresh(&mut self) -> u32 {
        self.next += 1;
        self.next
    }

    /// `project`'s tabs.
    pub fn view(&mut self, settings: &Settings, project: &str) -> TabsView {
        let kept = settings
            .preview_tabs
            .get(project)
            .cloned()
            .unwrap_or_default();
        let ids = self.of(project, kept.pages.len()).clone();
        let shown = ids.get(kept.shown as usize).or(ids.last()).copied();
        TabsView {
            tabs: ids
                .iter()
                .zip(kept.pages)
                .map(|(&id, url)| TabView { id, url })
                .collect(),
            shown,
            cap: cap(settings),
            revision: self.revision,
            unsaved: None,
        }
    }

    /// Where tab `id` is in `project`'s tabs, refused for one it does not hold.
    fn at(&mut self, settings: &Settings, project: &str, id: u32) -> Result<usize, String> {
        let kept = settings
            .preview_tabs
            .get(project)
            .map_or(0, |t| t.pages.len());
        self.of(project, kept)
            .iter()
            .position(|&i| i == id)
            .ok_or_else(|| format!("this project's preview has no tab {id}"))
    }

    /// Opens a tab at `url` (checked) after the others, showing it when `show` (a project's first
    /// tab shows anyway: its index starts at 0), and answers its id; refused at the cap.
    pub fn open(
        &mut self,
        settings: &mut Settings,
        project: &str,
        url: &str,
        show: bool,
    ) -> Result<u32, String> {
        let url = checked(url)?;
        let held = settings
            .preview_tabs
            .get(project)
            .map_or(0, |t| t.pages.len());
        self.of(project, held);
        let cap = cap(settings);
        if held as u32 >= cap {
            return Err(format!(
                "this project's preview holds {cap} tabs, its most: close one first"
            ));
        }
        let id = self.fresh();
        self.by_project
            .entry(project.to_owned())
            .or_default()
            .push(id);
        let tabs = settings.preview_tabs.entry(project.to_owned()).or_default();
        tabs.pages.push(url);
        if show {
            tabs.shown = (tabs.pages.len() - 1) as u32;
        }
        Ok(id)
    }

    /// Closes tab `id`. The tab that showed, closed, gives way to the one on its right, else its
    /// left; a project with no tabs left is not listed.
    pub fn close(&mut self, settings: &mut Settings, project: &str, id: u32) -> Result<(), String> {
        let at = self.at(settings, project, id)?;
        self.by_project
            .entry(project.to_owned())
            .or_default()
            .remove(at);
        let tabs = settings.preview_tabs.entry(project.to_owned()).or_default();
        tabs.pages.remove(at);
        let shown = tabs.shown as usize;
        if tabs.pages.is_empty() {
            settings.preview_tabs.remove(project);
        } else if shown > at || (shown == at && shown == tabs.pages.len()) {
            tabs.shown = (shown - 1) as u32;
        }
        Ok(())
    }

    /// Puts an empty tab in tab `id`'s place, with an id of its own: what is heard late of
    /// the old one then finds no tab, as it does of any closed. One step, so it cannot half happen,
    /// and no more tabs than there were, so the cap has no say. Answers the new id.
    pub fn empty_in_place(
        &mut self,
        settings: &mut Settings,
        project: &str,
        id: u32,
    ) -> Result<u32, String> {
        let at = self.at(settings, project, id)?;
        let fresh = self.fresh();
        self.by_project.entry(project.to_owned()).or_default()[at] = fresh;
        let tabs = settings.preview_tabs.entry(project.to_owned()).or_default();
        tabs.pages[at] = String::new();
        Ok(fresh)
    }

    /// Shows tab `id`.
    pub fn switch(
        &mut self,
        settings: &mut Settings,
        project: &str,
        id: u32,
    ) -> Result<(), String> {
        let at = self.at(settings, project, id)?;
        settings
            .preview_tabs
            .entry(project.to_owned())
            .or_default()
            .shown = at as u32;
        Ok(())
    }

    /// Keeps tab `id`'s address (checked): the user's Go, or where its page loaded.
    pub fn set_url(
        &mut self,
        settings: &mut Settings,
        project: &str,
        id: u32,
        url: &str,
    ) -> Result<(), String> {
        let url = checked(url)?;
        let at = self.at(settings, project, id)?;
        let tabs: &mut PreviewTabs = settings.preview_tabs.entry(project.to_owned()).or_default();
        tabs.pages[at] = url;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: &str = "E:\\p";

    fn urls(view: &TabsView) -> Vec<&str> {
        view.tabs.iter().map(|t| t.url.as_str()).collect()
    }

    #[test]
    fn tabs_open_in_order_with_ids_and_the_first_shows() {
        let mut s = Settings::default();
        let mut ids = Ids::default();
        let a = ids.open(&mut s, P, "http://localhost:1/", false).unwrap();
        let b = ids.open(&mut s, P, "http://localhost:2/", false).unwrap();
        let view = ids.view(&s, P);
        assert_eq!(urls(&view), ["http://localhost:1/", "http://localhost:2/"]);
        assert_eq!(view.tabs.iter().map(|t| t.id).collect::<Vec<_>>(), [a, b]);
        assert_ne!(a, b);
        assert_eq!(view.shown, Some(a));
        let c = ids.open(&mut s, P, "", true).unwrap();
        assert_eq!(ids.view(&s, P).shown, Some(c));
        assert_eq!(s.preview_tabs[P].pages[2], "");
    }

    #[test]
    fn a_tab_past_the_cap_or_at_an_address_that_is_not_http_is_refused() {
        let mut s = Settings {
            preview_tab_cap: Some(2),
            ..Settings::default()
        };
        let mut ids = Ids::default();
        // A file opens since item 251, kept as the address the browser loads.
        assert!(ids.open(&mut s, P, "ftp://files.example/x", false).is_err());
        let file = ids.open(&mut s, P, r"F:\jobs\a.html", false).unwrap();
        assert!(
            s.preview_tabs[P]
                .pages
                .contains(&"file:///F:/jobs/a.html".to_owned())
        );
        ids.close(&mut s, P, file).unwrap();
        ids.open(&mut s, P, "http://localhost:1/", false).unwrap();
        ids.open(&mut s, P, "http://localhost:2/", false).unwrap();
        assert!(
            ids.open(&mut s, P, "http://localhost:3/", false)
                .unwrap_err()
                .contains("holds 2 tabs")
        );
        // Lowered below the tabs open, the cap closes none.
        s.preview_tab_cap = Some(1);
        assert_eq!(ids.view(&s, P).tabs.len(), 2);
        assert_eq!(ids.view(&s, P).cap, 1);
    }

    #[test]
    fn closing_the_shown_tab_shows_its_right_neighbour_else_its_left() {
        let mut s = Settings::default();
        let mut ids = Ids::default();
        let [a, b, c] = ["1", "2", "3"].map(|n| {
            ids.open(&mut s, P, &format!("http://localhost:{n}/"), false)
                .unwrap()
        });
        ids.switch(&mut s, P, b).unwrap();
        ids.close(&mut s, P, b).unwrap();
        assert_eq!(ids.view(&s, P).shown, Some(c));
        // The kept index itself, not only the view (which falls back to the last tab).
        assert_eq!(s.preview_tabs[P].shown, 1);
        ids.close(&mut s, P, c).unwrap();
        assert_eq!(ids.view(&s, P).shown, Some(a));
        assert_eq!(s.preview_tabs[P].shown, 0);
        ids.close(&mut s, P, a).unwrap();
        assert!(!s.preview_tabs.contains_key(P));
        assert_eq!(
            ids.view(&s, P),
            TabsView {
                tabs: vec![],
                shown: None,
                cap: PREVIEW_TAB_CAP,
                revision: 0,
                unsaved: None
            }
        );
    }

    #[test]
    fn closing_a_tab_left_of_the_shown_one_keeps_the_same_tab_showing() {
        let mut s = Settings::default();
        let mut ids = Ids::default();
        let [a, _b, c, _d] = ["1", "2", "3", "4"].map(|n| {
            ids.open(&mut s, P, &format!("http://localhost:{n}/"), false)
                .unwrap()
        });
        ids.switch(&mut s, P, c).unwrap();
        ids.close(&mut s, P, a).unwrap();
        assert_eq!(ids.view(&s, P).shown, Some(c));
        assert_eq!(s.preview_tabs[P].shown, 1);
    }

    #[test]
    fn a_tab_not_held_is_refused_and_an_address_is_kept_by_id() {
        let mut s = Settings::default();
        let mut ids = Ids::default();
        let a = ids.open(&mut s, P, "", false).unwrap();
        ids.set_url(&mut s, P, a, "http://localhost:9/").unwrap();
        assert_eq!(urls(&ids.view(&s, P)), ["http://localhost:9/"]);
        assert!(ids.set_url(&mut s, P, a, "javascript:alert(1)").is_err());
        assert!(
            ids.switch(&mut s, P, a + 100)
                .unwrap_err()
                .contains("no tab")
        );
        assert!(ids.close(&mut s, P, a + 100).is_err());
    }

    #[test]
    fn tabs_the_settings_kept_from_before_are_given_ids_that_stay() {
        let mut s = Settings::default();
        s.preview_tabs.insert(
            P.to_owned(),
            PreviewTabs {
                pages: vec!["http://localhost:1/".into(), "http://localhost:2/".into()],
                shown: 1,
            },
        );
        let mut ids = Ids::default();
        let first = ids.view(&s, P);
        assert_eq!(first.shown, Some(first.tabs[1].id));
        assert_eq!(ids.view(&s, P), first);
    }

    #[test]
    fn ids_follow_tabs_the_settings_lost_elsewhere() {
        let mut s = Settings::default();
        let mut ids = Ids::default();
        let a = ids.open(&mut s, P, "http://localhost:1/", false).unwrap();
        ids.open(&mut s, P, "http://localhost:2/", false).unwrap();
        s.preview_tabs.get_mut(P).unwrap().pages.pop();
        let view = ids.view(&s, P);
        assert_eq!(view.tabs.iter().map(|t| t.id).collect::<Vec<_>>(), [a]);
        // A tab opened after has an id of its own, not the lost tab's.
        let c = ids.open(&mut s, P, "http://localhost:3/", false).unwrap();
        let after: Vec<u32> = ids.view(&s, P).tabs.iter().map(|t| t.id).collect();
        assert_eq!(after, [a, c]);
    }

    /// Item 150: which page a page tool would act on, and whether a card could let it.
    #[test]
    fn a_refused_page_is_the_tab_named_or_shown_where_its_page_is() {
        let at = |url: &str, id: u32| TabView {
            id,
            url: url.to_owned(),
        };
        let view = TabsView {
            tabs: vec![
                at("https://github.com/kept", 3),
                at("http://localhost:3000/", 5),
                at("", 7),
                at("https://claude.ai/x", 9),
            ],
            shown: Some(3),
            cap: 8,
            revision: 0,
            unsaved: None,
        };
        let only = Hosts::Only(Default::default());
        let none = |_: u32| None;
        assert_eq!(
            refused_page(&view, None, none, &only).as_deref(),
            Some("https://github.com/kept"),
            "the one that shows, by what core keeps"
        );
        assert_eq!(
            refused_page(&view, Some(5), none, &only),
            None,
            "this machine"
        );
        assert_eq!(
            refused_page(&view, Some(7), none, &only),
            None,
            "no address"
        );
        assert_eq!(refused_page(&view, Some(9), none, &only), None, "closed");
        assert_eq!(
            refused_page(&view, Some(99), none, &only),
            None,
            "no such tab"
        );
        let moved = |_: u32| Some("https://github.com/moved".to_owned());
        assert_eq!(
            refused_page(&view, None, moved, &only).as_deref(),
            Some("https://github.com/moved"),
            "where the page really is"
        );
        let blob = |_: u32| Some("blob:https://github.com/abc".to_owned());
        assert_eq!(
            refused_page(&view, None, blob, &only).as_deref(),
            Some("https://github.com/abc"),
            "a blob: page is the site that made it"
        );
        let allowed = Hosts::Only(["github.com".to_owned()].into());
        assert_eq!(refused_page(&view, None, none, &allowed), None);
        assert_eq!(refused_page(&view, None, none, &Hosts::Any), None);
    }

    fn two_tabs() -> TabsView {
        TabsView {
            tabs: vec![
                TabView {
                    id: 3,
                    url: "http://localhost:3000/".into(),
                },
                TabView {
                    id: 7,
                    url: String::new(),
                },
            ],
            shown: Some(7),
            cap: 8,
            revision: 0,
            unsaved: None,
        }
    }

    #[test]
    fn list_tabs_names_each_tab_its_title_and_address_and_the_one_the_user_sees() {
        let title = |id| (id == 3).then(|| "Orders".to_owned());
        assert_eq!(
            listed(&two_tabs(), title, &Hosts::Only(Default::default())),
            "tab 3: Orders http://localhost:3000/\n\
             tab 7: (no title yet) (no address yet) (the user sees this one)\n\
             2 of at most 8 tabs."
        );
        let none = TabsView {
            tabs: vec![],
            shown: None,
            cap: 8,
            revision: 0,
            unsaved: None,
        };
        assert_eq!(
            listed(&none, title, &Hosts::Any),
            "This project's preview has no tabs."
        );
    }

    #[test]
    fn f1_list_tabs_says_only_the_host_of_a_tab_the_session_may_not_open() {
        let mut view = two_tabs();
        view.tabs[0].url = "https://bank.example/account?token=secret".into();
        let title = |id| (id == 3).then(|| "My account".to_owned());
        let refused = listed(&view, title, &Hosts::Only(Default::default()));
        assert!(refused.contains("tab 3: on bank.example"), "{refused}");
        assert!(!refused.contains("secret"), "{refused}");
        assert!(!refused.contains("My account"), "{refused}");
        // Once allowed, the session reads it as any.
        let allowed = Hosts::Only(["bank.example".to_owned()].into());
        let told = listed(&view, title, &allowed);
        assert!(
            told.contains("My account https://bank.example/account?token=secret"),
            "{told}"
        );
        let any = listed(&view, title, &Hosts::Any);
        assert!(any.contains("secret"), "{any}");
    }

    #[test]
    fn f2_a_kept_tab_on_a_host_the_session_may_not_open_is_not_loaded_for_its_call() {
        let none = Hosts::Only(Default::default());
        let why = may_wake("https://bank.example/account", &none).unwrap_err();
        assert!(why.contains("bank.example"), "{why}");
        assert_eq!(may_wake("http://localhost:3000/", &none), Ok(()));
        assert_eq!(
            may_wake("https://bank.example/account", &Hosts::Any),
            Ok(())
        );
    }

    #[test]
    fn f5_a_new_window_shows_only_when_the_page_that_asked_shows() {
        let view = two_tabs();
        assert_eq!(
            new_window(&view, 7),
            NewWindow::Tab { show: true },
            "the tab the user sees"
        );
        assert_eq!(
            new_window(&view, 3),
            NewWindow::Tab { show: false },
            "a hidden tab"
        );
        let full = TabsView { cap: 2, ..view };
        assert_eq!(new_window(&full, 7), NewWindow::Itself, "at the cap");
    }

    /// 7b.14 review 5: a navigate naming no tab asks no card, for a page that could never open.
    #[test]
    fn a_navigate_is_checked_against_the_tab_it_would_take() {
        let view = two_tabs();
        assert!(may_take(&view, Some(99)).unwrap_err().contains("no tab 99"));
        assert_eq!(may_take(&view, Some(3)), Ok(()));
        assert_eq!(may_take(&view, None), Ok(()), "the tab that shows");
        let none = TabsView {
            tabs: Vec::new(),
            shown: None,
            ..two_tabs()
        };
        assert_eq!(may_take(&none, None), Ok(()), "a new tab takes nothing");
        let mut closed = two_tabs();
        closed.tabs[0].url = "https://claude.ai/x".into();
        let id = closed.tabs[0].id;
        assert!(may_take(&closed, Some(id)).is_err(), "a closed site's page");
    }

    #[test]
    fn an_open_tab_at_the_cap_asks_no_card() {
        let view = two_tabs();
        assert_eq!(may_open(&view), Ok(()));
        let full = TabsView { cap: 2, ..view };
        assert!(may_open(&full).unwrap_err().contains("its most"));
    }

    /// Item 135: a closed page's late request opened a tab, at the cap loading into nothing.
    #[test]
    fn a_new_window_from_a_tab_that_has_closed_opens_nothing() {
        let view = two_tabs();
        assert_eq!(new_window(&view, 99), NewWindow::Gone);
        let full = TabsView { cap: 2, ..view };
        assert_eq!(new_window(&full, 99), NewWindow::Gone);
    }

    #[test]
    fn the_cap_reads_within_its_range() {
        assert_eq!(cap(&Settings::default()), PREVIEW_TAB_CAP);
        let odd = Settings {
            preview_tab_cap: Some(99),
            ..Settings::default()
        };
        assert_eq!(cap(&odd), PREVIEW_TAB_CAP);
        assert!(cap_problem(0).is_some());
        assert!(cap_problem(21).is_some());
        assert_eq!(cap_problem(20), None);
        assert_eq!(cap_problem(1), None);
    }
}
