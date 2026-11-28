//! Pillar 3, Hive stays offline: no product crate may depend on an HTTP client.
//!
//! Reads the resolved graph from `cargo metadata --filter-platform` for each target Hive
//! builds for, and walks the normal (shipped) dependencies of every workspace member under
//! `crates/` or `src-tauri/`. Build and dev dependencies never ship and are not walked.
//!
//! The per-target graph matters: `Cargo.lock` lists `reqwest` because tauri 2.13.0 depends on
//! it for Android and iOS only, so a lockfile grep would fail a clean tree.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::process::Command;

use serde_json::Value;

use super::Violation;

pub const GATE: &str = "pillar-3-http-deps";
const TARGETS: &[&str] = &["x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"];
const PRODUCT_DIRS: &[&str] = &["crates", "src-tauri"];

/// Crates whose only job is making network requests, or Tauri plugins that do.
const CLIENTS: &[&str] = &[
    "reqwest",
    "ureq",
    "isahc",
    "surf",
    "attohttpc",
    "curl",
    "minreq",
    "awc",
    "tungstenite",
    "tokio-tungstenite",
    "async-tungstenite",
    "tauri-plugin-http",
    "tauri-plugin-websocket",
    "tauri-plugin-updater",
    "tauri-plugin-upload",
];

pub fn check(root: &Path) -> Result<Vec<Violation>, String> {
    let mut found = Vec::new();
    for target in TARGETS {
        let metadata = cargo_metadata(root, target)?;
        found.extend(http_clients(&metadata, target)?);
    }
    Ok(found)
}

pub(super) fn cargo_metadata(root: &Path, target: &str) -> Result<Value, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let out = Command::new(cargo)
        .args([
            "metadata",
            "--format-version",
            "1",
            "--locked",
            "--filter-platform",
            target,
        ])
        .arg("--manifest-path")
        .arg(root.join("Cargo.toml"))
        .output()
        .map_err(|e| format!("cannot run cargo metadata: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "cargo metadata --filter-platform {target} failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("cargo metadata output is not JSON: {e}"))
}

/// Whether a resolved package, with its enabled features, is an HTTP client.
fn is_client(name: &str, features: &[&str]) -> bool {
    match name {
        "hyper" => features.contains(&"client"),
        "hyper-util" => features
            .iter()
            .any(|f| *f == "client" || *f == "client-legacy"),
        _ => CLIENTS.contains(&name),
    }
}

struct Node<'a> {
    name: &'a str,
    features: Vec<&'a str>,
    normal_deps: Vec<&'a str>,
}

fn http_clients(metadata: &Value, target: &str) -> Result<Vec<Violation>, String> {
    let shape = |what: &str| format!("cargo metadata output has no {what}");
    let workspace_root = metadata["workspace_root"]
        .as_str()
        .ok_or_else(|| shape("workspace_root"))?;
    let packages = metadata["packages"]
        .as_array()
        .ok_or_else(|| shape("packages"))?;
    let manifests: HashMap<&str, &str> = packages
        .iter()
        .filter_map(|p| Some((p["id"].as_str()?, p["manifest_path"].as_str()?)))
        .collect();

    let resolve = metadata["resolve"]["nodes"]
        .as_array()
        .ok_or_else(|| shape("resolve.nodes"))?;
    let names: HashMap<&str, &str> = packages
        .iter()
        .filter_map(|p| Some((p["id"].as_str()?, p["name"].as_str()?)))
        .collect();
    let mut nodes: HashMap<&str, Node> = HashMap::new();
    for node in resolve {
        let Some(id) = node["id"].as_str() else {
            continue;
        };
        let features = node["features"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let normal_deps = node["deps"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|d| {
                d["dep_kinds"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|k| k["kind"].is_null())
            })
            .filter_map(|d| d["pkg"].as_str())
            .collect();
        nodes.insert(
            id,
            Node {
                name: names.get(id).copied().unwrap_or(id),
                features,
                normal_deps,
            },
        );
    }

    let mut found = Vec::new();
    let members = metadata["workspace_members"]
        .as_array()
        .ok_or_else(|| shape("workspace_members"))?;
    for member in members.iter().filter_map(Value::as_str) {
        let Some(manifest) = manifests.get(member) else {
            continue;
        };
        let Some(rel) = Path::new(manifest).strip_prefix(workspace_root).ok() else {
            continue;
        };
        let in_product = rel
            .components()
            .next()
            .is_some_and(|c| PRODUCT_DIRS.iter().any(|d| c.as_os_str() == *d));
        if !in_product {
            continue;
        }
        let rel = rel.to_string_lossy().replace('\\', "/");
        for chain in walk(&nodes, member) {
            found.push(Violation {
                gate: GATE,
                path: rel.clone(),
                line: None,
                message: format!("HTTP client on {target}: {}", chain.join(" -> ")),
            });
        }
    }
    Ok(found)
}

/// Breadth-first over normal dependencies from `start`; one name chain per client reached.
fn walk(nodes: &HashMap<&str, Node>, start: &str) -> Vec<Vec<String>> {
    let mut parent: HashMap<&str, &str> = HashMap::new();
    let mut queue = VecDeque::from([start]);
    let mut seen = std::collections::HashSet::from([start]);
    let mut chains = Vec::new();
    while let Some(id) = queue.pop_front() {
        let Some(node) = nodes.get(id) else { continue };
        if id != start && is_client(node.name, &node.features) {
            let mut chain = vec![node.name.to_string()];
            let mut at = id;
            while let Some(&p) = parent.get(at) {
                chain.push(nodes.get(p).map_or(p, |n| n.name).to_string());
                at = p;
            }
            chain.reverse();
            chains.push(chain);
            continue;
        }
        for &dep in &node.normal_deps {
            if seen.insert(dep) {
                parent.insert(dep, id);
                queue.push_back(dep);
            }
        }
    }
    chains
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Metadata for: hive-core -> mid -> `client`, plus a dev tool and a build-only edge.
    fn metadata(client: &str, client_features: &[&str]) -> Value {
        let root = if cfg!(windows) { "C:\\ws" } else { "/ws" };
        let sep = if cfg!(windows) { "\\" } else { "/" };
        let manifest = |dir: &str| format!("{root}{sep}{}{sep}Cargo.toml", dir.replace('/', sep));
        let normal = json!([{ "kind": null, "target": null }]);
        let build = json!([{ "kind": "build", "target": null }]);
        json!({
            "workspace_root": root,
            "workspace_members": ["core", "tool"],
            "packages": [
                { "id": "core", "name": "hive-core", "manifest_path": manifest("crates/hive-core") },
                { "id": "tool", "name": "xtask", "manifest_path": manifest("tools/xtask") },
                { "id": "mid", "name": "mid", "manifest_path": manifest("reg/mid") },
                { "id": "cl", "name": client, "manifest_path": manifest("reg/cl") },
                { "id": "bld", "name": "ureq", "manifest_path": manifest("reg/bld") },
            ],
            "resolve": { "nodes": [
                { "id": "core", "features": [], "deps": [
                    { "pkg": "mid", "dep_kinds": normal },
                    { "pkg": "bld", "dep_kinds": build },
                ] },
                { "id": "mid", "features": [], "deps": [{ "pkg": "cl", "dep_kinds": normal }] },
                { "id": "cl", "features": client_features, "deps": [] },
                { "id": "bld", "features": [], "deps": [] },
                { "id": "tool", "features": [], "deps": [{ "pkg": "cl", "dep_kinds": normal }] },
            ] }
        })
    }

    #[test]
    fn planted_transitive_client_fails_with_its_chain() {
        let found = http_clients(&metadata("reqwest", &[]), "t").unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].path, "crates/hive-core/Cargo.toml");
        assert_eq!(
            found[0].message,
            "HTTP client on t: hive-core -> mid -> reqwest"
        );
    }

    #[test]
    fn hyper_counts_only_with_its_client_feature() {
        assert_eq!(
            http_clients(&metadata("hyper", &["server", "http1"]), "t").unwrap(),
            []
        );
        assert_eq!(
            http_clients(&metadata("hyper", &["client"]), "t")
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            http_clients(&metadata("hyper-util", &["client-legacy"]), "t")
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn harmless_dependency_passes() {
        assert_eq!(http_clients(&metadata("serde", &[]), "t").unwrap(), []);
    }

    #[test]
    fn build_dependencies_and_dev_tools_are_not_walked() {
        // `bld` is ureq reached only as a build dependency; `tool` reaches the client but
        // lives under tools/. Neither is reported; only the product chain is.
        let found = http_clients(&metadata("reqwest", &[]), "t").unwrap();
        assert!(found.iter().all(|v| !v.message.contains("ureq")));
        assert!(found.iter().all(|v| v.path.starts_with("crates/")));
    }
}
