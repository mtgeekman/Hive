//! The shells a project's terminal can run. By default (decided at the Phase 7 open) PowerShell
//! 7 when `pwsh.exe` is on PATH, else Windows PowerShell; since Phase 7b.24 (item 243, the user,
//! 2026-11-07) a tab may run any of PowerShell 7, Windows PowerShell, Git Bash and Command
//! Prompt, each offered only when found. Off Windows, where v1 does not ship, there is one:
//! `$SHELL`, else `/bin/sh`, so the terminal's tests run on Linux CI too.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Every id a shell can have, on any machine: what a setting or a command may name.
pub const SHELL_IDS: [&str; 5] = ["pwsh", "powershell", "bash", "cmd", "sh"];

/// A shell and how it starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shell {
    /// What Hive's settings and a command name it by: `pwsh`, `powershell`, `bash`, `cmd`, or
    /// `sh` off Windows.
    pub id: String,
    /// Its name for the user (`PowerShell 7`).
    pub label: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Set in its environment, over Hive's own.
    pub env: Vec<(String, String)>,
    /// What Run sends first to clear a line left unsent at its prompt.
    pub clear: ClearLine,
}

/// How a shell's prompt drops a line typed and not sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClearLine {
    /// Esc: PowerShell's PSReadLine and Command Prompt's line editor.
    Esc,
    /// Ctrl+E then Ctrl+U, to the line's end and then all before it: bash's readline, where Esc
    /// is a prefix key.
    EndThenKill,
}

impl ClearLine {
    pub fn bytes(self) -> &'static [u8] {
        match self {
            Self::Esc => b"\x1b",
            Self::EndThenKill => b"\x05\x15",
        }
    }
}

/// The shell a terminal runs when none is chosen, found from Hive's own environment.
pub fn default_shell() -> Shell {
    imp::shells().remove(0)
}

/// Every shell found on this machine, the default first. Never empty.
pub fn shells() -> Vec<Shell> {
    imp::shells()
}

/// Git for Windows' install folder, from a `git.exe` it holds: the folder above it, two or three
/// up (`cmd\git.exe`, `bin\git.exe`, `mingw64\bin\git.exe`), that holds `usr\bin\bash.exe`.
pub fn git_root(git: &Path) -> Option<PathBuf> {
    git.ancestors()
        .skip(1)
        .take(3)
        .find(|folder| folder.join("usr").join("bin").join("bash.exe").is_file())
        .map(Path::to_owned)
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

    fn shell(id: &str, label: &str, program: PathBuf, args: &[&str], clear: ClearLine) -> Shell {
        Shell {
            id: id.to_owned(),
            label: label.to_owned(),
            program,
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            env: Vec::new(),
            clear,
        }
    }

    pub fn shells() -> Vec<Shell> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let windows =
            PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()));
        let system = windows.join("System32");
        let mut found = Vec::new();
        if let Some(pwsh) = find_on_path("pwsh.exe", &path) {
            found.push(shell(
                "pwsh",
                "PowerShell 7",
                pwsh,
                &["-NoLogo"],
                ClearLine::Esc,
            ));
        }
        // Always there on Windows, and the default when PowerShell 7 is not: kept even if the
        // file cannot be seen, as before item 243, so a terminal always has a shell.
        found.push(shell(
            "powershell",
            "Windows PowerShell",
            system.join("WindowsPowerShell\\v1.0\\powershell.exe"),
            &["-NoLogo"],
            ClearLine::Esc,
        ));
        let program_files = std::env::var_os("ProgramFiles").map(PathBuf::from);
        let git = find_on_path("git.exe", &path)
            .and_then(|git| git_root(&git))
            .or_else(|| {
                program_files
                    .map(|p| p.join("Git"))
                    .filter(|g| g.join("usr\\bin\\bash.exe").is_file())
            });
        if let Some(root) = git {
            // Git's own bash, not its `bin\bash.exe` launcher, which would stand between the
            // terminal and the shell whose console programs say a command runs. MSYSTEM picks
            // Git Bash's own PATH in its profile, and CHERE_INVOKING keeps the project's folder.
            let mut bash = shell(
                "bash",
                "Git Bash",
                root.join("usr\\bin\\bash.exe"),
                &["--login", "-i"],
                ClearLine::EndThenKill,
            );
            bash.env = vec![
                ("MSYSTEM".to_owned(), "MINGW64".to_owned()),
                ("CHERE_INVOKING".to_owned(), "1".to_owned()),
            ];
            found.push(bash);
        }
        let cmd = system.join("cmd.exe");
        if cmd.is_file() {
            found.push(shell("cmd", "Command Prompt", cmd, &[], ClearLine::Esc));
        }
        found
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub fn shells() -> Vec<Shell> {
        let program = std::env::var_os("SHELL")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| Path::new("/bin/sh").to_owned());
        vec![Shell {
            id: "sh".to_owned(),
            label: program
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "sh".to_owned()),
            program,
            args: Vec::new(),
            env: Vec::new(),
            clear: ClearLine::Esc,
        }]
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

    /// Item 243: Git for Windows' folder from each place its `git.exe` lives, and none without
    /// its bash.
    #[test]
    fn gits_folder_is_found_from_its_git_exe() {
        let root = tempfile_dir("git-root");
        for git in ["cmd/git.exe", "bin/git.exe", "mingw64/bin/git.exe"] {
            assert_eq!(git_root(&root.join(git)), None, "{git}: no bash yet");
        }
        std::fs::create_dir_all(root.join("usr/bin")).unwrap();
        std::fs::write(root.join("usr/bin/bash.exe"), b"").unwrap();
        for git in ["cmd/git.exe", "bin/git.exe", "mingw64/bin/git.exe"] {
            assert_eq!(
                git_root(&root.join(git)).as_deref(),
                Some(root.as_path()),
                "{git}"
            );
        }
        // Four up is past where Git puts it.
        assert_eq!(git_root(&root.join("a/b/c/git.exe")), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Item 243: the default is first, as before, and each shell found is offered once.
    #[test]
    fn the_shells_found_start_with_the_default() {
        let all = shells();
        assert_eq!(all[0], default_shell());
        let mut ids: Vec<&str> = all.iter().map(|s| s.id.as_str()).collect();
        assert!(ids.iter().all(|id| SHELL_IDS.contains(id)), "{ids:?}");
        ids.dedup();
        assert_eq!(ids.len(), all.len(), "{ids:?}");
        if cfg!(windows) {
            assert!(ids.contains(&"powershell"), "{ids:?}");
            let bash = all.iter().find(|s| s.id == "bash");
            assert!(bash.is_none_or(|b| b.clear == ClearLine::EndThenKill));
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
