//! The shell a project's terminal runs (decided at the Phase 7 open): PowerShell 7 when
//! `pwsh.exe` is on PATH, else Windows PowerShell. Off Windows, where v1 does not ship, it is
//! `$SHELL`, else `/bin/sh`, so the terminal's tests run on Linux CI too.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// A shell and the arguments it starts with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shell {
    pub program: PathBuf,
    pub args: Vec<String>,
}

/// The shell for a terminal, found from Hive's own environment.
pub fn default_shell() -> Shell {
    imp::default_shell()
}

/// The first `name` in the folders `path` lists (a PATH value), if any.
pub fn find_on_path(name: &str, path: &OsStr) -> Option<PathBuf> {
    std::env::split_paths(path)
        .map(|folder| folder.join(name))
        .find(|candidate| candidate.is_file())
}

#[cfg(windows)]
mod imp {
    use super::*;

    pub fn default_shell() -> Shell {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let program = find_on_path("pwsh.exe", &path).unwrap_or_else(|| {
            let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
            Path::new(&windows).join("System32\\WindowsPowerShell\\v1.0\\powershell.exe")
        });
        Shell {
            program,
            args: vec!["-NoLogo".to_owned()],
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub fn default_shell() -> Shell {
        let program = std::env::var_os("SHELL")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| Path::new("/bin/sh").to_owned());
        Shell {
            program,
            args: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_folder_holding_the_name_wins() {
        let (a, b, c) = (tempfile_dir("a"), tempfile_dir("b"), tempfile_dir("c"));
        std::fs::write(b.join("tool.exe"), b"").unwrap();
        std::fs::write(c.join("tool.exe"), b"").unwrap();
        let path = std::env::join_paths([&a, &b, &c]).unwrap();

        assert_eq!(find_on_path("tool.exe", &path), Some(b.join("tool.exe")));
        assert_eq!(find_on_path("other.exe", &path), None);
        for dir in [a, b, c] {
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn a_folder_named_like_the_program_is_not_it() {
        let a = tempfile_dir("folder");
        std::fs::create_dir(a.join("tool.exe")).unwrap();
        let path = std::env::join_paths([&a]).unwrap();

        assert_eq!(find_on_path("tool.exe", &path), None);
        std::fs::remove_dir_all(a).unwrap();
    }

    #[test]
    fn the_default_shell_exists() {
        let shell = default_shell();
        assert!(shell.program.is_file(), "{}", shell.program.display());
    }

    /// A fresh folder under the system's temp folder, unique to this test process.
    fn tempfile_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("hive-platform-shell-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
