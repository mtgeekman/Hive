//! The headless-core default: Windows-only code lives in `crates/hive-platform` alone, and no
//! crate under `crates/` depends on Tauri. Fails on a `cfg` line naming `windows` in any other
//! product Rust file, on a `windows`/`windows-sys`/`winapi` dependency or a Windows-only target
//! table in any other product `Cargo.toml`, and on a `tauri*` dependency in `crates/*`.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use super::{Violation, list, read, rel};
use crate::walk::code_part;

pub const GATE: &str = "headless-core";
const PLATFORM: &str = "crates/hive-platform";
const WINDOWS_CRATES: &[&str] = &["windows", "windows-sys", "windows-core", "winapi"];
const DEP_TABLES: &[&str] = &["dependencies", "dev-dependencies", "build-dependencies"];

static CFG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bcfg").unwrap());
static WINDOWS_WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bwindows\b").unwrap());
/// `windows_subsystem = "windows"` picks the PE subsystem and is ignored off Windows, so it is
/// not Windows-only code; it is blanked before a line is checked.
static SUBSYSTEM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"windows_subsystem\s*=\s*"\w+""#).unwrap());

pub fn check(root: &Path) -> Result<Vec<Violation>, String> {
    let mut found = Vec::new();
    let platform = root.join(PLATFORM);
    for dir in ["crates", "src-tauri"] {
        for file in list(&root.join(dir), &["rs"])? {
            if file.starts_with(&platform) {
                continue;
            }
            for (n, line) in read(&file)?.lines().enumerate() {
                let code = SUBSYSTEM.replace_all(line, "");
                if code_part(line, "rs").is_some()
                    && CFG.is_match(&code)
                    && WINDOWS_WORD.is_match(&code)
                {
                    found.push(violation(
                        root,
                        &file,
                        Some(n + 1),
                        format!("Windows-only cfg outside {PLATFORM}: {}", line.trim()),
                    ));
                }
            }
        }
    }

    let mut manifests = vec![root.join("src-tauri/Cargo.toml")];
    for entry in
        std::fs::read_dir(root.join("crates")).map_err(|e| format!("cannot list crates/: {e}"))?
    {
        let manifest = entry.map_err(|e| e.to_string())?.path().join("Cargo.toml");
        if manifest.is_file() {
            manifests.push(manifest);
        }
    }
    manifests.sort();
    for manifest in manifests {
        let text = read(&manifest)?;
        let doc: toml::Table = text
            .parse()
            .map_err(|e| format!("{} is not valid TOML: {e}", manifest.display()))?;
        let is_platform = manifest.starts_with(&platform);
        let in_crates = manifest.starts_with(root.join("crates"));
        for (table_name, deps) in dependency_tables(&doc) {
            if !is_platform
                && table_name.starts_with("target.")
                && WINDOWS_WORD.is_match(&table_name)
            {
                found.push(violation(
                    root,
                    &manifest,
                    None,
                    format!("Windows-only dependency table [{table_name}] outside {PLATFORM}"),
                ));
            }
            for (key, spec) in deps {
                let package = spec
                    .get("package")
                    .and_then(toml::Value::as_str)
                    .unwrap_or(key);
                if !is_platform && WINDOWS_CRATES.contains(&package) {
                    found.push(violation(
                        root,
                        &manifest,
                        None,
                        format!("depends on {package} in [{table_name}] outside {PLATFORM}"),
                    ));
                }
                if in_crates && package.starts_with("tauri") {
                    found.push(violation(
                        root,
                        &manifest,
                        None,
                        format!("core crate depends on {package} in [{table_name}]"),
                    ));
                }
            }
        }
    }
    Ok(found)
}

fn violation(root: &Path, path: &Path, line: Option<usize>, message: String) -> Violation {
    Violation {
        gate: GATE,
        path: rel(root, path),
        line,
        message,
    }
}

/// Every dependency table in a manifest, top-level and per target, with its dotted name.
fn dependency_tables(doc: &toml::Table) -> Vec<(String, &toml::Table)> {
    let mut tables = Vec::new();
    for kind in DEP_TABLES {
        if let Some(t) = doc.get(*kind).and_then(toml::Value::as_table) {
            tables.push((kind.to_string(), t));
        }
    }
    if let Some(targets) = doc.get("target").and_then(toml::Value::as_table) {
        for (cfg, body) in targets {
            for kind in DEP_TABLES {
                if let Some(t) = body.get(*kind).and_then(toml::Value::as_table) {
                    tables.push((format!("target.{cfg}.{kind}"), t));
                }
            }
        }
    }
    tables
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gates::tree;

    const CORE_TOML: &str = "[package]\nname = \"hive-core\"\n\n[dependencies]\nserde = \"1\"\n";
    const APP_TOML: &str = "[package]\nname = \"hive-app\"\n\n[dependencies]\ntauri = \"2\"\n";
    const PLATFORM_TOML: &str = "[package]\nname = \"hive-platform\"\n\n[target.'cfg(windows)'.dependencies]\nwindows-sys = \"0.60\"\n";

    fn run(extra: &[(&'static str, &'static str)]) -> Vec<Violation> {
        let mut files = vec![
            ("crates/hive-core/Cargo.toml", CORE_TOML),
            ("crates/hive-core/src/lib.rs", "pub fn f() {}\n"),
            ("crates/hive-platform/Cargo.toml", PLATFORM_TOML),
            (
                "crates/hive-platform/src/lib.rs",
                "#[cfg(windows)]\npub fn job() {}\n",
            ),
            ("src-tauri/Cargo.toml", APP_TOML),
            (
                "src-tauri/src/main.rs",
                "#![cfg_attr(not(debug_assertions), windows_subsystem = \"windows\")]\nfn main() {}\n",
            ),
        ];
        // A later entry for the same path replaces the default.
        for &(path, text) in extra {
            files.retain(|(p, _)| *p != path);
            files.push((path, text));
        }
        let t = tree(&files);
        check(t.path()).unwrap()
    }

    #[test]
    fn the_shipped_shape_passes() {
        assert_eq!(run(&[]), []);
    }

    #[test]
    fn planted_cfg_windows_in_core_fails() {
        let found = run(&[(
            "crates/hive-core/src/lib.rs",
            "#[cfg(all(test, target_os = \"windows\"))]\nmod win;\n#[cfg(windows)]\nfn f() {}\n",
        )]);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0].line, Some(1));
    }

    #[test]
    fn cfg_windows_in_the_shell_fails() {
        let found = run(&[("src-tauri/src/glue.rs", "if cfg!(windows) { spawn() }\n")]);
        assert_eq!(found.len(), 1, "{found:?}");
    }

    #[test]
    fn planted_windows_crate_dependency_fails() {
        let found = run(&[(
            "crates/hive-core/Cargo.toml",
            "[package]\nname = \"hive-core\"\n[target.'cfg(windows)'.dependencies]\nwin = { package = \"windows\", version = \"0.61\" }\n",
        )]);
        let msgs: Vec<_> = found.iter().map(|v| v.message.as_str()).collect();
        assert_eq!(found.len(), 2, "table and crate: {msgs:?}");
    }

    #[test]
    fn planted_tauri_dependency_in_a_core_crate_fails() {
        let found = run(&[(
            "crates/hive-core/Cargo.toml",
            "[package]\nname = \"hive-core\"\n[dev-dependencies]\ntauri-utils = \"2\"\n",
        )]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].message.contains("tauri-utils"));
    }

    #[test]
    fn comments_may_name_windows() {
        let found = run(&[(
            "crates/hive-core/src/lib.rs",
            "// cfg(windows) code goes in hive-platform\n",
        )]);
        assert_eq!(found, []);
    }
}
