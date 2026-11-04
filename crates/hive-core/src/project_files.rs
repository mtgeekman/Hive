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
const SNIFF: usize = 8 << 10;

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

/// One file's start, up to [`FILE_SHOWN_MAX`].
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
    let binary = bytes[..bytes.len().min(SNIFF)].contains(&0);
    Ok(FileShown {
        text: if binary {
            String::new()
        } else {
            String::from_utf8_lossy(&bytes).into_owned()
        },
        full_len: meta.len(),
        binary,
    })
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
