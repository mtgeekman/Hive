//! Phase 7b.42, fixes from two outside reviews (`plans/plan-outside-review-fixes`): each test
//! names the plan's item it pins. The git ones run on real repositories made in a temp folder,
//! as `phase7b25_git.rs` does.

use std::fs;
use std::path::Path;
use std::process::Command;

use hive_core::git::{GitAct, Repo};

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A repository on `main` with `a.txt` committed, and it renamed to `b.txt` in the index.
fn with_a_staged_rename(tmp: &Path) -> Repo {
    let dir = tmp.join("r");
    fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["config", "user.name", "Hive Test"]);
    git(&dir, &["config", "user.email", "hive@test.invalid"]);
    git(&dir, &["config", "commit.gpgsign", "false"]);
    fs::write(dir.join("a.txt"), "one\ntwo\nthree\nfour\nfive\n").unwrap();
    git(&dir, &["add", "a.txt"]);
    git(&dir, &["commit", "-q", "-m", "first"]);
    git(&dir, &["mv", "a.txt", "b.txt"]);
    // A folder beside the repository, never above it: one inside it is refused.
    let data = tmp.join("claude-data-elsewhere");
    fs::create_dir_all(&data).unwrap();
    Repo::holding(&dir, &data).unwrap().expect("a repository")
}

/// Item 3. The status names both of a rename's paths, which is what the pane sends back.
#[test]
fn item_3_a_staged_rename_unstaged_by_both_its_paths_leaves_nothing_staged() {
    let tmp = tempfile::tempdir().unwrap();
    let r = with_a_staged_rename(tmp.path());
    let staged = r.status().unwrap().staged;
    assert_eq!(staged.len(), 1, "{staged:?}");
    assert_eq!(staged[0].kind, "R");
    assert_eq!(staged[0].path, "b.txt");
    assert_eq!(staged[0].old_path.as_deref(), Some("a.txt"));
    r.act(&GitAct::Unstage {
        paths: vec!["a.txt".into(), "b.txt".into()],
    })
    .unwrap();
    let s = r.status().unwrap();
    assert!(s.staged.is_empty(), "{:?}", s.staged);
}

/// Item 3. Given the old path too, git reads the rename as one change: a file only moved has
/// no lines to show, and one moved and edited shows the edit alone.
#[test]
fn item_3_a_staged_renames_diff_is_the_rename_not_a_new_file() {
    let tmp = tempfile::tempdir().unwrap();
    let r = with_a_staged_rename(tmp.path());
    let moved = r.diff("b.txt", Some("a.txt"), true, false).unwrap();
    assert!(moved.lines.is_empty(), "{:?}", moved.lines);
    let root = tmp.path().join("r");
    fs::write(root.join("b.txt"), "one\ntwo\nTHREE\nfour\nfive\n").unwrap();
    git(&root, &["add", "b.txt"]);
    let edited = r.diff("b.txt", Some("a.txt"), true, false).unwrap();
    let changed: Vec<(&str, &str)> = edited
        .lines
        .iter()
        .filter(|l| l.kind == "add" || l.kind == "del")
        .map(|l| (l.kind.as_str(), l.text.as_str()))
        .collect();
    assert_eq!(changed, [("del", "three"), ("add", "THREE")]);
    // The old path is checked as the new one is: never an option, never outside the repository.
    assert!(r.diff("b.txt", Some("--output=x"), true, false).is_err());
    assert!(r.diff("b.txt", Some("../a.txt"), true, false).is_err());
}

/// Item 3. A file that was not renamed is read by its one path, as before.
#[test]
fn item_3_a_file_not_renamed_diffs_as_before() {
    let tmp = tempfile::tempdir().unwrap();
    let r = with_a_staged_rename(tmp.path());
    let root = tmp.path().join("r");
    fs::write(root.join("b.txt"), "one\ntwo\nthree\nfour\nFIVE\n").unwrap();
    let d = r.diff("b.txt", None, false, false).unwrap();
    assert!(d.lines.iter().any(|l| l.kind == "del" && l.text == "five"));
    assert!(d.lines.iter().any(|l| l.kind == "add" && l.text == "FIVE"));
}

/// Item 13. Push reads the branch's name from the repository, where a folder not the user's own
/// can have written anything: one that starts as an option was handed to `git push` as one.
#[test]
fn item_13_push_refuses_a_branch_name_that_reads_as_an_option() {
    let tmp = tempfile::tempdir().unwrap();
    let r = with_a_staged_rename(tmp.path());
    let head = tmp.path().join("r/.git/HEAD");
    fs::write(
        &head,
        "ref: refs/heads/--receive-pack=hive-test-never-run\n",
    )
    .unwrap();
    let refused = r.act(&GitAct::Push).unwrap_err();
    assert!(refused.contains("is not a branch name"), "{refused}");
}

/// Item 14. Tauri serves Hive's own window at `tauri.localhost`, with its IPC and assets beside
/// it: a name under `.localhost`, which a session's preview tools open without asking. No
/// session may act on Hive's own page, whatever the user allowed; every other `.localhost`
/// name stays the user's own dev server.
#[test]
fn item_14_hives_own_page_is_closed_to_the_preview_tools() {
    use hive_core::preview_tools::{Hosts, blocked, is_closed};
    for own in [
        "http://tauri.localhost/",
        "https://tauri.localhost/index.html",
        "http://tauri.localhost/assets/screen.css",
        "http://ipc.localhost/x",
        "http://asset.localhost/x",
    ] {
        assert!(is_closed(own), "{own}");
        assert!(!Hosts::Any.allows(own), "{own}");
    }
    for dev in [
        "http://app.localhost:3000/",
        "http://localhost:5173/",
        "http://127.0.0.1:8080/",
    ] {
        assert!(!is_closed(dev), "{dev}");
        assert!(Hosts::Any.allows(dev), "{dev}");
    }
    let said = blocked("tauri.localhost");
    assert!(said.contains("Hive's own page"), "{said}");
    assert!(!said.contains("Anthropic"), "{said}");
    // The account's sites are told as before.
    assert!(blocked("claude.ai").contains("Anthropic account"));
    // The page's own check is handed both kinds; the tools name the account's sites alone.
    let handed = hive_core::preview_tools::closed_hosts();
    for site in [
        "claude.ai",
        "anthropic.com",
        "tauri.localhost",
        "ipc.localhost",
    ] {
        assert!(handed.contains(&site), "{site}");
    }
    assert_eq!(
        hive_core::preview_tools::CLOSED,
        ["claude.ai", "claude.com", "anthropic.com"]
    );
}

/// A file's address as a page's is: a bare path is one only on Windows (`C:\\...`), and CI
/// runs these on Linux too.
fn file_address(path: &std::path::Path) -> String {
    url::Url::from_file_path(path).unwrap().to_string()
}

/// Whether the tests run on Windows, asked as core asks it: the rule that a file address needs
/// a drive or a server is Windows', and CI runs these on Linux too.
fn on_windows() -> bool {
    std::env::consts::OS == "windows"
}

/// File addresses that name no drive and no server, written without extra slashes.
const WINDOWS_ONLY_ODD: [&str; 4] = [
    "file://localhost/c$/Windows/win.ini",
    r"\\localhost\c$\Windows\win.ini",
    "file:///c$/Windows/win.ini",
    "file:///Windows/win.ini",
];

/// Item 15. A file's address names a share's server or a drive's path. One that names neither
/// (extra slashes, or `localhost` as its server, which the url crate drops) had no host to ask
/// a card for and no path to check against the closed folders, so it went to the page unasked.
/// It is no address the preview opens.
#[test]
fn item_15_a_file_address_with_no_server_and_no_drive_is_refused() {
    use hive_core::preview_tools::{host, preview_address};
    // Where there are no drives a rooted path is a whole one, and is an address as it was.
    if !on_windows() {
        assert!(preview_address("file:///srv/pages/a.html").is_ok());
        assert!(preview_address("file:///").is_err());
    }
    for odd in WINDOWS_ONLY_ODD.iter().filter(|_| on_windows()) {
        assert!(preview_address(odd).is_err(), "{odd}");
        assert_eq!(host(odd), None, "{odd}");
    }
    for odd in [
        "file:////localhost/c$/Windows/win.ini",
        "file://///localhost/c$/Windows/win.ini",
    ]
    .iter()
    .filter(|_| on_windows())
    {
        assert!(preview_address(odd).is_err(), "{odd}");
        assert_eq!(host(odd), None, "{odd}");
    }
    // A drive's file and a share's are addresses as before, each with a host to ask about.
    for (file, asked) in [
        ("file:///C:/pages/a.html", "files in c:/pages"),
        (r"C:\pages\a.html", "files in c:/pages"),
        ("file://localhost/c:/pages/a.html", "files in c:/pages"),
        ("file://server/share/a.html", "server"),
        (r"\\server\share\a.html", "server"),
    ] {
        assert!(preview_address(file).is_ok(), "{file}");
        assert_eq!(host(file).as_deref(), Some(asked), "{file}");
    }
}

/// Review finding 9. A page can be at an address no session could open: a file page follows its
/// own link to a file address naming no drive and no server. A session may not act on such a
/// page, whatever it was allowed: nothing of it could be asked on a card or checked against the
/// closed folders.
#[test]
fn review_9_a_page_at_a_file_address_with_no_drive_and_no_server_is_refused() {
    use hive_core::preview_tools::{Hosts, blocked, is_closed};
    for odd in [
        "file:///Users/me/secrets.json",
        "file:///c$/Windows/win.ini",
        "FILE:///Users/me/secrets.json",
    ]
    .iter()
    .filter(|_| on_windows())
    {
        assert!(is_closed(odd), "{odd}");
        let refused = Hosts::Any.refuses(odd).expect(odd);
        let said = blocked(&refused);
        assert!(said.contains("no drive and no server"), "{said}");
    }
    // A page that is no site's, and a drive's file a session may open, are acted on as before.
    for fine in [
        "about:blank",
        "chrome-error://chromewebdata/",
        "file:///C:/pages/a.html",
        "http://localhost:3000/",
    ] {
        assert!(!is_closed(fine), "{fine}");
        assert_eq!(Hosts::Any.refuses(fine), None, "{fine}");
    }
}

/// 7b.43, item 21. A session that asks for a closed file is told it is closed for good. It was
/// told the user would be asked, which no card does for a closed folder, so it asked again.
#[test]
fn item_21_a_closed_file_is_said_to_be_closed_not_to_be_asked_about() {
    use hive_core::preview_tools::{close_path, closed_said, files_host, kept_address};
    let tmp = tempfile::tempdir().unwrap();
    let closed = tmp.path().join("closed-data");
    fs::create_dir_all(&closed).unwrap();
    fs::write(closed.join("settings.json"), "{}").unwrap();
    close_path(&closed);
    let file = kept_address(&file_address(&closed.join("settings.json"))).unwrap();
    let said = closed_said(&file, &files_host(&closed));
    assert!(said.contains("the user cannot allow it"), "{said}");
    assert!(!said.contains("the user is asked"), "{said}");
    let share = closed_said("file://127.0.0.1/c$/x.txt", "127.0.0.1");
    assert!(share.contains("the user cannot allow it"), "{share}");
    // A file that is not closed is asked about.
    let open = tmp.path().join("open.html");
    fs::write(&open, "x").unwrap();
    let open = kept_address(&file_address(&open)).unwrap();
    assert!(closed_said(&open, &files_host(tmp.path())).contains("the user is asked"));
    // A closed site is told as before.
    let site = closed_said("https://claude.ai/chat", "claude.ai");
    assert!(site.contains("Anthropic account"), "{site}");
}

/// 7b.43 review finding 6. The page checks know a page's host alone, and told a session the
/// user would be asked about a closed folder or a share of this machine, which no card opens.
#[test]
fn review_6_a_closed_folders_host_is_said_to_be_closed_wherever_it_is_told() {
    use hive_core::preview_tools::{blocked, close_path, files_host};
    let tmp = tempfile::tempdir().unwrap();
    let closed = tmp.path().join("kept-closed");
    let open = tmp.path().join("open");
    fs::create_dir_all(closed.join("inner")).unwrap();
    fs::create_dir_all(&open).unwrap();
    close_path(&closed);
    for host in [files_host(&closed), files_host(&closed.join("inner"))] {
        let said = blocked(&host);
        assert!(said.contains("the user cannot allow it"), "{said}");
        assert!(!said.contains("the user is asked"), "{said}");
    }
    // A folder that is not closed, and a web host, are asked about as before. So is a web page
    // on another loopback address, which a card can allow: only a file's share on this
    // machine is closed (re-review 1), and that is told from the address.
    assert!(blocked(&files_host(&open)).contains("the user is asked"));
    assert!(blocked("docs.example:8080").contains("the user is asked"));
    let none = hive_core::preview_tools::Hosts::Only(Default::default());
    for web in ["http://127.0.0.2:8080/", "http://[::ffff:7f00:1]/x"] {
        let said = none.refusal(web).expect(web);
        assert!(said.contains("the user is asked"), "{web}: {said}");
    }
    let share = none.refusal("file://127.0.0.1/c$/x.txt").unwrap();
    assert!(share.contains("the user cannot allow it"), "{share}");
    // A page in the closed folder says so through the page checks' own way in.
    let page =
        hive_core::preview_tools::kept_address(&file_address(&closed.join("inner").join("a.html")))
            .unwrap();
    let said = hive_core::preview_tools::Hosts::Any.refusal(&page).unwrap();
    assert!(said.contains("the user cannot allow it"), "{said}");
}
