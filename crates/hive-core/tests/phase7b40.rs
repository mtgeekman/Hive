//! Phase 7b.40 in core: chat sessions, which belong to no project.

use std::fs;
use std::path::{Path, PathBuf};

use hive_core::claude_paths::ClaudeRoot;
use hive_core::state::State;
use serde_json::json;

const ONE: &str = "11111111-1111-4111-8111-111111111111";
const TWO: &str = "22222222-2222-4222-8222-222222222222";

struct Root {
    tmp: tempfile::TempDir,
}

impl Root {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("claude").join("projects")).unwrap();
        fs::create_dir_all(tmp.path().join("Hive")).unwrap();
        Self { tmp }
    }

    fn hive(&self) -> PathBuf {
        self.tmp.path().join("Hive")
    }

    /// The default chat folder.
    fn chat(&self) -> String {
        self.hive().join("chat").to_string_lossy().into_owned()
    }

    /// A folder of the test's own, made.
    fn folder(&self, name: &str) -> String {
        let folder = self.tmp.path().join(name);
        fs::create_dir_all(&folder).unwrap();
        folder.to_string_lossy().into_owned()
    }

    /// A session the CLI ran in `cwd`.
    fn session(&self, cwd: &str, id: &str) {
        let project = self
            .tmp
            .path()
            .join("claude/projects")
            .join(hive_core::index::encode(cwd));
        fs::create_dir_all(&project).unwrap();
        let line = json!({
            "type": "user", "uuid": "u", "parentUuid": null, "isSidechain": false, "cwd": cwd,
            "message": {"role": "user", "content": "hello"},
        });
        fs::write(project.join(format!("{id}.jsonl")), format!("{line}\n")).unwrap();
    }

    fn open(&self) -> State {
        State::open(ClaudeRoot::at(self.tmp.path().join("claude")), &self.hive())
    }
}

fn tiles(state: &State) -> Vec<String> {
    state.overview().tiles.into_iter().map(|t| t.key).collect()
}

fn chat_keys(state: &State) -> Vec<String> {
    let chat = state.overview().chat;
    chat.folders.into_iter().map(|f| f.key).collect()
}

#[test]
fn a_chat_is_listed_under_chat_and_gets_no_cell() {
    let root = Root::new();
    let atlas = root.folder("atlas");
    root.session(&atlas, ONE);
    root.session(&root.chat(), TWO);
    let state = root.open();
    assert_eq!(tiles(&state), std::slice::from_ref(&atlas));
    assert_eq!(chat_keys(&state), [root.chat()]);
    assert_eq!(state.overview().chat.folder, root.chat());
    let layout = fs::read_to_string(root.hive().join("layout.json")).unwrap();
    assert!(layout.contains("atlas"), "{layout}");
    assert!(
        !layout.contains("chat"),
        "a chat folder took a cell: {layout}"
    );
}

#[test]
fn the_default_chat_folder_is_made_when_a_chat_starts() {
    let root = Root::new();
    let state = root.open();
    assert!(!Path::new(&root.chat()).exists());
    assert_eq!(state.chat_folder_ready().unwrap(), root.chat());
    assert!(Path::new(&root.chat()).is_dir());
}

#[test]
fn a_session_in_a_chat_folder_is_a_chat() {
    let root = Root::new();
    let atlas = root.folder("atlas");
    let earlier = root.folder("earlier");
    let mut state = root.open();
    state.set_chat_folder(Some(earlier.clone())).unwrap();
    root.session(&earlier, ONE);
    state.set_chat_folder(None).unwrap();
    // Chats may move back to a folder they used, which holds their sessions now.
    state.set_chat_folder(Some(earlier.clone())).unwrap();
    state.set_chat_folder(None).unwrap();
    assert!(!state.chat_at(&atlas).unwrap());
    // The current one, the default, is made for the chat to start in.
    assert!(state.chat_at(&root.chat()).unwrap());
    assert!(Path::new(&root.chat()).is_dir());
    // An earlier one is a chat too; it is the user's, never made.
    fs::remove_dir(&earlier).unwrap();
    assert!(state.chat_at(&earlier).unwrap());
    assert!(!Path::new(&earlier).exists());
}

#[test]
fn the_file_and_git_panes_refuse_a_chat_folder() {
    let root = Root::new();
    let atlas = root.folder("atlas");
    root.session(&atlas, ONE);
    fs::create_dir_all(root.chat()).unwrap();
    root.session(&root.chat(), TWO);
    let state = root.open();
    assert!(state.writable(&atlas).is_ok());
    assert!(state.git_folder(&atlas).is_ok());
    let file = state.writable(&root.chat()).map(|_| ()).unwrap_err();
    assert!(
        file.ends_with("is a chat folder, not a project's"),
        "{file}"
    );
    let git = state.git_folder(&root.chat()).map(|_| ()).unwrap_err();
    assert!(git.ends_with("is a chat folder, not a project's"), "{git}");
}

#[test]
fn moving_chats_keeps_the_earlier_folder_listed() {
    let root = Root::new();
    root.session(&root.chat(), ONE);
    let mine = root.folder("my chats");
    let mut state = root.open();
    let overview = state.set_chat_folder(Some(mine.clone())).unwrap();
    assert_eq!(overview.chat.folder, mine);
    // The old folder's chat is still a chat, not a project.
    assert_eq!(chat_keys(&state), [root.chat()]);
    assert!(tiles(&state).is_empty());
    let settings = state.settings();
    assert_eq!(settings.chat_folder.as_deref(), Some(mine.as_str()));
    assert_eq!(settings.chat_folders_before, [root.chat()]);
    // Kept across a restart.
    let again = root.open();
    assert_eq!(again.overview().chat.folder, mine);
    assert_eq!(chat_keys(&again), [root.chat()]);
    // Back to the default: it is current again, and the folder of the user's is the earlier one.
    let back = state.set_chat_folder(None).unwrap();
    assert_eq!(back.chat.folder, root.chat());
    assert_eq!(state.settings().chat_folders_before, [mine]);
}

#[test]
fn a_chat_folder_must_exist_and_hold_no_project() {
    let root = Root::new();
    let atlas = root.folder("atlas");
    root.session(&atlas, ONE);
    let mut state = root.open();
    let gone = root.tmp.path().join("gone").to_string_lossy().into_owned();
    let missing = state.set_chat_folder(Some(gone)).unwrap_err();
    assert!(
        missing.ends_with("is not a folder that exists"),
        "{missing}"
    );
    let taken = state.set_chat_folder(Some(atlas)).unwrap_err();
    assert!(taken.contains("is a project's folder"), "{taken}");
    assert_eq!(state.settings().chat_folder, None);
    // A folder of the user's that is gone by the time a chat starts is refused, never made.
    let mine = root.folder("mine");
    state.set_chat_folder(Some(mine.clone())).unwrap();
    fs::remove_dir(&mine).unwrap();
    let start = state.chat_folder_ready().unwrap_err();
    assert!(start.contains("is gone"), "{start}");
    assert!(!Path::new(&mine).exists());
}
