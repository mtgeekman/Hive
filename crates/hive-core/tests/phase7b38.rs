//! Phase 7b.38: Google's Antigravity CLI (plan-antigravity; the spec's amendment of 2026-11-27).

use std::fs;

use hive_core::antigravity_paths::AntigravityRoot;
use hive_core::claude_paths::ClaudeRoot;
use hive_core::state::State;

/// A Claude project whose folder is `home` (the user's home, say), holding Antigravity's data
/// directory (as `agy-data`, since only `antigravity_paths` names its real folder).
fn home_project(tmp: &tempfile::TempDir) -> (String, std::path::PathBuf) {
    let home = tmp.path().join("home");
    let gemini = home.join("agy-data");
    fs::create_dir_all(gemini.join("antigravity-cli")).unwrap();
    fs::write(gemini.join("antigravity-cli").join("settings.json"), "{}").unwrap();
    fs::write(home.join("notes.md"), "mine").unwrap();
    let home_text = home.to_string_lossy().into_owned();
    let mangled: String = home_text
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let dir = tmp.path().join("claude/projects").join(mangled);
    fs::create_dir_all(&dir).unwrap();
    let line = serde_json::json!({
        "type": "user", "uuid": "u", "parentUuid": null, "isSidechain": false, "cwd": home_text,
        "timestamp": "2026-12-01T00:00:00Z",
        "message": {"role": "user", "content": "hello"}
    });
    fs::write(
        dir.join("38383838-3838-4838-8838-383838383838.jsonl"),
        format!("{line}\n"),
    )
    .unwrap();
    fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    (home_text, gemini)
}

/// Pillar 1 for Antigravity: the file pane writes nothing in its data directory, even inside a
/// listed project's folder, and no session's preview tools open a file there (it holds `agy`'s
/// sign-in). Other files in the same folder stay the user's.
#[test]
fn antigravitys_data_directory_is_closed_to_the_file_pane_and_the_preview() {
    let tmp = tempfile::tempdir().unwrap();
    let (home, gemini) = home_project(&tmp);
    let state = State::open_with(
        ClaudeRoot::at(tmp.path().join("claude")),
        None,
        &tmp.path().join("Hive"),
    )
    .closing_antigravity(AntigravityRoot::at(&gemini));
    let w = state.writable(&home).expect("a listed project's folder");
    assert!(w.to_recycle(&["agy-data".to_owned()]).is_err());
    assert!(w.rename("agy-data", "gone").is_err());
    assert_eq!(w.to_recycle(&["notes.md".to_owned()]).unwrap().len(), 1);
    let address = |p: &std::path::Path| url::Url::from_file_path(p).unwrap().to_string();
    assert!(hive_core::preview_tools::is_closed(&address(
        &gemini.join("antigravity-cli").join("settings.json")
    )));
}
