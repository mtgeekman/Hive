//! Pillar 3, Hive stays offline: the webview may load nothing from a remote origin. Parses
//! `src-tauri/tauri.conf.json` and fails when the CSP is missing or null, when any CSP source
//! (in `csp` or `devCsp`) is a remote origin, a wildcard or a bare network scheme, or when a
//! window URL, `devUrl` or `frontendDist` points off this machine.

use std::path::Path;

use serde_json::Value;

use super::{Violation, host_is_local, read, url_host};

pub const GATE: &str = "pillar-3-csp";
const CONFIG: &str = "src-tauri/tauri.conf.json";

/// Schemes Tauri serves itself, plus inline data; none reaches the network.
const LOCAL_SCHEMES: &[&str] = &["ipc:", "asset:", "tauri:", "data:", "blob:"];

pub fn check(root: &Path) -> Result<Vec<Violation>, String> {
    let text = read(&root.join(CONFIG))?;
    let config: Value =
        serde_json::from_str(&text).map_err(|e| format!("{CONFIG} is not JSON: {e}"))?;
    let mut found = Vec::new();
    let mut flag = |message: String| {
        found.push(Violation {
            gate: GATE,
            path: CONFIG.to_string(),
            line: None,
            message,
        })
    };

    match config.pointer("/app/security/csp") {
        None | Some(Value::Null) => {
            flag("app.security.csp is null, so the webview has no CSP".into())
        }
        Some(csp) => {
            for problem in remote_sources(csp) {
                flag(format!("app.security.csp {problem}"));
            }
        }
    }
    // devCsp null or absent means Tauri uses csp in dev too.
    if let Some(dev) = config
        .pointer("/app/security/devCsp")
        .filter(|v| !v.is_null())
    {
        for problem in remote_sources(dev) {
            flag(format!("app.security.devCsp {problem}"));
        }
    }
    for (pointer, what) in [
        ("/build/devUrl", "build.devUrl"),
        ("/build/frontendDist", "build.frontendDist"),
    ] {
        if let Some(url) = config.pointer(pointer).and_then(Value::as_str)
            && !url_is_local(url)
        {
            flag(format!("{what} {url:?} is not on this machine"));
        }
    }
    let windows = config.pointer("/app/windows").and_then(Value::as_array);
    for (i, window) in windows.into_iter().flatten().enumerate() {
        if let Some(url) = window.get("url").and_then(Value::as_str)
            && !url_is_local(url)
        {
            flag(format!(
                "app.windows[{i}].url {url:?} is not on this machine"
            ));
        }
    }
    Ok(found)
}

/// One line per remote source in a CSP given as a string or as a directive map.
fn remote_sources(csp: &Value) -> Vec<String> {
    let mut directives: Vec<(String, Vec<String>)> = Vec::new();
    match csp {
        Value::String(s) => {
            for part in s.split(';') {
                let mut words = part.split_whitespace();
                if let Some(name) = words.next() {
                    directives.push((name.to_string(), words.map(str::to_string).collect()));
                }
            }
        }
        Value::Object(map) => {
            for (name, sources) in map {
                let sources = match sources {
                    Value::String(s) => s.split_whitespace().map(str::to_string).collect(),
                    Value::Array(items) => items
                        .iter()
                        .map(|v| v.as_str().unwrap_or("<non-string>").to_string())
                        .collect(),
                    other => vec![other.to_string()],
                };
                directives.push((name.clone(), sources));
            }
        }
        other => return vec![format!("has an unreadable shape: {other}")],
    }
    let mut problems = Vec::new();
    for (name, sources) in directives {
        // sandbox takes flags, not sources.
        if name == "sandbox" {
            continue;
        }
        for source in sources {
            if !source_is_local(&source) {
                problems.push(format!("allows {source:?} in {name}"));
            }
        }
    }
    problems
}

fn source_is_local(source: &str) -> bool {
    // Quoted keywords ('self', 'none', nonces, hashes) name no origin.
    if source.starts_with('\'') {
        return true;
    }
    if LOCAL_SCHEMES.contains(&source) {
        return true;
    }
    if let Some((scheme, _)) = source.split_once("://") {
        return matches!(scheme, "http" | "https" | "ws" | "wss")
            && url_host(source).is_some_and(host_is_local);
    }
    // Bare hosts, wildcards and bare schemes such as https: all reach the network.
    false
}

/// A config URL is local when it is relative or names a local host.
fn url_is_local(url: &str) -> bool {
    match url_host(url) {
        None => !url.starts_with("//"),
        Some(host) => url.starts_with("tauri://") || host_is_local(host),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gates::tree;

    const GOOD: &str = r#"{
      "build": { "devUrl": "http://127.0.0.1:1420", "frontendDist": "../ui/dist" },
      "app": {
        "windows": [{ "title": "Hive" }],
        "security": { "csp": {
          "default-src": "'self'",
          "img-src": "'self' asset: http://asset.localhost data: blob:",
          "connect-src": "'self' ipc: http://ipc.localhost"
        } }
      }
    }"#;

    fn run(config: &str) -> Vec<Violation> {
        let t = tree(&[(CONFIG, config)]);
        check(t.path()).unwrap()
    }

    #[test]
    fn the_shipped_shape_passes() {
        assert_eq!(run(GOOD), []);
    }

    #[test]
    fn planted_remote_font_host_fails() {
        let bad = GOOD.replace(
            r#""default-src": "'self'""#,
            r#""default-src": "'self'", "font-src": "'self' https://fonts.gstatic.com""#,
        );
        let found = run(&bad);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].message.contains("fonts.gstatic.com"));
    }

    #[test]
    fn null_csp_fails() {
        let found = run(r#"{ "app": { "security": { "csp": null } } }"#);
        assert_eq!(found.len(), 1);
        assert!(found[0].message.contains("null"));
    }

    #[test]
    fn string_csp_wildcards_and_bare_schemes_fail() {
        let found = run(
            r#"{ "app": { "security": { "csp": "default-src 'self'; img-src * https:; connect-src wss://x.io; sandbox allow-scripts" } } }"#,
        );
        let msgs: Vec<_> = found.iter().map(|v| v.message.as_str()).collect();
        assert_eq!(found.len(), 3, "{msgs:?}");
    }

    #[test]
    fn dev_csp_is_checked_when_set() {
        let bad = GOOD.replace(
            r#""security": {"#,
            r#""security": { "devCsp": "connect-src http://evil.example.com","#,
        );
        assert_eq!(run(&bad).len(), 1);
    }

    #[test]
    fn remote_window_and_frontend_urls_fail() {
        let bad = GOOD
            .replace(
                r#"{ "title": "Hive" }"#,
                r#"{ "title": "Hive", "url": "https://example.com" }"#,
            )
            .replace("../ui/dist", "https://cdn.example.com/app");
        assert_eq!(run(&bad).len(), 2);
    }

    #[test]
    fn lookalike_localhost_fails() {
        let bad = GOOD.replace("http://ipc.localhost", "http://ipc.localhost.evil.com");
        assert_eq!(run(&bad).len(), 1);
    }

    #[test]
    fn a_missing_config_is_an_error() {
        let t = tree(&[("src-tauri/Cargo.toml", "")]);
        assert!(check(t.path()).is_err());
    }
}
