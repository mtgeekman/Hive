//! Chat sessions (7b.40, the wiki's `plans/plan-chat-sessions`): Claude sessions that belong to
//! no project, each started in one folder, by default `chat` in Hive's own folder. The user may
//! point chats at another folder that already exists; the folders chats used before stay listed,
//! so their sessions stay under Chat.
//!
//! A chat folder's sessions are a project to the index, so the CLI's data is read as for any
//! other; Hive keeps them out of the Hive view, the layout and Focus, shows them under the rail's
//! Chat entry, and refuses the file pane's writes and the git pane's acts in them.

use std::path::Path;

use crate::index::{Project, encode};
use crate::overview::same_path;

/// The default chat folder's name inside Hive's own folder.
pub const DEFAULT_FOLDER: &str = "chat";

/// The folder new chats start in, then the folders chats used before, newest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatFolders {
    folders: Vec<String>,
}

impl ChatFolders {
    /// `current` first; an earlier folder that is `current` again, or named twice, is listed once.
    pub fn new(current: &str, earlier: &[String]) -> Self {
        let mut folders = vec![current.to_owned()];
        for folder in earlier {
            if !folders.iter().any(|f| same_path(f) == same_path(folder)) {
                folders.push(folder.clone());
            }
        }
        Self { folders }
    }

    /// The folder new chats start in.
    pub fn current(&self) -> &str {
        &self.folders[0]
    }

    /// Every chat folder, the current one first.
    pub fn all(&self) -> &[String] {
        &self.folders
    }

    /// `path` is a chat folder, compared as Windows compares paths.
    pub fn is_folder(&self, path: &str) -> bool {
        self.folders.iter().any(|f| same_path(f) == same_path(path))
    }

    /// `project` is a chat folder's: by the path its sessions recorded, or, when none did (or one
    /// recorded it in another spelling), by the CLI's folder name, which [`encode`] makes from the
    /// path the CLI was started in.
    pub fn holds(&self, project: &Project) -> bool {
        project.path.as_deref().is_some_and(|p| self.is_folder(p))
            || self.folders.iter().any(|f| encode(f) == project.folder)
    }
}

/// The earlier folders once the user moves chats from `old` to `new`: `old` goes first, `new`
/// comes out, and the rest keep their order.
pub fn earlier_after(old: &str, new: &str, earlier: &[String]) -> Vec<String> {
    let mut kept = vec![old.to_owned()];
    for folder in earlier {
        if !kept.iter().any(|f| same_path(f) == same_path(folder)) {
            kept.push(folder.clone());
        }
    }
    kept.retain(|f| same_path(f) != same_path(new));
    kept
}

/// Why `folder` cannot be the chat folder, if it cannot: it must already exist (Hive makes no
/// folder outside its own), and may not be inside the Claude data directory (`claude_dir`) nor be
/// a listed project's folder, whose sessions would then show as chats. A folder chats used
/// (`chats`) holds chats, not a project, so chats may move back to it.
pub fn folder_problem(
    folder: &Path,
    claude_dir: &Path,
    projects: &[Project],
    chats: &ChatFolders,
) -> Option<String> {
    let shown = folder.display();
    if !folder.is_dir() {
        return Some(format!("{shown} is not a folder that exists"));
    }
    let text = folder.to_string_lossy();
    let claude = same_path(&claude_dir.to_string_lossy());
    let here = same_path(&text);
    if here == claude || here.starts_with(&format!("{claude}\\")) {
        return Some(format!("{shown} is inside Claude's data folder"));
    }
    let project = projects
        .iter()
        // One kept with no sessions (item 219) is a project too (7b.40 review finding 3).
        .filter(|p| !chats.holds(p))
        .filter_map(|p| p.path.as_deref())
        .any(|p| same_path(p) == here);
    project.then(|| format!("{shown} is a project's folder; chats need a folder of their own"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{Session, TitleFrom};
    use std::path::PathBuf;

    fn project(folder: &str, path: Option<&str>, sessions: usize) -> Project {
        Project {
            folder: folder.to_owned(),
            path: path.map(str::to_owned),
            sessions: (0..sessions)
                .map(|i| Session {
                    id: format!("s{i}"),
                    file: PathBuf::new(),
                    size: 0,
                    modified_ms: 0,
                    cwd: None,
                    started: None,
                    title: None,
                    title_from: TitleFrom::None,
                    last_prompt: None,
                    first_user: None,
                    engine: crate::index::Engine::Claude,
                })
                .collect(),
        }
    }

    #[test]
    fn current_first_and_each_folder_once() {
        let folders = ChatFolders::new(
            r"C:\Users\u\AppData\Roaming\Hive\chat",
            &[
                r"D:\notes".to_owned(),
                r"c:/users/u/appdata/roaming/hive/chat/".to_owned(),
                r"D:\Notes".to_owned(),
            ],
        );
        assert_eq!(folders.current(), r"C:\Users\u\AppData\Roaming\Hive\chat");
        assert_eq!(
            folders.all(),
            [r"C:\Users\u\AppData\Roaming\Hive\chat", r"D:\notes"]
        );
    }

    #[test]
    fn holds_a_project_by_its_path_or_its_folder_name() {
        let folders = ChatFolders::new(r"C:\Hive\chat", &[r"D:\old chats".to_owned()]);
        assert!(folders.holds(&project("C--Hive-chat", Some(r"c:\hive\chat"), 1)));
        // No session gave a path, or one gave another spelling: the CLI's folder name decides.
        assert!(folders.holds(&project("C--Hive-chat", None, 1)));
        assert!(folders.holds(&project("D--old-chats", Some(r"D:/old chats"), 1)));
        assert!(!folders.holds(&project("C--Hive-chat2", Some(r"C:\Hive\chat2"), 1)));
        assert!(!folders.holds(&project("E--dev-atlas", Some(r"E:\dev\atlas"), 1)));
    }

    #[test]
    fn earlier_folders_after_a_move() {
        let earlier = vec![r"D:\a".to_owned(), r"D:\b".to_owned()];
        assert_eq!(
            earlier_after(r"C:\now", r"D:\b", &earlier),
            [r"C:\now", r"D:\a"]
        );
        // Moving back to the folder chats left: it is current again, not earlier.
        assert_eq!(
            earlier_after(r"D:\a", r"C:\now", &[r"C:\now".to_owned()]),
            [r"D:\a"]
        );
    }

    #[test]
    fn a_chat_folder_must_exist_and_be_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let claude = dir.path().join("claude-data");
        let inside = claude.join("projects");
        std::fs::create_dir_all(&inside).unwrap();
        let mine = dir.path().join("chats");
        std::fs::create_dir(&mine).unwrap();
        let atlas = dir.path().join("atlas");
        std::fs::create_dir(&atlas).unwrap();
        let kept = dir.path().join("kept");
        std::fs::create_dir(&kept).unwrap();
        let projects = [
            project("atlas", Some(&atlas.to_string_lossy()), 2),
            // A project with no sessions left, kept for its notes or a pin (item 219): still a
            // project, so its folder is no chat folder (7b.40 review finding 3).
            project("kept", Some(&kept.to_string_lossy()), 0),
        ];
        let none = ChatFolders::new(r"Z:\elsewhere", &[]);
        assert_eq!(folder_problem(&mine, &claude, &projects, &none), None);
        let listed = folder_problem(&kept, &claude, &projects, &none).unwrap();
        assert!(listed.contains("is a project's folder"), "{listed}");
        let missing = folder_problem(&dir.path().join("nope"), &claude, &projects, &none).unwrap();
        assert!(
            missing.ends_with("is not a folder that exists"),
            "{missing}"
        );
        let data = folder_problem(&inside, &claude, &projects, &none).unwrap();
        assert!(data.ends_with("is inside Claude's data folder"), "{data}");
        let taken = folder_problem(&atlas, &claude, &projects, &none).unwrap();
        assert!(taken.contains("is a project's folder"), "{taken}");
        // A folder chats used holds chats: they may move back to it.
        let used = ChatFolders::new(r"Z:\elsewhere", &[atlas.to_string_lossy().into_owned()]);
        assert_eq!(folder_problem(&atlas, &claude, &projects, &used), None);
    }
}
