//! The headless-core default: Windows-only code lives in `crates/hive-platform` alone, and no
//! crate under `crates/` depends on Tauri. Fails on a `cfg` predicate naming `windows` in any
//! other product Rust file, on a `windows`/`windows-sys`/`windows-core`/`winapi` dependency or a
//! Windows-only target table in any other product `Cargo.toml`, and on a `tauri*` dependency in
//! `crates/*`.
//!
//! One exception, by the spec's decision of 2026-10-28 (Phase 7b.6): the shell's
//! `src-tauri/src/preview.rs` may hold one `cfg(windows)` and one `cfg(not(windows))`, the split
//! that hands a page's WebView2 controller (which Tauri gives only on Windows) to
//! `hive-platform`: for a preview page's screenshot and DevTools call (7b.37), and since 7b.53 to
//! hear a page's process fail and to end a hung one. Any other predicate there, or a second of
//! either, fails; no other file has an exception, and no dependency does.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use super::{Violation, list, read, rel};
use crate::walk::code_lines;

pub const GATE: &str = "headless-core";
const PLATFORM: &str = "crates/hive-platform";
const WINDOWS_CRATES: &[&str] = &["windows", "windows-sys", "windows-core", "winapi"];
/// The one shell file a Windows cfg may stand in, and the predicates it may hold, once each.
const SHELL_EXCEPTION: (&str, &[&str]) = ("src-tauri/src/preview.rs", &["windows", "not(windows)"]);
const DEP_TABLES: &[&str] = &["dependencies", "dev-dependencies", "build-dependencies"];

/// The start of a cfg predicate: `cfg(`, `cfg!(` or `cfg_attr(`.
static CFG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bcfg(_attr)?\s*!?\s*\(").unwrap());
static WINDOWS_WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bwindows\b").unwrap());

pub fn check(root: &Path) -> Result<Vec<Violation>, String> {
    let mut found = Vec::new();
    let platform = root.join(PLATFORM);
    for dir in ["crates", "src-tauri"] {
        for file in list(&root.join(dir), &["rs"])? {
            if file.starts_with(&platform) {
                continue;
            }
            let excepted = rel(root, &file) == SHELL_EXCEPTION.0;
            let mut allowed: Vec<&str> = SHELL_EXCEPTION.1.to_vec();
            for (line, predicate) in windows_predicates(&read(&file)?) {
                if excepted && let Some(i) = allowed.iter().position(|p| *p == predicate) {
                    allowed.remove(i);
                    continue;
                }
                found.push(violation(
                    root,
                    &file,
                    Some(line),
                    format!("Windows-only cfg outside {PLATFORM}: cfg({predicate})"),
                ));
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

/// Every cfg predicate in `source` that names `windows`, with the line it starts on. Only the
/// predicate counts: the whole argument of `cfg(...)` and `cfg!(...)`, the first argument of
/// `cfg_attr(...)` (so `windows_subsystem = "windows"` in its second argument is not one). A
/// predicate may span lines; comment lines are blanked first.
fn windows_predicates(source: &str) -> Vec<(usize, String)> {
    let code: String = code_lines(source, "rs").join("\n");
    let mut out = Vec::new();
    for m in CFG.captures_iter(&code) {
        let whole = m.get(0).expect("match");
        let is_attr = m.get(1).is_some();
        let mut depth = 1;
        let mut end = code.len();
        let mut first_comma = None;
        for (i, ch) in code[whole.end()..].char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => depth -= 1,
                ',' if depth == 1 && first_comma.is_none() => first_comma = Some(whole.end() + i),
                _ => {}
            }
            if depth == 0 {
                end = whole.end() + i;
                break;
            }
        }
        let stop = if is_attr {
            first_comma.unwrap_or(end)
        } else {
            end
        };
        let predicate = code[whole.end()..stop]
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if WINDOWS_WORD.is_match(&predicate) {
            let line = code[..whole.start()].matches('\n').count() + 1;
            out.push((line, predicate));
        }
    }
    out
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

    const SPLIT: &str = "#[cfg(windows)]\nfn capture() {}\n#[cfg(not(windows))]\nfn capture() {}\n";

    #[test]
    fn the_preview_screenshots_split_passes_in_its_one_file() {
        assert_eq!(run(&[("src-tauri/src/preview.rs", SPLIT)]), []);
    }

    #[test]
    fn the_split_anywhere_else_fails() {
        let found = run(&[("src-tauri/src/engine.rs", SPLIT)]);
        assert_eq!(found.len(), 2, "{found:?}");
    }

    #[test]
    fn a_second_or_another_windows_cfg_in_the_preview_file_fails() {
        let found = run(&[(
            "src-tauri/src/preview.rs",
            "#[cfg(windows)]\nfn a() {}\n#[cfg(not(windows))]\nfn a() {}\n#[cfg(windows)]\nfn b() {}\n#[cfg(all(windows, test))]\nfn c() {}\n",
        )]);
        let lines: Vec<_> = found.iter().map(|v| v.line).collect();
        assert_eq!(lines, [Some(5), Some(7)], "{found:?}");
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
    fn f7_a_cfg_split_across_lines_fails() {
        let found = run(&[(
            "crates/hive-core/src/lib.rs",
            "#[cfg(all(\n    feature = \"x\",\n    windows\n))]\nfn f() {}\n",
        )]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].line, Some(1));
    }

    #[test]
    fn f7_only_the_cfg_predicate_counts() {
        // `windows` outside the predicate is not Windows-only code; inside it is.
        let found = run(&[(
            "crates/hive-core/src/lib.rs",
            "#[cfg_attr(test, doc = \"runs on windows too\")]\nfn a() {}\n#[cfg_attr(target_os = \"windows\", allow(dead_code))]\nfn b() {}\n",
        )]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].line, Some(3));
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
