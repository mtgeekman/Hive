//! Hive's own settings (Phase 7b.3, decided 2026-10-24): what the UI asks Hive to remember across
//! restarts. One versioned JSON file beside the layout (`settings.json` in the directory the
//! shell passes, `%APPDATA%\Hive`).
//!
//! Loading never fails ([`crate::versioned`]: a missing file is the defaults, a file that cannot
//! be read is moved aside, a newer Hive's file is read and never overwritten). Writes replace
//! the file through a temporary one (`layout::write_whole`).

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::engine::PlanUsage;
use crate::layout::write_whole;
use crate::versioned::{self, Words};

/// The schema written today.
pub const SETTINGS_VERSION: u32 = 3;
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
    /// Since version 3 (the settings page, Phase 7b.5): the conversation's typeface, a bundled
    /// face or one installed on the machine, by family name; `None` is Hive's own default.
    #[serde(default)]
    pub chat_font: Option<String>,
    /// Since version 3: the conversation's text size in pixels ([`CHAT_FONT_SIZES`]).
    #[serde(default)]
    pub chat_font_size: Option<u32>,
    /// Since version 3: the conversation's background, `#rrggbb` (decided 2026-10-27: the
    /// conversation only; the rail, panels and Hive view keep the app's ground).
    #[serde(default)]
    pub chat_ground: Option<String>,
    /// Since version 3: the folder Add project's picker opens in (decided 2026-10-27).
    #[serde(default)]
    pub project_folder: Option<String>,
    /// Since version 3: the preview pane's last address in each project, by project key (Phase
    /// 7b.5, enhancement preview-pane); an http or https address the user gave.
    #[serde(default)]
    pub previews: BTreeMap<String, String>,
}

/// The conversation's text sizes the settings page offers, in pixels.
pub const CHAT_FONT_SIZES: std::ops::RangeInclusive<u32> = 11..=24;

/// Why a font family name cannot be kept: empty, too long, or holding a quote, a backslash or a
/// control character (the name goes into a CSS `font-family` in quotes). `None` when it can.
pub fn font_problem(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        Some("a font needs a name")
    } else if name.chars().count() > 200 {
        Some("that font name is too long")
    } else if name
        .chars()
        .any(|c| c == '"' || c == '\\' || c.is_control())
    {
        Some("a font name cannot hold quotes, backslashes or control characters")
    } else {
        None
    }
}

/// Whether `colour` is `#` and six hexadecimal digits.
pub fn is_colour(colour: &str) -> bool {
    colour.len() == 7
        && colour.starts_with('#')
        && colour[1..].chars().all(|c| c.is_ascii_hexdigit())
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
        let words = Words {
            what: "settings",
            fresh: "from its default settings",
        };
        let loaded = versioned::load::<Settings>(&dir.join(FILE), SETTINGS_VERSION, &words);
        let store = SettingsStore {
            dir: dir.to_owned(),
            settings: loaded.value,
            read_only: loaded.read_only,
        };
        (store, loaded.notice)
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
    use std::fs;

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
