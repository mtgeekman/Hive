//! Phase 7b.19 in core: the nineteenth dogfooding batch.

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::layout::{ALIAS_MAX, Cell, LAYOUT_VERSION};
use hive_core::overview::{Overview, Tile};
use hive_core::state::State;

struct Root {
    tmp: tempfile::TempDir,
}

/// Four projects, `E:\a` newest and `E:\d` oldest.
impl Root {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("Hive")).unwrap();
        let r = Self { tmp };
        for (folder, cwd, id, age) in [
            ("E--a", "E:\\\\a", "11111111-1111-4111-8111-111111111111", 0),
            ("E--b", "E:\\\\b", "22222222-2222-4222-8222-222222222222", 1),
            ("E--c", "E:\\\\c", "33333333-3333-4333-8333-333333333333", 2),
            ("E--d", "E:\\\\d", "44444444-4444-4444-8444-444444444444", 3),
        ] {
            let dir = r.tmp.path().join("claude/projects").join(folder);
            fs::create_dir_all(&dir).unwrap();
            let line = format!(
                r#"{{"type":"user","uuid":"u","parentUuid":null,"isSidechain":false,"cwd":"{cwd}","timestamp":"2026-11-0{}T00:00:00Z","message":{{"role":"user","content":"hello"}}}}"#,
                3 - age
            );
            let file = dir.join(format!("{id}.jsonl"));
            fs::write(&file, format!("{line}\n")).unwrap();
            let when = std::time::SystemTime::now() - std::time::Duration::from_secs(age * 3600);
            fs::File::options()
                .write(true)
                .open(&file)
                .unwrap()
                .set_modified(when)
                .unwrap();
        }
        r
    }

    fn open(&self) -> State {
        State::open(
            ClaudeRoot::at(self.tmp.path().join("claude")),
            &self.tmp.path().join("Hive"),
        )
    }

    fn layout(&self) -> serde_json::Value {
        serde_json::from_str(&fs::read_to_string(self.tmp.path().join("Hive/layout.json")).unwrap())
            .unwrap()
    }
}

const A: &str = "E:\\a";
const B: &str = "E:\\b";
const C: &str = "E:\\c";
const D: &str = "E:\\d";

fn tile<'a>(overview: &'a Overview, key: &str) -> &'a Tile {
    overview.tiles.iter().find(|t| t.key == key).unwrap()
}

/// Item 179.
#[test]
fn a_project_takes_the_name_given_and_its_folders_back_when_blank() {
    let r = Root::new();
    let mut state = r.open();
    assert_eq!(tile(&state.overview(), A).name, "a");
    let now = state.set_alias(A, Some("  The app  ")).unwrap();
    assert_eq!(tile(&now, A).name, "The app");
    assert_eq!(tile(&now, A).alias.as_deref(), Some("The app"));
    assert_eq!(
        tile(&now, A).path.as_deref(),
        Some("E:\\a"),
        "the folder is the same"
    );
    assert_eq!(r.layout()["projects"][A]["alias"], "The app");
    assert_eq!(r.layout()["version"], LAYOUT_VERSION);
    drop(state);
    let mut again = r.open();
    assert_eq!(tile(&again.overview(), A).name, "The app");
    let back = again.set_alias(A, Some("   ")).unwrap();
    assert_eq!(tile(&back, A).name, "a");
    assert_eq!(tile(&back, A).alias, None);
    assert!(again.set_alias(A, None).is_ok());
}

/// Item 179.
#[test]
fn a_name_too_long_or_for_no_project_is_refused() {
    let r = Root::new();
    let mut state = r.open();
    let long = "x".repeat(ALIAS_MAX + 1);
    assert!(state.set_alias(A, Some(&long)).is_err());
    assert!(state.set_alias(A, Some(&"x".repeat(ALIAS_MAX))).is_ok());
    assert!(state.set_alias("E:\\nowhere", Some("x")).is_err());
}

/// Item 179: a hidden project's name in the list of hidden projects is the one given too.
#[test]
fn a_hidden_project_keeps_the_name_given() {
    let r = Root::new();
    let mut state = r.open();
    state.set_alias(B, Some("Beta")).unwrap();
    let hidden = state.set_hidden(B, true).hidden;
    assert_eq!(hidden.iter().find(|h| h.key == B).unwrap().name, "Beta");
}

/// Item 178.
#[test]
fn a_sub_project_has_no_cell_of_its_own_and_comes_back_beside_its_parent() {
    let r = Root::new();
    let mut state = r.open();
    let before = state.overview();
    let b_cell = tile(&before, B).cell;
    let now = state.set_parent(B, Some(A)).unwrap();
    let b = tile(&now, B);
    assert_eq!(b.parent.as_deref(), Some(A));
    assert_eq!(
        b.cell,
        tile(&now, A).cell,
        "drawn nowhere: its parent's cell"
    );
    assert!(
        r.layout()["projects"][B]["cell"].is_null(),
        "its own is free"
    );
    assert!(
        now.tiles.iter().all(|t| t.key == B || t.cell != b_cell),
        "and stays free"
    );
    // It keeps its sessions, and so its own project.
    assert_eq!(b.sessions.len(), 1);
    drop(state);
    let mut again = r.open();
    assert_eq!(tile(&again.overview(), B).parent.as_deref(), Some(A));
    let back = again.set_parent(B, None).unwrap();
    let b = tile(&back, B);
    assert_eq!(b.parent, None);
    assert_ne!(b.cell, tile(&back, A).cell);
    let (a, b) = (tile(&back, A).cell, b.cell);
    let near = (a.q - b.q).abs() + (a.r - b.r).abs() + ((a.q + a.r) - (b.q + b.r)).abs();
    assert_eq!(near, 2, "beside it: one step on the honeycomb");
}

/// Item 178: one level only.
#[test]
fn a_sub_project_is_one_level_deep_and_never_inside_itself() {
    let r = Root::new();
    let mut state = r.open();
    assert!(state.set_parent(A, Some(A)).is_err());
    state.set_parent(B, Some(A)).unwrap();
    let inside_a_child = state.set_parent(C, Some(B));
    assert!(inside_a_child.unwrap_err().contains("no sub-projects"));
    let a_parent_inside = state.set_parent(A, Some(C));
    assert!(a_parent_inside.unwrap_err().contains("has sub-projects"));
    assert!(state.set_parent(B, Some("E:\\nowhere")).is_err());
    // Moving a sub-project to another parent is fine.
    let moved = state.set_parent(B, Some(C)).unwrap();
    assert_eq!(tile(&moved, B).parent.as_deref(), Some(C));
}

/// Item 178: a sub-project of a hidden project, or of one gone, has a tile of its own again.
#[test]
fn a_sub_project_whose_parent_is_hidden_stands_on_its_own() {
    let r = Root::new();
    let mut state = r.open();
    state.set_parent(B, Some(A)).unwrap();
    assert!(state.set_parent(C, Some(A)).is_ok());
    let hidden = state.set_hidden(A, true);
    for key in [B, C] {
        let t = tile(&hidden, key);
        assert_eq!(t.parent, None, "{key}");
    }
    assert_ne!(
        tile(&hidden, B).cell,
        tile(&hidden, C).cell,
        "each has its own cell"
    );
    assert!(
        state.set_parent(C, Some(A)).is_err(),
        "a hidden project takes none"
    );
}

/// Item 179 and 178: a layout file from before both reads with neither.
#[test]
fn a_layout_from_version_4_reads_with_no_names_or_sub_projects() {
    let r = Root::new();
    fs::write(
        r.tmp.path().join("Hive/layout.json"),
        r#"{"version": 4, "projects": {"E:\\a": {"cell": {"q": 0, "r": 0}}}, "regions": [], "pinned": []}"#,
    )
    .unwrap();
    let state = r.open();
    let overview = state.overview();
    assert_eq!(overview.layout_notice, None);
    assert_eq!(tile(&overview, A).name, "a");
    assert!(overview.tiles.iter().all(|t| t.parent.is_none()));
}

/// Item 180: Hive's own setting, kept across a restart; the CLI's settings are not touched.
#[test]
fn the_defaults_for_new_sessions_are_kept_and_checked() {
    let r = Root::new();
    let mut state = r.open();
    let now = state
        .set_session_defaults(Some("claude-opus-5-5".into()), Some("high".into()))
        .unwrap();
    assert_eq!(now.default_model.as_deref(), Some("claude-opus-5-5"));
    assert_eq!(now.default_effort.as_deref(), Some("high"));
    for (model, effort) in [
        (Some("two words"), None),
        (Some(&*"x".repeat(101)), None),
        (None, Some("High")),
        (None, Some("very high")),
    ] {
        let asked = state.set_session_defaults(model.map(str::to_owned), effort.map(str::to_owned));
        assert!(asked.is_err(), "{model:?} {effort:?}");
    }
    assert_eq!(
        state.settings().default_effort.as_deref(),
        Some("high"),
        "a refusal keeps them"
    );
    drop(state);
    let mut again = r.open();
    assert_eq!(
        again.settings().default_model.as_deref(),
        Some("claude-opus-5-5")
    );
    let blank = again
        .set_session_defaults(Some(" ".into()), Some(String::new()))
        .unwrap();
    assert_eq!((blank.default_model, blank.default_effort), (None, None));
    assert!(!r.tmp.path().join("claude/settings.json").exists());
}

/// Item 180: a settings file from before reads with the CLI's own.
#[test]
fn a_settings_file_from_version_11_reads_with_no_defaults() {
    let r = Root::new();
    fs::write(
        r.tmp.path().join("Hive/settings.json"),
        r#"{"version": 11}"#,
    )
    .unwrap();
    let state = r.open();
    assert_eq!(state.settings().default_model, None);
    assert_eq!(state.overview().layout_notice, None);
}

/// Item 178, from the user's check: which projects show their sub-projects' tabs is kept.
#[test]
fn a_projects_sub_project_tabs_shown_or_not_are_kept() {
    let r = Root::new();
    let mut state = r.open();
    assert!(state.settings().sub_tabs.is_empty());
    assert!(state.set_sub_tabs(A, true).unwrap().sub_tabs.contains(A));
    assert!(state.set_sub_tabs("E:\\nowhere", true).is_err());
    drop(state);
    let mut again = r.open();
    assert!(again.settings().sub_tabs.contains(A));
    assert!(again.set_sub_tabs(A, false).unwrap().sub_tabs.is_empty());
}

/// Review 1: taken out, a sub-project goes beside its project, which stays where it was, whichever
/// of the two was more recently active.
#[test]
fn a_sub_project_taken_out_never_moves_its_project() {
    let r = Root::new();
    let mut state = r.open();
    // A is the newest, so a shared cell would be A's to keep.
    let b_cell = tile(&state.overview(), B).cell;
    state.set_parent(A, Some(B)).unwrap();
    let back = state.set_parent(A, None).unwrap();
    assert_eq!(tile(&back, B).cell, b_cell, "the project stays");
    assert_ne!(tile(&back, A).cell, b_cell);
}

/// Review 8: taking out a project that is no counted sub-project leaves its cell alone.
#[test]
fn taking_out_a_project_that_is_not_inside_one_moves_nothing() {
    let r = Root::new();
    let mut state = r.open();
    let c_cell = tile(&state.overview(), C).cell;
    let again = state.set_parent(C, None).unwrap();
    assert_eq!(tile(&again, C).cell, c_cell);
    state.set_parent(C, Some(A)).unwrap();
    let out = state.set_parent(C, None).unwrap();
    let placed = tile(&out, C).cell;
    let twice = state.set_parent(C, None).unwrap();
    assert_eq!(
        tile(&twice, C).cell,
        placed,
        "a second take-out changes nothing"
    );
}

/// Review 4: a project standing alone because its own project is hidden can hold sub-projects,
/// and one put inside it counts.
#[test]
fn a_project_whose_own_project_is_hidden_can_hold_a_sub_project_that_counts() {
    let r = Root::new();
    let mut state = r.open();
    state.set_parent(B, Some(C)).unwrap();
    state.set_hidden(C, true);
    let now = state.set_parent(A, Some(B)).unwrap();
    assert_eq!(tile(&now, A).parent.as_deref(), Some(B));
    assert_eq!(tile(&now, A).cell, tile(&now, B).cell);
}

/// Review 7: a sub-project of a project shown again keeps no cell of its own, which another tile
/// could then share.
#[test]
fn a_sub_project_of_a_project_shown_again_holds_no_cell() {
    let r = Root::new();
    let mut state = r.open();
    state.set_parent(B, Some(A)).unwrap();
    state.set_hidden(A, true);
    assert!(
        !r.layout()["projects"][B]["cell"].is_null(),
        "standing alone, it had one"
    );
    state.set_hidden(A, false);
    assert!(r.layout()["projects"][B]["cell"].is_null());
    assert_eq!(tile(&state.overview(), B).parent.as_deref(), Some(A));
}

/// Re-review 1: whether a project can hold a sub-project and whether one put inside it counts
/// are one rule, however long the stored chain above it.
#[test]
fn a_project_standing_alone_holds_a_sub_project_that_counts_whatever_is_stored_above_it() {
    let r = Root::new();
    let mut state = r.open();
    // B inside C while D, C's own stored project, is hidden; then D shown again, so C is inside D
    // and B stands alone, its project being a sub-project.
    state.set_parent(C, Some(D)).unwrap();
    state.set_hidden(D, true);
    state.set_parent(B, Some(C)).unwrap();
    let shown = state.set_hidden(D, false);
    assert_eq!(tile(&shown, C).parent.as_deref(), Some(D));
    assert_eq!(tile(&shown, B).parent, None);
    // B stands alone, so it can hold A, and A then counts as inside it.
    let now = state.set_parent(A, Some(B)).unwrap();
    assert_eq!(tile(&now, A).parent.as_deref(), Some(B));
    assert_eq!(tile(&now, A).cell, tile(&now, B).cell);
}

/// Re-review 1: a sub-project left standing alone lands beside the nearest project up its stored
/// chain that has a cell, not out by the origin.
#[test]
fn a_sub_project_left_alone_lands_beside_its_stored_project() {
    let r = Root::new();
    let mut state = r.open();
    let far = Cell { q: 20, r: -10 };
    state.place(C, far);
    state.set_parent(B, Some(C)).unwrap();
    let alone = state.set_hidden(C, true);
    let b = tile(&alone, B).cell;
    let d = (b.q - far.q).abs() + (b.r - far.r).abs() + ((b.q + b.r) - (far.q + far.r)).abs();
    // A hidden project frees its cell, so the nearest free cell may be that one.
    assert!(d <= 2, "on the hidden project's cell or beside it: {d}");
}
