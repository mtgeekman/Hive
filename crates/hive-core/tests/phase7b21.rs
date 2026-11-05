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
