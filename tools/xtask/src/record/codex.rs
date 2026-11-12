//! Records `codex app-server` probes into sanitized fixtures under `fixtures/codex-<version>/`
//! (Phase 7b.27), as the Claude recorder does for `claude`. A probe (`tools/probes/codex/*.json`)
//! is a list of steps: requests to send and wait for, the `initialized` notification, turns to
//! wait out, a notification to wait for (`wait`), and the answers to give the server's own
//! requests. Each recorded process writes one
//! row per stdin or stdout line, `{t_ms, proc, dir, msg}`; stderr is printed, never kept.
//!
//! Sanitizing: identity is read from the account's own answer (`account/read`, asked in a run of
//! its own that is never kept), then the email, the account and installation ids, the machine's
//! name and the home folder are replaced wherever they appear, keyed values first, and the run
//! fails if anything personal survives. Output is staged beside the destination and swapped in
//! only once it is clean. Each turn spends the ChatGPT plan's limits.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::sanitize::{Identity, leaks_in, scrub_text};

/// Keys whose values name the user, the account, the machine or the installation: each is
/// replaced, wherever it sits, before the text scrub.
const KEYED: &[(&str, &str)] = &[
    ("email", "user@example.com"),
    ("chatgptAccountId", "00000000-0000-4000-8000-000000000000"),
    ("creator_account_id", "00000000-0000-4000-8000-000000000000"),
    ("creator_user_id", "user-REDACTED"),
    ("installationId", "00000000-0000-4000-8000-000000000000"),
    ("serverName", "MACHINE"),
];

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
        .unwrap_or_else(|| args.repo.join(format!("fixtures/codex-{version}")));
    let probes = probes(&args.probes_dir, args.only.as_deref())?;
    fs::create_dir_all(&args.sandbox)
        .map_err(|e| format!("cannot make {}: {e}", args.sandbox.display()))?;
    println!(
        "record-codex: codex {version}, {} probes, into {}",
        probes.len(),
        dest.display()
    );
    let id = identity(&args.program, &args.sandbox)?;
    let staging = dest.with_extension("staging");
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(staging.join("stream"))
        .map_err(|e| format!("cannot make {}: {e}", staging.display()))?;
    let mut index = BTreeMap::new();
    for probe in &probes {
        let script = read_json(&args.probes_dir.join(format!("{probe}.json")))?;
        let steps = script["steps"]
            .as_array()
            .ok_or_else(|| format!("{probe}.json has no steps"))?;
        let started = Instant::now();
        let recorded = record(&args.program, &args.sandbox, steps)?;
        let mut text = String::new();
        for row in &recorded.rows {
            let line = scrub_text(&serde_json::to_string(&scrub_keyed(row)).unwrap(), &id);
            text.push_str(&line);
            text.push('\n');
        }
        let leaks = leaks_in(&text, &id);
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
            json!({"args": {"main": ["app-server"]}, "rows": recorded.rows.len(), "problems": recorded.problems}),
        );
        println!(
            "record-codex: {probe}: {} rows in {:.1} s{}",
            recorded.rows.len(),
            started.elapsed().as_secs_f32(),
            if recorded.problems.is_empty() {
                String::new()
            } else {
                format!(", {}", recorded.problems.join("; "))
            }
        );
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
    println!("record-codex: done");
    Ok(())
}

/// `codex --version`'s version.
fn version(program: &str) -> Result<String, String> {
    let out = Command::new(program)
        .arg("--version")
        .output()
        .map_err(|e| format!("cannot run {program} --version: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    hive_protocol::codex::version_of(&text)
        .map(str::to_owned)
        .ok_or_else(|| format!("{program} --version printed no version: {text}"))
}

fn probes(dir: &Path, only: Option<&[String]>) -> Result<Vec<String>, String> {
    let mut found: Vec<String> = fs::read_dir(dir)
        .map_err(|e| format!("cannot list {}: {e}", dir.display()))?
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            e.file_name()
                .to_str()?
                .strip_suffix(".json")
                .map(str::to_owned)
        })
        .collect();
    found.sort();
    if let Some(only) = only {
        for name in only {
            if !found.contains(name) {
                return Err(format!("no probe {name} in {}", dir.display()));
            }
        }
        found.retain(|p| only.contains(p));
    }
    Ok(found)
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{} is not JSON: {e}", path.display()))
}

/// Who is to be scrubbed: the account's own answer, the machine and the home folder.
fn identity(program: &str, sandbox: &Path) -> Result<Identity, String> {
    let steps = vec![
        json!({"method": "initialize", "params": {"clientInfo": {"name": "hive-recorder", "version": "0"}}}),
        json!({"kind": "notify", "method": "initialized"}),
        json!({"method": "account/read", "params": {}, "keep": {"email": "result.account.email", "accountId": "result.workspaceRouting.chatgptAccountId"}}),
    ];
    let asked = record(program, sandbox, &steps)?;
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map_err(|_| "neither USERPROFILE nor HOME is set".to_owned())?;
    let user = Path::new(&home)
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("cannot name the user from the home folder")?
        .to_owned();
    let mut values = Vec::new();
    if let Some(email) = asked.kept.get("email").and_then(Value::as_str) {
        values.push((email.to_owned(), "user@example.com".to_owned()));
    }
    if let Some(account) = asked.kept.get("accountId").and_then(Value::as_str) {
        values.push((
            account.to_owned(),
            "00000000-0000-4000-8000-000000000000".to_owned(),
        ));
    }
    if values.is_empty() {
        return Err("account/read named no account, so nothing personal could be scrubbed: is Codex logged in?".into());
    }
    if let Ok(machine) = std::env::var("COMPUTERNAME")
        && !machine.is_empty()
    {
        values.push((machine, "MACHINE".to_owned()));
    }
    values.sort_by_key(|v| std::cmp::Reverse(v.0.len()));
    Ok(Identity {
        values,
        home,
        user,
        canaries: Vec::new(),
    })
}

/// `row` with every keyed value replaced, wherever it sits.
fn scrub_keyed(row: &Value) -> Value {
    match row {
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, v)| {
                    let keyed = KEYED.iter().find(|(key, _)| key == k);
                    match (keyed, v) {
                        (Some((_, placeholder)), Value::String(_)) => {
                            (k.clone(), json!(placeholder))
                        }
                        _ => (k.clone(), scrub_keyed(v)),
                    }
                })
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(scrub_keyed).collect()),
        other => other.clone(),
    }
}

struct Recorded {
    rows: Vec<Value>,
    kept: BTreeMap<String, Value>,
    problems: Vec<String>,
}

enum Out {
    Line(String),
    End,
}

/// Runs one `codex app-server` through `steps`, every line both ways kept.
fn record(program: &str, cwd: &Path, steps: &[Value]) -> Result<Recorded, String> {
    let mut child = Command::new(program)
        .arg("app-server")
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start {program} app-server: {e}"))?;
    let mut stdin = child.stdin.take().expect("piped");
    let stdout = child.stdout.take().expect("piped");
    let stderr = child.stderr.take().expect("piped");
    let (lines, inbox) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if lines.send(Out::Line(line)).is_err() {
                return;
            }
        }
        let _ = lines.send(Out::End);
    });
    let errors = std::thread::spawn(move || {
        BufReader::new(stderr)
            .lines()
            .map_while(Result::ok)
            .collect::<Vec<_>>()
    });
    let start = Instant::now();
    let mut rows = Vec::new();
    let mut kept = BTreeMap::new();
    let mut answers: BTreeMap<String, Value> = BTreeMap::new();
    let mut problems = Vec::new();
    let mut next_id = 0u64;
    let ms = |start: Instant| start.elapsed().as_millis() as u64;
    let send = |msg: Value, rows: &mut Vec<Value>, stdin: &mut std::process::ChildStdin| {
        rows.push(json!({"t_ms": ms(start), "proc": "main", "dir": "in", "msg": msg}));
        writeln!(stdin, "{msg}").map_err(|e| format!("writing to the app-server failed: {e}"))
    };
    for step in steps {
        let kind = step["kind"].as_str().unwrap_or("request");
        match kind {
            "answers" => {
                if let Some(m) = step["answers"].as_object() {
                    answers.extend(m.iter().map(|(k, v)| (k.clone(), v.clone())));
                }
            }
            "notify" => send(
                json!({"jsonrpc": "2.0", "method": step["method"]}),
                &mut rows,
                &mut stdin,
            )?,
            "request" | "turn" | "wait" => {
                let wanted = if kind == "request" {
                    next_id += 1;
                    let params = fill(&step["params"], &kept);
                    send(
                        json!({"jsonrpc": "2.0", "id": next_id, "method": step["method"], "params": params}),
                        &mut rows,
                        &mut stdin,
                    )?;
                    Some(next_id)
                } else {
                    None
                };
                let timeout =
                    Duration::from_secs(step["timeout"].as_u64().unwrap_or(if kind == "turn" {
                        240
                    } else {
                        60
                    }));
                let deadline = Instant::now() + timeout;
                let got = loop {
                    let left = deadline.saturating_duration_since(Instant::now());
                    let line = match inbox.recv_timeout(left) {
                        Ok(Out::Line(line)) => line,
                        Ok(Out::End) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                            break Err("the app-server ended".to_owned());
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            break Err(format!("no answer in {} s", timeout.as_secs()));
                        }
                    };
                    let msg: Value = serde_json::from_str(&line).unwrap_or(Value::String(line));
                    rows.push(json!({"t_ms": ms(start), "proc": "main", "dir": "out", "msg": msg}));
                    if let (Some(method), Some(id)) = (msg["method"].as_str(), msg.get("id")) {
                        let result = answers.get(method).cloned().unwrap_or_else(|| json!({}));
                        send(
                            json!({"jsonrpc": "2.0", "id": id, "result": result}),
                            &mut rows,
                            &mut stdin,
                        )?;
                        continue;
                    }
                    match wanted {
                        Some(n) if msg["id"] == json!(n) && msg.get("method").is_none() => {
                            break Ok(msg);
                        }
                        None if kind == "turn" && msg["method"] == "turn/completed" => {
                            break Ok(msg);
                        }
                        None if kind == "wait" && msg["method"] == step["method"] => break Ok(msg),
                        _ => {}
                    }
                };
                match got {
                    Ok(msg) => {
                        if let Some(keep) = step["keep"].as_object() {
                            for (key, path) in keep {
                                let mut v = &msg;
                                for part in path.as_str().unwrap_or_default().split('.') {
                                    v = &v[part];
                                }
                                kept.insert(key.clone(), v.clone());
                            }
                        }
                        if msg.get("error").is_some() {
                            problems.push(format!("{} answered an error", step["method"]));
                        }
                    }
                    Err(why) => {
                        problems.push(format!(
                            "{}: {why}",
                            step["method"].as_str().unwrap_or(kind)
                        ));
                        break;
                    }
                }
            }
            other => return Err(format!("no step kind {other}")),
        }
    }
    drop(stdin);
    let wait_until = Instant::now() + Duration::from_secs(10);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            _ if Instant::now() >= wait_until => {
                let _ = child.kill();
                problems.push("the app-server did not exit on its closed stdin".into());
                break;
            }
            _ => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    while let Ok(Out::Line(line)) = inbox.recv_timeout(Duration::from_millis(200)) {
        let msg: Value = serde_json::from_str(&line).unwrap_or(Value::String(line));
        rows.push(json!({"t_ms": ms(start), "proc": "main", "dir": "out", "msg": msg}));
    }
    for line in errors.join().unwrap_or_default() {
        eprintln!("codex: {line}");
    }
    Ok(Recorded {
        rows,
        kept,
        problems,
    })
}

/// `value` with each `"$name"` string replaced by what was kept under `name`.
fn fill(value: &Value, kept: &BTreeMap<String, Value>) -> Value {
    match value {
        Value::String(s) if s.starts_with('$') => {
            kept.get(&s[1..]).cloned().unwrap_or_else(|| value.clone())
        }
        Value::Object(m) => {
            Value::Object(m.iter().map(|(k, v)| (k.clone(), fill(v, kept))).collect())
        }
        Value::Array(a) => Value::Array(a.iter().map(|v| fill(v, kept)).collect()),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyed_values_are_replaced_wherever_they_sit() {
        let row = json!({"msg": {"method": "remoteControl/status/changed", "params": {"serverName": "geekman", "installationId": "0c62", "nested": [{"email": "me@x.example"}]}}});
        let scrubbed = scrub_keyed(&row);
        assert_eq!(scrubbed["msg"]["params"]["serverName"], "MACHINE");
        assert_eq!(
            scrubbed["msg"]["params"]["installationId"],
            "00000000-0000-4000-8000-000000000000"
        );
        assert_eq!(
            scrubbed["msg"]["params"]["nested"][0]["email"],
            "user@example.com"
        );
        assert_eq!(
            scrubbed["msg"]["method"], "remoteControl/status/changed",
            "other values stand"
        );
    }

    #[test]
    fn a_kept_value_fills_its_placeholder() {
        let kept = BTreeMap::from([("thread".to_owned(), json!("t-1"))]);
        let filled = fill(
            &json!({"threadId": "$thread", "input": [{"text": "$other"}]}),
            &kept,
        );
        assert_eq!(
            filled,
            json!({"threadId": "t-1", "input": [{"text": "$other"}]})
        );
    }
}
