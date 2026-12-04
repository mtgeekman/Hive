//! The Antigravity sessions Hive started (7b.38, the user's choice of 2026-12-01): `agy` keeps
//! each conversation in files Hive cannot read, so Hive keeps this list, in its own folder
//! (`antigravity.json`), so a session shows in its project's tabs across restarts. Each record is
//! the session's id, its folder, its title as `agy` named it, and when it started and last moved.
//! Beside it, since 2026-12-02 (the user's choice), Hive keeps its own copy of each session's rows
//! (`antigravity/<id>.jsonl`, [`AgySessions::save_log`]), which a past session opens to; one with
//! no copy opens to no rows, and they come when the user loads it (`session/load`, which replays
//! it). The pickers' lists are kept here too.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::layout::{write_whole, write_whole_bytes};
use crate::versioned::{self, Words};

const FILE: &str = "antigravity.json";
const VERSION: u32 = 1;
/// The folder beside the list holding Hive's copy of each session's rows, `<id>.jsonl`.
const LOGS: &str = "antigravity";

/// The file Hive's copy of session `id` is kept in: none for an id that is not a plain name
/// (agy names its sessions by UUID), so no id reaches outside the folder.
fn log_name(id: &str) -> Option<String> {
    let plain = !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    plain.then(|| format!("{id}.jsonl"))
}

/// One Antigravity session Hive started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgyRecord {
    pub id: String,
    /// The folder it runs in.
    pub cwd: String,
    /// Its title, as `agy` named it (`session_info_update`).
    #[serde(default)]
    pub title: Option<String>,
    /// Milliseconds since the Unix epoch.
    pub started_ms: u64,
    pub updated_ms: u64,
}

/// One value a picker offers: what agy takes, and the name it shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgyChoice {
    pub value: String,
    pub name: String,
}

/// Antigravity's model, thinking level and mode lists as the newest session read them from agy
/// (its config options), which the pickers offer before any session is open (the user's choice
/// of 2026-12-01). Empty until a session has opened.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgyChoices {
    pub models: Vec<AgyChoice>,
    pub thought: Vec<AgyChoice>,
    pub modes: Vec<AgyChoice>,
}

impl AgyChoices {
    /// The lists in agy's config options (`model`, `thought_level`, `mode`).
    pub fn read(options: &[hive_protocol::acp::ConfigOption]) -> Self {
        let list = |id: &str| {
            options
                .iter()
                .find(|o| o.id == id)
                .map(|o| {
                    o.options
                        .iter()
                        .map(|v| AgyChoice {
                            value: v.value.clone(),
                            name: if v.name.is_empty() {
                                v.value.clone()
                            } else {
                                v.name.clone()
                            },
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        Self {
            models: list("model"),
            thought: list("thought_level"),
            modes: list("mode"),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.models.is_empty() && self.thought.is_empty() && self.modes.is_empty()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct AgyFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    sessions: BTreeMap<String, AgyRecord>,
    #[serde(default)]
    choices: AgyChoices,
    /// The last usage read (7b.39), shown "as of" its time until the next.
    #[serde(default)]
    usage: Option<crate::agy_usage::AgyUsage>,
}

pub struct AgySessions {
    dir: PathBuf,
    file: AgyFile,
    read_only: Option<String>,
}

impl AgySessions {
    /// Loads `dir/antigravity.json`, and anything the user should be told about how it was found.
    pub fn load(dir: &Path) -> (Self, Option<String>) {
        let words = Words {
            what: "Antigravity sessions",
            fresh: "with no Antigravity sessions listed",
        };
        let loaded = versioned::load::<AgyFile>(&dir.join(FILE), VERSION, &words);
        let store = Self {
            dir: dir.to_owned(),
            file: loaded.value,
            read_only: loaded.read_only,
        };
        (store, loaded.notice)
    }

    /// The pickers' lists as the newest session read them.
    pub fn choices(&self) -> AgyChoices {
        self.file.choices.clone()
    }

    /// Keeps `choices` for the pickers; writes only when they changed, and never an empty set.
    pub fn set_choices(&mut self, choices: AgyChoices) -> Result<(), String> {
        if choices.is_empty() || choices == self.file.choices {
            return Ok(());
        }
        let mut file = self.file.clone();
        file.choices = choices;
        file.version = VERSION;
        let saved = match &self.read_only {
            Some(why) => Err(io::Error::new(io::ErrorKind::PermissionDenied, why.clone())),
            None => write_whole(&self.dir, FILE, &file),
        };
        saved.map_err(|e| format!("Antigravity's model list was not saved: {e}"))?;
        self.file = file;
        Ok(())
    }

    /// Whether session `id` is one Hive lists.
    pub fn lists(&self, id: &str) -> bool {
        self.file.sessions.contains_key(id)
    }

    /// The last usage read, if any (7b.39).
    pub fn usage(&self) -> Option<crate::agy_usage::AgyUsage> {
        self.file.usage.clone()
    }

    /// Keeps `usage`, the newest read, across restarts.
    pub fn set_usage(&mut self, usage: crate::agy_usage::AgyUsage) -> Result<(), String> {
        let mut file = self.file.clone();
        file.usage = Some(usage);
        file.version = VERSION;
        let saved = match &self.read_only {
            Some(why) => Err(io::Error::new(io::ErrorKind::PermissionDenied, why.clone())),
            None => write_whole(&self.dir, FILE, &file),
        };
        saved.map_err(|e| format!("Antigravity's usage was not saved: {e}"))?;
        self.file = file;
        Ok(())
    }

    /// Hive's copy of session `id`'s rows, if it keeps one.
    pub fn read_log(&self, id: &str) -> Option<Vec<u8>> {
        let name = log_name(id)?;
        std::fs::read(self.dir.join(LOGS).join(name)).ok()
    }

    /// Keeps `bytes`, session `id`'s rows, as Hive's copy, which a past session opens to (the
    /// user's choice of 2026-12-02); never for an id that is not a plain name, nor while a newer
    /// Hive's list is kept here.
    pub fn save_log(&self, id: &str, bytes: &[u8]) -> Result<(), String> {
        let Some(name) = log_name(id) else {
            return Err(format!(
                "Antigravity named a session {id:?}, which Hive keeps no copy under"
            ));
        };
        if let Some(why) = &self.read_only {
            return Err(format!("Antigravity's rows were not saved: {why}"));
        }
        write_whole_bytes(&self.dir.join(LOGS), &name, bytes)
            .map_err(|e| format!("Antigravity's rows were not saved: {e}"))
    }

    /// Takes session `id` off the list (Remove from Hive, the user's choice of 2026-12-04), and
    /// hands back the path of Hive's copy of its rows when there is one, for the caller to move to
    /// the Recycle Bin. Refused for a session not listed, and while a newer Hive's list is kept.
    pub fn forget(&mut self, id: &str) -> Result<Option<PathBuf>, String> {
        let copy = self.copy(id)?;
        let mut file = self.file.clone();
        file.sessions.remove(id);
        file.version = VERSION;
        let saved = match &self.read_only {
            Some(why) => Err(io::Error::new(io::ErrorKind::PermissionDenied, why.clone())),
            None => write_whole(&self.dir, FILE, &file),
        };
        saved.map_err(|e| format!("The Antigravity session was not removed: {e}"))?;
        self.file = file;
        Ok(copy.filter(|p| p.is_file()))
    }

    /// The path of Hive's copy of listed session `id`'s rows, when there is one. Refused for a
    /// session not listed, and while a newer Hive's list is kept: [`AgySessions::forget`] would
    /// refuse it after the copy moved (review of b91e3de, finding 1).
    pub fn copy(&self, id: &str) -> Result<Option<PathBuf>, String> {
        if !self.lists(id) {
            return Err(format!("{id} is not an Antigravity session Hive lists"));
        }
        if let Some(why) = &self.read_only {
            return Err(format!("The Antigravity session was not removed: {why}"));
        }
        Ok(log_name(id)
            .map(|name| self.dir.join(LOGS).join(name))
            .filter(|p| p.is_file()))
    }

    /// Every session listed, in no order.
    pub fn records(&self) -> Vec<AgyRecord> {
        self.file.sessions.values().cloned().collect()
    }

    /// The sessions as the index lists them: an Antigravity session, its title agy's, with no
    /// file.
    pub fn sessions(&self) -> Vec<crate::index::Session> {
        self.file
            .sessions
            .values()
            .map(|r| crate::index::Session {
                id: r.id.clone(),
                file: PathBuf::from(format!("agy:{}", r.id)),
                size: 0,
                modified_ms: r.updated_ms,
                cwd: Some(r.cwd.clone()),
                started: None,
                title: r.title.clone(),
                title_from: if r.title.is_some() {
                    crate::index::TitleFrom::AiTitle
                } else {
                    crate::index::TitleFrom::None
                },
                last_prompt: None,
                first_user: None,
                engine: crate::index::Engine::Antigravity,
            })
            .collect()
    }

    /// Records session `id` in `cwd` as moving `at`, with `title` when agy named one (a record's
    /// title stays until agy names another); writes the file only when the record changed.
    pub fn record(
        &mut self,
        id: &str,
        cwd: &str,
        title: Option<&str>,
        at: u64,
    ) -> Result<(), String> {
        let mut file = self.file.clone();
        let record = file
            .sessions
            .entry(id.to_owned())
            .or_insert_with(|| AgyRecord {
                id: id.to_owned(),
                cwd: cwd.to_owned(),
                title: None,
                started_ms: at,
                updated_ms: at,
            });
        let before = record.clone();
        if let Some(title) = title.filter(|t| !t.trim().is_empty()) {
            record.title = Some(title.to_owned());
        }
        record.updated_ms = record.updated_ms.max(at);
        if *record == before && self.file.sessions.contains_key(id) {
            return Ok(());
        }
        file.version = VERSION;
        let saved = match &self.read_only {
            Some(why) => Err(io::Error::new(io::ErrorKind::PermissionDenied, why.clone())),
            None => write_whole(&self.dir, FILE, &file),
        };
        saved.map_err(|e| format!("the Antigravity session list was not saved: {e}"))?;
        self.file = file;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_is_kept_across_a_load_and_its_title_stays_until_another() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut store, notice) = AgySessions::load(tmp.path());
        assert!(notice.is_none());
        store.record("s1", "E:/p", None, 10).unwrap();
        store.record("s1", "E:/p", Some("Run echo"), 20).unwrap();
        store.record("s1", "E:/p", None, 30).unwrap();
        let (store, _) = AgySessions::load(tmp.path());
        let records = store.records();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].title.as_deref(), Some("Run echo"));
        assert_eq!((records[0].started_ms, records[0].updated_ms), (10, 30));
        assert_eq!(records[0].cwd, "E:/p");
    }

    #[test]
    fn the_pickers_lists_are_kept_and_an_empty_set_never_replaces_them() {
        use hive_protocol::acp::{ConfigOption, OptionValue};
        let tmp = tempfile::tempdir().unwrap();
        let (mut store, _) = AgySessions::load(tmp.path());
        let option = |id: &str, values: &[(&str, &str)]| ConfigOption {
            id: id.into(),
            name: id.into(),
            category: None,
            current_value: None,
            options: values
                .iter()
                .map(|(v, n)| OptionValue {
                    value: (*v).into(),
                    name: (*n).into(),
                    description: None,
                })
                .collect(),
        };
        let choices = AgyChoices::read(&[
            option("model", &[("gemini-4-neon", "Gemini 4 Neon")]),
            option("thought_level", &[("low", "Low"), ("high", "High")]),
            option("mode", &[("default", "Default")]),
        ]);
        store.set_choices(choices.clone()).unwrap();
        store.set_choices(AgyChoices::default()).unwrap();
        let (store, _) = AgySessions::load(tmp.path());
        assert_eq!(store.choices(), choices);
        assert_eq!(store.choices().models[0].name, "Gemini 4 Neon");
    }
}
