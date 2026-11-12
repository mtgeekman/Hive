//! Pillar 1 for Codex (the spec's amendment of 2026-11-11): Hive never writes Codex's files (its
//! rollouts, `config.toml`, its auth and state). As with Claude Code's, the guard is structural:
//! only one `codex_paths` module may name Codex's data directory. This gate fails on any other
//! Rust line that spells the directory (`.codex` after a quote or path separator) or Codex's
//! `CODEX_HOME` override.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use super::{Violation, list, read, rel};
use crate::walk::code_lines;

pub const GATE: &str = "pillar-1-codex-paths";
const ALLOWED_FILE: &str = "codex_paths.rs";

static CODEX_DIR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"["'/\\]\.codex\b|CODEX_HOME"#).unwrap());

pub fn check(root: &Path) -> Result<Vec<Violation>, String> {
    let mut found = Vec::new();
    for dir in ["crates", "src-tauri"] {
        for file in list(&root.join(dir), &["rs"])? {
            if file.file_name().is_some_and(|n| n == ALLOWED_FILE) {
                continue;
            }
            let text = read(&file)?;
            let code = code_lines(&text, "rs");
            for (n, line) in text.lines().enumerate() {
                if CODEX_DIR.is_match(&code[n]) {
                    found.push(Violation {
                        gate: GATE,
                        path: rel(root, &file),
                        line: Some(n + 1),
                        message: format!(
                            "names Codex's data directory outside {ALLOWED_FILE}: {}",
                            line.trim()
                        ),
                    });
                }
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gates::tree;

    fn base(extra: &[(&'static str, &'static str)]) -> tempfile::TempDir {
        let mut files = vec![
            (
                "crates/hive-core/src/lib.rs",
                "//! Reads ~/.codex through codex_paths only.\n",
            ),
            ("src-tauri/src/main.rs", "fn main() {}\n"),
        ];
        files.extend_from_slice(extra);
        tree(&files)
    }

    #[test]
    fn a_clean_tree_passes() {
        assert_eq!(check(base(&[]).path()).unwrap(), []);
    }

    #[test]
    fn a_join_or_the_override_outside_codex_paths_fails() {
        let t = base(&[(
            "crates/hive-core/src/rollouts.rs",
            concat!(
                "fn root(home: &Path) -> PathBuf {\n    home.join(\".codex\").join(\"sessions\")\n}\n",
                "let h = std::env::var(\"CODEX_HOME\");\n",
            ),
        )]);
        let found = check(t.path()).unwrap();
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0].line, Some(2));
        assert_eq!(found[1].line, Some(4));
    }

    #[test]
    fn the_codex_paths_module_and_other_words_are_allowed() {
        let t = base(&[
            (
                "crates/hive-core/src/codex_paths.rs",
                "home.join(\".codex\")\n",
            ),
            (
                "crates/hive-core/src/engine.rs",
                "let v = codex_version; // the codex CLI\n",
            ),
        ]);
        assert_eq!(check(t.path()).unwrap(), []);
    }
}
