//! Pillar 3, Hive stays offline: neither the frontend nor the shell names a remote URL. Scans
//! `ui/src`, `ui/index.html`, `ui/public`, the shell's Rust sources (`src-tauri/src`) and its
//! capability files (`src-tauri/capabilities`) for absolute or protocol-relative URLs whose host
//! is not this machine: a `fetch` to an API, a WebSocket, a CDN script, a CSS `@import` or
//! `url()` pointing at a font host, a window or navigation the shell points off the machine
//! (`WebviewUrl::External`), and a capability granting IPC to a remote origin all fail. Fonts
//! and assets are bundled instead. `tauri.conf.json` belongs to the CSP gate.
//!
//! The CSP blocks remote loads at runtime; this gate keeps them out of the source, where a
//! dynamic URL the CSP would block is still a bug. Core crates are out of scope: they have no
//! webview, and the dependency gate keeps HTTP clients out of them.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use super::{Violation, host_is_local, list, read, rel, url_host};
use crate::walk::code_part;

pub const GATE: &str = "pillar-3-frontend-network";
const EXTS: &[&str] = &[
    "ts", "tsx", "js", "jsx", "mjs", "cjs", "css", "html", "svg", "json",
];

/// XML namespace identifiers: URIs by spec, never fetched.
const NAMESPACES: &[&str] = &[
    "http://www.w3.org/2000/svg",
    "http://www.w3.org/1999/xlink",
    "http://www.w3.org/1999/xhtml",
    "http://www.w3.org/1998/Math/MathML",
    "http://www.w3.org/XML/1998/namespace",
];

/// An absolute URL with a network scheme, or a protocol-relative `//host` right after a quote,
/// backtick or `url(`.
static URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\b(?:https?|wss?)://[^\s"'`)<>]+|(?:["'`]|url\(\s*)//[a-z0-9\[][^\s"'`)<>]*"#)
        .unwrap()
});

pub fn check(root: &Path) -> Result<Vec<Violation>, String> {
    let ui = root.join("ui");
    let mut files = list(&ui.join("src"), EXTS)?;
    let index = ui.join("index.html");
    if !index.is_file() {
        return Err(format!("{} is missing", index.display()));
    }
    files.push(index);
    let public = ui.join("public");
    if public.is_dir() {
        files.extend(list(&public, EXTS)?);
    }
    files.extend(list(&root.join("src-tauri").join("src"), &["rs"])?);
    let capabilities = root.join("src-tauri").join("capabilities");
    if capabilities.is_dir() {
        files.extend(list(&capabilities, &["json", "toml"])?);
    }

    let mut found = Vec::new();
    for file in files {
        let ext = file
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default();
        for (n, line) in read(&file)?.lines().enumerate() {
            let Some(code) = code_part(line, ext) else {
                continue;
            };
            for m in URL.find_iter(code) {
                let url = m.as_str().trim_start_matches(['"', '\'', '`']);
                let url = url.strip_prefix("url(").map_or(url, str::trim_start);
                if !is_allowed(url) {
                    found.push(Violation {
                        gate: GATE,
                        path: rel(root, &file),
                        line: Some(n + 1),
                        message: format!("remote URL {url}"),
                    });
                }
            }
        }
    }
    Ok(found)
}

fn is_allowed(url: &str) -> bool {
    if NAMESPACES.iter().any(|ns| url.starts_with(ns)) {
        return true;
    }
    let absolute = if url.starts_with("//") {
        format!("http:{url}")
    } else {
        url.to_string()
    };
    url_host(&absolute).is_some_and(host_is_local)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gates::tree;

    fn run(extra: &[(&'static str, &'static str)]) -> Vec<Violation> {
        let mut files = vec![
            (
                "ui/index.html",
                "<!doctype html><script type=\"module\" src=\"/src/main.tsx\"></script>\n",
            ),
            (
                "ui/src/main.tsx",
                "// Docs: https://react.dev/reference\nexport {};\n",
            ),
            (
                "src-tauri/src/main.rs",
                "// Tauri docs: https://v2.tauri.app\nfn main() {}\n",
            ),
        ];
        files.extend_from_slice(extra);
        let t = tree(&files);
        check(t.path()).unwrap()
    }

    #[test]
    fn f5_css_rules_starting_with_star_or_after_a_comment_are_scanned() {
        let found = run(&[(
            "ui/src/reset.css",
            "* { src: url(https://fonts.gstatic.com/x.woff2) }\n/* fonts */ @import url(\"https://fonts.googleapis.com/css\");\n",
        )]);
        assert_eq!(found.len(), 2, "{found:?}");
    }

    #[test]
    fn f5_doc_comment_lines_stay_skipped() {
        let found = run(&[(
            "ui/src/api.ts",
            "/**\n * See https://react.dev/learn for the hook rules.\n */\nexport const x = 1;\n",
        )]);
        assert_eq!(found, []);
    }

    #[test]
    fn f6_remote_urls_in_the_shell_fail() {
        let found = run(&[
            (
                "src-tauri/src/help.rs",
                "let url = WebviewUrl::External(\"https://docs.example.com\".parse()?);\n",
            ),
            (
                "src-tauri/capabilities/remote.json",
                "{ \"remote\": { \"urls\": [\"https://app.example.com\"] } }\n",
            ),
        ]);
        let mut paths: Vec<_> = found.iter().map(|v| v.path.as_str()).collect();
        paths.sort_unstable();
        assert_eq!(
            paths,
            [
                "src-tauri/capabilities/remote.json",
                "src-tauri/src/help.rs"
            ],
            "{found:?}"
        );
    }

    #[test]
    fn a_clean_frontend_passes() {
        assert_eq!(run(&[]), []);
    }

    #[test]
    fn planted_fetch_to_a_remote_api_fails() {
        let found = run(&[(
            "ui/src/api.ts",
            "await fetch(\"https://api.example.com/v1/events\");\n",
        )]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].path, "ui/src/api.ts");
        assert_eq!(found[0].line, Some(1));
    }

    #[test]
    fn planted_remote_font_css_fails() {
        let found = run(&[(
            "ui/src/theme.css",
            "@import url(\"https://fonts.googleapis.com/css2?family=IBM+Plex+Sans\");\n@font-face { src: url(//fonts.gstatic.com/x.woff2); }\n",
        )]);
        assert_eq!(found.len(), 2, "{found:?}");
    }

    #[test]
    fn websockets_cdn_scripts_and_public_assets_fail() {
        let found = run(&[
            (
                "ui/src/live.ts",
                "new WebSocket(`wss://stream.example.com`);\n",
            ),
            (
                "ui/public/manifest.json",
                "{ \"icon\": \"https://cdn.example.com/i.png\" }\n",
            ),
        ]);
        assert_eq!(found.len(), 2, "{found:?}");
    }

    #[test]
    fn local_urls_and_svg_namespaces_pass() {
        let found = run(&[(
            "ui/src/icons.tsx",
            "const a = \"http://ipc.localhost/cmd\";\nconst b = <svg xmlns=\"http://www.w3.org/2000/svg\" />;\nconst c = \"http://127.0.0.1:1420\";\n",
        )]);
        assert_eq!(found, []);
    }

    #[test]
    fn a_missing_index_html_is_an_error() {
        let t = tree(&[("ui/src/main.tsx", "")]);
        assert!(check(t.path()).is_err());
    }
}
