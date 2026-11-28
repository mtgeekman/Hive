//! What ships in Hive's exe carries its licences with it: `THIRD-PARTY-NOTICES.md`, which the shell
//! embeds and the settings page shows (Phase 7b.17, item 166).
//!
//! `cargo xtask notices` writes the file from the packages' own licence files. This gate holds it
//! to what the lockfiles resolve to, by name, version and declared licence, so a dependency change
//! has to come with a new file, and fails on a licence outside [`ALLOWED`], which someone then has
//! to read before it ships. It reads only `cargo metadata` and `ui/package-lock.json`, so it runs
//! without `node_modules`, and does not compare the licence texts, which writing the file needs.
//! A package's dev dependencies and build scripts never ship and are not walked.
//!
//! A package published with no licence file takes the one in [`SUPPLIED`], named
//! `<package>@<version>.txt` and taken by hand from its project (item 177). A file there that names
//! a version no longer locked fails the gate, so an upgrade cannot keep a stale copyright line.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{Violation, deps, read};

pub const GATE: &str = "licence-notices";
pub const FILE: &str = "THIRD-PARTY-NOTICES.md";
const TARGET: &str = "x86_64-pc-windows-msvc";
const SHIPPED: &str = "hive-app";
const LIST_START: &str = "## Packages";
const LIST_END: &str = "## Licence texts";
/// The licence files supplied by hand, with `SOURCES.md` saying where each came from.
const SUPPLIED: &str = "tools/xtask/licences";

/// The licences read and found fit to ship beside MIT code (2026-11-02). MPL-2.0 is fine while its
/// files are unmodified and OFL-1.1 for fonts bundled unsold; neither reaches Hive's own code.
const ALLOWED: &[&str] = &[
    "0BSD",
    "Apache-2.0",
    "Apache-2.0 WITH LLVM-exception",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "BSL-1.0",
    "CC0-1.0",
    "ISC",
    "MIT",
    "MIT-0",
    "MPL-2.0",
    "OFL-1.1",
    "Unicode-3.0",
    "Unlicense",
    "Zlib",
];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Package {
    name: String,
    version: String,
    licence: String,
    /// The package's folder, where its licence files are.
    dir: PathBuf,
    /// Lockfile's word: another platform's package, which need not be installed.
    optional: bool,
}

impl Package {
    fn line(&self) -> String {
        format!("- {} {} ({})", self.name, self.version, self.licence)
    }
}

/// Whether a declared licence can be met from [`ALLOWED`]: every `AND` part has an allowed choice.
fn allowed(licence: &str) -> bool {
    licence
        .replace(['(', ')'], "")
        .replace('/', " OR ")
        .split(" AND ")
        .all(|part| {
            part.split(" OR ")
                .any(|choice| ALLOWED.contains(&choice.trim()))
        })
}

/// The packages `hive-app` depends on to run, from `cargo metadata`, not counting the workspace's.
fn rust_packages(metadata: &Value) -> Result<Vec<Package>, String> {
    let bad = || "cargo metadata has an unexpected shape".to_owned();
    let packages = metadata["packages"].as_array().ok_or_else(bad)?;
    let by_id: HashMap<&str, &Value> = packages
        .iter()
        .filter_map(|p| Some((p["id"].as_str()?, p)))
        .collect();
    let members: HashSet<&str> = metadata["workspace_members"]
        .as_array()
        .ok_or_else(bad)?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let nodes: HashMap<&str, &Value> = metadata["resolve"]["nodes"]
        .as_array()
        .ok_or_else(bad)?
        .iter()
        .filter_map(|n| Some((n["id"].as_str()?, n)))
        .collect();
    let start = members
        .iter()
        .copied()
        .find(|id| by_id.get(id).is_some_and(|p| p["name"] == SHIPPED))
        .ok_or_else(|| format!("{SHIPPED} is not in the workspace"))?;
    let (mut seen, mut todo) = (HashSet::from([start]), vec![start]);
    while let Some(id) = todo.pop() {
        let deps = nodes.get(id).and_then(|n| n["deps"].as_array());
        for dep in deps.into_iter().flatten() {
            let normal = dep["dep_kinds"]
                .as_array()
                .is_some_and(|kinds| kinds.iter().any(|k| k["kind"].is_null()));
            if let (true, Some(next)) = (normal, dep["pkg"].as_str())
                && seen.insert(next)
            {
                todo.push(next);
            }
        }
    }
    let mut out = Vec::new();
    for id in seen.iter().filter(|id| !members.contains(*id)) {
        let p = by_id.get(id).ok_or_else(bad)?;
        let manifest = p["manifest_path"].as_str().ok_or_else(bad)?;
        out.push(Package {
            name: p["name"].as_str().ok_or_else(bad)?.to_owned(),
            version: p["version"].as_str().ok_or_else(bad)?.to_owned(),
            licence: p["license"].as_str().unwrap_or("not declared").to_owned(),
            dir: Path::new(manifest)
                .parent()
                .map(Path::to_owned)
                .unwrap_or_default(),
            optional: false,
        });
    }
    Ok(out)
}

/// The packages the UI ships from, from `ui/package-lock.json`: all but the dev ones. The bundle
/// holds fewer, so this errs on the side of listing one too many.
fn npm_packages(root: &Path, lock: &str) -> Result<Vec<Package>, String> {
    let lock: Value = serde_json::from_str(lock).map_err(|e| format!("package-lock.json: {e}"))?;
    let packages = lock["packages"]
        .as_object()
        .ok_or("package-lock.json has no packages")?;
    let mut out = Vec::new();
    for (path, p) in packages {
        if path.is_empty() || p["dev"] == true {
            continue;
        }
        let name = path.rsplit("node_modules/").next().unwrap_or(path);
        out.push(Package {
            name: name.to_owned(),
            version: p["version"].as_str().unwrap_or("?").to_owned(),
            licence: p["license"].as_str().unwrap_or("not declared").to_owned(),
            dir: root.join("ui").join(path),
            optional: p["optional"] == true,
        });
    }
    Ok(out)
}

fn packages(root: &Path) -> Result<Vec<Package>, String> {
    let metadata = deps::cargo_metadata(root, TARGET)?;
    let mut all = rust_packages(&metadata)?;
    all.extend(npm_packages(
        root,
        &read(&root.join("ui/package-lock.json"))?,
    )?);
    all.sort();
    all.dedup_by(|a, b| a.line() == b.line());
    Ok(all)
}

/// The lines of the file's package list.
fn listed(text: &str) -> Vec<&str> {
    text.lines()
        .map(str::trim_end)
        .skip_while(|line| *line != LIST_START)
        .take_while(|line| *line != LIST_END)
        .filter(|line| line.starts_with("- "))
        .collect()
}

fn violation(message: String) -> Violation {
    Violation {
        gate: GATE,
        path: FILE.to_owned(),
        line: None,
        message,
    }
}

fn compare(wanted: &[Package], text: Option<&str>) -> Vec<Violation> {
    let mut found: Vec<Violation> = wanted
        .iter()
        .filter(|p| !allowed(&p.licence))
        .map(|p| {
            violation(format!(
                "{} {} is under {}, which no one has read: read it, then add it to ALLOWED",
                p.name, p.version, p.licence
            ))
        })
        .collect();
    let Some(text) = text else {
        found.push(violation(
            "the file is missing: run `cargo xtask notices`".to_owned(),
        ));
        return found;
    };
    let wanted: Vec<String> = wanted.iter().map(Package::line).collect();
    let listed = listed(text);
    if listed != wanted {
        let new = wanted.iter().filter(|w| !listed.contains(&w.as_str()));
        let gone = listed.iter().filter(|l| !wanted.iter().any(|w| w == *l));
        let shown: Vec<String> = new
            .map(|l| format!("new {l}"))
            .chain(gone.map(|l| format!("gone {l}")))
            .take(5)
            .collect();
        found.push(violation(format!(
            "stale, so run `cargo xtask notices`: {}",
            shown.join("; ")
        )));
    }
    found
}

pub fn check(root: &Path) -> Result<Vec<Violation>, String> {
    let text = fs::read_to_string(root.join(FILE)).ok();
    let wanted = packages(root)?;
    let mut found = compare(&wanted, text.as_deref());
    found.extend(stale_supplied(&wanted, &supplied(root)?));
    Ok(found)
}

/// The licence files supplied by hand, by `<package>@<version>`, their text as a package's own.
fn supplied(root: &Path) -> Result<BTreeMap<String, String>, String> {
    let dir = root.join(SUPPLIED);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(format!("{SUPPLIED}: {e}")),
    };
    let mut found = BTreeMap::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(key) = name.strip_suffix(".txt") else {
            continue;
        };
        let bytes = fs::read(entry.path()).map_err(|e| format!("{SUPPLIED}/{name}: {e}"))?;
        found.insert(key.to_owned(), as_text(&bytes));
    }
    Ok(found)
}

/// A supplied file that names no locked package and version: an upgrade, or a package gone.
fn stale_supplied(wanted: &[Package], supplied: &BTreeMap<String, String>) -> Vec<Violation> {
    let locked: HashSet<String> = wanted
        .iter()
        .map(|p| format!("{}@{}", p.name, p.version))
        .collect();
    supplied
        .keys()
        .filter(|key| !locked.contains(key.as_str()))
        .map(|key| {
            violation(format!(
                "{SUPPLIED}/{key}.txt names a version no longer locked: take the new version's \
                 licence file from its project, say where in SOURCES.md, then run `cargo xtask notices`"
            ))
        })
        .collect()
}

fn as_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .replace("\r\n", "\n")
        .trim()
        .to_owned()
}

/// Whether a file in a package's folder is one of its licence files.
fn is_licence_file(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    ["LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE"]
        .iter()
        .any(|start| upper.starts_with(start))
}

/// A package's licence texts: its own, else the one supplied for its version. A folder or file
/// that cannot be read is an error, never read as a package with no licence file, but for an
/// optional package that is not installed.
fn texts_of(package: &Package, supplied: &BTreeMap<String, String>) -> Result<Vec<String>, String> {
    let own = own_texts(package)?;
    if !own.is_empty() {
        return Ok(own);
    }
    let key = format!("{}@{}", package.name, package.version);
    Ok(supplied.get(&key).cloned().into_iter().collect())
}

fn own_texts(package: &Package) -> Result<Vec<String>, String> {
    let why = |e: std::io::Error| format!("{} {}: {e}", package.name, package.version);
    let entries = match fs::read_dir(&package.dir) {
        Ok(entries) => entries,
        Err(_) if package.optional => return Ok(Vec::new()),
        Err(e) => return Err(why(e)),
    };
    let mut names: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| Some((e.file_name().into_string().ok()?, e.path())))
        .filter(|(name, _)| is_licence_file(name))
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|(_, path)| {
            let bytes = fs::read(path).map_err(why)?;
            Ok(as_text(&bytes))
        })
        .collect()
}

/// The file, from each package and its licence texts. A text several packages share shows once.
fn render(packages: &[(Package, Vec<String>)]) -> String {
    let mut out = String::from(
        "# Third-party notices\n\n\
         Hive is under the MIT licence (`LICENSE`). It ships with the packages below, each under \
         its own licence. Written by `cargo xtask notices`; do not edit by hand.\n\n",
    );
    out += LIST_START;
    out += "\n\n";
    for (package, _) in packages {
        out += &package.line();
        out.push('\n');
    }
    let mut texts: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let mut without = Vec::new();
    for (package, files) in packages {
        if files.is_empty() {
            without.push(package.line());
        }
        for text in files {
            texts
                .entry(text.as_str())
                .or_default()
                .push(package.name.clone());
        }
    }
    out.push('\n');
    out += LIST_END;
    out.push('\n');
    let mut by_users: Vec<(&str, Vec<String>)> = texts.into_iter().collect();
    by_users.sort_by(|a, b| a.1.cmp(&b.1));
    for (text, mut users) in by_users {
        users.dedup();
        out += &format!("\n---\n\nFor: {}\n\n{text}\n", users.join(", "));
    }
    if !without.is_empty() {
        out += "\n## No licence file in the package\n\nThese declare their licence only:\n\n";
        out += &without.join("\n");
        out.push('\n');
    }
    out
}

/// `cargo xtask notices`: writes the file. Needs `ui/node_modules` for the npm packages' texts, and
/// refuses without it rather than write a file with those texts missing.
pub fn write(root: &Path) -> Result<String, String> {
    if !root.join("ui/node_modules").is_dir() {
        return Err("ui/node_modules is missing: run `npm ci --ignore-scripts` in ui/".to_owned());
    }
    let all = packages(root)?;
    let supplied = supplied(root)?;
    let with_texts = all
        .into_iter()
        .map(|p| texts_of(&p, &supplied).map(|files| (p, files)))
        .collect::<Result<Vec<_>, _>>()?;
    let text = render(&with_texts);
    let without = with_texts.iter().filter(|(_, f)| f.is_empty()).count();
    fs::write(root.join(FILE), &text).map_err(|e| format!("cannot write {FILE}: {e}"))?;
    Ok(format!(
        "{FILE}: {} packages, {} bytes, {without} with no licence file",
        with_texts.len(),
        text.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(name: &str, licence: &str) -> Package {
        Package {
            name: name.into(),
            version: "1.0.0".into(),
            licence: licence.into(),
            dir: PathBuf::new(),
            optional: false,
        }
    }

    #[test]
    fn a_licence_is_allowed_when_every_part_has_an_allowed_choice() {
        for fine in [
            "MIT",
            "MIT OR Apache-2.0",
            "MIT/Apache-2.0",
            "Apache-2.0 / MIT",
            "(MIT OR Apache-2.0) AND Unicode-3.0",
            "BSD-3-Clause AND MIT",
            "GPL-3.0 OR MIT",
            "MPL-2.0",
            "OFL-1.1",
        ] {
            assert!(allowed(fine), "{fine}");
        }
        for not in [
            "GPL-3.0",
            "AGPL-3.0 OR SSPL-1.0",
            "MIT AND GPL-3.0",
            "not declared",
            "",
        ] {
            assert!(!allowed(not), "{not}");
        }
    }

    #[test]
    fn the_list_is_read_only_between_its_headings() {
        let text =
            "- not this\n## Packages\n\n- a 1 (MIT)\r\n- b 2 (MIT)\n## Licence texts\n- nor this\n";
        assert_eq!(listed(text), ["- a 1 (MIT)", "- b 2 (MIT)"]);
    }

    #[test]
    fn a_new_licence_or_a_stale_list_fails_and_a_true_one_does_not() {
        let fine = package("a", "MIT");
        let file = render(&[(fine.clone(), vec!["text".into()])]);
        assert_eq!(compare(std::slice::from_ref(&fine), Some(&file)), []);

        let added = compare(&[fine.clone(), package("b", "MIT")], Some(&file));
        assert!(added[0].message.contains("new - b 1.0.0"), "{added:?}");

        let gone = compare(&[], Some(&file));
        assert!(gone[0].message.contains("gone - a 1.0.0"), "{gone:?}");

        let bad = package("c", "GPL-3.0");
        let file = render(&[(bad.clone(), vec![])]);
        let found = compare(&[bad], Some(&file));
        assert_eq!(found.len(), 1);
        assert!(found[0].message.contains("under GPL-3.0"), "{found:?}");

        let missing = compare(&[fine], None);
        assert!(missing[0].message.contains("missing"), "{missing:?}");
    }

    #[test]
    fn a_shared_text_shows_once_and_a_package_with_none_is_said() {
        let file = render(&[
            (package("a", "MIT"), vec!["same".into()]),
            (package("b", "MIT"), vec!["same".into()]),
            (package("c", "MIT"), vec![]),
        ]);
        assert_eq!(file.matches("same").count(), 1);
        assert!(file.contains("For: a, b\n"));
        assert!(file.contains("## No licence file in the package"));
        let after = file.split("## No licence file").nth(1).unwrap();
        assert!(after.contains("- c 1.0.0 (MIT)"));
    }

    #[test]
    fn npm_packages_leave_out_the_dev_ones_and_name_a_nested_one_by_its_own_name() {
        let lock = r#"{"packages": {
            "": {"name": "hive-ui"},
            "node_modules/a": {"version": "1.0.0", "license": "MIT"},
            "node_modules/@scope/b": {"version": "2.0.0", "license": "ISC"},
            "node_modules/a/node_modules/c": {"version": "3.0.0"},
            "node_modules/dev": {"version": "9.0.0", "license": "MIT", "dev": true}
        }}"#;
        let lines: Vec<String> = npm_packages(Path::new("r"), lock)
            .unwrap()
            .iter()
            .map(Package::line)
            .collect();
        assert_eq!(
            lines,
            [
                "- a 1.0.0 (MIT)",
                "- @scope/b 2.0.0 (ISC)",
                "- c 3.0.0 (not declared)"
            ]
        );
    }

    #[test]
    fn rv9_a_folder_that_cannot_be_read_is_an_error_not_a_package_with_no_file() {
        let tmp = tempfile::tempdir().unwrap();
        let mut gone = package("a", "MIT");
        gone.dir = tmp.path().join("not installed");
        let none = BTreeMap::new();
        assert!(texts_of(&gone, &none).unwrap_err().contains("a 1.0.0"));

        gone.optional = true;
        assert_eq!(texts_of(&gone, &none).unwrap(), Vec::<String>::new());

        let mut there = package("b", "MIT");
        there.dir = tmp.path().to_owned();
        assert_eq!(texts_of(&there, &none).unwrap(), Vec::<String>::new());
        std::fs::write(tmp.path().join("LICENSE"), "the text\r\n").unwrap();
        assert_eq!(texts_of(&there, &none).unwrap(), ["the text"]);
    }

    /// Item 177.
    #[test]
    fn a_package_with_no_file_of_its_own_takes_the_one_supplied_for_its_version_only() {
        let tmp = tempfile::tempdir().unwrap();
        let mut bare = package("bare", "MIT");
        bare.dir = tmp.path().to_owned();
        let supplied =
            BTreeMap::from([("bare@1.0.0".to_owned(), "Copyright 2021 Someone".to_owned())]);
        assert_eq!(
            texts_of(&bare, &supplied).unwrap(),
            ["Copyright 2021 Someone"]
        );
        bare.version = "1.1.0".into();
        assert_eq!(texts_of(&bare, &supplied).unwrap(), Vec::<String>::new());
        // Its own file wins over one supplied.
        bare.version = "1.0.0".into();
        std::fs::write(tmp.path().join("LICENSE"), "its own").unwrap();
        assert_eq!(texts_of(&bare, &supplied).unwrap(), ["its own"]);
    }

    /// Item 177.
    #[test]
    fn a_supplied_file_for_a_version_no_longer_locked_fails_the_gate() {
        let supplied = BTreeMap::from([
            ("a@1.0.0".to_owned(), String::new()),
            ("a@0.9.0".to_owned(), String::new()),
            ("gone@1.0.0".to_owned(), String::new()),
        ]);
        let found = stale_supplied(&[package("a", "MIT")], &supplied);
        let said: Vec<&str> = found.iter().map(|v| v.message.as_str()).collect();
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said.iter().any(|m| m.contains("a@0.9.0.txt")));
        assert!(said.iter().any(|m| m.contains("gone@1.0.0.txt")));
    }

    /// Item 177: every file supplied now names a locked package, and is read as text.
    #[test]
    fn the_supplied_files_in_the_repository_are_current() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let supplied = supplied(&root).unwrap();
        assert_eq!(supplied.len(), 7, "{:?}", supplied.keys());
        assert!(supplied["webview2-com@0.39.1"].contains("Copyright (c) 2021 Bill Avery"));
        assert!(supplied["ts-rs@12.0.1"].contains("Copyright (c) 2020 Aleph Alpha GmbH"));
        assert!(supplied["alloc-stdlib@0.3.0"].contains("Dropbox, Inc."));
        assert!(supplied["selectors@0.41.0"].starts_with("Mozilla Public License Version 2.0"));
    }

    #[test]
    fn licence_files_are_told_by_their_names() {
        for name in [
            "LICENSE",
            "LICENSE-MIT",
            "license.txt",
            "COPYING",
            "NOTICE",
            "UNLICENSE",
            "LICENCE.md",
        ] {
            assert!(is_licence_file(name), "{name}");
        }
        for name in ["README.md", "Cargo.toml", "src"] {
            assert!(!is_licence_file(name), "{name}");
        }
    }
}
