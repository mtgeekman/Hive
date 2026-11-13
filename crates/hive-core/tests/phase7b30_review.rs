//! Phase 7b.30's code review: an agent's folder is made a sub-project only while it has no
//! project yet (finding 4, option A, the user's choice of 2026-11-12), and never inside a
//! hidden project (finding 4).

use hive_core::claude_paths::ClaudeRoot;
use hive_core::state::State;

/// A Claude session in `cwd`, in its project folder under `claude`.
fn claude_in(claude: &std::path::Path, cwd: &str, session: &str) {
    let folder = claude
        .join("projects")
        .join(cwd.replace([':', '\\', '/'], "-"));
    std::fs::create_dir_all(&folder).unwrap();
    let line = serde_json::json!({"type": "user", "uuid": format!("p-{session}"), "parentUuid": null,
        "isSidechain": false, "cwd": cwd, "timestamp": "2026-11-12T10:00:00.000Z",
        "message": {"role": "user", "content": "hi"}});
    std::fs::write(folder.join(format!("{session}.jsonl")), format!("{line}\n")).unwrap();
}

fn parent_of(state: &State, key: &str) -> Option<String> {
    let overview = state.overview();
    let tile = overview.tiles.iter().find(|t| t.key == key);
    tile.unwrap_or_else(|| panic!("no tile {key}: {:?}", overview.tiles))
        .parent
        .clone()
}

fn open(tmp: &tempfile::TempDir) -> State {
    State::open_with(
        ClaudeRoot::at(tmp.path().join("claude")),
        None,
        &tmp.path().join("Hive"),
    )
}

/// A folder already a project keeps its place, whether the user never placed it or took it out
/// of its parent: only the layout's own choices, made in the dialog, place a project there.
#[test]
fn finding_4_a_folder_already_a_project_keeps_its_place() {
    let tmp = tempfile::tempdir().unwrap();
    let claude = tmp.path().join("claude");
    claude_in(&claude, "E:\\rig", "s-parent");
    claude_in(&claude, "E:\\rig\\flight", "s-flight");
    let mut state = open(&tmp);
    assert_eq!(
        state.agent_folder("E:\\rig\\flight", "E:\\rig").unwrap(),
        None
    );
    assert_eq!(parent_of(&state, "E:\\rig\\flight"), None);
    // Put inside and taken out again by the user: it stays out.
    state
        .set_parent("E:\\rig\\flight", Some("E:\\rig"))
        .unwrap();
    state.set_parent("E:\\rig\\flight", None).unwrap();
    assert_eq!(
        state.agent_folder("E:\\rig\\flight", "E:\\rig").unwrap(),
        None
    );
    assert_eq!(parent_of(&state, "E:\\rig\\flight"), None);
}

/// A parent the user hid takes no sub-project, which would vanish with it.
#[test]
fn finding_4_no_sub_project_goes_inside_a_hidden_project() {
    let tmp = tempfile::tempdir().unwrap();
    let claude = tmp.path().join("claude");
    claude_in(&claude, "E:\\rig", "s-parent");
    claude_in(&claude, "E:\\other", "s-other");
    let mut state = open(&tmp);
    state.set_hidden("E:\\rig", true);
    assert_eq!(state.agent_folder("E:\\rig\\sim", "E:\\rig").unwrap(), None);
    claude_in(&claude, "E:\\rig\\sim", "s-sim");
    let state = open(&tmp);
    assert_eq!(parent_of(&state, "E:\\rig\\sim"), None);
}

/// Re-review RR3: a folder the layout already keeps, though no session of it is read (its
/// sessions gone, kept for its name), keeps its place too. A rule pin: it passed before any
/// change, a project kept for its name being present.
#[test]
fn rr3_a_folder_the_layout_keeps_keeps_its_place() {
    let tmp = tempfile::tempdir().unwrap();
    let claude = tmp.path().join("claude");
    claude_in(&claude, "E:\\rig", "s-parent");
    claude_in(&claude, "E:\\rig\\flight", "s-flight");
    let mut state = open(&tmp);
    state.set_alias("E:\\rig\\flight", Some("Flight")).unwrap();
    std::fs::remove_dir_all(claude.join("projects").join("E--rig-flight")).unwrap();
    let mut state = open(&tmp);
    assert_eq!(
        state.agent_folder("E:\\rig\\flight", "E:\\rig").unwrap(),
        None
    );
}
