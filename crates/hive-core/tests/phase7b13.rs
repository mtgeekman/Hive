//! Phase 7b.13 in core: a session's `close_tab` brings up a tab it may open (item 111), the newest
//! overview holds what two reads at once found (item 112), a page with no tab is told from one
//! with (item 114), and a context's memory files, MCP tools and agents as p42 recorded them
//! (item 116).

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::engine::ContextBreakdown;
use hive_core::preview_tabs;
use hive_core::preview_tools::Hosts;
use hive_core::state::{State, Window};
use serde_json::json;

const LOCAL: &str = "http://localhost:1/";
const OTHER_LOCAL: &str = "http://localhost:2/";
const BANK: &str = "https://bank.example/account";
const SHOP: &str = "https://shop.example/";
const PROJECT: &str = "E:\\a";

fn state(tmp: &tempfile::TempDir) -> State {
    let dir = tmp.path().join("claude").join("projects").join("E--a");
    fs::create_dir_all(&dir).unwrap();
    let line = json!({"type": "user", "uuid": "u0", "parentUuid": null, "isSidechain": false,
                      "cwd": PROJECT, "timestamp": "2026-10-31T10:00:00.000Z",
                      "message": {"role": "user", "content": "hello"}});
    fs::write(dir.join("s1.jsonl"), format!("{line}\n")).unwrap();
    State::open(
        ClaudeRoot::at(tmp.path().join("claude")),
        &tmp.path().join("Hive"),
    )
}

/// The project's tabs at these addresses, left to right, the one at `shown` showing.
fn tabs(state: &mut State, urls: &[&str], shown: usize) -> Vec<u32> {
    let ids: Vec<u32> = urls
        .iter()
        .map(|url| state.open_preview_tab(PROJECT, url, false).unwrap().0)
        .collect();
    state.switch_preview_tab(PROJECT, ids[shown]).unwrap();
    ids
}

fn none() -> Hosts {
    Hosts::Only(Default::default())
}

mod a_sessions_close_of_the_tab_showing {
    use super::*;

    #[test]
    fn passes_over_a_right_neighbour_it_may_not_open() {
        let tmp = tempfile::tempdir().unwrap();
        let mut state = state(&tmp);
        let ids = tabs(&mut state, &[LOCAL, OTHER_LOCAL, BANK, SHOP], 1);
        let view = state
            .close_preview_tab_for(PROJECT, ids[1], &none())
            .unwrap();
        assert_eq!(view.shown, Some(ids[0]), "the left is the nearest allowed");
        assert_eq!(view.tabs.len(), 3, "the kept tabs stay");
    }

    #[test]
    fn takes_the_next_on_the_right_past_one_it_may_not_open() {
        let tmp = tempfile::tempdir().unwrap();
        let mut state = state(&tmp);
        let ids = tabs(
            &mut state,
            &[LOCAL, OTHER_LOCAL, BANK, "http://localhost:3/"],
            1,
        );
        let view = state
            .close_preview_tab_for(PROJECT, ids[1], &none())
            .unwrap();
        assert_eq!(view.shown, Some(ids[3]));
    }

    #[test]
    fn takes_the_nearest_on_the_left_when_none_on_the_right_will_do() {
        let tmp = tempfile::tempdir().unwrap();
        let mut state = state(&tmp);
        let ids = tabs(&mut state, &[LOCAL, OTHER_LOCAL, SHOP, BANK], 2);
        let view = state
            .close_preview_tab_for(PROJECT, ids[2], &none())
            .unwrap();
        assert_eq!(view.shown, Some(ids[1]));
    }

    #[test]
    fn takes_its_right_neighbour_as_before_when_it_may_open_it() {
        let tmp = tempfile::tempdir().unwrap();
        let mut state = state(&tmp);
        let ids = tabs(&mut state, &[LOCAL, OTHER_LOCAL, BANK], 0);
        let view = state
            .close_preview_tab_for(PROJECT, ids[0], &none())
            .unwrap();
        assert_eq!(view.shown, Some(ids[1]));
    }

    #[test]
    fn takes_a_host_the_user_allowed() {
        let tmp = tempfile::tempdir().unwrap();
        let mut state = state(&tmp);
        let ids = tabs(&mut state, &[LOCAL, OTHER_LOCAL, BANK], 1);
        let allowed = Hosts::Only(["bank.example".to_owned()].into());
        let view = state
            .close_preview_tab_for(PROJECT, ids[1], &allowed)
            .unwrap();
        assert_eq!(view.shown, Some(ids[2]));
    }

    #[test]
    fn never_wakes_a_closed_site_whatever_the_session_may_open() {
        let tmp = tempfile::tempdir().unwrap();
        let mut state = state(&tmp);
        let ids = tabs(
            &mut state,
            &[LOCAL, OTHER_LOCAL, "https://claude.ai/artifact/x"],
            1,
        );
        let view = state
            .close_preview_tab_for(PROJECT, ids[1], &Hosts::Any)
            .unwrap();
        assert_eq!(view.shown, Some(ids[0]));
    }

    #[test]
    fn with_nothing_it_may_open_an_empty_tab_takes_its_place_and_loads_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let mut state = state(&tmp);
        let ids = tabs(&mut state, &[LOCAL, BANK, SHOP], 0);
        let view = state
            .close_preview_tab_for(PROJECT, ids[0], &none())
            .unwrap();
        let urls: Vec<&str> = view.tabs.iter().map(|t| t.url.as_str()).collect();
        assert_eq!(urls, ["", BANK, SHOP], "the kept tabs stay");
        assert_eq!(view.shown, Some(view.tabs[0].id));
    }

    /// Re-review finding 1: the empty tab is another tab. What was heard late of the closed one, a
    /// load's address, a save on its way, a page still being made, finds no tab, as it does of any
    /// tab closed, rather than putting its address back.
    #[test]
    fn the_empty_tab_is_a_new_one_so_a_late_word_of_the_closed_one_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let mut state = state(&tmp);
        let ids = tabs(&mut state, &[LOCAL, BANK], 0);
        let view = state
            .close_preview_tab_for(PROJECT, ids[0], &none())
            .unwrap();
        assert_ne!(view.tabs[0].id, ids[0]);
        assert!(state.set_preview_tab_url(PROJECT, ids[0], LOCAL).is_err());
        let held = state.preview_tabs(PROJECT);
        assert_eq!(held.tabs[0].url, "");
        assert!(preview_tabs::without_tab(&held, [ids[0]]) == [ids[0]]);
    }

    /// Review finding 1: with the cap lowered below what the project holds, no tab could be opened,
    /// so the close failed after it had taken the tab from the ids, which then named the wrong pages.
    #[test]
    fn under_a_lowered_cap_an_empty_tab_takes_its_place_and_the_ids_still_name_their_pages() {
        let tmp = tempfile::tempdir().unwrap();
        let mut state = state(&tmp);
        let ids = tabs(&mut state, &[LOCAL, BANK, SHOP], 0);
        state.set_preview_tab_cap(1).unwrap();
        let view = state
            .close_preview_tab_for(PROJECT, ids[0], &none())
            .unwrap();
        assert_eq!(view.tabs.len(), 3);
        let held = state.preview_tabs(PROJECT);
        let url_of = |id: u32| {
            held.tabs
                .iter()
                .find(|t| t.id == id)
                .map(|t| t.url.as_str())
                .unwrap()
                .to_owned()
        };
        assert_eq!(url_of(ids[1]), BANK);
        assert_eq!(url_of(ids[2]), SHOP);
    }

    /// Review finding 1: an empty tab closed again leaves one empty tab, not one more each time.
    #[test]
    fn closing_the_empty_tab_again_leaves_one_empty_tab() {
        let tmp = tempfile::tempdir().unwrap();
        let mut state = state(&tmp);
        let ids = tabs(&mut state, &[LOCAL, BANK], 0);
        let view = state
            .close_preview_tab_for(PROJECT, ids[0], &none())
            .unwrap();
        let view = state
            .close_preview_tab_for(PROJECT, view.shown.unwrap(), &none())
            .unwrap();
        let urls: Vec<&str> = view.tabs.iter().map(|t| t.url.as_str()).collect();
        assert_eq!(urls, ["", BANK]);
        assert_eq!(view.shown, Some(view.tabs[0].id));
    }

    #[test]
    fn leaves_no_tab_when_it_closes_the_last() {
        let tmp = tempfile::tempdir().unwrap();
        let mut state = state(&tmp);
        let ids = tabs(&mut state, &[LOCAL], 0);
        let view = state
            .close_preview_tab_for(PROJECT, ids[0], &none())
            .unwrap();
        assert!(view.tabs.is_empty());
        assert_eq!(view.shown, None);
    }
}

#[test]
fn a_sessions_close_of_another_tab_leaves_the_one_showing() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = state(&tmp);
    let ids = tabs(&mut state, &[BANK, LOCAL, OTHER_LOCAL], 0);
    let view = state
        .close_preview_tab_for(PROJECT, ids[2], &none())
        .unwrap();
    assert_eq!(view.shown, Some(ids[0]), "the user's own tab stays in view");
    assert_eq!(view.tabs.len(), 2);
}

/// Review finding 1: only the tab showing is ever emptied: another closes, whatever is left.
#[test]
fn a_sessions_close_of_another_tab_closes_it_though_it_may_open_none_of_the_rest() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = state(&tmp);
    let ids = tabs(&mut state, &[BANK, SHOP, LOCAL], 0);
    let view = state
        .close_preview_tab_for(PROJECT, ids[2], &none())
        .unwrap();
    let urls: Vec<&str> = view.tabs.iter().map(|t| t.url.as_str()).collect();
    assert_eq!(urls, [BANK, SHOP]);
    assert_eq!(view.shown, Some(ids[0]));
}

#[test]
fn the_users_own_close_is_not_asked() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = state(&tmp);
    let ids = tabs(&mut state, &[LOCAL, BANK], 0);
    let view = state.close_preview_tab(PROJECT, ids[0]).unwrap();
    assert_eq!(view.shown, Some(ids[1]), "the user may open what they kept");
}

/// Item 112, a pin of the rule that makes an overview's arrival order harmless, no fix: 7b.12's
/// finding that reads of different sessions could leave the older overview last was read, not
/// reproduced, and does not hold. A rescan is stamped under the state's lock, so the highest
/// revision has seen everything an earlier one had, and the UI keeps the highest (Phase 4's F2).
#[test]
fn of_two_new_sessions_read_at_once_the_newest_overview_holds_both() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("claude").join("projects").join("E--a");
    let window = Window::new(state(&tmp));
    let line = json!({"type": "user", "uuid": "u1", "parentUuid": null, "isSidechain": false,
                      "cwd": PROJECT, "timestamp": "2026-10-31T11:00:00.000Z",
                      "message": {"role": "user", "content": "hello"}})
    .to_string();
    for round in 0..20 {
        let names = [format!("a{round}"), format!("b{round}")];
        let overviews = std::thread::scope(|scope| {
            let reads: Vec<_> = names
                .iter()
                .map(|name| {
                    let (dir, line, window) = (&dir, &line, &window);
                    scope.spawn(move || {
                        fs::write(dir.join(format!("{name}.jsonl")), format!("{line}\n")).unwrap();
                        window.follow(name).unwrap().overview
                    })
                })
                .collect();
            reads
                .into_iter()
                .filter_map(|read| read.join().unwrap())
                .collect::<Vec<_>>()
        });
        let newest = overviews
            .iter()
            .max_by_key(|o| o.revision)
            .expect("a new file changes the overview");
        let listed: Vec<&str> = newest
            .tiles
            .iter()
            .flat_map(|t| t.sessions.iter().map(|s| s.id.as_str()))
            .collect();
        for name in &names {
            assert!(listed.contains(&name.as_str()), "{name} in {listed:?}");
        }
    }
}

/// Item 114: the rule the shell's sweep goes by; the shell has no harness for the page itself.
#[test]
fn a_page_whose_tab_was_closed_is_told_from_the_others() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = state(&tmp);
    let ids = tabs(&mut state, &[LOCAL, OTHER_LOCAL], 0);
    let gone = ids[1];
    let view = state.close_preview_tab(PROJECT, gone).unwrap();
    assert_eq!(preview_tabs::without_tab(&view, [ids[0], gone]), [gone]);
    assert!(preview_tabs::without_tab(&view, [ids[0]]).is_empty());
    assert!(preview_tabs::without_tab(&view, []).is_empty());
    // A project with no tabs left holds none of them.
    let view = state.close_preview_tab(PROJECT, ids[0]).unwrap();
    assert_eq!(preview_tabs::without_tab(&view, [ids[0]]), [ids[0]]);
}

/// Item 116: p42 is the first recording whose context has these lists not empty.
#[test]
fn a_contexts_memory_files_mcp_tools_and_agents_read_as_p42_recorded() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/cli-2.1.311/stream/p42-context-full.jsonl"
    );
    let answer = fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .find(|row| row["msg"]["response"]["request_id"] == "c1")
        .expect("the probe asks before its turn");
    let usage: hive_protocol::control::ContextUsage =
        serde_json::from_value(answer["msg"]["response"]["response"].clone()).unwrap();
    let breakdown = ContextBreakdown::read("s", &usage, 1);

    let memory = &breakdown.memory_files;
    assert_eq!(memory.len(), 1);
    assert!(memory[0].name.ends_with("CLAUDE.md"), "{memory:?}");
    assert!(memory[0].tokens > 0);

    let tools = &breakdown.mcp_tools;
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "mcp__hive-slow__ping");
    assert_eq!(tools[0].kind, "deferred", "not loaded, so nothing yet");

    let agents = &breakdown.agents;
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0].name, "probe-helper");
    assert!(agents[0].tokens > 0);

    // Item 184: what the CLI says of each, as p42 recorded it.
    assert_eq!(memory[0].group.as_deref(), Some("Project"));
    assert_eq!(tools[0].group.as_deref(), Some("hive-slow"));
    assert_eq!(agents[0].group.as_deref(), Some("flagSettings"));
}

/// Item 184: a listed skill's source and file, as p34 on 2.1.316 recorded them; a built-in skill
/// has no file, and a field of another shape reads as none while the rest still reads.
#[test]
fn a_listed_skills_source_and_file_read_as_recorded() {
    let usage: hive_protocol::control::ContextUsage = serde_json::from_value(json!({
        "totalTokens": 5, "maxTokens": 10,
        "skills": {"skillFrontmatter": [
            {"name": "hive-probe", "source": "projectSettings", "path": "E:\\p\\.claude\\skills\\hive-probe\\SKILL.md", "tokens": 29},
            {"name": "dataviz", "source": "built-in", "tokens": 482},
            {"name": "odd", "source": 7, "tokens": 3}
        ]}
    }))
    .unwrap();
    let breakdown = ContextBreakdown::read("s", &usage, 1);
    let by = |name: &str| {
        breakdown
            .skills
            .iter()
            .find(|s| s.name == name)
            .unwrap()
            .clone()
    };
    assert_eq!(by("hive-probe").group.as_deref(), Some("projectSettings"));
    assert!(by("hive-probe").path.unwrap().ends_with("SKILL.md"));
    assert_eq!(by("dataviz").group.as_deref(), Some("built-in"));
    assert_eq!(by("dataviz").path, None);
    assert_eq!(by("odd").group, None);
    assert_eq!(by("odd").tokens, 3);
}

/// Item 116: p34's lists were empty, so an older recording, or a version that drops them, reads as
/// none, and the totals still read.
#[test]
fn a_context_without_those_lists_reads_as_none() {
    let usage: hive_protocol::control::ContextUsage =
        serde_json::from_value(json!({"totalTokens": 5, "maxTokens": 10})).unwrap();
    let breakdown = ContextBreakdown::read("s", &usage, 1);
    assert!(breakdown.memory_files.is_empty());
    assert!(breakdown.mcp_tools.is_empty());
    assert!(breakdown.agents.is_empty());
    assert_eq!(breakdown.total, 5);
}
