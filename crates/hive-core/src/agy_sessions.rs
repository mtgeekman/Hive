//! The Antigravity sessions Hive started (7b.38, the user's choice of 2026-12-01): `agy` keeps
//! each conversation in files Hive cannot read, so Hive keeps only this list, in its own folder
//! (`antigravity.json`), so a session shows in its project's tabs across restarts. Each record is
//! the session's id, its folder, its title as `agy` named it, and when it started and last moved;
//! never what was said. A past session opens to a notice, and its rows come when the user loads it
//! (`session/load`, which replays it).

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::layout::write_whole;
use crate::versioned::{self, Words};

const FILE: &str = "antigravity.json";
const VERSION: u32 = 1;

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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct AgyFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    sessions: BTreeMap<String, AgyRecord>,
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
}
