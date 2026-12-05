//! Where Hive keeps its own files (7b.46, the user's decisions of 2026-12-05): portable by default,
//! in a `HiveData` folder beside the exe, its settings, layout, notes and task lists there and the
//! WebView2 profile under it; `%APPDATA%\Hive` (with WebView2's profile in `%LOCALAPPDATA%\Hive`)
//! for those already on it. The shell asks [`choose`] once, at the start of `main`, before any
//! window: the profile has to be named before WebView2 starts.
//!
//! The order, first match wins:
//! 1. `HIVE_DATA` names a folder (the benches, `cargo xtask try`): that, with the profile the
//!    caller set.
//! 2. `HiveData` beside the exe exists: portable.
//! 3. `%APPDATA%\Hive` exists: AppData, as before.
//! 4. A first start: `HiveData` is made beside the exe; where that folder cannot be written, Hive
//!    falls back to AppData and says why. That start makes `%APPDATA%\Hive`, so later starts take
//!    rule 3 quietly: the notice is shown once.
//!
//! An AppData Hive can move itself ([`make_portable`], Settings' Make portable): its folder is
//! copied beside the exe with a note naming the old profile, and the next start, before WebView2
//! runs, copies the profile ([`take_profile`]). The AppData copies stay, as a backup.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;
use ts_rs::TS;

/// The folder beside the exe that makes Hive portable.
pub const PORTABLE_DIR: &str = "HiveData";
/// The WebView2 user data folder inside [`PORTABLE_DIR`]; WebView2 makes `EBWebView` in it.
pub const PROFILE_DIR: &str = "WebView2";
/// What WebView2 names the profile inside a user data folder.
pub const EBWEBVIEW: &str = "EBWebView";
/// The note [`make_portable`] leaves in the new folder: the old profile's path, for the next start.
pub const PROFILE_FROM: &str = "profile-from.txt";
/// How long [`take_profile`] waits for the old Hive's browser to let go of its files.
const PROFILE_WAIT: Duration = Duration::from_secs(20);

/// Which rule chose the folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum HomeKind {
    /// `HIVE_DATA` named it.
    Named,
    Portable,
    AppData,
}

/// Where this start keeps its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Home {
    pub kind: HomeKind,
    /// The settings, layout, notes and task lists.
    pub data: PathBuf,
    /// The WebView2 user data folder to name, when not WebView2's default (Tauri's, under
    /// `%LOCALAPPDATA%\Hive`).
    pub profile: Option<PathBuf>,
    /// Why a first start fell back to AppData, for the notice.
    pub notice: Option<String>,
}

/// What Settings shows (7b.46): where the files are, and whether Make portable is offered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HomeInfo {
    pub kind: HomeKind,
    pub data: String,
    /// The folder Make portable would make; none when it is not offered (portable already, or
    /// `HIVE_DATA` names the folder).
    pub portable: Option<String>,
}

impl Home {
    pub fn info(&self, exe_dir: Option<&Path>) -> HomeInfo {
        HomeInfo {
            kind: self.kind,
            data: self.data.display().to_string(),
            portable: match (self.kind, exe_dir) {
                (HomeKind::AppData, Some(dir)) => {
                    Some(dir.join(PORTABLE_DIR).display().to_string())
                }
                _ => None,
            },
        }
    }
}

/// The folder for this start. `exe_dir` is the exe's folder, `appdata` is `%APPDATA%\Hive`, and
/// `named` is `HIVE_DATA` when set and not empty. None only when no rule can name a folder (no
/// exe folder and no `APPDATA`).
pub fn choose(
    exe_dir: Option<&Path>,
    appdata: Option<&Path>,
    named: Option<&Path>,
) -> Option<Home> {
    if let Some(named) = named {
        return Some(Home {
            kind: HomeKind::Named,
            data: named.to_owned(),
            profile: None,
            notice: None,
        });
    }
    let portable = exe_dir.map(|d| d.join(PORTABLE_DIR));
    let portable_home = |data: PathBuf| Home {
        kind: HomeKind::Portable,
        profile: Some(data.join(PROFILE_DIR)),
        data,
        notice: None,
    };
    if let Some(dir) = portable.as_ref().filter(|d| d.is_dir()) {
        return Some(portable_home(dir.clone()));
    }
    let appdata_home = |notice: Option<String>| {
        appdata.map(|a| Home {
            kind: HomeKind::AppData,
            data: a.to_owned(),
            profile: None,
            notice,
        })
    };
    if appdata.is_some_and(Path::is_dir) {
        return appdata_home(None);
    }
    let Some(dir) = portable else {
        return appdata_home(None);
    };
    match fs::create_dir_all(&dir) {
        Ok(()) => Some(portable_home(dir)),
        Err(e) => appdata_home(Some(format!(
            "Hive could not make {} beside its program ({e}), so it keeps its files in {} \
             instead. To make it portable, move hive-app.exe to a folder you can write to.",
            dir.display(),
            appdata.map_or_else(String::new, |a| a.display().to_string()),
        ))),
    }
}

/// The files Hive keeps in its folder, closed even before they are made.
const OWN_FILES: &[&str] = &[
    "settings.json",
    "layout.json",
    "notes.json",
    "tasks.json",
    "antigravity.json",
    "antigravity",
    PROFILE_FROM,
];

/// Hive's own files, closed to sessions' preview tools and to the file pane (7b.46 review finding
/// 4): a portable `HiveData` can sit inside a listed project's folder (the exe run from its
/// `target\release`), and the profile holds the preview's sign-in cookies. Everything in `data`
/// (what is there now and [`OWN_FILES`]) but the default chat folder, whose chats open their own
/// files, and the WebView2 profile folder `profile`.
pub fn own_paths(data: &Path, profile: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = OWN_FILES.iter().map(|name| data.join(name)).collect();
    if let Ok(entries) = fs::read_dir(data) {
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_name() != crate::chat::DEFAULT_FOLDER && !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    if !paths.iter().any(|p| p == profile) {
        paths.push(profile.to_owned());
    }
    paths
}

/// Whether [`make_portable`] from `from` to `to` can go ahead, asked before Hive closes for it:
/// `from` is a folder, `to` is not there yet, and its folder takes a new folder (made and removed).
pub fn can_make_portable(from: &Path, to: &Path) -> Result<(), String> {
    if !from.is_dir() {
        return Err(format!("{} is not there to copy.", from.display()));
    }
    if to.exists() {
        return Err(format!(
            "{} is there already. Delete or rename it to start over.",
            to.display()
        ));
    }
    let probe = to.with_extension("probe");
    fs::create_dir_all(&probe).map_err(|e| {
        format!(
            "Hive cannot write beside its program ({e}): move hive-app.exe to a folder you can \
             write to first."
        )
    })?;
    let _ = fs::remove_dir(&probe);
    Ok(())
}

/// Copies an AppData Hive's folder `from` to `to` (beside the exe), leaving `from` as it is, and
/// notes `profile` (the WebView2 user data folder in use) for the next start to copy. The chat
/// folder in `from`, when the user had not picked another, is kept as an earlier chat folder, so
/// its sessions stay under Chat. Refuses a `to` that holds a folder already.
pub fn make_portable(from: &Path, to: &Path, profile: &Path) -> Result<(), String> {
    if to.exists() {
        return Err(format!(
            "{} is there already: Hive would be using it. Delete or rename it to start over.",
            to.display()
        ));
    }
    let staging = to.with_extension("making");
    let _ = fs::remove_dir_all(&staging);
    let made = copy_tree(from, &staging)
        .map_err(|e| {
            format!(
                "Hive's files could not be copied to {}: {e}",
                staging.display()
            )
        })
        .and_then(|()| keep_old_chats(from, &staging))
        .and_then(|()| {
            fs::write(staging.join(PROFILE_FROM), profile.display().to_string())
                .map_err(|e| format!("the note for the browser profile was not written: {e}"))
        })
        .and_then(|()| {
            fs::rename(&staging, to)
                .map_err(|e| format!("{} could not be put in place: {e}", to.display()))
        });
    if made.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    made
}

/// The default chat folder of `from` goes into the copied settings' earlier chat folders, when
/// chats used it (no other folder picked) and it exists.
fn keep_old_chats(from: &Path, to: &Path) -> Result<(), String> {
    let old = from.join(crate::chat::DEFAULT_FOLDER);
    if !old.is_dir() {
        return Ok(());
    }
    let (mut store, notice) = crate::settings::SettingsStore::load(to);
    if let Some(notice) = notice {
        return Err(format!("the copied settings did not read: {notice}"));
    }
    if store.settings().chat_folder.is_some() {
        return Ok(());
    }
    let old = old.display().to_string();
    let mut before = store.settings().chat_folders_before.clone();
    if !before.contains(&old) {
        before.insert(0, old);
    }
    store
        .change(|s| s.chat_folders_before = before)
        .map_err(|e| format!("the copied settings were not saved: {e}"))
}

/// At a start on `home` (portable), copies the profile [`make_portable`] noted into
/// [`PROFILE_DIR`], before WebView2 runs, waiting a while for the old Hive's browser to let go of
/// its files; then the note goes. A notice when the copy fell short.
pub fn take_profile(home: &Home) -> Option<String> {
    let note = home.data.join(PROFILE_FROM);
    let from = fs::read_to_string(&note).ok()?;
    let from = PathBuf::from(from.trim()).join(EBWEBVIEW);
    let to = home.profile.as_ref()?.join(EBWEBVIEW);
    let until = Instant::now() + PROFILE_WAIT;
    let mut left = Vec::new();
    loop {
        left.clear();
        let copied = copy_tree_skipping(&from, &to, &mut left);
        if copied.is_ok() && left.is_empty() {
            break;
        }
        if Instant::now() >= until {
            let _ = fs::remove_file(&note);
            return Some(match copied {
                Err(e) => format!(
                    "Hive is portable now, but its browser profile was not copied ({e}): pages in \
                     the preview start signed out."
                ),
                Ok(()) => format!(
                    "Hive is portable now; {} of its browser profile's files were in use and not \
                     copied, so a page in the preview may start signed out.",
                    left.len()
                ),
            });
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let _ = fs::remove_file(&note);
    None
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    let mut left = Vec::new();
    copy_tree_skipping(from, to, &mut left)?;
    match left.first() {
        None => Ok(()),
        Some(p) => Err(io::Error::other(format!(
            "{} could not be read",
            p.display()
        ))),
    }
}

/// Copies `from` into `to`, a file at a time; a file that will not copy is listed in `left` and
/// the rest go on. A file already copied whole (the same size) is skipped, so a retry is cheap.
fn copy_tree_skipping(from: &Path, to: &Path, left: &mut Vec<PathBuf>) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let path = entry.path();
        let target = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_tree_skipping(&path, &target, left)?;
        } else if kind.is_file() {
            let done = match (fs::metadata(&path), fs::metadata(&target)) {
                (Ok(a), Ok(b)) => a.len() == b.len(),
                _ => false,
            };
            if !done && fs::copy(&path, &target).is_err() {
                left.push(path);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("exe");
        let appdata = tmp.path().join("roaming").join("Hive");
        fs::create_dir_all(&exe).unwrap();
        (tmp, exe, appdata)
    }

    /// The user, 2026-12-05: portable by default; an AppData folder in use is kept; HIVE_DATA wins.
    #[test]
    fn the_rules_in_order() {
        let (_tmp, exe, appdata) = dirs();
        let named = exe.join("named");
        let home = choose(Some(&exe), Some(&appdata), Some(&named)).unwrap();
        assert_eq!(
            (home.kind, home.data, home.profile),
            (HomeKind::Named, named, None)
        );

        // A first start: HiveData is made beside the exe, with the profile under it.
        let home = choose(Some(&exe), Some(&appdata), None).unwrap();
        assert_eq!(home.kind, HomeKind::Portable);
        assert_eq!(home.data, exe.join(PORTABLE_DIR));
        assert_eq!(home.profile, Some(exe.join(PORTABLE_DIR).join(PROFILE_DIR)));
        assert!(home.data.is_dir() && home.notice.is_none());
        assert!(!appdata.exists(), "AppData is not touched");

        // HiveData there wins over AppData there.
        fs::create_dir_all(&appdata).unwrap();
        assert_eq!(
            choose(Some(&exe), Some(&appdata), None).unwrap().kind,
            HomeKind::Portable
        );
    }

    #[test]
    fn a_hive_already_on_appdata_stays_there() {
        let (_tmp, exe, appdata) = dirs();
        fs::create_dir_all(&appdata).unwrap();
        let home = choose(Some(&exe), Some(&appdata), None).unwrap();
        assert_eq!(
            (home.kind, &home.data, &home.profile),
            (HomeKind::AppData, &appdata, &None)
        );
        assert!(!exe.join(PORTABLE_DIR).exists(), "no HiveData made");
        assert!(home.notice.is_none());
        let info = home.info(Some(&exe));
        assert_eq!(
            info.portable,
            Some(exe.join(PORTABLE_DIR).display().to_string())
        );
    }

    /// A folder beside the exe that cannot be made (here a file is in the way): AppData, and why.
    #[test]
    fn an_exe_folder_that_cannot_hold_hivedata_falls_back_with_a_notice() {
        let (_tmp, exe, appdata) = dirs();
        fs::write(exe.join(PORTABLE_DIR), "a file in the way").unwrap();
        let home = choose(Some(&exe), Some(&appdata), None).unwrap();
        assert_eq!(home.kind, HomeKind::AppData);
        assert_eq!(home.data, appdata);
        let notice = home.notice.unwrap();
        assert!(
            notice.contains("could not make") && notice.contains("instead"),
            "{notice}"
        );
    }

    #[test]
    fn make_portable_copies_the_folder_and_keeps_the_old_chats() {
        let (_tmp, exe, appdata) = dirs();
        fs::create_dir_all(appdata.join("chat")).unwrap();
        fs::create_dir_all(appdata.join("antigravity")).unwrap();
        fs::write(appdata.join("antigravity").join("a.jsonl"), "row\n").unwrap();
        fs::write(appdata.join("layout.json"), "{}").unwrap();
        let profile = exe.join("old-profile");
        let to = exe.join(PORTABLE_DIR);
        make_portable(&appdata, &to, &profile).unwrap();
        assert_eq!(
            fs::read_to_string(to.join("antigravity").join("a.jsonl")).unwrap(),
            "row\n"
        );
        assert_eq!(fs::read_to_string(to.join("layout.json")).unwrap(), "{}");
        assert!(
            appdata.join("layout.json").is_file(),
            "the AppData copy stays"
        );
        assert_eq!(
            fs::read_to_string(to.join(PROFILE_FROM)).unwrap(),
            profile.display().to_string()
        );
        let (settings, _) = crate::settings::SettingsStore::load(&to);
        assert_eq!(
            settings.settings().chat_folders_before,
            vec![appdata.join("chat").display().to_string()]
        );
        assert!(
            make_portable(&appdata, &to, &profile).is_err(),
            "not over a HiveData there"
        );
        assert!(!to.with_extension("making").exists());
    }

    #[test]
    fn make_portable_is_checked_before_hive_closes_for_it() {
        let (_tmp, exe, appdata) = dirs();
        let to = exe.join(PORTABLE_DIR);
        assert!(can_make_portable(&appdata, &to).is_err(), "nothing to copy");
        fs::create_dir_all(&appdata).unwrap();
        can_make_portable(&appdata, &to).unwrap();
        assert!(
            !to.exists() && !to.with_extension("probe").exists(),
            "the check leaves nothing"
        );
        fs::create_dir_all(&to).unwrap();
        assert!(
            can_make_portable(&appdata, &to)
                .unwrap_err()
                .contains("there already")
        );
    }

    #[test]
    fn the_next_start_takes_the_profile_and_drops_the_note() {
        let (_tmp, exe, _) = dirs();
        let old = exe.join("old");
        fs::create_dir_all(old.join(EBWEBVIEW).join("Default")).unwrap();
        fs::write(old.join(EBWEBVIEW).join("Default").join("Cookies"), "c").unwrap();
        let data = exe.join(PORTABLE_DIR);
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join(PROFILE_FROM), old.display().to_string()).unwrap();
        let home = choose(Some(&exe), None, None).unwrap();
        assert_eq!(take_profile(&home), None);
        let copied = home
            .profile
            .unwrap()
            .join(EBWEBVIEW)
            .join("Default")
            .join("Cookies");
        assert_eq!(fs::read_to_string(copied).unwrap(), "c");
        assert!(!data.join(PROFILE_FROM).exists());
        // With no note, nothing happens.
        let home = choose(Some(&exe), None, None).unwrap();
        assert_eq!(take_profile(&home), None);
    }
}
