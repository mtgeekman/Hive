//! Phase 7b.8 in core: settings version 6's session tabs, pinned (item 46) and hidden (item 47),
//! kept per project across restarts (decided 2026-10-29).

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::settings::SETTINGS_VERSION;
use hive_core::state::State;
use serde_json::json;

struct Root {
    tmp: tempfile::TempDir,
}

impl Root {
    /// Two projects, at `E:\a` and `E:\b`.
    fn two() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        for (folder, cwd) in [("E--a", "E:\\a"), ("E--b", "E:\\b")] {
            let dir = tmp.path().join("claude").join("projects").join(folder);
            fs::create_dir_all(&dir).unwrap();
            let line = json!({"type": "user", "uuid": "u0", "parentUuid": null, "isSidechain": false,
                              "cwd": cwd, "timestamp": "2026-10-29T10:00:00.000Z",
                              "message": {"role": "user", "content": "hello"}});
            fs::write(dir.join("s1.jsonl"), format!("{line}\n")).unwrap();
        }
        Self { tmp }
    }

    fn open(&self) -> State {
        State::open(
            ClaudeRoot::at(self.tmp.path().join("claude")),
            &self.tmp.path().join("Hive"),
        )
    }

    fn file(&self) -> serde_json::Value {
        let path = self.tmp.path().join("Hive").join("settings.json");
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
    }
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn pins_are_kept_in_their_order_across_a_restart_and_an_empty_list_forgets_them() {
    let r = Root::two();
    let mut state = r.open();
    state.set_session_pins("E:\\a", ids(&["s2", "s1"])).unwrap();
    let s = state.set_session_pins("E:\\b", ids(&["s9"])).unwrap();
    assert_eq!(s.pinned_sessions["E:\\a"], ids(&["s2", "s1"]));
    assert_eq!(r.file()["version"], SETTINGS_VERSION);
    assert_eq!(r.file()["pinnedSessions"]["E:\\a"], json!(["s2", "s1"]));
    drop(state);
    let mut again = r.open();
    let s = again.set_session_pins("E:\\b", Vec::new()).unwrap();
    assert_eq!(s.pinned_sessions["E:\\a"], ids(&["s2", "s1"]));
    assert!(!s.pinned_sessions.contains_key("E:\\b"));
}

#[test]
fn pins_for_no_project_an_empty_id_or_an_id_twice_are_refused() {
    let r = Root::two();
    let mut state = r.open();
    assert!(
        state
            .set_session_pins("E:\\nowhere", ids(&["s1"]))
            .unwrap_err()
            .contains("no project")
    );
    assert!(
        state
            .set_session_pins("E:\\a", ids(&[""]))
            .unwrap_err()
            .contains("needs an id")
    );
    assert!(
        state
            .set_session_pins("E:\\a", ids(&["s1", "s1"]))
            .unwrap_err()
            .contains("twice")
    );
    // A valid list still goes through after the refusals.
    assert_eq!(
        state
            .set_session_pins("E:\\a", ids(&["s1"]))
            .unwrap()
            .pinned_sessions["E:\\a"],
        ids(&["s1"])
    );
}

#[test]
fn hiding_is_kept_per_project_and_unpins_and_pinning_unhides() {
    let r = Root::two();
    let mut state = r.open();
    state.set_session_pins("E:\\a", ids(&["s1", "s2"])).unwrap();
    let s = state.set_session_hidden("E:\\a", "s1", true).unwrap();
    assert!(s.hidden_sessions["E:\\a"].contains("s1"));
    assert_eq!(s.pinned_sessions["E:\\a"], ids(&["s2"]));
    drop(state);
    let mut again = r.open();
    assert!(again.settings().hidden_sessions["E:\\a"].contains("s1"));
    // Pinning a hidden session shows it again.
    let s = again.set_session_pins("E:\\a", ids(&["s2", "s1"])).unwrap();
    assert!(!s.hidden_sessions.contains_key("E:\\a"));
    // Hiding the last pin forgets the project's pins; showing the last hidden forgets its list.
    again.set_session_pins("E:\\a", ids(&["s3"])).unwrap();
    let s = again.set_session_hidden("E:\\a", "s3", true).unwrap();
    assert!(!s.pinned_sessions.contains_key("E:\\a"));
    let s = again.set_session_hidden("E:\\a", "s3", false).unwrap();
    assert!(!s.hidden_sessions.contains_key("E:\\a"));
    assert!(
        again
            .set_session_hidden("E:\\nowhere", "s1", true)
            .unwrap_err()
            .contains("no project")
    );
    assert!(
        again
            .set_session_hidden("E:\\a", "", true)
            .unwrap_err()
            .contains("needs an id")
    );
}

#[test]
fn preview_tabs_are_kept_across_a_restart_with_the_one_that_shows() {
    let r = Root::two();
    let mut state = r.open();
    let (a, _) = state
        .open_preview_tab("E:\\a", "http://localhost:1/", false)
        .unwrap();
    let (b, view) = state
        .open_preview_tab("E:\\a", "http://localhost:2/", true)
        .unwrap();
    assert_eq!(view.shown, Some(b));
    state
        .set_preview_tab_url("E:\\a", a, "http://localhost:3/")
        .unwrap();
    assert_eq!(
        r.file()["previewTabs"]["E:\\a"],
        json!({"pages": ["http://localhost:3/", "http://localhost:2/"], "shown": 1})
    );
    drop(state);
    let mut again = r.open();
    let view = again.preview_tabs("E:\\a");
    let urls: Vec<&str> = view.tabs.iter().map(|t| t.url.as_str()).collect();
    assert_eq!(urls, ["http://localhost:3/", "http://localhost:2/"]);
    assert_eq!(view.shown, Some(view.tabs[1].id));
    let closed = again.close_preview_tab("E:\\a", view.tabs[1].id).unwrap();
    assert_eq!(closed.shown, Some(view.tabs[0].id));
}

#[test]
fn preview_tabs_for_no_project_and_a_cap_out_of_range_are_refused() {
    let r = Root::two();
    let mut state = r.open();
    assert!(
        state
            .open_preview_tab("E:\\nowhere", "", false)
            .unwrap_err()
            .contains("no project")
    );
    assert!(state.set_preview_tab_cap(0).is_err());
    assert!(state.set_preview_tab_cap(21).is_err());
    assert_eq!(
        state.set_preview_tab_cap(3).unwrap().preview_tab_cap,
        Some(3)
    );
    assert_eq!(state.preview_tabs("E:\\a").cap, 3);
    assert_eq!(r.file()["previewTabCap"], 3);
}

/// Review F3: a file Hive cannot write (here a newer Hive's) leaves a tab change holding for the
/// run: the call answers the tabs as they now are, and says so, so the UI and the tools go on.
#[test]
fn f3_a_tab_change_that_could_not_be_saved_answers_the_tabs_and_says_why() {
    let r = Root::two();
    let hive = r.tmp.path().join("Hive");
    fs::create_dir_all(&hive).unwrap();
    fs::write(hive.join("settings.json"), r#"{"version": 99}"#).unwrap();
    let mut state = r.open();
    let (tab, view) = state
        .open_preview_tab("E:\\a", "http://localhost:1/", true)
        .unwrap();
    assert_eq!(view.tabs.iter().map(|t| t.id).collect::<Vec<_>>(), [tab]);
    assert!(view.unsaved.unwrap().contains("not saved"));
    let closed = state.close_preview_tab("E:\\a", tab).unwrap();
    assert!(closed.tabs.is_empty());
    assert!(closed.unsaved.is_some());
    // A read says nothing of it: it answers no change.
    assert_eq!(state.preview_tabs("E:\\a").unsaved, None);
}

/// Review F4: each change raises the revision the UI orders answers by, and a read does not.
#[test]
fn f4_each_tab_change_raises_the_revision_and_a_read_does_not() {
    let r = Root::two();
    let mut state = r.open();
    let before = state.preview_tabs("E:\\a").revision;
    let (a, opened) = state.open_preview_tab("E:\\a", "", true).unwrap();
    assert!(opened.revision > before);
    let url = state
        .set_preview_tab_url("E:\\a", a, "http://localhost:1/")
        .unwrap();
    assert!(url.revision > opened.revision);
    assert_eq!(state.preview_tabs("E:\\a").revision, url.revision);
    let switched = state.switch_preview_tab("E:\\a", a).unwrap();
    assert!(switched.revision > url.revision);
    let closed = state.close_preview_tab("E:\\a", a).unwrap();
    assert!(closed.revision > switched.revision);
    // A refusal changes nothing.
    assert!(state.switch_preview_tab("E:\\a", a).is_err());
    assert_eq!(state.preview_tabs("E:\\a").revision, closed.revision);
}

/// Re-review RR2: a session's switch_tab does not bring up a tab on a host it may not open, whose
/// page would load with no site card; a local tab, or one it may open, shows.
#[test]
fn rr2_switch_tab_is_refused_for_a_tab_on_a_host_the_session_may_not_open() {
    use hive_core::preview_tools::Hosts;
    let r = Root::two();
    let mut state = r.open();
    let (local, _) = state
        .open_preview_tab("E:\\a", "http://localhost:1/", true)
        .unwrap();
    let (bank, _) = state
        .open_preview_tab("E:\\a", "https://bank.example/account", false)
        .unwrap();
    let none = Hosts::Only(Default::default());
    let why = state
        .switch_preview_tab_for("E:\\a", bank, &none)
        .unwrap_err();
    assert!(why.contains("bank.example"), "{why}");
    assert_eq!(state.preview_tabs("E:\\a").shown, Some(local));
    let allowed = Hosts::Only(["bank.example".to_owned()].into());
    let view = state
        .switch_preview_tab_for("E:\\a", bank, &allowed)
        .unwrap();
    assert_eq!(view.shown, Some(bank));
    let view = state.switch_preview_tab_for("E:\\a", local, &none).unwrap();
    assert_eq!(view.shown, Some(local));
    assert!(state.switch_preview_tab_for("E:\\a", 999, &none).is_err());
}

// Item 149: the decisions of the shell's tab paths, which moved here so a test can reach them.

mod tab_paths {
    use hive_core::preview_tabs::{at_pages, closed_text};

    use super::*;

    #[test]
    fn a_call_aims_at_the_tab_it_names_else_the_one_that_shows() {
        let r = Root::two();
        let mut state = r.open();
        let (one, _) = state
            .open_preview_tab("E:\\a", "http://localhost:1/", true)
            .unwrap();
        let (two, _) = state
            .open_preview_tab("E:\\a", "http://localhost:2/", false)
            .unwrap();
        let shown = state.aim_preview_tab("E:\\a", None, false).unwrap();
        assert_eq!(
            (shown.tab, shown.url.as_str()),
            (Some(one), "http://localhost:1/")
        );
        assert_eq!(shown.opened, None);
        let named = state.aim_preview_tab("E:\\a", Some(two), true).unwrap();
        assert_eq!(
            (named.tab, named.url.as_str()),
            (Some(two), "http://localhost:2/")
        );
        let none = state
            .aim_preview_tab("E:\\a", Some(999), false)
            .unwrap_err();
        assert!(none.contains("no tab 999"), "{none}");
    }

    #[test]
    fn with_no_tabs_only_a_navigate_opens_one() {
        let r = Root::two();
        let mut state = r.open();
        let page = state.aim_preview_tab("E:\\a", None, false).unwrap();
        assert_eq!((page.tab, page.opened), (None, None));
        assert!(
            state.preview_tabs("E:\\a").tabs.is_empty(),
            "nothing opened"
        );
        let go = state.aim_preview_tab("E:\\a", None, true).unwrap();
        let tab = go.tab.expect("a tab");
        let opened = go.opened.expect("the UI is told");
        assert_eq!(opened.shown, Some(tab), "it shows");
        assert_eq!(go.url, "");
    }

    #[test]
    fn a_navigate_is_refused_from_a_kept_closed_site_and_another_call_is_not() {
        let r = Root::two();
        let mut state = r.open();
        let (tab, _) = state
            .open_preview_tab("E:\\a", "https://claude.ai/x", true)
            .unwrap();
        for named in [None, Some(tab)] {
            assert!(
                state.aim_preview_tab("E:\\a", named, true).is_err(),
                "{named:?}"
            );
            assert!(
                state.aim_preview_tab("E:\\a", named, false).is_ok(),
                "{named:?}"
            );
        }
        assert_eq!(state.preview_tabs("E:\\a").tabs.len(), 1, "none opened");
    }

    #[test]
    fn a_tab_reads_where_its_page_is_and_one_with_no_page_what_core_keeps() {
        let r = Root::two();
        let mut state = r.open();
        let (one, _) = state
            .open_preview_tab("E:\\a", "http://localhost:1/", true)
            .unwrap();
        let (two, view) = state
            .open_preview_tab("E:\\a", "http://localhost:2/", false)
            .unwrap();
        let read = at_pages(view, |id| {
            (id == one).then(|| "http://localhost:9/moved".to_owned())
        });
        let url = |id| read.tabs.iter().find(|t| t.id == id).unwrap().url.as_str();
        assert_eq!(url(one), "http://localhost:9/moved");
        assert_eq!(url(two), "http://localhost:2/");
    }

    #[test]
    fn closing_says_so_and_says_when_what_shows_is_empty() {
        let r = Root::two();
        let mut state = r.open();
        let only_this_machine = hive_core::preview_tools::Hosts::Only(Default::default());
        let (one, _) = state
            .open_preview_tab("E:\\a", "http://localhost:1/", true)
            .unwrap();
        let (kept, _) = state
            .open_preview_tab("E:\\a", "https://bank.example/", false)
            .unwrap();
        let (two, _) = state
            .open_preview_tab("E:\\a", "http://localhost:2/", false)
            .unwrap();
        let tabs = state
            .close_preview_tab_for("E:\\a", two, &only_this_machine)
            .unwrap();
        assert_eq!(closed_text(&tabs, two), format!("Closed tab {two}."));
        // What shows goes, and the session may not wake the one left: an empty tab takes its place.
        let tabs = state
            .close_preview_tab_for("E:\\a", one, &only_this_machine)
            .unwrap();
        let shown = tabs.shown.expect("an empty tab in its place");
        assert_ne!(shown, kept);
        assert_eq!(
            closed_text(&tabs, one),
            format!("Closed tab {one}. Tab {shown}, empty, shows.")
        );
    }
}
