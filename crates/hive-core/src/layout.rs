//! The layout file: where each project's tile sits on the honeycomb and which projects are
//! hidden. One versioned JSON file per machine (spec D13), in the directory the shell passes
//! (`%APPDATA%\Hive`); core never works that directory out itself.
//!
//! Loading never fails. A missing file is an empty layout. A file that cannot be read is moved
//! aside (`layout.json.bad-<seconds>`) and Hive starts empty, saying so. A file from a newer
//! Hive is read as far as it can be and never overwritten. Writes go to a temporary file that
//! then replaces the old one, so a crash mid-write leaves the old layout whole.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::claude_paths::ClaudeRoot;

/// The schema written today. Each older version gets a step in [`migrate`].
pub const LAYOUT_VERSION: u32 = 1;
const FILE: &str = "layout.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Layout {
    pub version: u32,
    /// By project key ([`crate::index::Project::key`]). Only projects that differ from the
    /// default (shown, not yet placed) are listed.
    #[serde(default)]
    pub projects: BTreeMap<String, ProjectLayout>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            version: LAYOUT_VERSION,
            projects: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectLayout {
    #[serde(default)]
    pub hidden: bool,
    /// The tile's cell in axial coordinates; `None` until the project is placed.
    #[serde(default)]
    pub cell: Option<Cell>,
}

/// A honeycomb cell in axial coordinates (pointy-top hexes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Cell {
    pub q: i32,
    pub r: i32,
}

pub struct LayoutStore {
    dir: PathBuf,
    layout: Layout,
    /// Why saving is refused, when it is.
    read_only: Option<String>,
}

/// A store and anything the user should be told about how its file was found.
pub struct Loaded {
    pub store: LayoutStore,
    pub notice: Option<String>,
}

impl LayoutStore {
    /// Loads `dir/layout.json`; see the module docs for what happens when it cannot be read.
    pub fn load(dir: &Path) -> Loaded {
        let path = dir.join(FILE);
        let store = |layout, read_only| LayoutStore {
            dir: dir.to_owned(),
            layout,
            read_only,
        };
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Loaded {
                    store: store(Layout::default(), None),
                    notice: None,
                };
            }
            Err(e) => {
                let why = format!(
                    "{} could not be read ({e}); changes will not be saved",
                    path.display()
                );
                return Loaded {
                    store: store(Layout::default(), Some(why.clone())),
                    notice: Some(why),
                };
            }
        };
        match migrate(&text) {
            Ok(layout) => Loaded {
                store: store(layout, None),
                notice: None,
            },
            Err(Unreadable::Newer(version, layout)) => {
                let why = format!(
                    "{} was written by a newer Hive (layout version {version}); changes will not be saved",
                    path.display()
                );
                Loaded {
                    store: store(layout, Some(why.clone())),
                    notice: Some(why),
                }
            }
            Err(Unreadable::Bad(error)) => {
                let seconds = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                let aside = dir.join(format!("{FILE}.bad-{seconds}"));
                let notice = match fs::rename(&path, &aside) {
                    Ok(()) => format!(
                        "{} could not be read ({error}); it was kept as {} and Hive started with an empty layout",
                        path.display(),
                        aside.display()
                    ),
                    Err(e) => {
                        let why = format!(
                            "{} could not be read ({error}) or moved aside ({e}); changes will not be saved",
                            path.display()
                        );
                        return Loaded {
                            store: store(Layout::default(), Some(why.clone())),
                            notice: Some(why),
                        };
                    }
                };
                Loaded {
                    store: store(Layout::default(), None),
                    notice: Some(notice),
                }
            }
        }
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// Why saving is refused, if it is.
    pub fn read_only(&self) -> Option<&str> {
        self.read_only.as_deref()
    }

    pub fn is_hidden(&self, project: &str) -> bool {
        self.layout.projects.get(project).is_some_and(|p| p.hidden)
    }

    /// Projects that are hidden, by key.
    pub fn hidden(&self) -> Vec<&str> {
        let hidden = self.layout.projects.iter().filter(|(_, p)| p.hidden);
        hidden.map(|(key, _)| key.as_str()).collect()
    }

    pub fn set_hidden(&mut self, project: &str, hidden: bool) {
        self.edit(project, |p| p.hidden = hidden);
    }

    pub fn set_cell(&mut self, project: &str, cell: Option<Cell>) {
        self.edit(project, |p| p.cell = cell);
    }

    fn edit(&mut self, project: &str, change: impl FnOnce(&mut ProjectLayout)) {
        let entry = self.layout.projects.entry(project.to_owned()).or_default();
        change(entry);
        if *entry == ProjectLayout::default() {
            self.layout.projects.remove(project);
        }
    }

    /// Writes the layout: to a temporary file, which then replaces `layout.json`.
    pub fn save(&self) -> io::Result<()> {
        if let Some(why) = &self.read_only {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, why.clone()));
        }
        if let Some(root) = ClaudeRoot::for_current_user()
            && inside(&self.dir, root.dir())
        {
            // Pillar 1: Hive never writes in the Claude data directory.
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{} is inside the Claude data directory", self.dir.display()),
            ));
        }
        fs::create_dir_all(&self.dir)?;
        let temp = self.dir.join(format!("{FILE}.tmp"));
        let mut text = serde_json::to_string_pretty(&self.layout).map_err(io::Error::other)?;
        text.push('\n');
        fs::write(&temp, text)?;
        fs::rename(&temp, self.dir.join(FILE))
    }
}

enum Unreadable {
    /// A version this Hive does not know, and what could be read of it.
    Newer(u32, Layout),
    Bad(String),
}

/// Reads any version of the file into today's [`Layout`].
fn migrate(text: &str) -> Result<Layout, Unreadable> {
    let value: Value = serde_json::from_str(text).map_err(|e| Unreadable::Bad(e.to_string()))?;
    let version = value
        .get("version")
        .and_then(Value::as_u64)
        .ok_or_else(|| Unreadable::Bad("no numeric `version`".into()))?;
    match version {
        1 => Layout::deserialize(&value).map_err(|e| Unreadable::Bad(e.to_string())),
        newer if newer > u64::from(LAYOUT_VERSION) => {
            let mut layout = Layout::deserialize(&value).unwrap_or_default();
            layout.version = LAYOUT_VERSION;
            Err(Unreadable::Newer(newer as u32, layout))
        }
        older => Err(Unreadable::Bad(format!("unknown layout version {older}"))),
    }
}

/// Whether `dir` is `root` or inside it, ignoring case (Windows paths are case-insensitive).
/// Both are resolved first, so another spelling of a place inside the root (`..`, a short
/// name, a link) is still inside it.
fn inside(dir: &Path, root: &Path) -> bool {
    let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    lower(&resolve(dir)).starts_with(lower(&resolve(root)))
}

/// `path` made absolute and walked one part at a time: wherever the path so far exists it is
/// replaced by what the file system says it is (links, short names, real case, and `..` as the
/// OS takes it: through a link on Unix, by spelling on Windows); while it does not exist yet,
/// `.` and `..` are folded by spelling. A missing folder's `..` can climb back into folders
/// that exist, so this is checked after every part, not once.
fn resolve(path: &Path) -> PathBuf {
    let absolute = match std::env::current_dir() {
        Ok(cwd) if path.is_relative() => cwd.join(path),
        _ => path.to_owned(),
    };
    let mut out = PathBuf::new();
    for part in absolute.components() {
        match part {
            // A drive prefix alone ("C:") would canonicalize to that drive's current folder.
            Component::Prefix(_) | Component::RootDir => out.push(part),
            Component::CurDir => {}
            // What is built so far is already resolved wherever it exists (a link replaced by
            // its target), so dropping its last part is the `..` the OS would take.
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(name) => {
                out.push(name);
                if let Ok(real) = fs::canonicalize(&out) {
                    out = real;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(q: i32, r: i32) -> Option<Cell> {
        Some(Cell { q, r })
    }

    #[test]
    fn a_missing_file_is_an_empty_layout_and_saves_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Hive");
        let Loaded { mut store, notice } = LayoutStore::load(&dir);
        assert_eq!((store.layout(), notice), (&Layout::default(), None));
        store.set_hidden("E:\\a", true);
        store.set_cell("E:\\b", cell(2, -1));
        store.save().unwrap();
        let text = fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(text.contains("\"version\": 1"), "{text}");
        let again = LayoutStore::load(&dir);
        assert_eq!(again.notice, None);
        assert_eq!(again.store.layout(), store.layout());
        assert!(again.store.is_hidden("E:\\a"));
        assert_eq!(again.store.hidden(), ["E:\\a"]);
        assert_eq!(again.store.layout().projects["E:\\b"].cell, cell(2, -1));
        assert!(!dir.join(format!("{FILE}.tmp")).exists());
    }

    #[test]
    fn a_project_back_at_the_default_leaves_the_file() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = LayoutStore::load(tmp.path()).store;
        store.set_hidden("p", true);
        store.set_cell("p", cell(0, 0));
        store.set_hidden("p", false);
        assert!(store.layout().projects.contains_key("p"));
        store.set_cell("p", None);
        assert!(store.layout().projects.is_empty());
    }

    #[test]
    fn an_unreadable_file_is_moved_aside() {
        for bad in [
            "{not json",
            r#"{"projects": {}}"#,
            r#"{"version": 0}"#,
            r#"{"version": 1, "projects": {"p": {"hidden": "yes"}}}"#,
        ] {
            let tmp = tempfile::tempdir().unwrap();
            fs::write(tmp.path().join(FILE), bad).unwrap();
            let Loaded { mut store, notice } = LayoutStore::load(tmp.path());
            assert!(
                notice.as_deref().is_some_and(|n| n.contains("kept as")),
                "{bad}: {notice:?}"
            );
            assert_eq!(store.layout(), &Layout::default());
            let aside: Vec<_> = fs::read_dir(tmp.path())
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            assert!(
                aside.iter().any(|n| n.starts_with("layout.json.bad-")),
                "{aside:?}"
            );
            assert_eq!(
                fs::read_to_string(
                    tmp.path().join(
                        aside
                            .iter()
                            .find(|n| n.starts_with("layout.json.bad-"))
                            .unwrap()
                    )
                )
                .unwrap(),
                bad
            );
            store.set_hidden("p", true);
            store.save().unwrap();
        }
    }

    #[test]
    fn a_newer_file_is_read_and_never_overwritten() {
        let tmp = tempfile::tempdir().unwrap();
        let newer = r#"{"version": 9, "projects": {"p": {"hidden": true, "regions": [1]}}, "future": true}"#;
        fs::write(tmp.path().join(FILE), newer).unwrap();
        let Loaded { mut store, notice } = LayoutStore::load(tmp.path());
        assert!(notice.unwrap().contains("newer Hive (layout version 9)"));
        assert!(store.is_hidden("p"), "what could be read is used");
        store.set_hidden("q", true);
        let error = store.save().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(store.read_only().is_some());
        assert_eq!(fs::read_to_string(tmp.path().join(FILE)).unwrap(), newer);
    }

    #[test]
    fn unknown_fields_in_a_current_file_are_ignored() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join(FILE), r#"{"version": 1, "extra": 1, "projects": {"p": {"cell": {"q": 1, "r": 2}, "note": "x"}}}"#).unwrap();
        let Loaded { store, notice } = LayoutStore::load(tmp.path());
        assert_eq!(notice, None);
        assert_eq!(store.layout().projects["p"].cell, cell(1, 2));
    }

    #[test]
    fn inside_compares_whole_components_ignoring_case() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Data-Root");
        fs::create_dir_all(&root).unwrap();
        assert!(inside(&root, &root));
        assert!(inside(&tmp.path().join("data-root").join("hive"), &root));
        assert!(!inside(&tmp.path().join("AppData").join("Hive"), &root));
        assert!(!inside(&tmp.path().join("Data-Root-other"), &root));
    }

    /// R2-4: on Unix the kernel resolves `link/..` through the link, so the guard must too.
    #[cfg(unix)]
    #[test]
    fn r2_4_dot_dot_after_a_link_goes_through_the_link() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root");
        fs::create_dir_all(root.join("inner")).unwrap();
        std::os::unix::fs::symlink(root.join("inner"), tmp.path().join("link")).unwrap();
        let through = tmp.path().join("link").join("..").join("hive");
        assert!(inside(&through, &root), "{}", through.display());
    }

    /// R3-1: a missing folder's `..` climbs back into folders that exist, and a link there is
    /// still resolved.
    #[cfg(unix)]
    #[test]
    fn r3_1_a_link_after_a_missing_folders_dot_dot_is_resolved() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root");
        fs::create_dir_all(root.join("inner")).unwrap();
        std::os::unix::fs::symlink(root.join("inner"), tmp.path().join("link")).unwrap();
        let into = tmp
            .path()
            .join("missing")
            .join("..")
            .join("link")
            .join("hive");
        assert!(inside(&into, &root), "{}", into.display());
        let up = tmp
            .path()
            .join("missing")
            .join("..")
            .join("link")
            .join("..")
            .join("hive");
        assert!(inside(&up, &root), "{}", up.display());
        let away = tmp.path().join("missing").join("..").join("other");
        assert!(!inside(&away, &root), "{}", away.display());
    }

    /// F9: another spelling of a place inside the root is still inside it.
    #[test]
    fn f9_inside_sees_through_other_spellings() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Data-Root");
        fs::create_dir_all(tmp.path().join("other")).unwrap();
        fs::create_dir_all(&root).unwrap();
        let via_parent = tmp
            .path()
            .join("other")
            .join("..")
            .join("Data-Root")
            .join("hive");
        assert!(inside(&via_parent, &root), "{}", via_parent.display());
        let via_dot = tmp.path().join(".").join("Data-Root");
        assert!(inside(&via_dot, &root), "{}", via_dot.display());
        let not_yet = tmp
            .path()
            .join("other")
            .join("..")
            .join("elsewhere")
            .join("..")
            .join("x");
        assert!(!inside(&not_yet, &root), "{}", not_yet.display());
    }

    #[test]
    fn saving_inside_the_claude_data_directory_is_refused() {
        let Some(root) = ClaudeRoot::for_current_user() else {
            return;
        };
        let dir = root.dir().join("hive-layout-must-not-exist");
        let mut store = LayoutStore::load(&dir).store;
        store.set_hidden("p", true);
        let error = store.save().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(
            !dir.exists(),
            "the refusal comes before anything is created"
        );
    }
}
