//! Records `agy acp` probes (Google's Antigravity CLI over the Agent Client Protocol, 7b.38) into
//! sanitized fixtures under `fixtures/agy-<version>/`, through the step runner the Codex recorder
//! uses ([`super::codex::record`]). A probe (`tools/probes/agy/*.json`) is a list of steps; ACP's
//! `session/prompt` answers only as its turn ends, so a probe that cancels a turn `send`s the
//! prompt, waits for its reply to stream, sends `session/cancel` and then waits for the prompt's
//! `reply`. `$cwd` in a step's params is the sandbox folder, which ACP wants as an absolute path.
//! Every `agy` is started with `--disable-telemetry` (the spec's amendment of 2026-11-27).
//!
//! Sanitizing: ACP has no call that names the account, so the home folder, the user's name and
//! the machine's name are scrubbed, and the run fails if any email address survives, as well as
//! on anything the Codex recorder's leak check finds. Output is staged beside the destination and
//! swapped in only once it is clean. Each prompt spends the user's Antigravity plan.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Instant;

use regex::Regex;
use serde_json::{Value, json};

use super::codex::{keep_others, probes, read_json, record};
use super::sanitize::{Identity, leaks_in, scrub_text};

/// The stand-in stdio MCP server probe a09 names in `session/new` (its one tool, `echo`).
const ECHO_MCP: &str = include_str!("../../../probes/assets/hive-echo-mcp.mjs");

/// The same echo tool as a Streamable HTTP server on 127.0.0.1, for probe a10, which names it in
/// its `serve` (`{"file": ..., "port": ...}`): the recorder starts it with node before the probe's
/// steps and ends it after.
const ECHO_HTTP: &str = include_str!("../../../probes/assets/hive-echo-http.mjs");

/// The arguments every recorded `agy` runs with.
pub const ACP_ARGS: &[&str] = &["acp", "--disable-telemetry"];

pub struct Args {
    pub repo: PathBuf,
    pub probes_dir: PathBuf,
    pub only: Option<Vec<String>>,
    pub sandbox: PathBuf,
    pub dest: Option<PathBuf>,
    pub program: String,
}

pub fn run(args: &Args) -> Result<(), String> {
    let version = version(&args.program)?;
    let dest = args
        .dest
        .clone()
        .unwrap_or_else(|| args.repo.join(format!("fixtures/agy-{version}")));
    let probes = probes(&args.probes_dir, args.only.as_deref())?;
    fs::create_dir_all(&args.sandbox)
        .map_err(|e| format!("cannot make {}: {e}", args.sandbox.display()))?;
    let sandbox = fs::canonicalize(&args.sandbox)
        .map_err(|e| format!("cannot resolve {}: {e}", args.sandbox.display()))?;
    let cwd = plain_path(&sandbox);
    let echo = sandbox.join("hive-echo-mcp.mjs");
    fs::write(&echo, ECHO_MCP).map_err(|e| format!("cannot write {}: {e}", echo.display()))?;
    let echo_http = sandbox.join("hive-echo-http.mjs");
    fs::write(&echo_http, ECHO_HTTP)
        .map_err(|e| format!("cannot write {}: {e}", echo_http.display()))?;
    println!(
        "record-agy: agy {version}, {} probes, into {}",
        probes.len(),
        dest.display()
    );
    let id = identity()?;
    let staging = dest.with_extension("staging");
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(staging.join("stream"))
        .map_err(|e| format!("cannot make {}: {e}", staging.display()))?;
    let launch: Vec<String> = ACP_ARGS.iter().map(|a| (*a).to_owned()).collect();
    let mut index = BTreeMap::new();
    for probe in &probes {
        let script = read_json(&args.probes_dir.join(format!("{probe}.json")))?;
        let steps: Vec<Value> = script["steps"]
            .as_array()
            .ok_or_else(|| format!("{probe}.json has no steps"))?
            .iter()
            .map(|s| with_cwd(s, &cwd))
            .collect();
        let started = Instant::now();
        let server = match script["serve"].as_object() {
            Some(serve) => {
                let file = serve["file"].as_str().unwrap_or_default();
                let port = serve["port"].as_u64().unwrap_or(47811).to_string();
                Some(serve_with("node", &cwd, file, &port).map_err(|e| format!("{probe}: {e}"))?)
            }
            None => None,
        };
        let recorded = record(&args.program, &sandbox, &steps, &launch);
        if let Some(mut child) = server {
            let _ = child.kill();
            let _ = child.wait();
        }
        let recorded = recorded?;
        let mut text = String::new();
        for row in &recorded.rows {
            text.push_str(&scrub_text(
                &serde_json::to_string(&sandbox_sessions(row, &cwd)).unwrap(),
                &id,
            ));
            text.push('\n');
        }
        let mut leaks = leaks_in(&text, &id);
        leaks.extend(emails_in(&text));
        if !leaks.is_empty() {
            let _ = fs::remove_dir_all(&staging);
            return Err(format!(
                "{probe}: something personal survived the scrub: {}",
                leaks.join(", ")
            ));
        }
        fs::write(staging.join("stream").join(format!("{probe}.jsonl")), &text)
            .map_err(|e| format!("cannot write {probe}: {e}"))?;
        index.insert(
            probe.clone(),
            json!({"args": {"main": ACP_ARGS}, "rows": recorded.rows.len(), "problems": recorded.problems}),
        );
        println!(
            "record-agy: {probe}: {} rows in {:.1} s{}",
            recorded.rows.len(),
            started.elapsed().as_secs_f32(),
            if recorded.problems.is_empty() {
                String::new()
            } else {
                format!(", {}", recorded.problems.join("; "))
            }
        );
    }
    if args.only.is_some() {
        keep_others(&dest, &staging, &probes, &mut index)?;
    }
    let index = json!({"version": version, "probes": index});
    fs::write(
        staging.join("index.json"),
        format!("{}\n", serde_json::to_string_pretty(&index).unwrap()),
    )
    .map_err(|e| format!("cannot write the index: {e}"))?;
    let aside = dest.with_extension("old");
    let _ = fs::remove_dir_all(&aside);
    if dest.exists() {
        fs::rename(&dest, &aside)
            .map_err(|e| format!("cannot move {} aside: {e}", dest.display()))?;
    }
    fs::rename(&staging, &dest).map_err(|e| format!("cannot put the fixtures in place: {e}"))?;
    let _ = fs::remove_dir_all(&aside);
    println!("record-agy: done");
    Ok(())
}

/// `agy --version`'s version: its first line, `major.minor.patch`.
fn version(program: &str) -> Result<String, String> {
    let out = Command::new(program)
        .arg("--version")
        .output()
        .map_err(|e| format!("cannot run {program} --version: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    version_of(&text)
        .map(str::to_owned)
        .ok_or_else(|| format!("{program} --version printed no version: {text}"))
}

/// The version on the first line of `agy --version`'s output.
fn version_of(text: &str) -> Option<&str> {
    let line = text.lines().next()?.trim();
    let parts: Vec<&str> = line.split('.').collect();
    (parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())))
    .then_some(line)
}

/// A path as ACP takes it: absolute, with Windows' verbatim prefix (`\\?\`) taken off.
fn plain_path(path: &Path) -> String {
    let s = path.display().to_string();
    s.strip_prefix(r"\\?\").map(str::to_owned).unwrap_or(s)
}

/// Starts `file` in `cwd` with `program`, a server that must still run a second later: one that
/// ended would leave the probe recording a session without it (a10 on 1.6.1, 7b.49). `cwd` is the
/// plain path, since node refuses the `\\?\` form `fs::canonicalize` gives.
fn serve_with(program: &str, cwd: &str, file: &str, port: &str) -> Result<Child, String> {
    let mut child = Command::new(program)
        .arg(file)
        .arg(port)
        .current_dir(cwd)
        .spawn()
        .map_err(|e| format!("cannot start {program} {file}: {e}"))?;
    std::thread::sleep(std::time::Duration::from_secs(1));
    match child.try_wait() {
        Ok(None) => Ok(child),
        Ok(Some(status)) => Err(format!("{program} {file} ended at once ({status})")),
        Err(e) => {
            let _ = child.kill();
            Err(format!("cannot tell whether {program} {file} runs: {e}"))
        }
    }
}

/// `step` with each `"$cwd"` string replaced by the sandbox's path, and `"$cwd/<file>"` by that
/// file's path in it.
fn with_cwd(step: &Value, cwd: &str) -> Value {
    match step {
        Value::String(s) if s == "$cwd" => json!(cwd),
        Value::String(s) if s.starts_with("$cwd/") => {
            json!(
                Path::new(cwd)
                    .join(&s["$cwd/".len()..])
                    .display()
                    .to_string()
            )
        }
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, v)| (k.clone(), with_cwd(v, cwd)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(|v| with_cwd(v, cwd)).collect()),
        other => other.clone(),
    }
}

/// Who is to be scrubbed: the home folder, the user's name and the machine's.
fn identity() -> Result<Identity, String> {
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map_err(|_| "neither USERPROFILE nor HOME is set".to_owned())?;
    let user = Path::new(&home)
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("cannot name the user from the home folder")?
        .to_owned();
    let mut values = Vec::new();
    if let Ok(machine) = std::env::var("COMPUTERNAME")
        && !machine.is_empty()
    {
        values.push((machine, "MACHINE".to_owned()));
    }
    Ok(Identity {
        values,
        home,
        user,
        canaries: Vec::new(),
    })
}

/// `row` with every session list (`sessions`, as session/list answers) cut to the sandbox's
/// sessions. Since 1.5.23 agy ignores session/list's `cwd` and lists every folder's sessions, whose
/// titles name the user's other work.
fn sandbox_sessions(row: &Value, sandbox: &str) -> Value {
    match row {
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, v)| match v {
                    Value::Array(list) if k == "sessions" => (
                        k.clone(),
                        Value::Array(
                            list.iter()
                                .filter(|s| {
                                    s["cwd"].as_str().is_some_and(|c| same_folder(c, sandbox))
                                })
                                .cloned()
                                .collect(),
                        ),
                    ),
                    _ => (k.clone(), sandbox_sessions(v, sandbox)),
                })
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(|v| sandbox_sessions(v, sandbox)).collect()),
        other => other.clone(),
    }
}

/// Whether two spellings name one folder: agy writes `/E:/a/b`, Windows `E:\a\b`.
fn same_folder(a: &str, b: &str) -> bool {
    let plain = |s: &str| {
        s.replace('\\', "/")
            .trim_start_matches('/')
            .trim_end_matches('/')
            .to_lowercase()
    };
    plain(a) == plain(b)
}

/// Every email address in `text` but the scrub's own placeholders (`@example.com`).
fn emails_in(text: &str) -> Vec<String> {
    let found = Regex::new(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}").unwrap();
    let mut out: Vec<String> = found
        .find_iter(text)
        .map(|m| m.as_str().to_owned())
        .filter(|m| !m.to_ascii_lowercase().ends_with("@example.com"))
        .collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-04: since 1.5.23 session/list ignores its `cwd` and lists every folder's sessions,
    /// their titles naming the user's other work; a recording keeps the sandbox's only.
    #[test]
    fn only_the_sandboxs_sessions_are_recorded() {
        let row = json!({"dir": "out", "msg": {"id": 2, "result": {"sessions": [
            {"sessionId": "a", "cwd": "/E:/Development/Hive-agy-sandbox", "title": "Echo"},
            {"sessionId": "b", "cwd": "/E:/Development/Other", "title": "Private work"},
            {"sessionId": "c", "cwd": "/e:/development/hive-agy-sandbox/", "title": "Echo again"},
        ]}}});
        let kept = sandbox_sessions(&row, r"E:\Development\Hive-agy-sandbox");
        let ids: Vec<&str> = kept["msg"]["result"]["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["sessionId"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["a", "c"]);
        let other = json!({"msg": {"result": {"sessionId": "b", "cwd": "/E:/Development/Other"}}});
        assert_eq!(
            sandbox_sessions(&other, r"E:\Development\Hive-agy-sandbox"),
            other,
            "a row with no session list is kept as it is"
        );
    }

    #[test]
    fn the_version_is_the_first_lines_number() {
        assert_eq!(version_of("1.5.18\n"), Some("1.5.18"));
        assert_eq!(version_of("agy version 1.5.18"), None);
        assert_eq!(version_of(""), None);
    }

    #[test]
    fn an_email_left_in_a_recording_is_found() {
        assert_eq!(
            emails_in(r#"{"user":"someone@gmail.com","x":"user@example.com"}"#),
            ["someone@gmail.com"]
        );
        assert!(emails_in(r#"{"ok":true}"#).is_empty());
    }

    /// cargo stands in for node: no toolchain image of the CI has node beside it.
    #[test]
    fn a_server_that_ends_at_once_fails_the_probe() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path().to_str().unwrap();
        let ended = serve_with("cargo", cwd, "--version", "-q").unwrap_err();
        assert!(ended.contains("ended at once"), "{ended}");
        assert!(serve_with("hive-no-such-program", cwd, "x", "1").is_err());
    }

    #[test]
    fn the_cwd_placeholder_is_the_sandbox() {
        let step = json!({"method": "session/new", "params": {"cwd": "$cwd", "mcpServers": []}});
        assert_eq!(with_cwd(&step, "E:/sb")["params"]["cwd"], "E:/sb");
        let file = with_cwd(&json!("$cwd/hive-echo-mcp.mjs"), "E:/sb");
        assert!(
            file.as_str().unwrap().ends_with("hive-echo-mcp.mjs"),
            "{file}"
        );
        assert!(file.as_str().unwrap().starts_with("E:/sb"), "{file}");
        assert_eq!(plain_path(Path::new(r"\\?\E:\sb")), r"E:\sb");
    }
}
