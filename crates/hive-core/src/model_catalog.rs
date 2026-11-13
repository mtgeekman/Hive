//! Claude's models from Claude Code's own model catalog (7b.31, the user's choice of 2026-11-12,
//! "cache first, live process refreshes"): the new-session picker's Claude group before any
//! process is warm. A live process's `initialize` answer, read as each session's process comes up,
//! still names the session's models; this list stands only until then.
//!
//! The catalog (`claude_paths::model_catalog`) is undocumented and version-coupled. Version 2, as
//! Claude Code 2.1.322 writes it, holds `catalog.config.models` (each an `id`, `name`,
//! `description`, a `section` of `main` or `overflow` and its `runtime.effort_levels`) and
//! `provider_alias_targets` (an alias such as `opus` and the id it runs as). The list a process
//! gives is read here as p00 recorded it: a Default row, the `main` models under their aliases,
//! then the rest under their ids. Another version, or a file that does not read, gives no list,
//! so the picker waits for a process as before. Only those fields are named, so the file's others
//! (its `organizationUuid` among them) are never read into anything.

use std::collections::HashMap;

use serde::Deserialize;

use crate::engine::ModelChoice;

/// The one version of the catalog this Hive reads.
pub const CATALOG_VERSION: u64 = 2;

#[derive(Deserialize)]
struct CatalogFile {
    #[serde(default)]
    version: Option<u64>,
    #[serde(default)]
    catalog: Option<Catalog>,
}

#[derive(Deserialize)]
struct Catalog {
    #[serde(default)]
    config: Option<Config>,
}

#[derive(Deserialize)]
struct Config {
    #[serde(default)]
    models: Vec<serde_json::Value>,
    #[serde(default, deserialize_with = "hive_protocol::json::or_default")]
    provider_alias_targets: HashMap<String, AliasTarget>,
}

#[derive(Deserialize)]
struct AliasTarget {
    #[serde(default)]
    default: Option<String>,
}

#[derive(Deserialize)]
struct CatalogModel {
    id: String,
    #[serde(default, deserialize_with = "hive_protocol::json::or_default")]
    name: String,
    #[serde(default, deserialize_with = "hive_protocol::json::or_default")]
    description: String,
    #[serde(default, deserialize_with = "hive_protocol::json::or_default")]
    section: String,
    #[serde(default, deserialize_with = "hive_protocol::json::or_none")]
    runtime: Option<Runtime>,
}

#[derive(Deserialize)]
struct Runtime {
    #[serde(default, deserialize_with = "hive_protocol::json::or_default")]
    effort_levels: Vec<String>,
}

/// The picker's Claude choices from the catalog's text, or why there are none.
pub fn claude_choices(text: &str) -> Result<Vec<ModelChoice>, String> {
    let file: CatalogFile = serde_json::from_str(text)
        .map_err(|e| format!("Claude Code's model catalog did not read: {e}"))?;
    match file.version {
        Some(CATALOG_VERSION) => {}
        Some(other) => {
            return Err(format!(
                "Claude Code's model catalog is version {other}, which this Hive does not read."
            ));
        }
        None => return Err("Claude Code's model catalog names no version.".into()),
    }
    let config = file
        .catalog
        .and_then(|c| c.config)
        .ok_or("Claude Code's model catalog holds no models.")?;
    // The alias a model is listed under: the one whose target it is.
    let alias_of: HashMap<&str, &str> = config
        .provider_alias_targets
        .iter()
        .filter_map(|(alias, target)| Some((target.default.as_deref()?, alias.as_str())))
        .collect();
    let mut unread = 0;
    let models: Vec<CatalogModel> = config
        .models
        .into_iter()
        .filter_map(|m| match serde_json::from_value::<CatalogModel>(m) {
            Ok(model) => Some(model),
            Err(_) => {
                unread += 1;
                None
            }
        })
        .collect();
    if unread > 0 {
        eprintln!(
            "hive: {unread} of the models in Claude Code's catalog did not read and are not offered"
        );
    }
    if models.is_empty() {
        return Err("Claude Code's model catalog holds no models Hive can offer.".into());
    }
    let mut choices = vec![ModelChoice {
        value: "default".into(),
        label: "Default".into(),
        description: Some("The model Claude Code picks for your account".into()),
        resolved: None,
        efforts: Vec::new(),
    }];
    choices.extend(models.into_iter().map(|m| {
        let alias = (m.section == "main")
            .then(|| alias_of.get(m.id.as_str()))
            .flatten();
        ModelChoice {
            value: alias.map_or_else(|| m.id.clone(), |a| (*a).to_owned()),
            label: if m.name.is_empty() {
                m.id.clone()
            } else {
                m.name
            },
            description: (!m.description.is_empty()).then_some(m.description),
            resolved: Some(m.id),
            efforts: m.runtime.map(|r| r.effort_levels).unwrap_or_default(),
        }
    }));
    Ok(choices)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/cli-2.1.322/model-catalog/account-cc.json");
        std::fs::read_to_string(path).unwrap()
    }

    /// The values the live list p00 recorded on 2.1.322 gives, in its order.
    #[test]
    fn the_catalog_reads_as_a_live_process_lists_its_models() {
        let choices = claude_choices(&fixture()).unwrap();
        let values: Vec<&str> = choices.iter().map(|c| c.value.as_str()).collect();
        assert_eq!(
            values,
            [
                "default",
                "opus",
                "fable",
                "sonnet",
                "haiku",
                "claude-fable-5-1",
                "claude-haiku-4-5-20251001",
                "claude-sonnet-5",
                "claude-opus-5",
                "claude-fable-5",
                "claude-opus-4-8",
                "claude-opus-4-7",
                "claude-opus-4-6",
                "claude-sonnet-4-6",
            ]
        );
        let opus = &choices[1];
        assert_eq!(opus.label, "Opus 5.5");
        assert_eq!(opus.resolved.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(opus.efforts, ["low", "medium", "high", "xhigh", "max"]);
        let haiku_45 = &choices[6];
        assert!(haiku_45.efforts.is_empty(), "it takes no effort");
        assert_eq!(choices[0].resolved, None, "the catalog names no default");
    }

    #[test]
    fn another_version_or_a_changed_shape_gives_no_list_or_leaves_a_model_out() {
        let at = |version: serde_json::Value, models: serde_json::Value| {
            json!({"version": version, "catalog": {"config": {"models": models,
                "provider_alias_targets": {"opus": {"default": "claude-opus-9"}}}}})
            .to_string()
        };
        let one = json!([{"id": "claude-opus-9", "name": "Opus 9", "section": "main",
            "runtime": {"effort_levels": ["low"]}}]);
        assert!(
            claude_choices(&at(json!(3), one.clone()))
                .unwrap_err()
                .contains("version 3")
        );
        assert!(claude_choices(r#"{"catalog": {}}"#).is_err());
        assert!(claude_choices("not json").is_err());
        assert!(claude_choices(&at(json!(2), json!([]))).is_err());
        // A model with no id is left out; a runtime of another shape reads as no efforts.
        let mixed = json!([{"name": "no id"},
            {"id": "claude-opus-9", "section": "main", "runtime": "changed"},
            {"id": "claude-x", "section": "overflow", "name": ""}]);
        let choices = claude_choices(&at(json!(2), mixed)).unwrap();
        let values: Vec<&str> = choices.iter().map(|c| c.value.as_str()).collect();
        assert_eq!(values, ["default", "opus", "claude-x"]);
        assert!(choices[1].efforts.is_empty());
        assert_eq!(choices[1].label, "claude-opus-9", "no name shows the id");
        // An alias's model listed outside `main` keeps its id, as the live list does.
        let overflow = json!([{"id": "claude-opus-9", "section": "overflow"}]);
        let choices = claude_choices(&at(json!(2), overflow)).unwrap();
        assert_eq!(choices[1].value, "claude-opus-9");
    }
}
