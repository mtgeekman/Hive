//! The small versioned JSON files Hive keeps beside the layout (`settings.json` since Phase 7b.3,
//! `notes.json` since 7b.4), loaded by one rule.
//!
//! Loading never fails, as the layout's does not: a missing file is the defaults; a file that
//! cannot be read is moved aside (`<file>.bad-<seconds>`) and Hive starts from the defaults,
//! saying so; a file from a newer Hive is read as far as it can be and never overwritten. Its
//! version is read first, as the layout's migrate does, so a newer file is never set aside
//! whatever shape its fields have now (review RV1).

use std::fs;
use std::io;
use std::path::Path;

use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::layout::set_aside;

/// How a file's notices name what it holds.
pub(crate) struct Words {
    /// "settings": "... settings will not be saved".
    pub what: &'static str,
    /// "from its default settings": "... and Hive started from its default settings".
    pub fresh: &'static str,
}

/// What loading a file found.
pub(crate) struct Loaded<T> {
    pub value: T,
    /// Why saving is refused: the file is a newer Hive's, or could not be read or moved aside.
    pub read_only: Option<String>,
    /// What the user should be told about how the file was found.
    pub notice: Option<String>,
}

/// Loads `path`, a file whose `version` this Hive writes as `current`.
pub(crate) fn load<T: DeserializeOwned + Default>(
    path: &Path,
    current: u32,
    words: &Words,
) -> Loaded<T> {
    let what = words.what;
    let refused = |why: String| Loaded {
        value: T::default(),
        read_only: Some(why.clone()),
        notice: Some(why),
    };
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Loaded {
                value: T::default(),
                read_only: None,
                notice: None,
            };
        }
        Err(e) => {
            return refused(format!(
                "{} could not be read ({e}); {what} will not be saved",
                path.display()
            ));
        }
    };
    let read = serde_json::from_str::<Value>(&text).and_then(|value| {
        let version = value.get("version").and_then(Value::as_u64).unwrap_or(0);
        if version > u64::from(current) {
            return Ok(Err((version, T::deserialize(&value).unwrap_or_default())));
        }
        serde_json::from_value::<T>(value).map(Ok)
    });
    match read {
        Ok(Ok(value)) => Loaded {
            value,
            read_only: None,
            notice: None,
        },
        Ok(Err((version, value))) => {
            let why = format!(
                "{} was written by a newer Hive ({what} version {version}); {what} will not be saved",
                path.display()
            );
            Loaded {
                value,
                read_only: Some(why.clone()),
                notice: Some(why),
            }
        }
        Err(error) => match set_aside(path) {
            Ok(aside) => Loaded {
                value: T::default(),
                read_only: None,
                notice: Some(format!(
                    "{} could not be read ({error}); it was kept as {} and Hive started {}",
                    path.display(),
                    aside.display(),
                    words.fresh
                )),
            },
            Err(e) => refused(format!(
                "{} could not be read ({error}) or moved aside ({e}); {what} will not be saved",
                path.display()
            )),
        },
    }
}
