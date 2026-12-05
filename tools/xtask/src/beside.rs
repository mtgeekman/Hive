//! What lets a build run beside the user's own Hive, so that a bench or a hand check does not ask
//! them to close it. Three things stood in the way:
//!
//! - A running Hive locks its exe, so while the user ran `target\release\hive-app.exe` no release
//!   build could replace it. `cargo xtask promote` copies a build to a folder of its own, which the
//!   user runs from, and the release folder stays free.
//! - Every Hive uses one WebView2 profile, and a Hive that finds the profile's browser running joins
//!   it, with no browser of its own below it: the launch bench's memory reading then misses the
//!   browser and its pages. `WEBVIEW2_USER_DATA_FOLDER` overrides the profile Tauri asks for (seen
//!   2026-11-01: a Hive with it started its own browser on that folder beside a running Hive, and one
//!   without it joined the running browser).
//! - The launch bench ran on the user's own `layout.json` and `settings.json`, and rewrote the
//!   layout at each launch. `HIVE_DATA` names another folder, which holds a copy.
//!
//! `cargo xtask try` starts a build in an ordinary window with all of this, for a hand check.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// WebView2's own variable: the profile folder, over what the app asks for.
pub const PROFILE_VAR: &str = "WEBVIEW2_USER_DATA_FOLDER";
/// Hive's: the folder of its layout, settings and notes, over the one Hive would choose
/// (`src-tauri/src/home.rs`, `hive_core::home::choose`).
pub const DATA_VAR: &str = "HIVE_DATA";
/// All that Hive keeps in its settings folder that a run needs.
const USER_FILES: [&str; 3] = ["layout.json", "settings.json", "notes.json"];
/// What a build is called in the folder the user runs it from, whatever it was built as, so a
/// shortcut to it keeps working.
const INSTALLED: &str = if cfg!(windows) {
    "hive-app.exe"
} else {
    "hive-app"
};
/// The start of the name of a build set aside, which stays while it runs.
const SET_ASIDE: &str = "hive-app.old-";

/// Where a run keeps its data and its browser's profile, apart from the user's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Apart {
    pub data: PathBuf,
    pub profile: PathBuf,
}

impl Apart {
    /// Tells the app to start with these.
    pub fn apply(&self, command: &mut Command) {
        command
            .env(DATA_VAR, &self.data)
            .env(PROFILE_VAR, &self.profile);
    }
}

/// `%LOCALAPPDATA%\Hive`, Hive's own cache folder (pillar 1).
pub fn local_hive() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Hive")
}

/// The benches' WebView2 profile. It is kept between benches, and is not in a scratch folder a run
/// makes afresh, so a bench starts with a warm profile as the user's Hive does.
pub fn bench_profile() -> PathBuf {
    local_hive().join("bench-profile")
}

/// The folder the user's own Hive keeps its layout, settings and notes in: `HiveData` beside the
/// promoted build once it is portable (7b.46), else `%APPDATA%\Hive`.
fn users_data() -> Result<PathBuf, String> {
    if let Ok(portable) = program_folder().map(|dir| dir.join("HiveData"))
        && portable.is_dir()
    {
        return Ok(portable);
    }
    std::env::var_os("APPDATA")
        .map(|dir| PathBuf::from(dir).join("Hive"))
        .ok_or_else(|| "APPDATA is not set, so Hive's settings folder cannot be found".to_owned())
}

/// The launch bench's: a new copy of the user's files each time, so it measures their layout as
/// it is today and whatever it writes stays in the copy.
pub fn for_launch_bench() -> Result<Apart, String> {
    let data = local_hive().join("bench-launch");
    fresh_copy(&users_data()?, &data)?;
    Ok(Apart {
        data,
        profile: bench_profile(),
    })
}

/// A hand check's. Its copy stays between starts unless `fresh`, so a check can see what a restart
/// keeps.
pub fn for_try(fresh: bool) -> Result<Apart, String> {
    let base = local_hive().join("try");
    let data = base.join("data");
    kept_or_fresh(&users_data()?, &data, fresh)?;
    Ok(Apart {
        data,
        profile: base.join("profile"),
    })
}

fn kept_or_fresh(from: &Path, to: &Path, fresh: bool) -> Result<(), String> {
    if fresh || !to.exists() {
        fresh_copy(from, to)?;
    }
    Ok(())
}

/// Replaces `to` with a copy of the user's files in `from`. A file they do not have yet is left
/// out, as Hive makes it when it needs it. Returns how many were copied.
fn fresh_copy(from: &Path, to: &Path) -> Result<usize, String> {
    let io = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    if to.exists() {
        std::fs::remove_dir_all(to).map_err(|e| io(to, e))?;
    }
    std::fs::create_dir_all(to).map_err(|e| io(to, e))?;
    let mut copied = 0;
    for name in USER_FILES {
        let file = from.join(name);
        if file.is_file() {
            std::fs::copy(&file, to.join(name)).map_err(|e| io(&file, e))?;
            copied += 1;
        }
    }
    Ok(copied)
}

/// `%LOCALAPPDATA%\Programs\Hive`, where Windows keeps a program one user installed. Not in Hive's
/// cache folder, which holds nothing the user would miss.
pub fn program_folder() -> Result<PathBuf, String> {
    std::env::var_os("LOCALAPPDATA")
        .map(|dir| PathBuf::from(dir).join("Programs").join("Hive"))
        .ok_or_else(|| "LOCALAPPDATA is not set, so there is no folder to put Hive in".to_owned())
}

/// What `promote` did.
#[derive(Debug, PartialEq, Eq)]
pub struct Promoted {
    /// The build the user now runs.
    pub path: PathBuf,
    /// A build was there before.
    pub replaced: bool,
    /// How many older builds could not be deleted, so are still running.
    pub still_running: usize,
}

/// Makes `source` the build in `folder`. Windows lets a running exe be renamed though not written
/// or deleted, so one that is running is set aside under another name and deleted by a later
/// promote, and the Hive running it carries on until the user restarts it. The new build is copied
/// in whole before anything is moved, so a failed copy leaves the old one in place.
pub fn promote(source: &Path, folder: &Path) -> Result<Promoted, String> {
    let io = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    if !source.is_file() {
        return Err(format!(
            "{} is missing; build it with `npm run tauri -- build --no-bundle` in ui/",
            source.display()
        ));
    }
    std::fs::create_dir_all(folder).map_err(|e| io(folder, e))?;
    let path = folder.join(INSTALLED);
    if path.is_file()
        && std::fs::canonicalize(source).map_err(|e| io(source, e))?
            == std::fs::canonicalize(&path).map_err(|e| io(&path, e))?
    {
        return Err(format!("{} is already that build", path.display()));
    }
    let incoming = folder.join(format!("{INSTALLED}.incoming"));
    std::fs::copy(source, &incoming).map_err(|e| io(&incoming, e))?;

    let replaced = path.is_file();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let aside = folder.join(format!(
        "{SET_ASIDE}{stamp}{}",
        std::env::consts::EXE_SUFFIX
    ));
    swap_in(&incoming, &path, replaced.then_some(&*aside), |from, to| {
        std::fs::rename(from, to)
    })?;

    let mut still_running = 0;
    for entry in std::fs::read_dir(folder).map_err(|e| io(folder, e))? {
        let entry = entry.map_err(|e| io(folder, e))?;
        if entry.file_name().to_string_lossy().starts_with(SET_ASIDE)
            && std::fs::remove_file(entry.path()).is_err()
        {
            still_running += 1;
        }
    }
    Ok(Promoted {
        path,
        replaced,
        still_running,
    })
}

/// Moves the old build to `aside`, if there is one, and the new one in. A new build that will not
/// go in (a virus scanner can hold a file just written) leaves the old one back where it was, so
/// the user is never left with nothing to start.
fn swap_in(
    incoming: &Path,
    path: &Path,
    aside: Option<&Path>,
    rename: impl Fn(&Path, &Path) -> std::io::Result<()>,
) -> Result<(), String> {
    if let Some(aside) = aside {
        rename(path, aside).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    rename(incoming, path).map_err(|e| {
        let back = aside.map_or(Ok(()), |aside| rename(aside, path));
        match back {
            Ok(()) => format!("{}: {e}", incoming.display()),
            Err(lost) => format!(
                "{}: {e}, and the old build could not be put back: {lost}",
                incoming.display()
            ),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, name: &str, text: &str) {
        std::fs::write(dir.join(name), text).unwrap();
    }

    fn read(dir: &Path, name: &str) -> String {
        std::fs::read_to_string(dir.join(name)).unwrap()
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_fresh_copy_holds_the_users_files_alone_and_leaves_the_originals() {
        let user = tempfile::tempdir().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        let to = scratch.path().join("data");
        std::fs::create_dir(&to).unwrap();
        write(&to, "layout.json", "yesterday's");
        write(&to, "stale.json", "left by an older run");
        write(user.path(), "layout.json", "the layout");
        write(user.path(), "settings.json", "the settings");
        write(user.path(), "notes.json", "the notes");
        write(user.path(), "settings.json.bad", "set aside by Hive");

        assert_eq!(fresh_copy(user.path(), &to), Ok(3));

        assert_eq!(names(&to), ["layout.json", "notes.json", "settings.json"]);
        assert_eq!(read(&to, "layout.json"), "the layout");
        assert_eq!(read(&to, "settings.json"), "the settings");
        assert_eq!(read(&to, "notes.json"), "the notes");
        write(&to, "layout.json", "written by the bench");
        assert_eq!(read(user.path(), "layout.json"), "the layout");
    }

    #[test]
    fn a_file_the_user_does_not_have_is_left_out() {
        let user = tempfile::tempdir().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        write(user.path(), "layout.json", "the layout");
        let to = scratch.path().join("some").join("data");
        assert_eq!(fresh_copy(user.path(), &to), Ok(1));
        assert_eq!(names(&to), ["layout.json"]);

        let none = scratch.path().join("no such folder");
        assert_eq!(fresh_copy(&none, &to), Ok(0));
        assert!(names(&to).is_empty());
    }

    #[test]
    fn a_hand_checks_copy_stays_until_a_fresh_one_is_asked_for() {
        let user = tempfile::tempdir().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        let to = scratch.path().join("data");
        write(user.path(), "settings.json", "the user's");

        kept_or_fresh(user.path(), &to, false).unwrap();
        assert_eq!(read(&to, "settings.json"), "the user's", "the first start");

        write(&to, "settings.json", "changed during the check");
        kept_or_fresh(user.path(), &to, false).unwrap();
        assert_eq!(read(&to, "settings.json"), "changed during the check");

        kept_or_fresh(user.path(), &to, true).unwrap();
        assert_eq!(read(&to, "settings.json"), "the user's");
    }

    #[test]
    fn the_app_is_told_both_folders() {
        let apart = Apart {
            data: PathBuf::from("the data"),
            profile: PathBuf::from("the profile"),
        };
        let mut command = Command::new("hive-app");
        apart.apply(&mut command);
        let envs: Vec<_> = command.get_envs().collect();
        assert!(envs.contains(&(DATA_VAR.as_ref(), Some("the data".as_ref()))));
        assert!(envs.contains(&(PROFILE_VAR.as_ref(), Some("the profile".as_ref()))));
    }

    #[test]
    fn the_benches_profile_outlives_a_scratch_folder_made_afresh() {
        let profile = bench_profile();
        assert!(!profile.starts_with(local_hive().join("bench-launch")));
        assert!(!profile.starts_with(crate::live_bench::scratch_base()));
    }

    #[test]
    fn a_first_build_goes_in_under_the_installed_name() {
        let built = tempfile::tempdir().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        let folder = scratch.path().join("Programs").join("Hive");
        write(built.path(), "another-name.exe", "the build");

        let done = promote(&built.path().join("another-name.exe"), &folder).unwrap();

        assert_eq!(
            done,
            Promoted {
                path: folder.join(INSTALLED),
                replaced: false,
                still_running: 0,
            }
        );
        assert_eq!(read(&folder, INSTALLED), "the build");
        assert_eq!(names(&folder), [INSTALLED]);
        assert_eq!(read(built.path(), "another-name.exe"), "the build");
    }

    #[test]
    fn a_build_not_running_is_replaced_and_leaves_nothing_behind() {
        let built = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        write(built.path(), "hive-app.exe", "the new build");
        write(folder.path(), INSTALLED, "the old build");

        let done = promote(&built.path().join("hive-app.exe"), folder.path()).unwrap();

        assert!(done.replaced);
        assert_eq!(done.still_running, 0);
        assert_eq!(read(folder.path(), INSTALLED), "the new build");
        assert_eq!(names(folder.path()), [INSTALLED]);
    }

    #[test]
    fn a_missing_build_changes_nothing() {
        let built = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        write(folder.path(), INSTALLED, "the old build");

        let refused = promote(&built.path().join("hive-app.exe"), folder.path()).unwrap_err();

        assert!(refused.contains("is missing"), "{refused}");
        assert_eq!(read(folder.path(), INSTALLED), "the old build");
        assert_eq!(names(folder.path()), [INSTALLED]);
    }

    #[test]
    fn the_installed_build_is_not_promoted_over_itself() {
        let folder = tempfile::tempdir().unwrap();
        write(folder.path(), INSTALLED, "the build");

        let refused = promote(&folder.path().join(INSTALLED), folder.path()).unwrap_err();

        assert!(refused.contains("already"), "{refused}");
        assert_eq!(read(folder.path(), INSTALLED), "the build");
        assert_eq!(names(folder.path()), [INSTALLED]);
    }

    #[test]
    fn a_new_build_that_will_not_go_in_leaves_the_old_one() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(INSTALLED);
        let incoming = folder.path().join("incoming");
        let aside = folder.path().join("aside");
        write(folder.path(), INSTALLED, "the old build");
        write(folder.path(), "incoming", "the new build");

        let refused = swap_in(&incoming, &path, Some(&aside), |from, to| {
            if from == incoming {
                return Err(std::io::Error::other("held by a scanner"));
            }
            std::fs::rename(from, to)
        })
        .unwrap_err();

        assert!(refused.contains("held by a scanner"), "{refused}");
        assert_eq!(read(folder.path(), INSTALLED), "the old build");
        assert!(!aside.exists());
    }

    /// The point of it all, on a real running exe: Windows' `cmd.exe` copied in as the installed
    /// build, which waits on its input while it runs.
    #[cfg(windows)]
    #[test]
    fn a_running_build_is_set_aside_and_goes_once_it_has_ended() {
        use std::process::Stdio;

        let built = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        write(built.path(), "hive-app.exe", "the new build");
        let shell = std::env::var_os("ComSpec").expect("Windows names its shell");
        let installed = folder.path().join(INSTALLED);
        std::fs::copy(shell, &installed).unwrap();
        let mut running = Command::new(&installed)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        assert!(
            std::fs::OpenOptions::new()
                .write(true)
                .open(&installed)
                .is_err(),
            "a running exe cannot be written, or this test shows nothing"
        );

        let done = promote(&built.path().join("hive-app.exe"), folder.path());
        running.kill().unwrap();
        running.wait().unwrap();

        let done = done.unwrap();
        assert!(done.replaced);
        assert_eq!(done.still_running, 1, "it ran when promote tried to delete");
        assert_eq!(read(folder.path(), INSTALLED), "the new build");
        assert_eq!(names(folder.path()).len(), 2);

        write(built.path(), "hive-app.exe", "a newer build");
        let done = promote(&built.path().join("hive-app.exe"), folder.path()).unwrap();
        assert_eq!(done.still_running, 0);
        assert_eq!(read(folder.path(), INSTALLED), "a newer build");
        assert_eq!(names(folder.path()), [INSTALLED]);
    }
}
