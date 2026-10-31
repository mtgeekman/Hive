//! Phase 7b.10: artifacts in Hive's own sessions. What the preview tools never act on, read as a
//! browser reads an address, and the settings page's switch.

use hive_core::preview_tabs;
use hive_core::preview_tools::{Hosts, blocked, is_closed};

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
