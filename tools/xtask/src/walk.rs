//! Listing source files for the gates to scan.

use std::io;
use std::path::{Path, PathBuf};

/// Folders that hold build output or installed packages, never source.
const SKIP_DIRS: &[&str] = &["target", "node_modules", "dist", "gen"];

/// Every file under `dir` whose extension is in `exts`, sorted, skipping build output and
/// dot-folders. A missing `dir` is an error: a gate must never pass by scanning nothing.
pub fn files(dir: &Path, exts: &[&str]) -> io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    collect(dir, exts, &mut out)?;
    out.sort();
    Ok(out)
}

fn collect(dir: &Path, exts: &[&str], out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if entry.file_type()?.is_dir() {
            if !name.starts_with('.') && !SKIP_DIRS.contains(&name.as_ref()) {
                collect(&path, exts, out)?;
            }
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| exts.contains(&e))
        {
            out.push(path);
        }
    }
    Ok(())
}

/// Whether a source line is a comment line in Rust, TypeScript, CSS or HTML. Gates skip these
/// so docs may name what the code must not do.
pub fn is_comment(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("//") || t.starts_with("/*") || t.starts_with('*') || t.starts_with("<!--")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_matching_files_and_skips_build_output() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        for rel in [
            "a.rs",
            "sub/b.rs",
            "sub/c.txt",
            "target/d.rs",
            ".git/e.rs",
            "node_modules/f.rs",
        ] {
            let p = root.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "").unwrap();
        }
        let found: Vec<_> = files(root, &["rs"])
            .unwrap()
            .into_iter()
            .map(|p| {
                p.strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(found, ["a.rs", "sub/b.rs"]);
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(files(&tmp.path().join("nope"), &["rs"]).is_err());
    }

    #[test]
    fn comment_lines_are_recognised() {
        for line in [
            "// x",
            "  /// doc",
            "//! crate",
            "/* a */",
            " * cont",
            "<!-- c -->",
        ] {
            assert!(is_comment(line), "{line}");
        }
        for line in ["let x = 1; // trailing", "\"//not\""] {
            assert!(!is_comment(line), "{line}");
        }
    }
}
