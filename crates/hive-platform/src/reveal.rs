//! Showing a project's file or folder in Explorer (item 182): a folder opens, a file is selected in
//! its folder. Explorer is started and left alone; nothing is written. Off Windows, where v1 does
//! not ship, it refuses.

use std::io;
use std::path::Path;

/// Explorer's argument for `path`: the folder itself, or `/select,` and the file, quoted.
pub fn explorer_argument(path: &Path, folder: bool) -> String {
    // The file pane's paths come with `/` between their parts, and Explorer, given one
    // in a path, opens its default folder in place of the one asked for.
    let whole = path.display().to_string().replace('/', "\\");
    // A separator before the closing quote would read as an escaped quote, so none ends it; a
    // drive's root keeps its own and goes bare, holding no space.
    let text = whole.trim_end_matches('\\');
    let quoted = if text.ends_with(':') {
        format!("{text}\\")
    } else {
        format!("\"{text}\"")
    };
    if folder {
        quoted
    } else {
        format!("/select,{quoted}")
    }
}

/// Opens `path` in Explorer, which must exist and be whole.
pub fn reveal(path: &Path) -> io::Result<()> {
    if !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a whole path", path.display()),
        ));
    }
    let meta = std::fs::metadata(path)?;
    imp::reveal(&explorer_argument(path, meta.is_dir()))
}

#[cfg(windows)]
mod imp {
    use std::io;
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    pub fn reveal(argument: &str) -> io::Result<()> {
        // Explorer answers 1 when it has done what was asked, so its exit code says nothing: it
        // is started and not waited for. The argument goes as written, since Explorer reads
        // `/select,` and a quoted path as one.
        Command::new("explorer.exe")
            .raw_arg(argument)
            .spawn()
            .map(|_| ())
    }
}

#[cfg(not(windows))]
mod imp {
    use std::io;

    pub fn reveal(_argument: &str) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "there is no Explorer on this system",
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn a_folder_opens_and_a_file_is_selected_each_quoted_whole() {
        let path = PathBuf::from(r"E:\My Projects\hive\src");
        assert_eq!(
            explorer_argument(&path, true),
            r#""E:\My Projects\hive\src""#
        );
        assert_eq!(
            // One literal, not `join`, which puts `/` between the parts off Windows (check:rust).
            explorer_argument(&PathBuf::from(r"E:\My Projects\hive\src\main.rs"), false),
            r#"/select,"E:\My Projects\hive\src\main.rs""#
        );
    }

    /// The file pane asks for `design/game-design.md` in the project's folder (reported 2026-12-30).
    #[test]
    fn a_path_with_forward_slashes_reaches_explorer_with_backslashes() {
        assert_eq!(
            explorer_argument(Path::new(r"E:\My Projects\design/art/logo.png"), false),
            r#"/select,"E:\My Projects\design\art\logo.png""#
        );
        assert_eq!(
            explorer_argument(Path::new(r"E:\My Projects\design/art/"), true),
            r#""E:\My Projects\design\art""#
        );
        assert_eq!(explorer_argument(Path::new("E:/"), true), "E:\\");
    }

    /// Review 5.
    #[test]
    fn a_drive_root_goes_bare_since_its_separator_would_escape_the_quote() {
        assert_eq!(explorer_argument(Path::new("E:\\"), true), "E:\\");
        // Any other path loses the separator at its end and stays quoted (re-review 3).
        assert_eq!(
            explorer_argument(Path::new("E:\\My Projects\\"), true),
            "\"E:\\My Projects\""
        );
    }

    #[test]
    fn a_relative_or_missing_path_starts_nothing() {
        assert_eq!(
            reveal(Path::new("src")).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        let missing = std::env::temp_dir().join("hive-reveal-not-there-at-all");
        assert_eq!(
            reveal(&missing).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }
}
