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

/// The `claude` in the folders `path` lists, as Windows would pick it from a folder: the native
/// `claude.exe`, else the `claude.cmd` npm installs, which a bare name does not find, since Rust
/// looks only for an `.exe` (deferred/phase-02). The first folder holding either wins. `None` when
/// none does, or off Windows, where the name alone finds it.
pub fn claude_on_path(path: &OsStr) -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    std::env::split_paths(path).find_map(|folder| {
        ["claude.exe", "claude.cmd"]
            .iter()
            .map(|name| folder.join(name))
            .find(|candidate| candidate.is_file())
    })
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

    #[cfg(windows)]
    #[test]
    fn claude_is_the_exe_or_the_cmd_of_the_first_folder_holding_either() {
        let (a, b, c) = (
            tempfile_dir("claude-a"),
            tempfile_dir("claude-b"),
            tempfile_dir("claude-c"),
        );
        let path = std::env::join_paths([&a, &b, &c]).unwrap();
        assert_eq!(claude_on_path(&path), None);
        std::fs::write(c.join("claude.exe"), b"").unwrap();
        assert_eq!(claude_on_path(&path), Some(c.join("claude.exe")));
        // An earlier folder's npm install is what a terminal there would run.
        std::fs::write(b.join("claude.cmd"), b"").unwrap();
        assert_eq!(claude_on_path(&path), Some(b.join("claude.cmd")));
        // In one folder the native one goes first.
        std::fs::write(b.join("claude.exe"), b"").unwrap();
        assert_eq!(claude_on_path(&path), Some(b.join("claude.exe")));
        for dir in [a, b, c] {
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    /// A batch file by its whole path runs as a program does: its arguments, its output and its
    /// input, which is all the driver asks of `claude`.
    #[cfg(windows)]
    #[test]
    fn a_cmd_found_this_way_runs_with_its_arguments_and_pipes() {
        use std::io::Write;
        use std::process::{Command, Stdio};

        let dir = tempfile_dir("claude-run");
        let cmd = dir.join("claude.cmd");
        std::fs::write(&cmd, "@echo %1\r\n@more\r\n").unwrap();
        let path = std::env::join_paths([&dir]).unwrap();
        let found = claude_on_path(&path).unwrap();
        let mut child = Command::new(found)
            .arg("--version")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"from stdin\r\n")
            .unwrap();
        let output = child.wait_with_output().unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(text.contains("--version"), "{text}");
        assert!(text.contains("from stdin"), "{text}");
        std::fs::remove_dir_all(dir).unwrap();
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
