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

/// The part of a source line a gate should scan, or `None` for a comment line, so docs may name
/// what the code must not do. `ext` is the file's extension.
///
/// Skipped: `//` lines and block-comment continuation lines (` * text`, ` *`, ` **bold**`) in
/// Rust and TypeScript, and a line that is only a `/* */` or `<!-- -->` comment. Code after a
/// comment that closes on the line (`/* a */ code`, ` */ code`) is scanned, and so is a Rust
/// deref (`*dir = x`); a double deref (`**dir = x`) reads as a comment continuation and is not.
/// In CSS, HTML and SVG a line starting with `*` or `//` is code (the
/// universal selector, a protocol-relative URL), so a comment continuation line there is
/// scanned too: a false alarm is the safe side. Line by line, so a block comment opened on an
/// earlier line is not tracked (deferred: it needs a lexer).
pub fn code_part<'a>(line: &'a str, ext: &str) -> Option<&'a str> {
    let t = line.trim_start();
    let markup = matches!(ext, "css" | "html" | "svg");
    for (open, close) in [("/*", "*/"), ("<!--", "-->")] {
        if let Some(rest) = t.strip_prefix(open) {
            return rest
                .split_once(close)
                .map(|(_, after)| after)
                .filter(|after| !after.trim().is_empty());
        }
    }
    if !markup {
        if t.starts_with("//") {
            return None;
        }
        // The closing line of a block comment: whatever follows the closer is code.
        if let Some(after) = t.strip_prefix("*/") {
            return Some(after).filter(|after| !after.trim().is_empty());
        }
        // A continuation line (` * text`, a bare ` *`, ` **bold**`); `*dir = x` is code.
        if t == "*" || t.starts_with("* ") || t.starts_with("**") {
            return None;
        }
    }
    Some(line)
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
            assert_eq!(code_part(line, "ts"), None, "{line}");
        }
        for line in ["let x = 1; // trailing", "\"//not\""] {
            assert_eq!(code_part(line, "rs"), Some(line), "{line}");
        }
    }

    #[test]
    fn r1_rust_deref_lines_and_code_after_a_closer_are_code() {
        let deref = "    *dir = home.join(\".claude\");";
        assert_eq!(code_part(deref, "rs"), Some(deref));
        assert_eq!(
            code_part(" */ const u = \"https://evil.example\";", "ts"),
            Some(" const u = \"https://evil.example\";")
        );
        for comment in [" * See the docs.", " *", " */", "  **bold** in a doc block"] {
            assert_eq!(code_part(comment, "ts"), None, "{comment}");
        }
    }

    #[test]
    fn code_after_a_closed_comment_and_markup_star_lines_are_code() {
        assert_eq!(
            code_part("/* fonts */ @import url(x);", "css"),
            Some(" @import url(x);")
        );
        assert_eq!(
            code_part("<!-- c --> <link href=x>", "html"),
            Some(" <link href=x>")
        );
        assert_eq!(code_part("* { margin: 0 }", "css"), Some("* { margin: 0 }"));
        assert_eq!(
            code_part("//fonts.example.com", "css"),
            Some("//fonts.example.com")
        );
        assert_eq!(code_part("/* opens", "css"), None);
    }
}
