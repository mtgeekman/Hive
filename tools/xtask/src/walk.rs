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

/// What a gate should scan of a file, one entry for each of its lines: the line without its
/// comments, empty when nothing else is on it, so docs may name what the code must not do. `ext` is
/// the file's extension.
///
/// A small lexer (Phase 7b.14, item 144), so a block comment opened on an earlier line is tracked and
/// a Rust double deref (`**dir = x`) is code. It knows strings only so that a `/*` or a quote in one
/// opens nothing (a glob's `"**/*.ts"`), and it errs on the side of scanning:
///
/// - Only a line that starts with `//` is skipped in Rust and TypeScript. A `//` after code stays,
///   since in JSX text it is part of a link, and a false alarm is the safe side.
/// - In CSS only `/* */` is a comment, and in HTML and SVG only `<!-- -->`: a line starting with `*`
///   or `//` there is code (the universal selector, a protocol-relative URL).
/// - A `/*` right after a word's character, a slash or a `[` is not a comment (`part_of_a_word`), and
///   one that does not close on its line opens a comment only if it starts the line
///   (`starts_the_line`).
/// - A block comment never closed leaves its lines as code.
pub fn code_lines(text: &str, ext: &str) -> Vec<String> {
    let (open, close, source) = match ext {
        "css" => ("/*", "*/", false),
        "html" | "svg" => ("<!--", "-->", false),
        _ => ("/*", "*/", true),
    };
    let rust = ext == "rs";
    let originals: Vec<&str> = text.lines().collect();
    let mut out = Vec::with_capacity(originals.len());
    let mut lexer = Lexer {
        state: State::Code,
        depth: 0,
        opened_on: 0,
    };
    for (n, line) in originals.iter().enumerate() {
        out.push(lexer.line(line, n, open, close, source, rust));
    }
    if matches!(lexer.state, State::Comment) {
        for n in lexer.opened_on..originals.len() {
            out[n] = originals[n].to_owned();
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Code,
    Comment,
    /// A string that goes on until its closer, past line ends where the language allows it: a Rust
    /// `"`, a TypeScript `` ` ``, and a raw string's `"` and hashes, where a backslash escapes nothing.
    Long {
        close: char,
        hashes: usize,
        raw: bool,
    },
}

struct Lexer {
    state: State,
    /// How many block comments are open: Rust's nest.
    depth: u32,
    opened_on: usize,
}

impl Lexer {
    fn line(
        &mut self,
        line: &str,
        n: usize,
        open: &str,
        close: &str,
        source: bool,
        rust: bool,
    ) -> String {
        let mut out = String::with_capacity(line.len());
        if source && self.state == State::Code && line.trim_start().starts_with("//") {
            return out;
        }
        let mut i = 0;
        while i < line.len() {
            let rest = &line[i..];
            let ch = rest.chars().next().expect("not at the end");
            match self.state {
                State::Comment => {
                    if rust && rest.starts_with(open) {
                        self.depth += 1;
                        i += open.len();
                    } else if rest.starts_with(close) {
                        self.depth -= 1;
                        i += close.len();
                        if self.depth == 0 {
                            self.state = State::Code;
                        }
                    } else {
                        i += ch.len_utf8();
                    }
                }
                State::Long { close, hashes, raw } => {
                    let closes = rest.starts_with(close)
                        && rest[close.len_utf8()..]
                            .bytes()
                            .take_while(|b| *b == b'#')
                            .count()
                            >= hashes;
                    let width = if closes {
                        close.len_utf8() + hashes
                    } else if ch == '\\' && !raw {
                        // An escaped character, whatever it is, closes nothing.
                        ch.len_utf8() + rest[1..].chars().next().map_or(0, char::len_utf8)
                    } else {
                        ch.len_utf8()
                    };
                    out.push_str(&rest[..width]);
                    i += width;
                    if closes {
                        self.state = State::Code;
                    }
                }
                State::Code => {
                    let opens = rest.starts_with(open)
                        && (!source
                            || (!part_of_a_word(line[..i].chars().next_back())
                                && (starts_the_line(&line[..i])
                                    || rest[open.len()..].contains(close))));
                    if opens {
                        self.state = State::Comment;
                        self.depth = 1;
                        self.opened_on = n;
                        i += open.len();
                    } else if source && rest.starts_with("//") {
                        // Past here nothing opens anything; the text stays, to be scanned.
                        out.push_str(rest);
                        return out;
                    } else if source && ch == '\\' {
                        // A regular expression's `\/*` opens no comment.
                        let width =
                            ch.len_utf8() + rest[1..].chars().next().map_or(0, char::len_utf8);
                        out.push_str(&rest[..width]);
                        i += width;
                    } else if source {
                        let width = self.string_start(rest, rust, &mut out);
                        i += width;
                    } else {
                        out.push(ch);
                        i += ch.len_utf8();
                    }
                }
            }
        }
        out
    }

    /// Takes one token of code from the start of `rest` into `out`, and says its width: a string of
    /// one line whole, the start of one that may go on, else one character.
    fn string_start(&mut self, rest: &str, rust: bool, out: &mut String) -> usize {
        let ch = rest.chars().next().expect("not at the end");
        let raw = rust.then(|| raw_opener(rest)).flatten();
        let width = if let Some((width, hashes)) = raw {
            self.state = State::Long {
                close: '"',
                hashes,
                raw: true,
            };
            width
        } else if ch == '"' && rust || ch == '`' && !rust {
            self.state = State::Long {
                close: ch,
                hashes: 0,
                raw: false,
            };
            1
        } else if ch == '"' || ch == '\'' && !rust {
            one_line_string(rest, ch)
        } else if ch == '\'' {
            char_literal(rest).unwrap_or(1)
        } else {
            ch.len_utf8()
        };
        out.push_str(&rest[..width]);
        width
    }
}

/// Whether a comment opened after `before` may run past its line: only one that starts the line (or
/// JSX's `{/*`). One later on a line that does not close there is taken as code, a false alarm at
/// worst: a regular expression's `/[^/*]+/` or JSX text's `globs: /*.ts` must not hide what follows.
fn starts_the_line(before: &str) -> bool {
    let before = before.trim();
    before.is_empty() || before == "{"
}

/// Whether a `/*` after `before` is part of something else, not a comment: a path's `src/*.tsx`, a
/// regular expression's class `[/*]`, a glob. Code hidden by a comment that is none is what a gate
/// must not do, and a comment read as code is only a false alarm.
fn part_of_a_word(before: Option<char>) -> bool {
    before.is_some_and(|c| {
        c.is_alphanumeric() || matches!(c, '_' | '.' | '-' | '[' | '/' | '\\' | '*')
    })
}

/// A Rust raw string's opener at the start of `rest` (`r"`, `r#"`, `br##"`): its width and hashes.
fn raw_opener(rest: &str) -> Option<(usize, usize)> {
    let after = rest.strip_prefix("br").or_else(|| rest.strip_prefix('r'))?;
    let hashes = after.bytes().take_while(|b| *b == b'#').count();
    after[hashes..]
        .starts_with('"')
        .then_some((rest.len() - after.len() + hashes + 1, hashes))
}

/// The width of a string that ends with its line at the latest, as TypeScript's quotes do.
fn one_line_string(rest: &str, quote: char) -> usize {
    let mut chars = rest.char_indices().skip(1);
    while let Some((at, ch)) = chars.next() {
        if ch == '\\' {
            chars.next();
        } else if ch == quote {
            return at + ch.len_utf8();
        }
    }
    rest.len()
}

/// The width of a Rust char literal at the start of `rest`; `None` for a lifetime's quote.
fn char_literal(rest: &str) -> Option<usize> {
    let mut chars = rest.char_indices().skip(1);
    let (_, first) = chars.next()?;
    if first == '\\' {
        chars.next();
        // `'\n'`, `'\''`, `'\u{1F600}'`.
        for (at, ch) in chars {
            if ch == '\'' {
                return Some(at + 1);
            }
        }
        return None;
    }
    let (at, second) = chars.next()?;
    (second == '\'').then_some(at + 1)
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

    /// The one line's code; empty when it holds nothing else.
    fn code(line: &str, ext: &str) -> String {
        code_lines(line, ext).remove(0)
    }

    #[test]
    fn comment_lines_are_recognised() {
        for line in ["// x", "  /// doc", "//! crate", "/* a */", "<!-- c -->"] {
            let ext = if line.starts_with('<') { "html" } else { "ts" };
            assert_eq!(code(line, ext), "", "{line}");
        }
        for line in ["let x = 1; // trailing", "\"//not\""] {
            assert_eq!(code(line, "rs"), line, "{line}");
        }
    }

    #[test]
    fn r1_rust_deref_lines_and_code_after_a_closer_are_code() {
        let deref = "    *dir = home.join(\".claude\");";
        assert_eq!(code(deref, "rs"), deref);
        let lines = code_lines(
            "/* opens\n * See the docs.\n *\n  **bold** in a doc block\n */ const u = \"https://evil.example\";",
            "ts",
        );
        assert_eq!(lines[..4], ["", "", "", ""]);
        assert_eq!(lines[4], " const u = \"https://evil.example\";");
    }

    #[test]
    fn code_after_a_closed_comment_and_markup_star_lines_are_code() {
        assert_eq!(
            code("/* fonts */ @import url(x);", "css"),
            " @import url(x);"
        );
        assert_eq!(code("<!-- c --> <link href=x>", "html"), " <link href=x>");
        assert_eq!(code("* { margin: 0 }", "css"), "* { margin: 0 }");
        assert_eq!(code("//fonts.example.com", "css"), "//fonts.example.com");
        assert_eq!(code("//fonts.example.com", "html"), "//fonts.example.com");
    }

    /// Item 144: what the line-by-line reading could not see.
    #[test]
    fn a_block_comment_over_several_lines_is_tracked() {
        let lines = code_lines(
            "a();\n/* opens\nhttps://in.comment\ncloses */ b();\nc();",
            "ts",
        );
        assert_eq!(lines, ["a();", "", "", " b();", "c();"]);
        let css = code_lines("a {}\n/* opens\nurl(https://in.comment)\n*/ b {}", "css");
        assert_eq!(css, ["a {}", "", "", " b {}"]);
        let html = code_lines("<a>\n<!-- opens\n<link href=x>\n--><b>", "html");
        assert_eq!(html, ["<a>", "", "", "<b>"]);
    }

    #[test]
    fn a_double_deref_is_code_outside_a_comment() {
        assert_eq!(code("    **dir = x;", "rs"), "    **dir = x;");
        assert_eq!(code("* cont", "rs"), "* cont");
    }

    #[test]
    fn rust_block_comments_nest_and_typescript_ones_do_not() {
        let rust = code_lines("/* a /* b */ still */ code", "rs");
        assert_eq!(rust, [" code"]);
        let ts = code_lines("/* a /* b */ code", "ts");
        assert_eq!(ts, [" code"]);
    }

    /// A comment opener in a string opens nothing: the next lines must still be scanned.
    #[test]
    fn a_string_opens_no_comment() {
        for (text, ext) in [
            ("let g = \"**/*.rs\";\nscan();", "rs"),
            ("let g = r#\"**/*.rs\"#;\nscan();", "rs"),
            ("let c = '\"'; let g = \"/*\";\nscan();", "rs"),
            ("fn f<'a>(x: &'a str) { \"/*\"; }\nscan();", "rs"),
            ("const g = '**/*.ts';\nscan();", "ts"),
            ("const g = \"**/*.ts\";\nscan();", "ts"),
            ("const g = `**/*.ts`;\nscan();", "ts"),
            ("const r = /\\/*x/;\nscan();", "ts"),
        ] {
            let lines = code_lines(text, ext);
            assert_eq!(lines[1], "scan();", "{text}");
            assert_eq!(lines[0], text.lines().next().unwrap(), "{text}");
        }
    }

    /// A raw string's own quote closes nothing, and a comment opener after it is in the string.
    #[test]
    fn a_raw_strings_quote_closes_nothing() {
        let lines = code_lines("let g = r#\"a\"/*\"#; x();\nscan(); /* c */", "rs");
        assert_eq!(lines[0], "let g = r#\"a\"/*\"#; x();");
        assert_eq!(lines[1], "scan(); ");
    }

    /// A lifetime's quote is no string, so a comment after it on the line is one.
    #[test]
    fn a_lifetime_hides_no_comment() {
        assert_eq!(
            code("fn f<'a>() { /* c */ x(); }", "rs"),
            "fn f<'a>() {  x(); }"
        );
    }

    /// A regular expression's `\/*` opens no comment, though a later `*/` would close one.
    #[test]
    fn an_escape_in_code_opens_no_comment() {
        let lines = code_lines("const r = /\\/*x/;\nscan(); /* c */", "ts");
        assert_eq!(lines[0], "const r = /\\/*x/;");
        assert_eq!(lines[1], "scan(); ");
    }

    /// 7b.14 review 7: a `/*` that is part of something else opens no comment, or the lines up to the
    /// next `*/` would go unscanned, past what the line-by-line reading let through.
    #[test]
    fn a_comment_opener_in_a_path_or_a_class_opens_nothing() {
        for (text, ext) in [
            (
                "<code>ui/src/*.tsx</code>\nhttps://scanned\n/** doc */",
                "tsx",
            ),
            ("const r = /[/*]/;\nhttps://scanned\n/** doc */", "ts"),
            ("let g = a/*b;\nhttps://scanned\n/** doc */", "rs"),
        ] {
            let lines = code_lines(text, ext);
            assert_eq!(lines[1], "https://scanned", "{text}");
            assert_eq!(lines[2], "", "{text}");
        }
    }

    /// 7b.14 re-review 2: any other `/*` in a line's middle hides nothing past that line.
    #[test]
    fn a_comment_opener_mid_line_that_does_not_close_hides_no_line() {
        for text in [
            "const r = /[^/*]+/;\n'https://scanned'\n/** doc */",
            "<code>/*.tsx</code>\n'https://scanned'\n/** doc */",
            "<code>(src)/*.tsx</code>\n'https://scanned'\n/** doc */",
            "<p>globs: /*.ts</p>\n'https://scanned'\n/** doc */",
        ] {
            let lines = code_lines(text, "tsx");
            assert_eq!(lines[1], "'https://scanned'", "{text}");
        }
    }

    /// One that starts its line runs on, JSX's too.
    #[test]
    fn a_comment_that_starts_its_line_runs_on() {
        assert_eq!(code_lines("  /* a\nb */ c", "ts"), ["  ", " c"]);
        assert_eq!(code_lines("{/* a\nb */} c", "tsx"), ["{", "} c"]);
    }

    /// A comment still opens after anything a comment follows in code.
    #[test]
    fn a_comment_opens_after_code_that_is_not_part_of_a_word() {
        for (line, code_left) in [
            ("foo(/* a */ b);", "foo( b);"),
            ("x = 1; /* a */", "x = 1; "),
            ("{/* a */}", "{}"),
            ("a /* c */ b", "a  b"),
        ] {
            assert_eq!(code(line, "tsx"), code_left, "{line}");
        }
    }

    /// 7b.14 review 9: a backslash escapes nothing in a raw string with no hashes.
    #[test]
    fn a_raw_string_ends_at_its_quote_after_a_backslash() {
        let lines = code_lines("let p = r\"C:\\\"; /* c */ x();\nscan();", "rs");
        assert_eq!(lines[0], "let p = r\"C:\\\";  x();");
        assert_eq!(lines[1], "scan();");
        let rest = code_lines("let p = \"a\\\"b\"; /* c */ x();", "rs");
        assert_eq!(rest[0], "let p = \"a\\\"b\";  x();");
    }

    /// A string over several lines hides no comment and is no comment.
    #[test]
    fn a_long_string_goes_on_over_its_lines() {
        let rust = code_lines(
            "let s = \"one\n/* not a comment\n// nor this\ntwo\"; /* c */ d();",
            "rs",
        );
        assert_eq!(rust[1], "/* not a comment");
        assert_eq!(rust[2], "// nor this");
        assert_eq!(rust[3], "two\";  d();");
        let raw = code_lines("let s = r#\"a\"b\n/* no\n\"#; /* c */ d();", "rs");
        assert_eq!(raw[1], "/* no");
        assert_eq!(raw[2], "\"#;  d();");
        let template = code_lines("const s = `a\n/* no\n`; /* c */ d();", "ts");
        assert_eq!(template[1], "/* no");
        assert_eq!(template[2], "`;  d();");
    }

    /// A quote in JSX text, which is no string, costs only its one line.
    #[test]
    fn a_stray_quote_ends_with_its_line_in_typescript() {
        let lines = code_lines("<p>Don't</p>\n/* c */ x();", "tsx");
        assert_eq!(lines[1], " x();");
    }

    /// A `//` after code is kept: in JSX text it is a link's, and a quote after it opens nothing.
    #[test]
    fn a_trailing_comment_stays_to_be_scanned_and_opens_nothing() {
        let lines = code_lines(
            "<a>https://remote.example</a>\nx(); // don't /* really\ny();",
            "tsx",
        );
        assert_eq!(lines[0], "<a>https://remote.example</a>");
        assert_eq!(lines[1], "x(); // don't /* really");
        assert_eq!(lines[2], "y();");
    }

    #[test]
    fn a_comment_never_closed_leaves_its_lines_as_code() {
        let lines = code_lines("a();\n/* opens\nhttps://never.closed", "ts");
        assert_eq!(lines, ["a();", "/* opens", "https://never.closed"]);
    }

    #[test]
    fn a_lines_multibyte_text_survives() {
        assert_eq!(code("let s = \"é/*\"; // ü", "rs"), "let s = \"é/*\"; // ü");
        let lines = code_lines("/* é\nü */ ñ();", "ts");
        assert_eq!(lines, ["", " ñ();"]);
    }
}
