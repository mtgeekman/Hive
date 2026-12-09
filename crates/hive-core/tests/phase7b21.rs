//! Phase 7b.21 in core: the twenty-first dogfooding batch.

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::settings::SETTINGS_VERSION;
use hive_core::state::State;

struct Root {
    tmp: tempfile::TempDir,
}

impl Root {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("Hive")).unwrap();
        fs::create_dir_all(tmp.path().join("claude/projects")).unwrap();
        Self { tmp }
    }

    fn open(&self) -> State {
        State::open(
            ClaudeRoot::at(self.tmp.path().join("claude")),
            &self.tmp.path().join("Hive"),
        )
    }
}

/// Item 210: the permission mode a new session starts in is Hive's own setting, kept across a
/// restart, one of the composer's four modes or none; the CLI's settings are not touched.
#[test]
fn the_default_permission_mode_is_kept_and_checked() {
    let r = Root::new();
    let mut state = r.open();
    assert_eq!(state.settings().default_mode, None);
    for mode in ["default", "acceptEdits", "plan", "auto"] {
        let now = state.set_default_mode(Some(mode.to_owned())).unwrap();
        assert_eq!(now.default_mode.as_deref(), Some(mode));
    }
    for mode in ["bypassPermissions", "dontAsk", "Auto", "", " "] {
        assert!(
            state.set_default_mode(Some(mode.to_owned())).is_err(),
            "{mode:?}"
        );
    }
    assert_eq!(
        state.settings().default_mode.as_deref(),
        Some("auto"),
        "a refusal keeps it"
    );
    drop(state);
    let mut again = r.open();
    assert_eq!(again.settings().default_mode.as_deref(), Some("auto"));
    assert_eq!(again.settings().version, SETTINGS_VERSION);
    assert_eq!(again.set_default_mode(None).unwrap().default_mode, None);
    assert!(!r.tmp.path().join("claude/settings.json").exists());
}

/// Item 210: a settings file from before reads with no default mode.
#[test]
fn a_settings_file_from_version_15_reads_with_no_default_mode() {
    let r = Root::new();
    fs::write(
        r.tmp.path().join("Hive/settings.json"),
        r#"{"version": 15, "defaultEffort": "high"}"#,
    )
    .unwrap();
    let state = r.open();
    assert_eq!(state.settings().default_mode, None);
    assert_eq!(state.settings().default_effort.as_deref(), Some("high"));
}

/// Item 204: a project's repository link is kept beside its notes, and Hive suggests the page its
/// folder's `origin` remote names, read from the folder's own `.git/config`.
#[test]
fn a_projects_repository_link_is_kept_and_suggested() {
    let r = Root::new();
    let folder = r.tmp.path().join("work");
    fs::create_dir_all(folder.join(".git")).unwrap();
    fs::write(
        folder.join(".git/config"),
        "[remote \"origin\"]\n\turl = git@gitlab.example:g/work.git\n",
    )
    .unwrap();
    let key = folder.to_string_lossy().into_owned();
    // Named as the CLI names it: each character of the folder's path that is not a letter or a
    // digit becomes `-`.
    let mangled: String = key
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let dir = r.tmp.path().join("claude/projects").join(mangled);
    fs::create_dir_all(&dir).unwrap();
    let line = serde_json::json!({
        "type": "user", "uuid": "u", "parentUuid": null, "isSidechain": false, "cwd": key,
        "timestamp": "2026-11-05T00:00:00Z", "message": {"role": "user", "content": "hello"}
    });
    fs::write(
        dir.join("55555555-5555-4555-8555-555555555555.jsonl"),
        format!("{line}\n"),
    )
    .unwrap();
    let mut state = r.open();
    assert_eq!(
        state.repo_suggestion(&key).unwrap().as_deref(),
        Some("https://gitlab.example/g/work")
    );
    assert!(state.repo_suggestion("E:/nowhere").is_err());
    let kept = state
        .set_repo(&key, "https://gitlab.example/g/work")
        .unwrap();
    assert_eq!(kept.repo.as_deref(), Some("https://gitlab.example/g/work"));
    assert!(
        state
            .set_repo(&key, "git@gitlab.example:g/work.git")
            .is_err()
    );
    assert!(state.set_repo("E:/nowhere", "https://x.example/y").is_err());
    // 7b.47, t634: the GitLab mark, kept with the link, refused for no project.
    assert!(state.set_repo_gitlab(&key, true).unwrap().repo_gitlab);
    assert!(state.set_repo_gitlab("E:/nowhere", true).is_err());
    drop(state);
    let again = r.open();
    assert_eq!(
        again.notes()[&key].repo.as_deref(),
        Some("https://gitlab.example/g/work")
    );
}

/// Two projects, `A` newest, as the CLI names their folders.
fn with_projects(r: &Root) -> (String, String) {
    let mut keys = Vec::new();
    for (name, id, age) in [
        ("alpha", "66666666-6666-4666-8666-666666666666", 0u64),
        ("beta", "77777777-7777-4777-8777-777777777777", 1),
    ] {
        let folder = r.tmp.path().join(name);
        fs::create_dir_all(&folder).unwrap();
        let key = folder.to_string_lossy().into_owned();
        let mangled: String = key
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let dir = r.tmp.path().join("claude/projects").join(mangled);
        fs::create_dir_all(&dir).unwrap();
        let line = serde_json::json!({
            "type": "user", "uuid": "u", "parentUuid": null, "isSidechain": false, "cwd": key,
            "timestamp": format!("2026-11-0{}T00:00:00Z", 5 - age),
            "message": {"role": "user", "content": "hello"}
        });
        fs::write(dir.join(format!("{id}.jsonl")), format!("{line}\n")).unwrap();
        keys.push(key);
    }
    (keys[0].clone(), keys[1].clone())
}

/// Item 197: groups the user makes in the rail hold a project at most each, fold, pin among the
/// projects, and are kept across a restart; the regions are groups too.
#[test]
fn rail_groups_hold_fold_pin_and_are_kept() {
    let r = Root::new();
    let (a, b) = with_projects(&r);
    let mut state = r.open();
    let overview = state.create_group("This week").unwrap();
    assert_eq!(overview.groups.len(), 1);
    let week = overview.groups[0].id.clone();
    assert_eq!(week, "g1");
    assert!(state.create_group("  ").is_err());
    assert!(state.create_group(&"x".repeat(41)).is_err());
    let later = state.create_group("Later").unwrap().groups[1].id.clone();
    state.set_group(&a, Some(&week)).unwrap();
    let overview = state.set_group(&a, Some(&later)).unwrap();
    assert!(overview.groups[0].members.is_empty(), "one group at most");
    assert_eq!(overview.groups[1].members, vec![a.clone()]);
    assert!(state.set_group(&a, Some("g99")).is_err());
    assert!(state.set_group("E:/nowhere", Some(&week)).is_err());
    let overview = state.fold_group(&later, true).unwrap();
    assert_eq!(overview.folded, vec![later.clone()]);
    assert!(state.fold_group("g99", true).is_err());
    state.set_pinned(&b, true);
    let overview = state.set_pinned(&later, true);
    assert_eq!(overview.pinned, vec![b.clone(), later.clone()]);
    let overview = state.move_pin(&later, Some(&b));
    assert_eq!(
        overview.pinned,
        vec![later.clone(), b.clone()],
        "a group moves among the pins"
    );
    state.rename_group(&later, "Someday").unwrap();
    drop(state);
    let mut again = r.open();
    let overview = again.overview();
    assert_eq!(overview.groups[1].name, "Someday");
    assert_eq!(overview.groups[1].members, vec![a.clone()]);
    assert_eq!(overview.folded, vec![later.clone()]);
    assert_eq!(overview.pinned, vec![later.clone(), b.clone()]);
    let overview = again.delete_group(&later).unwrap();
    assert_eq!(overview.groups.len(), 1);
    assert_eq!(overview.pinned, vec![b.clone()], "its pin goes with it");
    assert!(overview.folded.is_empty(), "and its fold");
    let overview = again.set_group(&a, None).unwrap();
    assert!(overview.groups.iter().all(|g| g.members.is_empty()));
}

/// Item 197: putting a project in a region's group moves its tile onto a free cell of that region,
/// and out of the group the user made; a full region refuses.
#[test]
fn putting_a_project_in_a_regions_group_moves_its_tile_there() {
    use hive_core::layout::Cell;
    let r = Root::new();
    let (a, b) = with_projects(&r);
    let mut state = r.open();
    let far = [Cell { q: 20, r: 20 }];
    let overview = state.create_region("Far", &far).unwrap();
    let region = overview.regions[0].id.clone();
    let week = state.create_group("This week").unwrap().groups[0]
        .id
        .clone();
    state.set_group(&a, Some(&week)).unwrap();
    let overview = state.set_group(&a, Some(&region)).unwrap();
    let tile = overview.tiles.iter().find(|t| t.key == a).unwrap();
    assert_eq!(tile.cell, far[0]);
    assert!(
        overview.groups[0].members.is_empty(),
        "out of the group the user made"
    );
    let full = state.set_group(&b, Some(&region));
    assert!(full.is_err_and(|why| why.contains("no free cell")));
    let fold = state.fold_group(&region, true).unwrap();
    assert_eq!(fold.folded, vec![region.clone()]);
    let gone = state.delete_region(&region).unwrap();
    assert!(gone.folded.is_empty(), "a region's fold goes with it");
}

/// 7b.42, item 9: a full region refuses the project, and a refusal changes nothing. The project
/// was taken out of the group it was in before the region's cells were counted, so it lost its
/// group to a move that never happened.
#[test]
fn a_full_regions_refusal_leaves_the_project_in_its_group() {
    use hive_core::layout::Cell;
    let r = Root::new();
    let (a, b) = with_projects(&r);
    let mut state = r.open();
    let overview = state
        .create_region("Far", &[Cell { q: 20, r: 20 }])
        .unwrap();
    let region = overview.regions[0].id.clone();
    let week = state.create_group("This week").unwrap().groups[0]
        .id
        .clone();
    state.set_group(&a, Some(&region)).unwrap();
    state.set_group(&b, Some(&week)).unwrap();
    let full = state.set_group(&b, Some(&region));
    assert!(full.is_err_and(|why| why.contains("no free cell")));
    let members = |state: &mut hive_core::state::State| state.overview().groups[0].members.clone();
    assert_eq!(members(&mut state), vec![b.clone()]);
    // And nothing of it is saved: the group holds it after a restart too.
    state.fold_group(&week, true).unwrap();
    drop(state);
    assert_eq!(members(&mut r.open()), vec![b]);
}

/// Item 197: a layout file from before reads with no groups.
#[test]
fn a_layout_file_from_version_5_reads_with_no_groups() {
    let r = Root::new();
    fs::write(
        r.tmp.path().join("Hive/layout.json"),
        r#"{"version": 5, "pinned": ["E:/x"]}"#,
    )
    .unwrap();
    let state = r.open();
    let overview = state.overview();
    assert!(overview.groups.is_empty() && overview.folded.is_empty());
    assert_eq!(overview.layout_notice, None);
}

/// Item 207: a set's key is its group's id, or its projects' keys sorted, whatever their order.
#[test]
fn a_sets_key_is_its_group_or_its_sorted_projects() {
    use hive_core::focus::set_key;
    let keys = vec!["E:/b".to_owned(), "E:/a".to_owned()];
    assert_eq!(set_key(Some("g1"), &keys), "g1");
    assert_eq!(set_key(None, &keys), "p:E:/a|E:/b");
    assert_eq!(
        set_key(None, &["E:/a".into(), "E:/b".into()]),
        set_key(None, &keys)
    );
}

/// Item 207: the first time a set shows, each project's own cells start it, the second project
/// moved down by whole pairs of rows, so its columns stay as they were.
#[test]
fn a_new_sets_cells_are_each_projects_own_stacked() {
    use hive_core::focus::{MIN_ROWS, stacked};
    use hive_core::layout::Cell;
    use std::collections::BTreeMap;
    let a = BTreeMap::from([("a1".to_owned(), Cell { q: 1, r: 0 })]);
    let b = BTreeMap::from([
        ("b1".to_owned(), Cell { q: 0, r: 1 }),
        ("b2".to_owned(), Cell { q: 2, r: 0 }),
    ]);
    let cells = stacked(&[(a, 1), (b, 2)]);
    // Project a's field is MIN_ROWS deep, rounded up to an even number of rows.
    let down = MIN_ROWS + MIN_ROWS % 2;
    assert_eq!(cells["a1"], Cell { q: 1, r: 0 });
    assert_eq!(
        cells["b1"],
        Cell {
            q: 0 - down / 2,
            r: 1 + down
        }
    );
    assert_eq!(
        cells["b2"],
        Cell {
            q: 2 - down / 2,
            r: down
        }
    );
}

/// Item 207: a set of projects shows each one's sessions on one field, each naming its project;
/// a move is kept under the set's key, apart from each project's own Focus view.
#[test]
fn a_set_of_projects_shows_on_one_field_and_keeps_its_moves() {
    use hive_core::layout::Cell;
    let r = Root::new();
    let (a, b) = with_projects(&r);
    let mut state = r.open();
    let alone = state.focus_plan(&a).unwrap().read();
    let a_cell = alone.placement.cells[0].cell;
    let keys = vec![a.clone(), b.clone()];
    let set = state.focus_set_plan(&keys, None).unwrap().read();
    assert_eq!(
        set.project,
        format!("p:{}", {
            let mut k = keys.clone();
            k.sort();
            k.join("|")
        })
    );
    assert_eq!(
        set.sessions
            .iter()
            .map(|s| s.project.clone())
            .collect::<Vec<_>>(),
        vec![a.clone(), b.clone()]
    );
    assert!(set.older.is_empty());
    assert_eq!(
        set.placement.cells[0].cell, a_cell,
        "the first project's cells as its own view has them"
    );
    let b_session = set.sessions[1].summary.id.clone();
    let to = Cell { q: 3, r: 0 };
    let moved = state
        .place_set_session(&keys, None, &b_session, to)
        .unwrap();
    assert!(
        moved
            .cells
            .iter()
            .any(|c| c.session == b_session && c.cell == to)
    );
    drop(state);
    let mut again = r.open();
    let set = again.focus_set_plan(&keys, None).unwrap().read();
    assert!(
        set.placement
            .cells
            .iter()
            .any(|c| c.session == b_session && c.cell == to),
        "kept"
    );
    let b_alone = again.focus_plan(&b).unwrap().read();
    assert_ne!(
        b_alone.placement.cells[0].cell, to,
        "the project's own view keeps its own cells"
    );
    assert!(again.focus_set_plan(&[], None).is_err());
    assert!(again.focus_set_plan(&["E:/nowhere".into()], None).is_err());
    // A group's set keeps its cells under the group's id, and they go with the group.
    let g = again.create_group("Pair").unwrap().groups[0].id.clone();
    let set = again.focus_set_plan(&keys, Some(&g)).unwrap().read();
    assert_eq!(set.project, g);
    again.delete_group(&g).unwrap();
}

/// 7b.21 review finding 2: a set of projects shows those still shown when one of them is hidden or
/// gone, and is refused only when none is.
#[test]
fn a_set_with_a_project_gone_shows_the_others() {
    let r = Root::new();
    let (a, b) = with_projects(&r);
    let mut state = r.open();
    let keys = vec![a.clone(), b.clone(), "E:/gone".to_owned()];
    let set = state.focus_set_plan(&keys, None).unwrap().read();
    assert_eq!(set.sessions.len(), 2);
    state.set_hidden(&b, true);
    let set = state.focus_set_plan(&keys, None).unwrap().read();
    assert_eq!(
        set.sessions
            .iter()
            .map(|s| s.project.clone())
            .collect::<Vec<_>>(),
        vec![a.clone()]
    );
    let one = set.sessions[0].summary.id.clone();
    assert!(
        state
            .place_set_session(&keys, None, &one, hive_core::layout::Cell { q: 3, r: 0 })
            .is_ok()
    );
    assert!(state.focus_set_plan(&["E:/gone".to_owned()], None).is_err());
}

/// 7b.21 review finding 3: a region dropped by losing its last cell to another, or deleted, takes
/// its pin, its fold and its Focus set's cells with it, so a new region given its id starts clean.
#[test]
fn a_dropped_region_leaves_nothing_under_its_id() {
    use hive_core::layout::Cell;
    let r = Root::new();
    let (a, _) = with_projects(&r);
    let mut state = r.open();
    state.create_region("One", &[Cell { q: 30, r: 0 }]).unwrap();
    let two = state
        .create_region("Two", &[Cell { q: 40, r: 0 }])
        .unwrap()
        .regions[1]
        .id
        .clone();
    state.set_pinned(&two, true);
    state.fold_group(&two, true).unwrap();
    state
        .focus_set_plan(std::slice::from_ref(&a), Some(&two))
        .unwrap();
    // One is repainted over Two's only cell: Two is dropped.
    let one = state.overview().regions[0].id.clone();
    let overview = state
        .update_region(
            &one,
            None,
            Some(&[Cell { q: 30, r: 0 }, Cell { q: 40, r: 0 }]),
        )
        .unwrap();
    assert_eq!(overview.regions.len(), 1);
    assert!(!overview.pinned.contains(&two) && !overview.folded.contains(&two));
    let again = state.create_region("New", &[Cell { q: 50, r: 0 }]).unwrap();
    let new = again
        .regions
        .iter()
        .find(|r| r.name == "New")
        .unwrap()
        .id
        .clone();
    assert_eq!(new, two, "the id comes back");
    assert!(
        !again.pinned.contains(&new) && !again.folded.contains(&new),
        "with nothing of the old one's"
    );
    // A set view left open on a group since gone keeps nothing under the dead id.
    let left = state
        .focus_set_plan(std::slice::from_ref(&a), Some("g9"))
        .unwrap()
        .read();
    assert!(left.project.starts_with("p:"), "{}", left.project);
    drop(state);
    let layout = fs::read_to_string(r.tmp.path().join("Hive/layout.json")).unwrap();
    assert!(
        !layout.contains(&format!("\"{two}\": {{")),
        "no Focus set cells under it: {layout}"
    );
}

/// 7b.21 re-review: a project hidden from a set keeps its sessions' cells there, so it comes back
/// to where the user put it.
#[test]
fn a_project_hidden_from_a_set_comes_back_to_its_cells() {
    use hive_core::layout::Cell;
    let r = Root::new();
    let (a, b) = with_projects(&r);
    let mut state = r.open();
    let keys = vec![a.clone(), b.clone()];
    let set = state.focus_set_plan(&keys, None).unwrap().read();
    let b_session = set
        .sessions
        .iter()
        .find(|s| s.project == b)
        .unwrap()
        .summary
        .id
        .clone();
    let to = Cell { q: 3, r: 0 };
    state
        .place_set_session(&keys, None, &b_session, to)
        .unwrap();
    state.set_hidden(&b, true);
    state.focus_set_plan(&keys, None).unwrap();
    state.set_hidden(&b, false);
    let back = state.focus_set_plan(&keys, None).unwrap().read();
    assert!(
        back.placement
            .cells
            .iter()
            .any(|c| c.session == b_session && c.cell == to),
        "{:?}",
        back.placement.cells
    );
}

/// 7b.42, item 17: the file pane's guard closes the CLI's own config file beside the Claude data
/// directory, for a project whose folder holds both (a home folder).
#[test]
fn the_file_pane_does_not_write_the_clis_config_file() {
    let r = Root::new();
    let home = r.tmp.path().to_string_lossy().into_owned();
    let mangled: String = home
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let dir = r.tmp.path().join("claude/projects").join(mangled);
    fs::create_dir_all(&dir).unwrap();
    let line = serde_json::json!({
        "type": "user", "uuid": "u", "parentUuid": null, "isSidechain": false, "cwd": home,
        "timestamp": "2026-11-05T00:00:00Z",
        "message": {"role": "user", "content": "hello"}
    });
    fs::write(
        dir.join("88888888-8888-4888-8888-888888888888.jsonl"),
        format!("{line}\n"),
    )
    .unwrap();
    // The config file, where and as `claude_paths` names it.
    let config = ClaudeRoot::at(r.tmp.path().join("claude"))
        .config_file()
        .unwrap();
    let config_name = config.file_name().unwrap().to_string_lossy().into_owned();
    fs::write(&config, "{}").unwrap();
    fs::write(r.tmp.path().join("notes.md"), "mine").unwrap();
    let state = r.open();
    let w = state.writable(&home).expect("a listed project's folder");
    assert!(w.to_recycle(std::slice::from_ref(&config_name)).is_err());
    assert!(w.rename(&config_name, "gone.json").is_err());
    assert!(w.to_recycle(&["claude".to_owned()]).is_err());
    assert_eq!(w.to_recycle(&["notes.md".to_owned()]).unwrap().len(), 1);
}

/// 7b.42, item 17: the editors' saves name a project's folder, which must be one Hive lists.
#[test]
fn an_editors_save_names_only_a_listed_projects_folder() {
    let r = Root::new();
    let (a, _) = with_projects(&r);
    let state = r.open();
    assert!(state.editors_folder(&a).is_ok());
    // Another spelling of it is the same folder.
    assert!(state.editors_folder(&a.to_uppercase()).is_ok());
    let elsewhere = r.tmp.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    let refused = state
        .editors_folder(&elsewhere.to_string_lossy())
        .unwrap_err();
    assert!(
        refused.contains("not the folder of a project Hive lists"),
        "{refused}"
    );
}

/// 7b.42 review finding 1: a project just added has no transcript, so the index does not list
/// it. The folder the user picked in the system's dialog is its project's for the editors.
#[test]
fn a_folder_the_user_picked_is_one_an_editors_save_may_name() {
    let r = Root::new();
    let fresh = r.tmp.path().join("fresh");
    fs::create_dir_all(&fresh).unwrap();
    let fresh = fresh.to_string_lossy().into_owned();
    let mut state = r.open();
    assert!(state.editors_folder(&fresh).is_err(), "not picked yet");
    state.picked_folder(&fresh);
    assert!(state.editors_folder(&fresh).is_ok());
    assert!(state.editors_folder(&fresh.to_uppercase()).is_ok());
    // Picking one folder opens no other.
    let other = r.tmp.path().join("other");
    fs::create_dir_all(&other).unwrap();
    assert!(state.editors_folder(&other.to_string_lossy()).is_err());
}
