//! Pillar 1, CLI is the engine: Hive never writes Claude Code's files. The spec's guard is
//! structural: only one `claude_paths` module may name the Claude data directory, and it
//! hands out read-only handles. This gate fails on any other Rust line that spells the
//! directory (`.claude` after a quote or path separator) or the CLI's `CLAUDE_CONFIG_DIR`
//! override.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use super::{Violation, list, read, rel};
use crate::walk::code_lines;

pub const GATE: &str = "pillar-1-claude-paths";
const ALLOWED_FILE: &str = "claude_paths.rs";

static CLAUDE_DIR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"["'/\\]\.claude\b|CLAUDE_CONFIG_DIR"#).unwrap());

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
                if CLAUDE_DIR.is_match(&code[n]) {
                    found.push(Violation {
                        gate: GATE,
                        path: rel(root, &file),
                        line: Some(n + 1),
                        message: format!(
                            "names the Claude data directory outside {ALLOWED_FILE}: {}",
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
                "//! Reads ~/.claude through claude_paths only.\n",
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
    fn planted_join_outside_claude_paths_fails() {
        let t = base(&[(
            "crates/hive-core/src/index.rs",
            "fn root(home: &Path) -> PathBuf {\n    home.join(\".claude\").join(\"projects\")\n}\n",
        )]);
        let found = check(t.path()).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].path, "crates/hive-core/src/index.rs");
        assert_eq!(found[0].line, Some(2));
    }

    #[test]
    fn other_spellings_fail_too() {
        let t = base(&[(
            "src-tauri/src/paths.rs",
            concat!(
                "let a = format!(\"{home}/.claude/projects\");\n",
                "let b = r\"C:\\Users\\me\\.claude.json\";\n",
                "let c = std::env::var(\"CLAUDE_CONFIG_DIR\");\n",
            ),
        )]);
        assert_eq!(check(t.path()).unwrap().len(), 3);
    }

    #[test]
    fn the_claude_paths_module_and_field_names_are_allowed() {
        let t = base(&[
            (
                "crates/hive-core/src/claude_paths.rs",
                "home.join(\".claude\")\n",
            ),
            (
                "crates/hive-core/src/model.rs",
                "let v = msg.claude_code_version;\n",
            ),
        ]);
        assert_eq!(check(t.path()).unwrap(), []);
    }

    #[test]
    fn a_missing_scan_root_is_an_error() {
        let t = tree(&[("crates/hive-core/src/lib.rs", "")]);
        assert!(check(t.path()).is_err());
    }
}
