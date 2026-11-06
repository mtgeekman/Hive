//! Phase 7b.22 in core: each test names the item it pins.

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::live::Live;
use hive_core::overview::Overview;
use hive_core::state::State;

struct Root {
    tmp: tempfile::TempDir,
}

const KEY: &str = "E:\\p";
const OTHER: &str = "E:\\q";
const ONE: &str = "11111111-1111-4111-8111-111111111111";
const TWO: &str = "22222222-2222-4222-8222-222222222222";

impl Root {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("claude").join("projects")).unwrap();
        fs::create_dir_all(tmp.path().join("Hive")).unwrap();
        let root = Self { tmp };
        root.session("E--p", "E:\\\\p", ONE);
        root.session("E--q", "E:\\\\q", TWO);
        root
    }

    fn session(&self, folder: &str, cwd_json: &str, id: &str) {
        let project = self.tmp.path().join("claude/projects").join(folder);
        fs::create_dir_all(&project).unwrap();
        let line = format!(
            "{{\"type\":\"user\",\"uuid\":\"u\",\"parentUuid\":null,\"isSidechain\":false,\"cwd\":\"{cwd_json}\",\"message\":{{\"role\":\"user\",\"content\":\"hello\"}}}}\n"
        );
        fs::write(project.join(format!("{id}.jsonl")), line).unwrap();
    }

    fn open(&self) -> State {
        let mut state = State::open(
            ClaudeRoot::at(self.tmp.path().join("claude")),
            &self.tmp.path().join("Hive"),
        );
        state.set_live(Live::Listed(Vec::new()));
        state
    }

    /// Both projects' only sessions go, as the shell's move to the Recycle Bin leaves them.
    fn delete_all(&self, state: &mut State) -> Overview {
        fs::remove_file(
            self.tmp
                .path()
                .join(format!("claude/projects/E--p/{ONE}.jsonl")),
        )
        .unwrap();
        fs::remove_file(
            self.tmp
                .path()
                .join(format!("claude/projects/E--q/{TWO}.jsonl")),
        )
        .unwrap();
        state.sessions_moved(OTHER, &[TWO.to_owned()]);
        state.sessions_moved(KEY, &[ONE.to_owned()])
    }
}

fn tile_keys(overview: &Overview) -> Vec<&str> {
    overview.tiles.iter().map(|t| t.key.as_str()).collect()
}

/// Item 219: a project never touched goes with its last session, as before.
#[test]
fn an_untouched_project_goes_with_its_last_session() {
    let r = Root::new();
    let mut state = r.open();
    let overview = r.delete_all(&mut state);
    assert!(
        tile_keys(&overview).is_empty(),
        "{:?}",
        tile_keys(&overview)
    );
}

/// Item 219: a name the user gave keeps the tile, empty, at its cell, with its path for New session.
#[test]
fn a_named_project_keeps_its_tile_with_no_sessions() {
    let r = Root::new();
    let mut state = r.open();
    let before = state.set_alias(KEY, Some("Mine")).unwrap();
    let cell = before.tiles.iter().find(|t| t.key == KEY).unwrap().cell;
    let overview = r.delete_all(&mut state);
    assert_eq!(tile_keys(&overview), [KEY], "the untouched one goes");
    let tile = &overview.tiles[0];
    assert_eq!(tile.name, "Mine");
    assert_eq!(tile.path.as_deref(), Some(KEY));
    assert_eq!(tile.cell, cell);
    assert!(tile.sessions.is_empty());
    drop(state);
    let again = r.open();
    assert_eq!(tile_keys(&again.overview()), [KEY], "kept across a restart");
}

/// Item 219: each other way of touching a project keeps it too.
#[test]
fn a_pin_a_group_a_sub_project_or_notes_keep_a_tile() {
    for how in ["pin", "group", "parent", "child", "notes", "region"] {
        let r = Root::new();
        let mut state = r.open();
        match how {
            "pin" => {
                state.set_pinned(KEY, true);
            }
            "group" => {
                let groups = state.create_group("Work").unwrap().groups;
                state.set_group(KEY, Some(&groups[0].id)).unwrap();
            }
            "parent" => {
                state.set_parent(KEY, Some(OTHER)).unwrap();
            }
            "child" => {
                state.set_parent(OTHER, Some(KEY)).unwrap();
            }
            "notes" => {
                state.set_notes(KEY, "Where it stands.".into(), "").unwrap();
            }
            "region" => {
                let cell = state
                    .overview()
                    .tiles
                    .iter()
                    .find(|t| t.key == KEY)
                    .unwrap()
                    .cell;
                state.create_region("Area", &[cell]).unwrap();
            }
            _ => unreachable!(),
        }
        let overview = r.delete_all(&mut state);
        let keys = tile_keys(&overview);
        assert!(keys.contains(&KEY), "{how}: {keys:?}");
    }
}

/// Item 219: a kept tile goes once the last thing that kept it does.
#[test]
fn an_empty_tile_goes_when_its_name_is_taken_away() {
    let r = Root::new();
    let mut state = r.open();
    state.set_alias(KEY, Some("Mine")).unwrap();
    r.delete_all(&mut state);
    let overview = state.set_alias(KEY, None).unwrap();
    assert!(
        tile_keys(&overview).is_empty(),
        "{:?}",
        tile_keys(&overview)
    );
}

/// Item 219: a session that comes back lands in the kept project, not beside it.
#[test]
fn a_new_session_joins_the_kept_tile() {
    let r = Root::new();
    let mut state = r.open();
    state.set_alias(KEY, Some("Mine")).unwrap();
    r.delete_all(&mut state);
    r.session("E--p", "E:\\\\p", TWO);
    let overview = state.rescan().unwrap();
    let mine: Vec<_> = overview.tiles.iter().filter(|t| t.key == KEY).collect();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].sessions.len(), 1);
}
