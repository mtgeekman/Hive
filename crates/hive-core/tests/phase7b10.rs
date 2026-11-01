//! Phase 7b.10: artifacts in Hive's own sessions. What the preview tools never act on, read as a
//! browser reads an address, and the settings page's switch.

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::preview_tabs;
use hive_core::preview_tools::{Handled, Hosts, blocked, handle, is_closed};
use hive_core::render::ItemBody;
use hive_core::settings::SETTINGS_VERSION;
use hive_core::state::State;
use hive_core::transcript::open::OpenTranscript;

const CLOSED: &[&str] = &[
    "https://claude.ai/",
    "https://claude.ai/artifact/x",
    "http://claude.ai/",
    "https://CLAUDE.AI/",
    "https://claude.ai./",
    "https://www.claude.ai/",
    "https://a.b.claude.ai/x",
    "https://claude.com/",
    "https://platform.claude.com/x",
    "https://anthropic.com/",
    "https://console.anthropic.com/settings",
    // A name before an @ is no host: the browser goes to claude.ai.
    "https://example.com@claude.ai/",
];

const OPEN: &[&str] = &[
    "https://notclaude.ai/",
    "https://claude.ai.example.com/",
    "https://claude.aim/",
    "https://myanthropic.com/",
    "https://example.com/claude.ai",
    "https://example.com/?to=claude.ai",
    "https://claude.ai@example.com/",
    "http://claude.ai.localhost/",
];

fn only(hosts: &[&str]) -> Hosts {
    Hosts::Only(hosts.iter().map(|h| (*h).to_owned()).collect())
}

#[test]
fn closed_sites_are_read_as_the_browser_reads_them() {
    for address in CLOSED {
        assert!(is_closed(address), "{address}");
    }
    for address in OPEN {
        assert!(!is_closed(address), "{address}");
    }
    assert!(!is_closed("file:///C:/claude.ai"));
    assert!(!is_closed("not an address"));
}

#[test]
fn closed_sites_are_refused_whatever_the_user_allowed() {
    let listed = only(&["claude.ai", "www.claude.ai", "console.anthropic.com"]);
    for hosts in [Hosts::Any, only(&[]), listed] {
        for address in CLOSED {
            assert!(!hosts.allows(address), "{hosts:?} {address}");
            assert!(hosts.refuses(address).is_some(), "{hosts:?} {address}");
        }
    }
}

#[test]
fn closed_sites_leave_every_other_rule_as_it_was() {
    assert!(Hosts::Any.allows("https://notclaude.ai/"));
    assert!(only(&["notclaude.ai"]).allows("https://notclaude.ai/"));
    assert!(!only(&[]).allows("https://notclaude.ai/"));
    assert!(only(&[]).allows("http://localhost:3000/"));
    assert!(only(&[]).allows("http://claude.ai.localhost/"));
    assert_eq!(only(&[]).refuses("about:blank"), None);
}

/// The word a session gets on a closed site does not send it to navigate, which cannot help, and
/// tells it what will.
#[test]
fn closed_sites_are_told_apart_from_a_host_that_can_be_asked() {
    let word = blocked("claude.ai");
    assert!(word.contains("claude.ai"), "{word}");
    assert!(!word.contains("call navigate"), "{word}");
    assert!(word.contains("link"), "{word}");
    assert!(blocked("www.claude.ai").contains("link"));
    let other = blocked("example.com");
    assert!(other.contains("call navigate"), "{other}");
}

/// A session's call naming a tab on a closed site does not load it, and is told the closed word.
#[test]
fn closed_a_kept_tab_there_does_not_wake() {
    let why = preview_tabs::may_wake("https://claude.ai/artifact/x", &Hosts::Any).unwrap_err();
    assert!(why.contains("link"), "{why}");
    assert!(preview_tabs::may_wake("https://example.com/", &Hosts::Any).is_ok());
}

struct Root {
    tmp: tempfile::TempDir,
}

impl Root {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("claude").join("projects")).unwrap();
        fs::create_dir_all(tmp.path().join("Hive")).unwrap();
        Self { tmp }
    }

    fn open(&self) -> State {
        State::open(
            ClaudeRoot::at(self.tmp.path().join("claude")),
            &self.tmp.path().join("Hive"),
        )
    }

    fn settings_file(&self) -> std::path::PathBuf {
        self.tmp.path().join("Hive").join("settings.json")
    }
}

#[test]
fn the_artifacts_switch_starts_off_and_is_kept_across_a_restart() {
    let r = Root::new();
    let mut state = r.open();
    assert!(
        !state.settings().artifacts,
        "off until the user turns it on"
    );
    assert!(state.set_artifacts(true).unwrap().artifacts);
    let file: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(r.settings_file()).unwrap()).unwrap();
    assert_eq!(file["artifacts"], true);
    assert_eq!(file["version"], SETTINGS_VERSION);
    drop(state);
    let mut again = r.open();
    assert!(again.settings().artifacts);
    assert!(!again.set_artifacts(false).unwrap().artifacts);
    drop(again);
    assert!(!r.open().settings().artifacts);
}

#[test]
fn an_older_settings_file_reads_with_the_switch_off() {
    let r = Root::new();
    fs::write(r.settings_file(), r#"{"version": 7, "previewWidth": 620}"#).unwrap();
    let state = r.open();
    assert!(!state.settings().artifacts);
    assert_eq!(state.settings().preview_width, Some(620));
    assert_eq!(state.overview().layout_notice, None);
}

/// A slash command that runs in the CLI lands as a command row, with the id it was sent with, as
/// the real CLI wrote `/cost` on 2.1.311 (2026-10-30), so the row Hive shows while it is on its way
/// can find it.
#[test]
fn a_typed_commands_row_names_the_message_it_came_from() {
    let tmp = tempfile::tempdir().unwrap();
    let line = serde_json::json!({
        "type": "user", "uuid": "sent-id", "parentUuid": null, "isSidechain": false,
        "timestamp": "2026-10-30T10:00:00.000Z", "sessionId": "s",
        "message": {"role": "user", "content": "<command-name>/usage</command-name>\n            <command-message>usage</command-message>\n            <command-args></command-args>"}
    });
    let path = tmp.path().join("s.jsonl");
    fs::write(&path, format!("{line}\n")).unwrap();
    let open = OpenTranscript::open(&path).unwrap();
    let items = open.model().items();
    let ItemBody::Command(command) = &items[0].body else {
        panic!("{:?}", items[0])
    };
    assert_eq!(command.name, "/usage");
    assert_eq!(command.source.as_deref(), Some("sent-id"));
}

/// Review finding 1: a session's call does not take a tab from a page on a closed site, which is
/// the user's, with what they have not saved. It may take one from any other page, as it did.
#[test]
fn closed_a_page_there_is_not_replaced_or_closed() {
    let why = preview_tabs::may_replace("https://claude.ai/artifact/x").unwrap_err();
    assert!(why.contains("claude.ai"), "{why}");
    assert!(why.contains("open_tab"), "{why}");
    assert!(why.contains("switch_tab"), "{why}");
    // A way out when the project's tabs are full, or all on such sites (re-review finding 2).
    assert!(why.contains("ask the user"), "{why}");
    // It is the page being left, not one the session asked for (re-review finding 7).
    assert!(!why.contains("as a link"), "{why}");
    // Not every page under those sites is the user's account's; that it signs in there is so.
    assert!(why.contains("signs in"), "{why}");
    assert!(preview_tabs::may_replace("https://example.com/").is_ok());
    assert!(preview_tabs::may_replace("http://localhost:5173/").is_ok());
    assert!(preview_tabs::may_replace("about:blank").is_ok());
}

/// Review finding 6: the page script says a host with its port.
#[test]
fn closed_a_site_on_a_port_gets_the_same_word() {
    assert!(blocked("claude.ai:8443").contains("link"));
    assert!(blocked("example.com:8443").contains("call navigate"));
}

/// Review finding 7: what `tools/list` tells the model of the tools that open a page.
#[test]
fn closed_sites_are_named_by_the_tools_that_open_a_page() {
    let asked = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
    let Handled::Reply(reply) = handle(&asked) else {
        panic!("a reply")
    };
    let tools = reply["result"]["tools"].as_array().unwrap();
    for name in ["navigate", "open_tab", "close_tab"] {
        let tool = tools.iter().find(|t| t["name"] == name).unwrap();
        let said = tool["description"].as_str().unwrap();
        for site in hive_core::preview_tools::CLOSED {
            assert!(said.contains(site), "{name}: {said}");
        }
    }
}

/// Third round finding 3: a tab with no page yet still holds its place. A session's close_tab reads
/// the address core keeps, so a kept tab on a closed site stays, whatever the pane has open.
#[test]
fn closed_a_kept_tab_there_stays_through_a_sessions_close() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("claude").join("projects").join("E--a");
    fs::create_dir_all(&dir).unwrap();
    let line = serde_json::json!({"type": "user", "uuid": "u0", "parentUuid": null, "isSidechain": false,
                                  "cwd": "E:\\a", "timestamp": "2026-10-30T10:00:00.000Z",
                                  "message": {"role": "user", "content": "hello"}});
    fs::write(dir.join("s1.jsonl"), format!("{line}\n")).unwrap();
    let mut state = State::open(
        ClaudeRoot::at(tmp.path().join("claude")),
        &tmp.path().join("Hive"),
    );
    let (canvas, _) = state
        .open_preview_tab("E:\\a", "https://claude.ai/artifact/x", true)
        .unwrap();
    let (other, _) = state
        .open_preview_tab("E:\\a", "http://localhost:1/", false)
        .unwrap();
    let why = state
        .close_preview_tab_for("E:\\a", canvas, &Hosts::Any)
        .unwrap_err();
    assert!(why.contains("claude.ai"), "{why}");
    assert_eq!(state.preview_tabs("E:\\a").tabs.len(), 2);
    let view = state
        .close_preview_tab_for("E:\\a", other, &Hosts::Any)
        .unwrap();
    assert_eq!(view.tabs.len(), 1);
    assert!(
        state
            .close_preview_tab_for("E:\\a", 999, &Hosts::Any)
            .is_err()
    );
    // The user's own close is not asked.
    assert!(state.close_preview_tab("E:\\a", canvas).is_ok());
}
