//! The folder this start keeps Hive's files in (7b.46): chosen once, first thing in `main`
//! ([`init`]), by [`hive_core::home::choose`]. A portable Hive tells Tauri before it builds
//! anything ([`apply`]): its app data folder is `HiveData` and its local data folder, every
//! webview's default profile (the main window's, each preview page's and a sign-in pop-up's),
//! `HiveData\WebView2`. Every later reader (the single-instance claim, the scan, the bridge's
//! pipe, Settings) asks [`get`].

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use hive_core::home::{Home, HomeInfo, HomeKind};
use tauri::utils::config::{AppDirectoriesOverride, AppDirectoryOverrides};

/// Hive's: another folder for its files (the benches, `cargo xtask try`).
const DATA_VAR: &str = "HIVE_DATA";
/// The argument a Hive Make portable starts again is given: the id of the Hive closing, which it
/// waits for before anything else (7b.46 review finding 1).
pub const AFTER: &str = "--after";
/// How long a start waits for the Hive that started it to end.
const AFTER_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// The process `--after` names, if this start was given one.
fn after(args: &[String]) -> Option<u32> {
    let at = args.iter().position(|a| a == AFTER)?;
    args.get(at + 1)?.parse().ok()
}

static HOME: OnceLock<Option<Home>> = OnceLock::new();
static NOTICE: OnceLock<Option<String>> = OnceLock::new();

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_owned))
}

/// Chooses the folder and takes a profile a move to portable left to copy, before WebView2 runs.
/// Called once, at the start of `main`.
pub fn init() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pid) = after(&args) {
        let _ = hive_platform::wait_for_exit(pid, AFTER_WAIT);
    }
    let appdata = std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Hive"));
    let named = std::env::var_os(DATA_VAR)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let home = hive_core::home::choose(exe_dir().as_deref(), appdata.as_deref(), named.as_deref());
    let mut notice = home.as_ref().and_then(|h| h.notice.clone());
    // A Make portable that failed as the last Hive closed (7b.46 review finding 1).
    if let Some(failed) = home
        .as_ref()
        .and_then(|h| hive_core::home::failure_told(&h.data))
    {
        notice = Some(failed);
    }
    if let Some(home) = home.as_ref().filter(|h| h.kind == HomeKind::Portable)
        && let Some(fell_short) = hive_core::home::take_profile(home)
    {
        notice = Some(fell_short);
    }
    let _ = HOME.set(home);
    let _ = NOTICE.set(notice);
}

/// Points Tauri's app folders at a portable Hive's (7b.46), before the app is built; AppData and a
/// folder `HIVE_DATA` names leave Tauri's own, as before.
pub fn apply<R: tauri::Runtime>(context: &mut tauri::Context<R>) {
    if let Some(home) = get()
        && let Some(profile) = &home.profile
    {
        context.config_mut().app.app_directories_override =
            Some(AppDirectoriesOverride::Directories(AppDirectoryOverrides {
                data: Some(home.data.clone()),
                local_data: Some(profile.clone()),
                ..AppDirectoryOverrides::default()
            }));
    }
}

/// The folder chosen at [`init`].
pub fn get() -> Option<&'static Home> {
    HOME.get().and_then(Option::as_ref)
}

/// What the user should hear about where this start keeps its files, once.
pub fn notice() -> Option<String> {
    NOTICE.get().cloned().flatten()
}

/// Hive's own files in `data` and the browser profile this start uses, to close to sessions'
/// preview tools and the file pane (7b.46 review finding 4): a portable Hive's profile, or the one
/// `WEBVIEW2_USER_DATA_FOLDER` names (a try, a bench), or Tauri's own, `%LOCALAPPDATA%\Hive`.
pub fn own_paths(data: &Path) -> Vec<PathBuf> {
    let profile = get()
        .and_then(|home| home.profile.clone())
        .or_else(|| std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").map(PathBuf::from))
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join("Hive")));
    // With no LOCALAPPDATA, no profile folder can be named; the data folder itself is not taken
    // for one, which would close its chat folder too (7b.46 re-review).
    let profile = profile.unwrap_or_else(|| data.join(hive_core::home::PROFILE_DIR));
    hive_core::home::own_paths(data, &profile)
}

/// What Settings shows.
pub fn info() -> Option<HomeInfo> {
    get().map(|home| home.info(exe_dir().as_deref()))
}

/// Whether Make portable can go ahead, before Hive closes for it: from AppData, with no
/// `HiveData` beside the exe yet and that folder writable.
pub fn check_portable() -> Result<(), String> {
    let (home, to) = portable_target()?;
    hive_core::home::can_make_portable(&home.data, &to)
}

fn portable_target() -> Result<(&'static Home, PathBuf), String> {
    let home = get().ok_or("Hive has no folder for its files")?;
    if home.kind != HomeKind::AppData {
        return Err(
            "Hive is not keeping its files in AppData, so there is nothing to move.".into(),
        );
    }
    let to = exe_dir()
        .ok_or("Hive cannot tell where its program is")?
        .join(hive_core::home::PORTABLE_DIR);
    Ok((home, to))
}

/// Settings' Make portable (7b.46), as Hive closes: copies Hive's folder beside the exe and notes
/// the browser profile for the next start to copy. Only from AppData.
pub fn make_portable() -> Result<(), String> {
    let (home, to) = portable_target()?;
    // The profile Tauri named: `%LOCALAPPDATA%\Hive`, WebView2's `EBWebView` inside it.
    let profile = std::env::var_os("LOCALAPPDATA")
        .map(|l| PathBuf::from(l).join("Hive"))
        .ok_or("LOCALAPPDATA is not set, so the browser profile cannot be found")?;
    hive_core::home::make_portable(&home.data, &to, &profile)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 7b.46 review finding 1: the Hive Make portable starts again names the one closing.
    #[test]
    fn a_start_after_make_portable_names_the_hive_it_waits_for() {
        let args = |a: &[&str]| a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(after(&args(&["hive-app.exe", AFTER, "4242"])), Some(4242));
        assert_eq!(after(&args(&["hive-app.exe"])), None);
        assert_eq!(after(&args(&["hive-app.exe", AFTER])), None);
        assert_eq!(after(&args(&["hive-app.exe", AFTER, "hive://x"])), None);
    }
}
