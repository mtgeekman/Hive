//! Phase 7b.46's code review (2026-12-05): the findings fixed, each pinned here.

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::state::State;

/// A Claude project whose folder is `project`, holding a portable Hive's `HiveData` (the exe run
/// from the project's `target\release`, say), with a chat in its chat folder.
fn project_holding_hivedata(tmp: &tempfile::TempDir) -> (String, std::path::PathBuf) {
    let project = tmp.path().join("project");
    let data = project.join("target").join("release").join("HiveData");
    fs::create_dir_all(data.join("WebView2").join("EBWebView")).unwrap();
    fs::create_dir_all(data.join("chat")).unwrap();
    fs::create_dir_all(data.join("antigravity")).unwrap();
    fs::write(data.join("settings.json"), "{}").unwrap();
    fs::write(data.join("WebView2").join("EBWebView").join("Cookies"), "c").unwrap();
    fs::write(data.join("chat").join("plan.md"), "a chat's own file").unwrap();
    fs::write(project.join("notes.md"), "mine").unwrap();
    let text = project.to_string_lossy().into_owned();
    let mangled: String = text
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let dir = tmp.path().join("claude/projects").join(mangled);
    fs::create_dir_all(&dir).unwrap();
    let line = serde_json::json!({
        "type": "user", "uuid": "u", "parentUuid": null, "isSidechain": false, "cwd": text,
        "timestamp": "2026-12-05T00:00:00Z",
        "message": {"role": "user", "content": "hello"}
    });
    fs::write(
        dir.join("46464646-4646-4646-8646-464646464646.jsonl"),
        format!("{line}\n"),
    )
    .unwrap();
    (text, data)
}

/// Review finding 4: Hive's own folder, settings and browser profile (its sign-in cookies) are
/// closed to the file pane and to sessions' preview tools, even inside a listed project's folder;
/// the chat folder inside it stays open to its chats, and the project's other files stay the
/// user's. A file Hive has not made yet (tasks.json) is closed too.
#[test]
fn hives_own_folder_is_closed_to_the_file_pane_and_the_preview() {
    let tmp = tempfile::tempdir().unwrap();
    let (project, data) = project_holding_hivedata(&tmp);
    let profile = data.join("WebView2");
    let state = State::open_with(ClaudeRoot::at(tmp.path().join("claude")), None, &data)
        .closing_own(&hive_core::home::own_paths(&data, &profile), &data);
    let w = state.writable(&project).expect("a listed project's folder");
    let inside = |p: &str| format!("target/release/HiveData/{p}");
    assert!(w.to_recycle(&[inside("settings.json")]).is_err());
    assert!(w.to_recycle(&[inside("WebView2")]).is_err());
    assert!(w.rename(&inside("antigravity"), "gone").is_err());
    // Re-review: the folder itself, and the folders holding it, are no more the file pane's to
    // move or recycle than what is in it.
    assert!(
        w.to_recycle(&["target/release/HiveData".to_owned()])
            .is_err()
    );
    assert!(w.rename("target/release/HiveData", "Moved").is_err());
    assert!(w.to_recycle(&["target".to_owned()]).is_err());
    assert!(w.make_folder("target/release/HiveData", "new").is_err());
    // A folder that only holds Hive's is still the user's to work in.
    assert!(w.make_folder("target", "new").is_ok());
    assert_eq!(w.to_recycle(&["notes.md".to_owned()]).unwrap().len(), 1);
    let address = |p: &std::path::Path| url::Url::from_file_path(p).unwrap().to_string();
    use hive_core::preview_tools::is_closed;
    assert!(is_closed(&address(&data.join("settings.json"))));
    assert!(
        is_closed(&address(&data.join("tasks.json"))),
        "not made yet"
    );
    assert!(is_closed(&address(
        &profile.join("EBWebView").join("Cookies")
    )));
    assert!(!is_closed(&address(&data.join("chat").join("plan.md"))));
}
