//! Hive's own settings (Phase 7b.3, decided 2026-10-24): what the UI asks Hive to remember across
//! restarts. One versioned JSON file beside the layout (`settings.json` in the directory the
//! shell passes, `%APPDATA%\Hive`).
//!
//! Loading never fails, as the layout's does not: a missing file is the defaults; a file that
//! cannot be read is moved aside (`settings.json.bad-<seconds>`) and Hive starts from the
//! defaults, saying so; a file from a newer Hive is read as far as it can be and never
//! overwritten. Writes replace the file through a temporary one (`layout::write_whole`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::engine::PlanUsage;
use crate::layout::{set_aside, write_whole};

/// The schema written today.
pub const SETTINGS_VERSION: u32 = 2;
const FILE: &str = "settings.json";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(default)]
    pub version: u32,
    /// The tool calls timeline's pixels a second, as last picked.
    #[serde(default)]
    pub timeline_zoom: Option<u32>,
    /// The plan's usage limits as last reported, for the top bar until a process Hive runs
    /// reports them again.
    #[serde(default)]
    pub plan_usage: Option<PlanUsage>,
    /// Since version 2: whether the chat's rail is open, showing each project's name.
    #[serde(default)]
    pub rail_open: bool,
}

pub struct SettingsStore {
    dir: PathBuf,
    settings: Settings,
    /// Why saving is refused: the file is a newer Hive's, or could not be read or moved aside.
    read_only: Option<String>,
}

impl SettingsStore {
    /// Loads `dir/settings.json`, and anything the user should be told about how it was found.
    pub fn load(dir: &Path) -> (Self, Option<String>) {
        let path = dir.join(FILE);
        let store = |settings, read_only| SettingsStore {
            dir: dir.to_owned(),
            settings,
            read_only,
        };
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return (store(Settings::default(), None), None);
            }
            Err(e) => {
                let why = format!(
                    "{} could not be read ({e}); settings will not be saved",
                    path.display()
                );
                return (store(Settings::default(), Some(why.clone())), Some(why));
            }
        };
        // The version first, as the layout's migrate does: a newer Hive's file is read as far as
        // it can be and never set aside, whatever shape its fields have now (review RV1).
        let read = serde_json::from_str::<Value>(&text).and_then(|value| {
            let version = value.get("version").and_then(Value::as_u64).unwrap_or(0);
            if version > u64::from(SETTINGS_VERSION) {
                return Ok(Err((
                    version,
                    Settings::deserialize(&value).unwrap_or_default(),
                )));
            }
            serde_json::from_value::<Settings>(value).map(Ok)
        });
        match read {
            Ok(Ok(settings)) => (store(settings, None), None),
            Ok(Err((version, settings))) => {
                let why = format!(
                    "{} was written by a newer Hive (settings version {version}); settings will not be saved",
                    path.display()
                );
                (store(settings, Some(why.clone())), Some(why))
            }
            Err(error) => match set_aside(&path) {
                Ok(aside) => {
                    let notice = format!(
                        "{} could not be read ({error}); it was kept as {} and Hive started from its default settings",
                        path.display(),
                        aside.display()
                    );
                    (store(Settings::default(), None), Some(notice))
                }
                Err(e) => {
                    let why = format!(
                        "{} could not be read ({error}) or moved aside ({e}); settings will not be saved",
                        path.display()
                    );
                    (store(Settings::default(), Some(why.clone())), Some(why))
                }
            },
        }
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Changes the settings and writes them; the change holds for this run even when the write
    /// is refused or fails, which the error says.
    pub fn change(&mut self, edit: impl FnOnce(&mut Settings)) -> io::Result<()> {
        edit(&mut self.settings);
        self.settings.version = SETTINGS_VERSION;
        if let Some(why) = &self.read_only {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, why.clone()));
        }
        write_whole(&self.dir, FILE, &self.settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_is_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let (store, notice) = SettingsStore::load(dir.path());
        assert_eq!(store.settings(), &Settings::default());
        assert_eq!(notice, None);
    }

    #[test]
    fn a_change_is_written_and_read_back_by_the_next_run() {
        let dir = tempfile::tempdir().unwrap();
        let (mut store, _) = SettingsStore::load(dir.path());
        store.change(|s| s.timeline_zoom = Some(50)).unwrap();
        let (again, notice) = SettingsStore::load(dir.path());
        assert_eq!(again.settings().timeline_zoom, Some(50));
        assert_eq!(again.settings().version, SETTINGS_VERSION);
        assert_eq!(notice, None);
        assert!(!dir.path().join("settings.json.tmp").exists());
    }

    #[test]
    fn a_file_that_cannot_be_read_is_set_aside_and_the_defaults_used() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(FILE), "{ not json").unwrap();
        let (mut store, notice) = SettingsStore::load(dir.path());
        assert_eq!(store.settings(), &Settings::default());
        assert!(notice.unwrap().contains("default settings"));
        let names: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            names.iter().any(|n| n.starts_with("settings.json.bad-")),
            "{names:?}"
        );
        // And the next change writes a good file.
        store.change(|s| s.timeline_zoom = Some(2)).unwrap();
        assert_eq!(
            SettingsStore::load(dir.path()).0.settings().timeline_zoom,
            Some(2)
        );
    }

    #[test]
    fn a_newer_hives_file_is_read_and_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let newer = r#"{"version": 99, "timelineZoom": 10, "somethingNew": true}"#;
        fs::write(dir.path().join(FILE), newer).unwrap();
        let (mut store, notice) = SettingsStore::load(dir.path());
        assert_eq!(store.settings().timeline_zoom, Some(10));
        assert!(notice.unwrap().contains("newer Hive"));
        assert!(store.change(|s| s.timeline_zoom = Some(50)).is_err());
        assert_eq!(
            store.settings().timeline_zoom,
            Some(50),
            "this run keeps the change"
        );
        assert_eq!(fs::read_to_string(dir.path().join(FILE)).unwrap(), newer);
    }

    #[test]
    fn a_field_of_another_shape_sets_the_file_aside() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(FILE),
            r#"{"version": 1, "timelineZoom": "wide"}"#,
        )
        .unwrap();
        let (store, notice) = SettingsStore::load(dir.path());
        assert_eq!(store.settings().timeline_zoom, None);
        assert!(notice.is_some());
    }
}
