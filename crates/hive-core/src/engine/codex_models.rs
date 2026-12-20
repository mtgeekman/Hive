//! The models a Codex session may run on, for the new-session picker's Codex group (7b.29).
//!
//! Since 7b.31 (the user's choice of 2026-11-12, "cache first, live process refreshes") they come
//! first from Codex's own `models_cache.json` (`codex_paths::models_cache`; read only, its
//! `identity` never read), so no process starts just to list them. Each Codex session's process,
//! once initialized, asks `model/list` and `windowsSandbox/readiness` (probe c14), and what it
//! reads replaces the list for the rest of the run, the default model and the sandbox's
//! readiness with it, which the cache does not hold. With no cache file and no session run yet,
//! there is no list, and the picker says why.

use std::ffi::OsString;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::ModelChoice;

/// Codex's models, as the picker lists them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CodexModels {
    /// In Codex's order; `value` is the model's id, which a turn takes.
    pub models: Vec<ModelChoice>,
    /// The model Codex runs when none is chosen; `None` when not known (the cache names none).
    pub default_model: Option<String>,
    /// Whether Codex's Windows sandbox is set up: `Some(false)` when it is not, and the default
    /// preset's turns then run read-only (7b.29: c04 and c10 asked for workspace-write and ran
    /// read-only on a machine whose readiness said `notConfigured`); `None` when Codex did not
    /// say, or no session has asked yet.
    pub sandbox_ready: Option<bool>,
}

pub(super) struct Catalog {
    program: OsString,
    env: Vec<(OsString, OsString)>,
    /// Codex's `models_cache.json`, when Codex keeps a data directory here.
    cache: Option<PathBuf>,
    /// The newest list a session's process read this run (7b.31), which wins over the cache.
    live: std::sync::Mutex<Option<CodexModels>>,
}

impl Catalog {
    pub(super) fn new(
        program: OsString,
        env: Vec<(OsString, OsString)>,
        cache: Option<PathBuf>,
    ) -> Self {
        Self {
            program,
            env,
            cache,
            live: std::sync::Mutex::new(None),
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

    /// The list a session's process read (7b.31): it stands for the rest of the run.
    pub(super) fn refreshed(&self, models: CodexModels) {
        *self.live.lock().unwrap_or_else(|e| e.into_inner()) = Some(models);
    }

    /// Whether Codex's Windows sandbox is set up, as a session read it this run; `None` before
    /// one has, or when Codex did not say.
    pub(super) fn sandbox_ready(&self) -> Option<bool> {
        self.live
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .and_then(|m| m.sandbox_ready)
    }

    /// The newest list a session read this run, else the cache's as it stands now.
    pub(super) async fn models(&self) -> Result<CodexModels, String> {
        let live = self.live.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(live) = live {
            return Ok(live);
        }
        let Some(cache) = &self.cache else {
            return Err("Codex keeps no data folder on this machine.".into());
        };
        // A small file, read on the task the caller spawned for the list.
        match std::fs::read_to_string(cache) {
            Ok(text) => from_cache(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(
                "Codex has not listed its models on this machine yet: they show once a Codex \
                 session has run here, or Codex itself has."
                    .into(),
            ),
            Err(e) => Err(format!("Codex's list of its models could not be read: {e}")),
        }
    }
}

/// `models_cache.json` as Hive reads it: its models only. The file's other fields, its
/// `identity` among them, are never named, so never read into anything.
#[derive(Deserialize)]
struct CacheFile {
    #[serde(default)]
    models: Vec<serde_json::Value>,
}

/// One model in the cache (seen as written by Codex 0.169.0, 2026-11-13).
#[derive(Deserialize)]
struct CacheModel {
    slug: String,
    #[serde(default, deserialize_with = "hive_protocol::json::or_default")]
    display_name: String,
    #[serde(default, deserialize_with = "hive_protocol::json::or_default")]
    description: String,
    /// `list` for a model the picker offers; `hide` (or anything else) for one it does not.
    #[serde(default, deserialize_with = "hive_protocol::json::or_default")]
    visibility: String,
    /// Codex's order, lowest first.
    #[serde(default, deserialize_with = "hive_protocol::json::or_default")]
    priority: i64,
    #[serde(default, deserialize_with = "hive_protocol::json::or_default")]
    supported_reasoning_levels: Vec<CacheLevel>,
}

#[derive(Deserialize)]
struct CacheLevel {
    effort: String,
}

/// The picker's choices from the cache's text (7b.31): the models it lists, in Codex's order.
/// The cache names no default and says nothing of the sandbox: both are left unknown. A model
/// that does not read is said and left out; none listed is a failure.
pub(super) fn from_cache(text: &str) -> Result<CodexModels, String> {
    let file: CacheFile = serde_json::from_str(text)
        .map_err(|e| format!("Codex's list of its models did not read: {e}"))?;
    let mut unread = 0;
    let mut models: Vec<CacheModel> = file
        .models
        .into_iter()
        .filter_map(|m| match serde_json::from_value::<CacheModel>(m) {
            Ok(model) => Some(model),
            Err(_) => {
                unread += 1;
                None
            }
        })
        .filter(|m| m.visibility == "list")
        .collect();
    if unread > 0 {
        eprintln!("hive: {unread} of the models in Codex's cache did not read and are not offered");
    }
    if models.is_empty() {
        return Err("Codex's list of its models holds none Hive can offer.".into());
    }
    models.sort_by_key(|m| m.priority);
    Ok(CodexModels {
        models: models
            .into_iter()
            .map(|m| ModelChoice {
                label: if m.display_name.is_empty() {
                    m.slug.clone()
                } else {
                    m.display_name
                },
                description: (!m.description.is_empty()).then_some(m.description),
                resolved: Some(m.slug.clone()),
                value: m.slug,
                efforts: m
                    .supported_reasoning_levels
                    .into_iter()
                    .map(|l| l.effort)
                    .collect(),
            })
            .collect(),
        default_model: None,
        sandbox_ready: None,
    })
}

/// The picker's choices from what was read: an entry that did not read is said, never dropped
/// unseen (none read at all is a failure).
pub(super) fn choices(read: hive_protocol::driver::CodexModels) -> Result<CodexModels, String> {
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

    fn cache() -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/codex-0.167.2/cache/models_cache.json");
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn the_cache_lists_the_models_codex_offers_in_its_order() {
        let read = from_cache(&cache()).unwrap();
        let values: Vec<&str> = read.models.iter().map(|m| m.value.as_str()).collect();
        // As c09's model/list gave them: the hidden left out.
        assert_eq!(values, ["gpt-6-luna", "gpt-5.6-terra", "gpt-5.6-luna"]);
        assert_eq!(read.models[1].label, "GPT-5.6-Terra");
        assert_eq!(
            read.models[1].efforts,
            ["low", "medium", "high", "xhigh", "max", "ultra"]
        );
        assert_eq!(read.models[1].resolved.as_deref(), Some("gpt-5.6-terra"));
        assert_eq!(read.default_model, None, "the cache names no default");
        assert_eq!(read.sandbox_ready, None);
    }

    #[test]
    fn a_cache_model_that_does_not_read_is_left_out_and_none_is_a_failure() {
        let text = json!({"models": [
            {"slug": "b", "visibility": "list", "priority": 2},
            {"display_name": "no slug", "visibility": "list"},
            {"slug": "a", "display_name": "A", "visibility": "list", "priority": 1,
             "supported_reasoning_levels": "not a list"},
            {"slug": "h", "visibility": "hide", "priority": 0},
            {"slug": "n", "visibility": "new-kind", "priority": 0}
        ]})
        .to_string();
        let read = from_cache(&text).unwrap();
        let values: Vec<&str> = read.models.iter().map(|m| m.value.as_str()).collect();
        assert_eq!(values, ["a", "b"]);
        assert!(
            read.models[0].efforts.is_empty(),
            "a changed shape reads as none"
        );
        assert_eq!(read.models[1].label, "b", "no name shows the slug");
        assert!(from_cache(r#"{"models": []}"#).is_err());
        assert!(from_cache(r#"{"models": [{"slug": "h", "visibility": "hide"}]}"#).is_err());
        assert!(from_cache("not json").unwrap_err().contains("did not read"));
    }

    #[tokio::test]
    async fn a_list_a_session_read_wins_over_the_cache_and_no_cache_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("models_cache.json");
        let catalog = Catalog::new("codex".into(), Vec::new(), Some(path.clone()));
        let missing = catalog.models().await.unwrap_err();
        assert!(missing.contains("has not listed its models"), "{missing}");
        std::fs::write(&path, cache()).unwrap();
        assert_eq!(catalog.models().await.unwrap().models.len(), 3);
        let live = CodexModels {
            models: Vec::new(),
            default_model: Some("gpt-6-luna".into()),
            sandbox_ready: Some(true),
        };
        catalog.refreshed(live.clone());
        assert_eq!(catalog.models().await.unwrap(), live);
        let none = Catalog::new("codex".into(), Vec::new(), None);
        assert!(none.models().await.is_err());
    }
}
