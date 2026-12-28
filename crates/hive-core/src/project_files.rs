//! The file browser's reads (item 154): one folder of a project at a time, as the user opens it, so
//! a large project costs nothing until it is looked through, and one file whole, up to
//! [`FILE_SHOWN_MAX`]. Hive only reads here, and only inside the project's folder: a path is
//! relative, with no `..`, and must still be inside once its links are resolved; a link or junction
//! in a listing is named as one and not followed. What `.gitignore` names is left out, and `.git`.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use ignore::WalkBuilder;
use serde::Serialize;
use ts_rs::TS;

/// The most entries one folder lists; more says so. A folder past this is no folder to look
/// through by hand, and the panel draws every row.
pub const ENTRIES_MAX: usize = 5_000;
/// The most of a file the sheet is given, in bytes.
pub const FILE_SHOWN_MAX: u64 = 2 << 20;
/// How much of a file's start decides whether it is text.
pub(crate) const SNIFF: usize = 8 << 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum EntryKind {
    Folder,
    File,
    /// A symbolic link or junction: shown, never followed.
    Link,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FolderEntry {
    pub name: String,
    pub kind: EntryKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FolderList {
    /// Folders first, then files, each by name without regard to case.
    pub entries: Vec<FolderEntry>,
    /// The folder holds more than [`ENTRIES_MAX`].
    pub cut: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FileShown {
    /// The file's text from its start; empty when it is not text.
    pub text: String,
    /// The file's whole length in bytes; more than `text` holds when it was cut.
    #[ts(type = "number")]
    pub full_len: u64,
    /// It holds a NUL early on, so it is not shown as text.
    pub binary: bool,
    /// What was read, which an edit's Save hands back (item 220): only for a text file read whole,
    /// the only kind the pane edits.
    pub version: Option<String>,
}

/// `relative` under `root`, refused when it is not inside it: a part that is not a plain name, or
/// a link on the way that leads out. `root` is the project's folder.
fn inside(root: &Path, relative: &str) -> io::Result<PathBuf> {
    let denied = || {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            "that is outside the project's folder",
        )
    };
    let parts = Path::new(relative);
    if !parts
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(denied());
    }
    let path = root.join(parts);
    if !path.canonicalize()?.starts_with(root.canonicalize()?) {
        return Err(denied());
    }
    Ok(path)
}

/// One folder's entries; `relative` is empty for the project's folder itself.
pub fn list_folder(root: &Path, relative: &str) -> io::Result<FolderList> {
    let folder = inside(root, relative)?;
    let mut walk = WalkBuilder::new(&folder);
    walk.max_depth(Some(1))
        .hidden(false)
        .follow_links(false)
        .ignore(false)
        .require_git(false);
    let mut entries = Vec::new();
    let mut cut = false;
    // An entry that cannot be read (taken away as it was listed, or no access) is left out.
    for found in walk.build().flatten() {
        if found.depth() == 0 {
            continue;
        }
        let Some(kind) = found.file_type() else {
            continue;
        };
        let name = found.file_name().to_string_lossy().into_owned();
        if name == ".git" {
            continue;
        }
        if entries.len() == ENTRIES_MAX {
            cut = true;
            break;
        }
        let kind = if kind.is_symlink() {
            EntryKind::Link
        } else if kind.is_dir() {
            EntryKind::Folder
        } else {
            EntryKind::File
        };
        entries.push(FolderEntry { name, kind });
    }
    entries.sort_by_cached_key(|e| (e.kind != EntryKind::Folder, e.name.to_lowercase()));
    Ok(FolderList { entries, cut })
}

/// The whole path of `relative` under `root`, a file or folder that is there, for Explorer (item
/// 182); the project's own folder for an empty `relative`. Refused as [`read_file`] refuses.
pub fn whole_path(root: &Path, relative: &str) -> io::Result<PathBuf> {
    if relative.is_empty() {
        // `join("")` would end it in a separator, which Explorer's quoting reads as an escape.
        std::fs::metadata(root)?;
        return Ok(root.to_path_buf());
    }
    let path = inside(root, relative)?;
    std::fs::symlink_metadata(&path)?;
    Ok(path)
}

/// One file's start, up to [`FILE_SHOWN_MAX`].
pub fn read_file(root: &Path, relative: &str) -> io::Result<FileShown> {
    if relative.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "that is a folder",
        ));
    }
    let file = File::open(inside(root, relative)?)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "that is not a file",
        ));
    }
    let mut bytes = Vec::new();
    file.take(FILE_SHOWN_MAX).read_to_end(&mut bytes)?;
    Ok(shown(bytes, meta.len()))
}

pub(crate) fn shown(bytes: Vec<u8>, full_len: u64) -> FileShown {
    let binary = bytes[..bytes.len().min(SNIFF)].contains(&0);
    let whole = full_len == bytes.len() as u64;
    // Only text that reads as UTF-8 is edited: other bytes would come back from the box as U+FFFD
    // (review finding 4).
    let utf8 = std::str::from_utf8(&bytes).is_ok();
    let version = (whole && !binary && utf8).then(|| crate::claude_md::version_of(&bytes));
    FileShown {
        text: if binary {
            String::new()
        } else {
            String::from_utf8_lossy(&bytes).into_owned()
        },
        full_len,
        binary,
        version,
    }
}

/// Where the file pane may write on the user's own act (item 220, pillar 1 amendment 2026-11-05):
/// inside a project's folder, links resolved, and never inside the Claude data directory. Made by
/// [`crate::state::State::writable`], which knows the project's folder is one.
pub struct Writable {
    root: PathBuf,
    /// The places Hive never writes: the Claude data directory, and what `closing` adds (Codex's
    /// folder, the CLI's own config file). A project's folder may hold them (the home folder as
    /// a project), so each path written is checked against them, in lowercase, since Windows
    /// reads a path in any case (7b.42).
    closed: Vec<PathBuf>,
}

/// `place` as paths are compared with it: resolved when it is there, and as its folder resolves
/// with its own name after it, which is what a link standing at the place is called. Lowercase.
fn closed_forms(place: &Path) -> Vec<PathBuf> {
    let spelled = place
        .parent()
        .zip(place.file_name())
        .and_then(|(folder, name)| Some(folder.canonicalize().ok()?.join(name)));
    [place.canonicalize().ok(), spelled]
        .into_iter()
        .flatten()
        .map(|p| lower(&p))
        .collect()
}

fn lower(path: &Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().to_lowercase())
}

fn refused(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, why.to_owned())
}

/// A file or folder name the user typed: one part, none of Windows's forbidden characters, and not
/// ending in a dot or a space, which Windows drops.
fn plain_name(name: &str) -> io::Result<&str> {
    let bad = name.is_empty()
        || name == "."
        || name == ".."
        || name.ends_with(['.', ' '])
        || name.chars().any(|c| {
            c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        });
    if bad {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("\"{name}\" is not a name a file or folder can have"),
        ));
    }
    Ok(name)
}

impl Writable {
    /// `root`, a project's folder, with `data`, the Claude data directory.
    pub fn new(root: &Path, data: &Path) -> io::Result<Self> {
        Ok(Self {
            root: root.canonicalize()?,
            closed: closed_forms(data),
        })
    }

    /// With `places` closed as the Claude data directory is: Codex's folder and the CLI's own
    /// config file, which pillar 1 names beside it.
    pub fn closing(mut self, places: &[&Path]) -> Self {
        for place in places {
            self.closed.extend(closed_forms(place));
        }
        self
    }

    /// `path`, refused when it is a place Hive never writes or inside one.
    fn not_data(&self, path: PathBuf) -> io::Result<PathBuf> {
        let asked = lower(&path);
        if self.closed.iter().any(|place| asked.starts_with(place)) {
            return Err(refused(
                "that is data Hive does not write (Claude's, Codex's, Antigravity's or Hive's own)",
            ));
        }
        Ok(path)
    }

    /// A folder inside the project, resolved; empty for the project's folder.
    fn folder(&self, relative: &str) -> io::Result<PathBuf> {
        let path = if relative.is_empty() {
            self.root.clone()
        } else {
            inside(&self.root, relative)?.canonicalize()?
        };
        if !path.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "that is not a folder",
            ));
        }
        self.not_data(path)
    }

    /// An entry inside the project, its folder resolved and the entry itself not followed, so a
    /// link is renamed, moved or deleted as itself.
    fn entry(&self, relative: &str) -> io::Result<PathBuf> {
        let path = Path::new(relative);
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            return Err(refused("that is the project's folder itself"));
        };
        let folder = self.folder(&parent.to_string_lossy())?;
        let entry = folder.join(name);
        // A link is checked where it stands, since it is acted on as itself; anything else by
        // what it resolves to, so a short name of a closed place is that place (7b.42).
        let checked = if std::fs::symlink_metadata(&entry)?.file_type().is_symlink() {
            entry.clone()
        } else {
            entry.canonicalize()?
        };
        self.not_data(checked.clone())?;
        // Nor a folder holding one, moved, renamed or recycled with it inside (7b.46 re-review:
        // `target` holding a portable Hive's folder).
        let asked = lower(&checked);
        if self.closed.iter().any(|place| place.starts_with(&asked)) {
            return Err(refused(
                "that folder holds data Hive does not write (Claude's, Codex's or Hive's own)",
            ));
        }
        Ok(entry)
    }

    /// `relative` as the project's own path for the UI, with `/` between its parts.
    fn relative(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/")
    }

    /// Makes folder `name` in `parent` (empty for the project's folder); refused when it is there.
    pub fn make_folder(&self, parent: &str, name: &str) -> io::Result<String> {
        // What it makes is checked too: a closed place not made yet stays unmade (7b.46).
        let path = self.not_data(self.folder(parent)?.join(plain_name(name)?))?;
        std::fs::create_dir(&path)?;
        Ok(self.relative(&path))
    }

    /// Renames `relative` to `name` in its own folder; refused when that name is taken.
    pub fn rename(&self, relative: &str, name: &str) -> io::Result<String> {
        let from = self.entry(relative)?;
        let to = self.not_data(from.with_file_name(plain_name(name)?))?;
        // Taken when another entry in the folder has the name, in any case: compared by name, so a
        // change of case to the entry's own name goes through (review finding 9), a name another
        // entry has where both cases can be (re-review 3) is refused, and no link is followed to
        // decide, which let a link be renamed onto its own target (third round).
        let names: Vec<std::ffi::OsString> =
            std::fs::read_dir(from.parent().expect("an entry has a folder"))?
                .filter_map(|e| e.ok().map(|e| e.file_name()))
                .collect();
        if taken(&names, from.file_name().expect("an entry has a name"), name) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "something of that name is there already",
            ));
        }
        std::fs::rename(&from, &to)?;
        Ok(self.relative(&to))
    }

    /// Moves `relative` into folder `into` (empty for the project's folder), keeping its name;
    /// refused when the name is taken there, or for a folder into itself or below it.
    pub fn move_into(&self, relative: &str, into: &str) -> io::Result<String> {
        let from = self.entry(relative)?;
        let folder = self.folder(into)?;
        if folder.starts_with(&from) {
            return Err(refused("a folder cannot go inside itself"));
        }
        let to = self.not_data(folder.join(from.file_name().expect("an entry has a name")))?;
        no_entry_at(&to)?;
        std::fs::rename(&from, &to)?;
        Ok(self.relative(&to))
    }

    /// The paths of `relatives`, each checked, for the shell to move to the Recycle Bin.
    pub fn to_recycle(&self, relatives: &[String]) -> io::Result<Vec<PathBuf>> {
        relatives.iter().map(|r| self.entry(r)).collect()
    }

    /// Writes `text` over the text file `relative`, read at `version`; refused when the file
    /// changed since, is not text, or is past what the pane reads whole. Replaced in place, so
    /// nothing else in its folder is written.
    pub fn save(&self, relative: &str, text: &str, version: &str) -> io::Result<FileShown> {
        let path = self.not_data(inside(&self.root, relative)?.canonicalize()?)?;
        // By its size first, before it is read whole (review: the guard below never fired).
        if std::fs::metadata(&path)?.len() > FILE_SHOWN_MAX {
            return Err(refused("that file is too large to edit here"));
        }
        let now = std::fs::read(&path)?;
        let read = shown(now, std::fs::metadata(&path)?.len());
        match &read.version {
            None if read.binary => {
                return Err(refused("that file is not text, so it is not edited here"));
            }
            None => {
                return Err(refused(
                    "that file is not UTF-8 text, so it is not edited here",
                ));
            }
            Some(v) if v != version => {
                return Err(refused(
                    "this file changed on disk since Hive read it, so nothing was saved",
                ));
            }
            Some(_) => {}
        }
        std::fs::write(&path, text.as_bytes())?;
        let bytes = text.as_bytes().to_vec();
        let len = bytes.len() as u64;
        Ok(shown(bytes, len))
    }
}

/// Whether `name` is taken in a folder holding `names` by an entry other than `mine`: one whose name
/// is the same without regard to case.
fn taken(names: &[std::ffi::OsString], mine: &std::ffi::OsStr, name: &str) -> bool {
    let wanted = name.to_lowercase();
    names
        .iter()
        .any(|n| n.as_os_str() != mine && n.to_string_lossy().to_lowercase() == wanted)
}

/// Refused when something is at `path` already, a link included.
fn no_entry_at(path: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "something of that name is there already",
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    /// Item 182: Explorer is handed only what is inside the project and there.
    #[test]
    fn a_whole_path_is_inside_the_project_and_there() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir(tmp.path().join("src")).unwrap();
        fs::write(tmp.path().join("src").join("a.rs"), "").unwrap();
        assert_eq!(
            super::whole_path(tmp.path(), "src/a.rs").unwrap(),
            tmp.path().join("src").join("a.rs")
        );
        // Its own folder as written, with no separator at its end (review 5).
        let own = super::whole_path(tmp.path(), "").unwrap();
        assert_eq!(own.to_string_lossy(), tmp.path().to_string_lossy());
        for outside in ["../x", "..", "src/../../x", "C:\\Windows"] {
            assert!(super::whole_path(tmp.path(), outside).is_err(), "{outside}");
        }
        assert!(super::whole_path(tmp.path(), "src/gone.rs").is_err());
    }
    use std::process::Command;

    use super::*;

    fn names(list: &FolderList) -> Vec<&str> {
        list.entries.iter().map(|e| e.name.as_str()).collect()
    }

    fn project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("src/deep")).unwrap();
        fs::create_dir_all(root.join("target/debug")).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".gitignore"), "target/\n*.log\n").unwrap();
        fs::write(root.join("README.md"), "hello").unwrap();
        fs::write(root.join("a.log"), "noise").unwrap();
        fs::write(root.join(".env.example"), "A=1").unwrap();
        fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
        fs::write(root.join("src/b.log"), "noise").unwrap();
        fs::write(root.join("src/deep/z.txt"), "z").unwrap();
        dir
    }

    /// A link to `target` at `link`, as a symbolic link or, on Windows where that needs a
    /// privilege, a junction; `false` when this machine can make neither.
    fn link_folder(target: &Path, link: &Path) -> bool {
        let junction = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output();
        if junction.is_ok_and(|o| o.status.success()) {
            return true;
        }
        let symlink = Command::new("ln").arg("-s").arg(target).arg(link).output();
        symlink.is_ok_and(|o| o.status.success())
    }

    #[test]
    fn a_folder_lists_its_own_entries_folders_first_without_what_is_ignored() {
        let dir = project();
        let list = list_folder(dir.path(), "").unwrap();
        assert_eq!(
            names(&list),
            ["src", ".env.example", ".gitignore", "README.md"]
        );
        assert_eq!(list.entries[0].kind, EntryKind::Folder);
        assert_eq!(list.entries[3].kind, EntryKind::File);
        assert!(!list.cut);
    }

    #[test]
    fn a_subfolder_lists_alone_and_the_project_gitignore_still_holds() {
        let dir = project();
        let list = list_folder(dir.path(), "src").unwrap();
        assert_eq!(names(&list), ["deep", "main.rs"]);
    }

    #[test]
    fn a_gitignore_in_a_subfolder_holds_there() {
        let dir = project();
        fs::write(dir.path().join("src/.gitignore"), "main.rs\n").unwrap();
        assert_eq!(
            names(&list_folder(dir.path(), "src").unwrap()),
            ["deep", ".gitignore"]
        );
    }

    #[test]
    fn a_folder_past_the_limit_says_so() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..=ENTRIES_MAX {
            File::create(dir.path().join(format!("{i}.txt"))).unwrap();
        }
        let list = list_folder(dir.path(), "").unwrap();
        assert_eq!(list.entries.len(), ENTRIES_MAX);
        assert!(list.cut);
    }

    #[test]
    fn a_path_outside_the_folder_is_refused() {
        let dir = project();
        let outer = dir.path().join("src");
        for bad in ["..", "../README.md", "deep/../.."] {
            assert_eq!(
                read_file(&outer, bad).unwrap_err().kind(),
                io::ErrorKind::PermissionDenied,
                "{bad}"
            );
        }
        let absolute = dir.path().join("README.md");
        assert_eq!(
            read_file(&outer, &absolute.to_string_lossy())
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied
        );
    }

    #[test]
    fn a_link_out_of_the_folder_is_named_and_not_followed() {
        let dir = project();
        let elsewhere = tempfile::tempdir().unwrap();
        fs::write(elsewhere.path().join("secret.txt"), "secret").unwrap();
        if !link_folder(elsewhere.path(), &dir.path().join("out")) {
            return;
        }
        let list = list_folder(dir.path(), "").unwrap();
        let out = list.entries.iter().find(|e| e.name == "out").unwrap();
        assert_eq!(out.kind, EntryKind::Link);
        assert_eq!(
            list_folder(dir.path(), "out").unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            read_file(dir.path(), "out/secret.txt").unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
    }

    #[test]
    fn a_file_reads_whole_and_a_large_one_says_how_long_it_is() {
        let dir = project();
        let shown = read_file(dir.path(), "src/main.rs").unwrap();
        assert_eq!(shown.text, "fn main() {}");
        assert_eq!(shown.full_len, 12);
        assert!(!shown.binary);
        fs::write(
            dir.path().join("big.txt"),
            vec![b'x'; FILE_SHOWN_MAX as usize + 9],
        )
        .unwrap();
        let big = read_file(dir.path(), "big.txt").unwrap();
        assert_eq!(big.text.len() as u64, FILE_SHOWN_MAX);
        assert_eq!(big.full_len, FILE_SHOWN_MAX + 9);
    }

    #[test]
    fn a_binary_file_shows_no_text_and_a_folder_is_no_file() {
        let dir = project();
        fs::write(dir.path().join("b.bin"), [b'M', b'Z', 0, 1, 2]).unwrap();
        let shown = read_file(dir.path(), "b.bin").unwrap();
        assert!(shown.binary);
        assert_eq!(shown.text, "");
        assert!(read_file(dir.path(), "").is_err());
        assert!(read_file(dir.path(), "src").is_err());
    }
}

/// Item 220 (pillar 1 amendment 2026-11-05): the file pane's writes, each the user's own act.
#[cfg(test)]
mod writes {
    use std::fs;

    use super::*;

    /// A project folder `p` holding `src/a.rs` and `notes.md`, with the Claude data directory
    /// inside it as `claude-data` (the home folder as a project), and a folder `outside` beside it.
    fn project() -> (tempfile::TempDir, Writable) {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("p");
        fs::create_dir_all(p.join("src")).unwrap();
        fs::create_dir_all(p.join("claude-data/projects")).unwrap();
        fs::create_dir_all(tmp.path().join("outside")).unwrap();
        fs::write(p.join("src/a.rs"), "fn a() {}\n").unwrap();
        fs::write(p.join("notes.md"), "# Notes\n").unwrap();
        fs::write(p.join("claude-data/settings.json"), "{}").unwrap();
        let w = Writable::new(&p, &p.join("claude-data")).unwrap();
        (tmp, w)
    }

    #[test]
    fn a_folder_is_made_renamed_and_moved_inside_the_project() {
        let (tmp, w) = project();
        let p = tmp.path().join("p");
        assert_eq!(w.make_folder("src", "deep").unwrap(), "src/deep");
        assert!(p.join("src/deep").is_dir());
        assert_eq!(w.rename("notes.md", "readme.md").unwrap(), "readme.md");
        assert!(p.join("readme.md").is_file() && !p.join("notes.md").exists());
        assert_eq!(
            w.move_into("readme.md", "src/deep").unwrap(),
            "src/deep/readme.md"
        );
        assert!(p.join("src/deep/readme.md").is_file());
        assert_eq!(w.move_into("src/deep/readme.md", "").unwrap(), "readme.md");
    }

    #[test]
    fn what_is_refused() {
        let (tmp, w) = project();
        let p = tmp.path().join("p");
        for name in ["", ".", "..", "a/b", "a\\b", "c:", "x.", "y ", "q?"] {
            assert!(w.make_folder("", name).is_err(), "{name:?}");
            assert!(w.rename("notes.md", name).is_err(), "{name:?}");
        }
        assert!(w.make_folder("", "src").is_err(), "there already");
        assert!(w.rename("notes.md", "src").is_err(), "that name is taken");
        // Windows refuses these too; Hive says why first.
        let into = |to: &str| w.move_into("src", to).unwrap_err().to_string();
        assert!(
            into("src").contains("inside itself"),
            "a folder into itself"
        );
        w.make_folder("src", "deep").unwrap();
        assert!(
            into("src/deep").contains("inside itself"),
            "a folder below itself"
        );
        for outside in ["../outside", "..", "src/../../outside"] {
            assert!(w.make_folder(outside, "x").is_err(), "{outside}");
            assert!(w.rename(outside, "x").is_err(), "{outside}");
            assert!(w.move_into("notes.md", outside).is_err(), "{outside}");
            assert!(w.to_recycle(&[outside.to_owned()]).is_err(), "{outside}");
        }
        assert!(w.rename("", "x").is_err(), "the project's folder itself");
        assert!(tmp.path().join("outside").is_dir());
        assert!(p.join("notes.md").is_file());
    }

    #[test]
    fn nothing_in_the_claude_data_directory_is_written() {
        let (tmp, w) = project();
        let p = tmp.path().join("p");
        assert!(w.rename("claude-data", "gone").is_err());
        assert!(w.make_folder("claude-data", "x").is_err());
        assert!(w.make_folder("claude-data/projects", "x").is_err());
        assert!(w.move_into("notes.md", "claude-data").is_err());
        assert!(w.move_into("claude-data/settings.json", "").is_err());
        assert!(w.to_recycle(&["claude-data".to_owned()]).is_err());
        let read = read_file(&p, "claude-data/settings.json").unwrap();
        assert!(
            w.save(
                "claude-data/settings.json",
                "x",
                read.version.as_deref().unwrap()
            )
            .is_err()
        );
        assert_eq!(
            fs::read_to_string(p.join("claude-data/settings.json")).unwrap(),
            "{}"
        );
    }

    /// 7b.42, item 17: Windows reads a path in any case, so another spelling of the data
    /// directory's name is the data directory. The entry was compared as the caller spelled it,
    /// and a capital let a rename, a move and a delete through. Where a file system tells the
    /// cases apart there is no such entry, and each act is refused for that.
    #[test]
    fn the_data_directory_in_another_case_is_still_the_data_directory() {
        let (tmp, w) = project();
        let p = tmp.path().join("p");
        assert!(w.rename("CLAUDE-DATA", "gone").is_err());
        assert!(w.move_into("Claude-Data", "src").is_err());
        assert!(w.to_recycle(&["CLAUDE-data".to_owned()]).is_err());
        assert!(w.rename("claude-data/SETTINGS.JSON", "gone").is_err());
        assert!(p.join("claude-data/settings.json").is_file());
    }

    /// 7b.46 third round: a closed place not made yet (Codex's folder on a machine with no Codex,
    /// the CLI's config file before its first run) is not made by the file pane either: a rename,
    /// a new folder or a move would have put something of the user's where the CLI keeps its own.
    #[test]
    fn a_closed_place_not_there_yet_is_not_made_by_the_pane() {
        let (tmp, w) = project();
        let p = tmp.path().join("p");
        fs::create_dir_all(p.join("old")).unwrap();
        fs::create_dir_all(p.join("src").join("codex-data")).unwrap();
        let w = w.closing(&[&p.join("codex-data"), &p.join("claude.json")]);
        assert!(w.rename("old", "codex-data").is_err());
        assert!(w.rename("notes.md", "CLAUDE.json").is_err(), "in any case");
        assert!(w.make_folder("", "codex-data").is_err());
        assert!(w.move_into("src/codex-data", "").is_err());
        assert!(!p.join("codex-data").exists() && !p.join("claude.json").exists());
        // A name that is no closed place is still the user's.
        w.make_folder("", "codex").unwrap();
        w.rename("old", "older").unwrap();
    }

    /// 7b.42, item 17: pillar 1 names Codex's files and the CLI's own config file beside the
    /// Claude data directory, and the file pane's guard named only the directory.
    #[test]
    fn codexs_folder_and_the_clis_config_file_are_closed_too() {
        let (tmp, w) = project();
        let p = tmp.path().join("p");
        fs::create_dir_all(p.join("codex-data")).unwrap();
        fs::write(p.join("codex-data/auth.json"), "{}").unwrap();
        fs::write(p.join("claude.json"), "{}").unwrap();
        let w = w.closing(&[&p.join("codex-data"), &p.join("claude.json")]);
        assert!(w.rename("codex-data", "gone").is_err());
        assert!(w.make_folder("codex-data", "x").is_err());
        assert!(w.move_into("notes.md", "codex-data").is_err());
        assert!(w.move_into("codex-data/auth.json", "").is_err());
        assert!(w.to_recycle(&["codex-data".to_owned()]).is_err());
        assert!(w.rename("claude.json", "gone.json").is_err());
        assert!(w.to_recycle(&["claude.json".to_owned()]).is_err());
        let read = read_file(&p, "claude.json").unwrap();
        assert!(
            w.save("claude.json", "x", read.version.as_deref().unwrap())
                .is_err()
        );
        assert_eq!(fs::read_to_string(p.join("claude.json")).unwrap(), "{}");
        // The Claude data directory stays closed, and a file beside them all is the user's.
        assert!(w.rename("claude-data", "gone").is_err());
        w.rename("notes.md", "kept.md").unwrap();
        assert!(p.join("kept.md").is_file());
    }

    #[test]
    fn a_save_writes_a_text_file_read_at_its_version_and_refuses_one_changed_since() {
        let (tmp, w) = project();
        let p = tmp.path().join("p");
        let read = read_file(&p, "src/a.rs").unwrap();
        let version = read.version.clone().unwrap();
        let saved = w.save("src/a.rs", "fn b() {}\n", &version).unwrap();
        assert_eq!(
            fs::read_to_string(p.join("src/a.rs")).unwrap(),
            "fn b() {}\n"
        );
        assert_ne!(saved.version, Some(version.clone()));
        assert!(
            w.save("src/a.rs", "fn c() {}\n", &version).is_err(),
            "changed since that read"
        );
        assert_eq!(
            fs::read_to_string(p.join("src/a.rs")).unwrap(),
            "fn b() {}\n"
        );
        assert!(
            w.save("src/a.rs", "fn c() {}\n", saved.version.as_deref().unwrap())
                .is_ok()
        );
    }

    #[test]
    fn a_file_not_text_or_too_large_has_no_version_and_is_not_saved() {
        let (tmp, w) = project();
        let p = tmp.path().join("p");
        fs::write(p.join("blob.bin"), [0u8, 1, 2]).unwrap();
        fs::write(p.join("big.txt"), vec![b'x'; FILE_SHOWN_MAX as usize + 1]).unwrap();
        for name in ["blob.bin", "big.txt"] {
            assert_eq!(read_file(&p, name).unwrap().version, None, "{name}");
            assert!(w.save(name, "x", "any").is_err(), "{name}");
        }
    }

    #[test]
    fn what_goes_to_the_recycle_bin_is_named_and_left_for_the_shell() {
        let (tmp, w) = project();
        let p = tmp.path().join("p");
        let paths = w.to_recycle(&["notes.md".into(), "src".into()]).unwrap();
        assert_eq!(paths.len(), 2);
        assert!(paths[0].ends_with("notes.md"));
        assert!(p.join("notes.md").is_file(), "nothing moved here");
    }
}

/// Phase 7b.22's code review: each test names the finding it pins.
#[cfg(test)]
mod review {
    use std::fs;

    use super::*;

    fn project() -> (tempfile::TempDir, Writable) {
        let tmp = tempfile::tempdir().unwrap();
        let w = Writable::new(tmp.path(), &tmp.path().join("claude-data")).unwrap();
        (tmp, w)
    }

    /// Finding 4: a file that is not UTF-8 is not edited, so Save never writes U+FFFD over it.
    #[test]
    fn f4_a_file_not_utf8_has_no_version_and_is_not_saved() {
        let (tmp, w) = project();
        fs::write(tmp.path().join("latin1.txt"), b"caf\xe9\n").unwrap();
        assert_eq!(read_file(tmp.path(), "latin1.txt").unwrap().version, None);
        assert!(w.save("latin1.txt", "x", "any").is_err());
        assert_eq!(
            fs::read(tmp.path().join("latin1.txt")).unwrap(),
            b"caf\xe9\n"
        );
    }

    /// Finding 9: a rename that changes only case goes through.
    #[test]
    fn f9_a_rename_of_case_only_goes_through() {
        let (tmp, w) = project();
        fs::write(tmp.path().join("readme.md"), "x").unwrap();
        assert_eq!(w.rename("readme.md", "README.md").unwrap(), "README.md");
        let names: Vec<String> = fs::read_dir(tmp.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.eq_ignore_ascii_case("readme.md"))
            .collect();
        assert_eq!(names, ["README.md"]);
        fs::write(tmp.path().join("other.md"), "y").unwrap();
        assert!(
            w.rename("other.md", "readme.MD").is_err(),
            "another file's name, in any case, is taken"
        );
    }

    /// The review's left-out third: a file past what the pane reads whole is refused before it is
    /// read, whatever version is given.
    #[test]
    fn f11_a_file_too_large_is_refused_by_its_size() {
        let (tmp, w) = project();
        let big = vec![b'x'; FILE_SHOWN_MAX as usize + 1];
        fs::write(tmp.path().join("big.txt"), &big).unwrap();
        let version = crate::claude_md::version_of(&big);
        let refused = w.save("big.txt", "x", &version).unwrap_err().to_string();
        assert!(refused.contains("too large"), "{refused}");
        assert_eq!(
            fs::metadata(tmp.path().join("big.txt")).unwrap().len(),
            big.len() as u64
        );
    }

    /// Re-review 3: a case-only rename goes through for any letters, and only when both names lead
    /// to the same entry; another entry is never replaced.
    #[test]
    fn rr3_a_case_only_rename_needs_the_same_entry() {
        let (tmp, w) = project();
        fs::write(tmp.path().join("\u{e9}t\u{e9}.md"), "x").unwrap();
        assert_eq!(
            w.rename("\u{e9}t\u{e9}.md", "\u{c9}t\u{c9}.md").unwrap(),
            "\u{c9}t\u{c9}.md"
        );
        fs::write(tmp.path().join("a.md"), "a").unwrap();
        fs::write(tmp.path().join("b.md"), "b").unwrap();
        assert!(
            w.rename("a.md", "B.md").is_err(),
            "another file, in another case"
        );
        assert_eq!(fs::read_to_string(tmp.path().join("b.md")).unwrap(), "b");
    }

    /// Third round: a rename's name is judged by the folder's names, never by following a link.
    #[test]
    fn r3_a_name_is_taken_by_any_other_entry_in_any_case() {
        use std::ffi::{OsStr, OsString};
        let names: Vec<OsString> = ["readme.md", "README.md", "link", "target"]
            .iter()
            .map(OsString::from)
            .collect();
        assert!(
            taken(&names, OsStr::new("readme.md"), "README.md"),
            "both cases there: the other is taken"
        );
        assert!(
            taken(&names, OsStr::new("link"), "target"),
            "a link onto its target"
        );
        assert!(taken(&names, OsStr::new("link"), "TARGET"));
        let one: Vec<OsString> = vec!["readme.md".into()];
        assert!(
            !taken(&one, OsStr::new("readme.md"), "README.md"),
            "its own name in another case"
        );
        assert!(!taken(&one, OsStr::new("readme.md"), "new.md"));
    }
}
