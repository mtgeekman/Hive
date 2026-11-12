//! The models a Codex session may run on, for the new-session picker's Codex group (7b.29).
//!
//! They come from `model/list` on a short-lived `codex app-server`, which starts no thread and
//! runs no turn (probe c09), asked the first time a new session's composer wants them (when it
//! takes the focus, the moment a Claude session's process is warmed), never at launch. A list
//! read is kept for the rest of the run. A read that failed (Codex not installed, not logged in,
//! too slow) is kept for [`RETRY_AFTER`], so a picker opened again does not start a process each
//! time, and then asked again.

use std::ffi::OsString;
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::sync::Mutex;
use ts_rs::TS;

use super::ModelChoice;

/// How long `codex app-server` may take to answer: its start, its login read and the list.
const READ_WITHIN: Duration = Duration::from_secs(20);

/// How long a failed read stands before the next asking reads again.
const RETRY_AFTER: Duration = Duration::from_secs(30);

/// Codex's models, as the picker lists them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CodexModels {
    /// In Codex's order; `value` is the model's id, which a turn takes.
    pub models: Vec<ModelChoice>,
    /// The model Codex runs when none is chosen.
    pub default_model: Option<String>,
    /// Whether Codex's Windows sandbox is set up: `Some(false)` when it is not, and the default
    /// preset's turns then run read-only (7b.29: c04 and c10 asked for workspace-write and ran
    /// read-only on a machine whose readiness said `notConfigured`); `None` when Codex did not
    /// say.
    pub sandbox_ready: Option<bool>,
}

pub(super) struct Catalog {
    program: OsString,
    env: Vec<(OsString, OsString)>,
    /// The last read and when it ended; held while a read runs, so two askings read once.
    read: Mutex<Option<(Instant, Result<CodexModels, String>)>>,
}

impl Catalog {
    pub(super) fn new(program: OsString, env: Vec<(OsString, OsString)>) -> Self {
        Self {
            program,
            env,
            read: Mutex::new(None),
        }
    }

    /// Whether the program is on this machine, on the `PATH` its process would get (7b.30).
    pub(super) fn installed(&self) -> bool {
        let path = self
            .env
            .iter()
            .rev()
            .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
            .map(|(_, v)| v.clone())
            .or_else(|| std::env::var_os("PATH"));
        super::installed(&self.program, path.as_deref())
    }

    pub(super) async fn models(&self) -> Result<CodexModels, String> {
        let mut read = self.read.lock().await;
        if let Some((at, kept)) = read.as_ref()
            && (kept.is_ok() || at.elapsed() < RETRY_AFTER)
        {
            return kept.clone();
        }
        let fresh = hive_protocol::driver::codex_models(
            &self.program,
            &self.env,
            &std::env::temp_dir(),
            READ_WITHIN,
        )
        .await
        .and_then(choices);
        *read = Some((Instant::now(), fresh.clone()));
        fresh
    }
}

/// The picker's choices from what was read: an entry that did not read is said, never dropped
/// unseen (none read at all is a failure).
fn choices(read: hive_protocol::driver::CodexModels) -> Result<CodexModels, String> {
    if read.models.is_empty() {
        return Err(if read.unread > 0 {
            format!(
                "None of the {} models Codex listed could be read.",
                read.unread
            )
        } else {
            "Codex listed no models.".into()
        });
    }
    if read.unread > 0 {
        eprintln!(
            "hive: {} of Codex's models did not read and are not offered",
            read.unread
        );
    }
    let default_model = read
        .models
        .iter()
        .find(|m| m.is_default)
        .map(|m| m.id.clone());
    let models = read
        .models
        .into_iter()
        .map(|m| ModelChoice {
            label: if m.display_name.is_empty() {
                m.id.clone()
            } else {
                m.display_name
            },
            description: (!m.description.is_empty()).then_some(m.description),
            resolved: Some(m.id.clone()),
            value: m.id,
            efforts: m
                .supported_reasoning_efforts
                .into_iter()
                .map(|e| e.reasoning_effort)
                .collect(),
        })
        .collect();
    Ok(CodexModels {
        models,
        default_model,
        sandbox_ready: read.sandbox.as_deref().map(|s| s == "ready"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use hive_protocol::codex::CodexModel;
    use serde_json::json;

    fn model(id: &str, name: &str, default: bool) -> CodexModel {
        serde_json::from_value(json!({
            "id": id, "displayName": name, "isDefault": default,
            "supportedReasoningEfforts": [{"reasoningEffort": "low"}, {"reasoningEffort": "high"}]
        }))
        .unwrap()
    }

    #[test]
    fn the_choices_keep_codexs_order_and_name_its_default() {
        let read = hive_protocol::driver::CodexModels {
            models: vec![model("a", "A", false), model("b", "", true)],
            unread: 1,
            sandbox: Some("notConfigured".into()),
        };
        let out = choices(read).unwrap();
        assert_eq!(out.default_model.as_deref(), Some("b"));
        let values: Vec<&str> = out.models.iter().map(|m| m.value.as_str()).collect();
        assert_eq!(values, ["a", "b"]);
        // A model with no display name shows its id.
        assert_eq!(out.models[1].label, "b");
        assert_eq!(out.models[0].efforts, ["low", "high"]);
        assert_eq!(out.models[0].resolved.as_deref(), Some("a"));
        assert_eq!(out.sandbox_ready, Some(false), "notConfigured is not ready");
        let ready = hive_protocol::driver::CodexModels {
            models: vec![model("a", "A", true)],
            unread: 0,
            sandbox: Some("ready".into()),
        };
        assert_eq!(choices(ready).unwrap().sandbox_ready, Some(true));
    }

    #[test]
    fn no_model_read_is_a_failure_that_says_why() {
        let none = |unread| hive_protocol::driver::CodexModels {
            models: Vec::new(),
            unread,
            sandbox: None,
        };
        assert_eq!(choices(none(0)), Err("Codex listed no models.".into()));
        assert_eq!(
            choices(none(2)),
            Err("None of the 2 models Codex listed could be read.".into())
        );
    }

    #[tokio::test]
    async fn a_failed_read_is_kept_a_while_and_a_good_one_for_the_run() {
        let missing = Catalog::new("hive-no-such-codex".into(), Vec::new());
        let first = missing.models().await;
        assert_eq!(
            first,
            Err("Codex is not installed (no codex on PATH).".into())
        );
        let at = missing.read.lock().await.as_ref().unwrap().0;
        // Asked again at once, the same failure without another start.
        assert_eq!(missing.models().await, first);
        assert_eq!(missing.read.lock().await.as_ref().unwrap().0, at);
        // Past the wait, it reads again.
        missing.read.lock().await.as_mut().unwrap().0 = Instant::now() - RETRY_AFTER;
        let _ = missing.models().await;
        assert!(missing.read.lock().await.as_ref().unwrap().0 > at);
    }
}
