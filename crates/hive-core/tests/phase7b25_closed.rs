//! The 7b.25 re-review's findings on the closed folders (2026-11-11): what no session's preview
//! tools open, whatever the user allowed, is closed by what it is, not by how it is spelled.

use std::fs;
use std::process::Command;

use hive_core::preview_tools::{Hosts, close_path, is_closed, preview_address};

/// RR1: a closed folder reached by another spelling of it, here its 8.3 short name, is closed. On
/// a volume with short names off, or off Windows (no `cmd`), there is no other spelling to try.
#[test]
fn a_closed_folder_by_its_short_name_is_closed() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("closed data folder long name");
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("secret.json"), "{}").unwrap();
    close_path(&data);
    // `dir /x` lists each name's short form before it: `<DIR>  CLOSED~1  closed data folder...`.
    let Ok(out) = Command::new("cmd")
        .args(["/c", "dir", "/x"])
        .current_dir(tmp.path())
        .output()
    else {
        return;
    };
    let listing = String::from_utf8_lossy(&out.stdout).into_owned();
    let Some(short) = listing.lines().find_map(|line| {
        let before = line.strip_suffix("closed data folder long name")?;
        before
            .split_whitespace()
            .last()
            .filter(|s| s.contains('~'))
            .map(str::to_owned)
    }) else {
        return;
    };
    let file = format!("{}\\{short}\\secret.json", tmp.path().display());
    assert!(is_closed(&file), "{file}");
    assert!(!Hosts::Any.allows(&file), "{file}");
}

/// RR2: a single file can be closed (the CLI's own config beside its data folder), and a file
/// beside it is not.
#[test]
fn a_closed_file_is_closed_and_its_neighbour_is_not() {
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("cli-config.json");
    fs::write(&config, "{}").unwrap();
    fs::write(tmp.path().join("notes.html"), "x").unwrap();
    close_path(&config);
    // As file addresses, which name the file on any platform (a Linux temp path is no drive path).
    let address = |p: &std::path::Path| url::Url::from_file_path(p).unwrap().to_string();
    assert!(is_closed(&address(&config)));
    assert!(!is_closed(&address(&tmp.path().join("notes.html"))));
}

/// RR1: a share on this machine itself (the loopback address) reaches its drives past the folder
/// rule, so it is closed.
#[test]
fn a_share_on_this_machine_is_closed() {
    assert!(is_closed(r"\\127.0.0.1\c$\Users\me\x.html"));
    assert!(is_closed("file://[::1]/c$/x.html"));
    // Third round: the IPv4-mapped loopback is this machine too.
    assert!(is_closed("file://[::ffff:127.0.0.1]/c$/x.html"));
    assert!(!is_closed(r"\\nas\jobs\a.html"));
}

/// RR3: a file address whose path climbs out with an encoded separator is refused.
#[test]
fn a_file_address_climbing_out_is_refused() {
    assert!(preview_address("file:///E:/dev/cinder/..%5C..%5CUsers/me/x").is_err());
    assert!(preview_address("file:///E:/dev/cinder/a.html").is_ok());
}
