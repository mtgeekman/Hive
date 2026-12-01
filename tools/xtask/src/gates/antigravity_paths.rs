//! Pillar 1 for Google's Antigravity CLI (the spec's amendment of 2026-11-27): Hive never writes
//! Antigravity's files (its conversations, settings, credentials, MCP config and state, in
//! `~/.gemini`). As with Claude Code's and Codex's, the guard is structural: only one
//! `antigravity_paths` module may name the data directory. This gate fails on any other Rust line
//! that spells it (`.gemini` after a quote or path separator).

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use super::{Violation, list, read, rel};
use crate::walk::code_lines;

pub const GATE: &str = "pillar-1-antigravity-paths";
const ALLOWED_FILE: &str = "antigravity_paths.rs";

static GEMINI_DIR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"["'/\\]\.gemini\b"#).unwrap());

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
                if GEMINI_DIR.is_match(&code[n]) {
                    found.push(Violation {
                        gate: GATE,
                        path: rel(root, &file),
                        line: Some(n + 1),
                        message: format!(
                            "names Antigravity's data directory outside {ALLOWED_FILE}: {}",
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
                "//! Reads ~/.gemini through antigravity_paths only.\n",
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
    fn a_join_outside_antigravity_paths_fails() {
        let t = base(&[(
            "crates/hive-core/src/conversations.rs",
            "fn root(home: &Path) -> PathBuf {\n    home.join(\".gemini\").join(\"antigravity-cli\")\n}\n",
        )]);
        let found = check(t.path()).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].line, Some(2));
    }

    #[test]
    fn the_antigravity_paths_module_and_other_words_are_allowed() {
        let t = base(&[
            (
                "crates/hive-core/src/antigravity_paths.rs",
                "home.join(\".gemini\")\n",
            ),
            (
                "crates/hive-core/src/engine.rs",
                "let m = \"gemini-4-neon\"; // a Gemini model\n",
            ),
        ]);
        assert_eq!(check(t.path()).unwrap(), []);
    }
}
