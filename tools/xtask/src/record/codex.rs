//! Records `codex app-server` probes into sanitized fixtures under `fixtures/codex-<version>/`
//! (Phase 7b.27), as the Claude recorder does for `claude`. A probe (`tools/probes/codex/*.json`)
//! is a list of steps: requests to send and wait for, the `initialized` notification, turns to
//! wait out, a notification to wait for (`wait`), the answers to give the server's own requests
//! (`"firstOption"` answers a question card with each question's first option), and `restart`,
//! which ends the process and starts another so a thread can be resumed as Hive resumes one. A
//! probe's `config` is passed as `-c` flags. Each recorded process writes one
//! row per stdin or stdout line, `{t_ms, proc, dir, msg}`; stderr is printed, never kept. Each
//! thread's rollout file (`thread.path`) is kept too, scrubbed the same way, under
//! `rollout/<probe>/` (7b.28: the rollout reader's fixtures).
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
    // p54's stand-in MCP server, which c19 starts from the sandbox (7b.36).
    let ask = args.sandbox.join("hive-ask-mcp.mjs");
    fs::write(&ask, super::ASK_MCP).map_err(|e| format!("cannot write {}: {e}", ask.display()))?;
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
        let config: Vec<String> = script["config"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c.as_str().map(str::to_owned))
            .collect();
        let ours = mcp_servers(&config);
        let started = Instant::now();
        let mut recorded = record(&args.program, &args.sandbox, steps, &app_server(&config))?;
        let mut text = String::new();
        for row in &recorded.rows {
            let line = scrub_text(
                &serde_json::to_string(&scrub_keyed(row, &ours)).unwrap(),
                &id,
            );
            text.push_str(&line);
            text.push('\n');
        }
        let clean = |text: &str, what: &str| -> Result<(), String> {
            let leaks = leaks_in(text, &id);
            if leaks.is_empty() {
                return Ok(());
            }
            let _ = fs::remove_dir_all(&staging);
            Err(format!(
                "{probe}: something personal survived the scrub of {what}: {}",
                leaks.join(", ")
            ))
        };
        clean(&text, "its stream")?;
        fs::write(staging.join("stream").join(format!("{probe}.jsonl")), &text)
            .map_err(|e| format!("cannot write {probe}: {e}"))?;
        // Each thread's rollout file, as Codex wrote it, scrubbed line by line (7b.28): the
        // rollout reader's fixtures.
        let mut kept_rollouts = Vec::new();
        for found in &recorded.rollouts {
            let Some(path) = rollout_of(found) else {
                recorded
                    .problems
                    .push(format!("no rollout found for thread {found}"));
                continue;
            };
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| format!("{probe}: a rollout path with no file name: {found}"))?
                .to_owned();
            // A thread resumed in a new process names its file again (c08).
            if kept_rollouts.contains(&name) {
                continue;
            }
            let raw = match fs::read_to_string(&path) {
                Ok(raw) => raw,
                Err(e) => {
                    recorded
                        .problems
                        .push(format!("rollout {name} not read: {e}"));
                    continue;
                }
            };
            let mut scrubbed = String::new();
            for line in raw.lines() {
                let line = match serde_json::from_str::<Value>(line) {
                    Ok(v) => serde_json::to_string(&scrub_keyed(&v, &ours)).unwrap(),
                    Err(_) => line.to_owned(),
                };
                scrubbed.push_str(&scrub_text(&line, &id));
                scrubbed.push('\n');
            }
            clean(&scrubbed, &name)?;
            let dir = staging.join("rollout").join(probe);
            fs::create_dir_all(&dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
            fs::write(dir.join(&name), &scrubbed)
                .map_err(|e| format!("cannot write {name}: {e}"))?;
            kept_rollouts.push(name);
        }
        index.insert(
            probe.clone(),
            json!({"args": {"main": ["app-server"]}, "config": config, "rows": recorded.rows.len(), "rollouts": kept_rollouts, "problems": recorded.problems}),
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

pub(super) fn probes(dir: &Path, only: Option<&[String]>) -> Result<Vec<String>, String> {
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

/// With `--only`, the destination's other probes stay (2026-12-03: `record-agy --only a12` replaced
/// `fixtures/agy-1.5.21` with a12 alone, its eleven other probes gone until git gave them back):
/// each probe the destination's index lists and this run did not record is copied into the
/// staging folder, its stream, its Codex rollouts and its index entry, so the swap replaces only
/// what was recorded. A destination with no index has nothing to keep.
pub(super) fn keep_others(
    dest: &Path,
    staging: &Path,
    recorded: &[String],
    index: &mut BTreeMap<String, Value>,
) -> Result<(), String> {
    let Ok(text) = fs::read_to_string(dest.join("index.json")) else {
        return Ok(());
    };
    let kept: Value = serde_json::from_str(&text)
        .map_err(|e| format!("{}'s index does not read: {e}", dest.display()))?;
    // A file beside the index recorded apart from the probes (`usage.json`) stays too; one the
    // run has made is its own.
    for file in fs::read_dir(dest).map_err(|e| format!("cannot read {}: {e}", dest.display()))? {
        let file = file.map_err(|e| e.to_string())?;
        let to = staging.join(file.file_name());
        if file.path().is_file() && !to.exists() {
            fs::copy(file.path(), &to)
                .map_err(|e| format!("cannot keep {}: {e}", file.path().display()))?;
        }
    }
    for (probe, entry) in kept["probes"].as_object().into_iter().flatten() {
        if recorded.iter().any(|r| r == probe) {
            continue;
        }
        let stream = format!("{probe}.jsonl");
        fs::copy(
            dest.join("stream").join(&stream),
            staging.join("stream").join(&stream),
        )
        .map_err(|e| format!("cannot keep {probe}'s stream: {e}"))?;
        let rollouts = dest.join("rollout").join(probe);
        if rollouts.is_dir() {
            let to = staging.join("rollout").join(probe);
            fs::create_dir_all(&to).map_err(|e| format!("cannot make {}: {e}", to.display()))?;
            for file in fs::read_dir(&rollouts)
                .map_err(|e| format!("cannot read {}: {e}", rollouts.display()))?
            {
                let file = file.map_err(|e| e.to_string())?;
                fs::copy(file.path(), to.join(file.file_name()))
                    .map_err(|e| format!("cannot keep {probe}'s rollout: {e}"))?;
            }
        }
        index.insert(probe.clone(), entry.clone());
    }
    Ok(())
}

pub(super) fn read_json(path: &Path) -> Result<Value, String> {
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
    let asked = record(program, sandbox, &steps, &app_server(&[]))?;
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
/// Replaces the [`KEYED`] values wherever they sit, but for a `serverName` naming one of the
/// probe's own MCP servers (`ours`, from its `mcp_servers.<name>` config): an MCP server's question
/// (`mcpServer/elicitation/request`, 7b.36) names its server under the same key as the remote
/// control status names the machine. The text scrub and the leak check still run after this.
fn scrub_keyed(row: &Value, ours: &[String]) -> Value {
    match row {
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, v)| {
                    // A rollout's saved state lists every command the user approved in Codex,
                    // from all their projects (2026-12-04); a recording keeps none of them.
                    if k == "approved_command_prefixes" && v.is_array() {
                        return (k.clone(), json!([]));
                    }
                    let keyed = KEYED.iter().find(|(key, _)| key == k);
                    match (keyed, v) {
                        (Some(_), Value::String(s))
                            if k == "serverName" && ours.iter().any(|o| o == s) =>
                        {
                            (k.clone(), v.clone())
                        }
                        (Some((_, placeholder)), Value::String(_)) => {
                            (k.clone(), json!(placeholder))
                        }
                        _ => (k.clone(), scrub_keyed(v, ours)),
                    }
                })
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(|v| scrub_keyed(v, ours)).collect()),
        Value::String(s) => Value::String(without_approved_list(s)),
        other => other.clone(),
    }
}

/// What starts the approved commands in Codex's permissions instructions.
const APPROVED: &str = "The following prefix rules have already been approved: ";

/// `s` with the approved commands Codex writes into its permissions instructions (a line `- [...]`
/// each, then maybe `[Some commands were truncated]`) taken out: they are the user's, from all
/// their projects (2026-12-04). The text around them stays.
fn without_approved_list(s: &str) -> String {
    let Some(at) = s.find(APPROVED).map(|i| i + APPROVED.len()) else {
        return s.to_owned();
    };
    let rest = &s[at..];
    let mut end = 0;
    for line in rest.split_inclusive('\n') {
        let line_text = line.trim_end();
        if line_text.starts_with("- [") || line_text == "[Some commands were truncated]" {
            end += line.len();
        } else {
            break;
        }
    }
    format!("{}- (not recorded)\n{}", &s[..at], &rest[end..])
}

/// The MCP servers a probe's `config` names (`mcp_servers.<name>.<field>=...`).
fn mcp_servers(config: &[String]) -> Vec<String> {
    let mut names: Vec<String> = config
        .iter()
        .filter_map(|c| c.strip_prefix("mcp_servers."))
        .filter_map(|rest| rest.split('.').next())
        .map(str::to_owned)
        .collect();
    names.dedup();
    names
}

/// `codex app-server`'s arguments: each `config` as a `-c` flag, then the subcommand.
fn app_server(config: &[String]) -> Vec<String> {
    let mut args = Vec::new();
    for c in config {
        args.push("-c".to_owned());
        args.push(c.clone());
    }
    args.push("app-server".to_owned());
    args
}

pub(super) struct Recorded {
    pub(super) rows: Vec<Value>,
    pub(super) kept: BTreeMap<String, Value>,
    pub(super) problems: Vec<String>,
    /// Every rollout file a thread of the run named (`thread.path`), in the order first seen.
    rollouts: Vec<String>,
}

enum Out {
    Line(String),
    End,
}

/// One running JSON-RPC server (`codex app-server`, or `agy acp` for record-agy).
struct Proc {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    inbox: mpsc::Receiver<Out>,
    errors: std::thread::JoinHandle<Vec<String>>,
}

fn spawn(program: &str, cwd: &Path, args: &[String]) -> Result<Proc, String> {
    let mut child = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start {program} {}: {e}", args.join(" ")))?;
    let stdin = child.stdin.take().expect("piped");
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
    Ok(Proc {
        child,
        stdin,
        inbox,
        errors,
    })
}

/// Closes `proc`'s stdin, waits for it to end (killing it after 10 s), and returns the lines it
/// wrote after the last step, its stderr printed.
fn finish(proc: Proc, problems: &mut Vec<String>) -> Vec<String> {
    let Proc {
        mut child,
        stdin,
        inbox,
        errors,
    } = proc;
    drop(stdin);
    let wait_until = Instant::now() + Duration::from_secs(10);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            _ if Instant::now() >= wait_until => {
                let _ = child.kill();
                problems.push("the server did not exit on its closed stdin".into());
                break;
            }
            _ => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    let mut tail = Vec::new();
    while let Ok(Out::Line(line)) = inbox.recv_timeout(Duration::from_millis(200)) {
        tail.push(line);
    }
    for line in errors.join().unwrap_or_default() {
        eprintln!("server: {line}");
    }
    tail
}

/// The answer to a server request: the probe's answer for its method, where an answer of
/// `"firstOption"` (the question card, whose question ids are the model's) picks each question's
/// first option, and `{"pickKind": <kind>}` picks the permission option of that kind (ACP's
/// `session/request_permission`, whose option ids are the agent's: 7b.38).
fn answer_for(answers: &BTreeMap<String, Value>, method: &str, params: &Value) -> Value {
    if let Some(kind) = answers.get(method).and_then(|a| a["pickKind"].as_str()) {
        let picked = params["options"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|o| o["kind"] == kind)
            .and_then(|o| o["optionId"].as_str());
        return match picked {
            Some(id) => json!({"outcome": {"outcome": "selected", "optionId": id}}),
            None => json!({"outcome": {"outcome": "cancelled"}}),
        };
    }
    match answers.get(method) {
        Some(Value::String(s)) if s == "firstOption" => {
            let mut chosen = serde_json::Map::new();
            for q in params["questions"].as_array().into_iter().flatten() {
                let first = q["options"][0]["label"]
                    .as_str()
                    .unwrap_or("yes")
                    .to_owned();
                if let Some(id) = q["id"].as_str() {
                    chosen.insert(id.to_owned(), json!({"answers": [first]}));
                }
            }
            json!({"answers": chosen})
        }
        Some(v) => v.clone(),
        None => json!({}),
    }
}

/// The threads `msg` names: each `thread` object's rollout file (`path`), or, for a thread whose
/// path is not given (a subagent's child thread, named only in `receiverThreadIds` or
/// `threadId`), its id, found later in Codex's sessions folder ([`rollout_of`]).
fn rollouts_in(msg: &Value, found: &mut Vec<String>) {
    let mut add = |s: &str| {
        if !found.iter().any(|f| f == s) {
            found.push(s.to_owned());
        }
    };
    match msg {
        Value::Object(m) => {
            if let Some(path) = m
                .get("thread")
                .and_then(|t| t.get("path"))
                .and_then(Value::as_str)
            {
                add(path);
            }
            for id in m
                .get("receiverThreadIds")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                add(id);
            }
            m.values().for_each(|v| rollouts_in(v, found));
        }
        Value::Array(a) => a.iter().for_each(|v| rollouts_in(v, found)),
        _ => {}
    }
}

/// The rollout file of `found` (a path, or a thread id): a thread id's is the file in Codex's
/// sessions folder whose name ends in `-<id>.jsonl`.
fn rollout_of(found: &str) -> Option<PathBuf> {
    if found.ends_with(".jsonl") {
        return Some(PathBuf::from(found));
    }
    let home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .map(|h| PathBuf::from(h).join(".codex"))
        })?;
    let suffix = format!("-{found}.jsonl");
    let mut stack = vec![home.join("sessions")];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(&suffix))
            {
                return Some(path);
            }
        }
    }
    None
}

/// Runs `program` with `args` (a JSON-RPC server on stdio) through `steps`, every line both ways
/// kept. A `restart` step ends the process and starts another (a thread resumed in a new process,
/// as Hive resumes one); the rows before it are a setup and are not kept. A `send` step sends a
/// request without waiting for its answer, keeping its id under its `as`; a `reply` step waits for
/// the answer to the request kept under its `of` (ACP's `session/prompt` answers only as its turn
/// ends, so a cancel goes between the two: 7b.38).
pub(super) fn record(
    program: &str,
    cwd: &Path,
    steps: &[Value],
    args: &[String],
) -> Result<Recorded, String> {
    let mut proc = spawn(program, cwd, args)?;
    let start = Instant::now();
    let mut rows = Vec::new();
    let mut kept = BTreeMap::new();
    let mut answers: BTreeMap<String, Value> = BTreeMap::new();
    let mut problems = Vec::new();
    let mut rollouts = Vec::new();
    let mut next_id = 0u64;
    let ms = |start: Instant| start.elapsed().as_millis() as u64;
    let send = |msg: Value, rows: &mut Vec<Value>, stdin: &mut std::process::ChildStdin| {
        rows.push(json!({"t_ms": ms(start), "proc": "main", "dir": "in", "msg": msg}));
        writeln!(stdin, "{msg}").map_err(|e| format!("writing to the app-server failed: {e}"))
    };
    for step in steps {
        let kind = step["kind"].as_str().unwrap_or("request");
        let stdin = &mut proc.stdin;
        match kind {
            "answers" => {
                if let Some(m) = step["answers"].as_object() {
                    answers.extend(m.iter().map(|(k, v)| (k.clone(), v.clone())));
                }
            }
            "restart" => {
                let _ = finish(proc, &mut problems);
                rows.clear();
                next_id = 0;
                proc = spawn(program, cwd, args)?;
            }
            "notify" => {
                let mut msg = json!({"jsonrpc": "2.0", "method": step["method"]});
                if step.get("params").is_some() {
                    msg["params"] = fill(&step["params"], &kept);
                }
                send(msg, &mut rows, stdin)?
            }
            "send" => {
                next_id += 1;
                let params = fill(&step["params"], &kept);
                send(
                    json!({"jsonrpc": "2.0", "id": next_id, "method": step["method"], "params": params}),
                    &mut rows,
                    stdin,
                )?;
                if let Some(name) = step["as"].as_str() {
                    kept.insert(name.to_owned(), json!(next_id));
                }
            }
            "request" | "turn" | "wait" | "reply" => {
                let wanted = if kind == "request" {
                    next_id += 1;
                    let params = fill(&step["params"], &kept);
                    send(
                        json!({"jsonrpc": "2.0", "id": next_id, "method": step["method"], "params": params}),
                        &mut rows,
                        stdin,
                    )?;
                    Some(next_id)
                } else if kind == "reply" {
                    let of = step["of"].as_str().unwrap_or_default();
                    Some(
                        kept.get(of)
                            .and_then(Value::as_u64)
                            .ok_or_else(|| format!("a reply step names no request sent as {of}"))?,
                    )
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
                    let line = match proc.inbox.recv_timeout(left) {
                        Ok(Out::Line(line)) => line,
                        Ok(Out::End) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                            break Err("the server ended".to_owned());
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            break Err(format!("no answer in {} s", timeout.as_secs()));
                        }
                    };
                    let msg: Value = serde_json::from_str(&line).unwrap_or(Value::String(line));
                    rollouts_in(&msg, &mut rollouts);
                    rows.push(json!({"t_ms": ms(start), "proc": "main", "dir": "out", "msg": msg}));
                    if let (Some(method), Some(id)) = (msg["method"].as_str(), msg.get("id")) {
                        let result = answer_for(&answers, method, &msg["params"]);
                        send(
                            json!({"jsonrpc": "2.0", "id": id, "result": result}),
                            &mut rows,
                            stdin,
                        )?;
                        continue;
                    }
                    match wanted {
                        Some(n) if msg["id"] == json!(n) && msg.get("method").is_none() => {
                            break Ok(msg);
                        }
                        // The probe's own thread's turn: a subagent's child thread ends its own
                        // turns first (7b.28, c07).
                        None if kind == "turn"
                            && msg["method"] == "turn/completed"
                            && kept
                                .get("thread")
                                .is_none_or(|t| msg["params"]["threadId"] == *t) =>
                        {
                            break Ok(msg);
                        }
                        None if kind == "wait"
                            && msg["method"] == step["method"]
                            && matches(&msg, &step["match"]) =>
                        {
                            break Ok(msg);
                        }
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
                            step["method"]
                                .as_str()
                                .or(step["of"].as_str())
                                .unwrap_or(kind)
                        ));
                        break;
                    }
                }
            }
            other => return Err(format!("no step kind {other}")),
        }
    }
    for line in finish(proc, &mut problems) {
        let msg: Value = serde_json::from_str(&line).unwrap_or(Value::String(line));
        rollouts_in(&msg, &mut rollouts);
        rows.push(json!({"t_ms": ms(start), "proc": "main", "dir": "out", "msg": msg}));
    }
    Ok(Recorded {
        rows,
        kept,
        problems,
        rollouts,
    })
}

/// Whether `msg` holds each of `wanted`'s values at its dotted path (a `wait` step's `match`, as
/// `{"params.update.sessionUpdate": "agent_message_chunk"}`: ACP sends every update as one
/// method, 7b.38). No `match` matches everything.
fn matches(msg: &Value, wanted: &Value) -> bool {
    wanted.as_object().is_none_or(|m| {
        m.iter().all(|(path, want)| {
            let mut v = msg;
            for part in path.split('.') {
                v = &v[part];
            }
            v == want
        })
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

    /// 2026-12-04: a rollout's saved state carries every command the user ever approved in Codex,
    /// from all their projects (`permissions.approved_command_prefixes`); a recording keeps none.
    #[test]
    fn the_users_approved_commands_are_not_recorded() {
        let row = json!({"payload": {"state": {"permissions": {
            "instructions": "abc",
            "approved_command_prefixes": [["powershell.exe", "-Command", "git commit -m \"other work\""]],
        }}}});
        let scrubbed = scrub_keyed(&row, &[]);
        let permissions = &scrubbed["payload"]["state"]["permissions"];
        assert_eq!(permissions["approved_command_prefixes"], json!([]));
        assert_eq!(permissions["instructions"], "abc", "the rest is kept");
        let other = json!({"args": [["git", "status"]]});
        assert_eq!(scrub_keyed(&other, &[]), other, "another list is kept");
    }

    /// 2026-12-04: the same commands come again as text in the permissions instructions Codex
    /// gives the model; the list goes and the text around it stays.
    #[test]
    fn the_approved_commands_text_is_not_recorded() {
        let text = "## Approved command prefixes\r\nThe following prefix rules have already been approved: - [\"git\", \"commit\", \"-m\", \"other work\"]\n- [\"rg\", \"--files\", \"src/private\"]\n- [\"powershell.exe\", \"-Comm...\n[Some commands were truncated]\n The writable root is `E:\\sb`.\n</permissions instructions>";
        let row = json!({"payload": {"content": [{"type": "input_text", "text": text}]}});
        let scrubbed = scrub_keyed(&row, &[]);
        let kept = scrubbed["payload"]["content"][0]["text"].as_str().unwrap();
        assert_eq!(
            kept,
            "## Approved command prefixes\r\nThe following prefix rules have already been approved: - (not recorded)\n The writable root is `E:\\sb`.\n</permissions instructions>"
        );
        let plain = json!({"text": "- [\"npm\", \"run\", \"dev\"]\n"});
        assert_eq!(
            scrub_keyed(&plain, &[]),
            plain,
            "a list under another heading is kept"
        );
    }

    /// 2026-12-03: `--only` keeps the destination's other probes (their streams, rollouts and
    /// index entries) and lets go of the ones it recorded again.
    #[test]
    fn only_keeps_the_other_probes_of_the_destination() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("fixtures");
        let staging = tmp.path().join("staging");
        for dir in [
            dest.join("stream"),
            dest.join("rollout/c02"),
            staging.join("stream"),
        ] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(dest.join("stream/a01.jsonl"), "old a01\n").unwrap();
        fs::write(dest.join("stream/c02.jsonl"), "old c02\n").unwrap();
        fs::write(dest.join("rollout/c02/r.jsonl"), "rollout\n").unwrap();
        fs::write(dest.join("stream/a12.jsonl"), "old a12\n").unwrap();
        fs::write(
            dest.join("index.json"),
            r#"{"version":"1","probes":{"a01":{"rows":1},"c02":{"rows":2},"a12":{"rows":3}}}"#,
        )
        .unwrap();
        fs::write(staging.join("stream/a12.jsonl"), "new a12\n").unwrap();
        let mut index = BTreeMap::from([("a12".to_owned(), json!({"rows": 9}))]);
        keep_others(&dest, &staging, &["a12".to_owned()], &mut index).unwrap();
        assert_eq!(
            fs::read_to_string(staging.join("stream/a01.jsonl")).unwrap(),
            "old a01\n"
        );
        assert_eq!(
            fs::read_to_string(staging.join("stream/c02.jsonl")).unwrap(),
            "old c02\n"
        );
        assert_eq!(
            fs::read_to_string(staging.join("rollout/c02/r.jsonl")).unwrap(),
            "rollout\n"
        );
        assert_eq!(
            fs::read_to_string(staging.join("stream/a12.jsonl")).unwrap(),
            "new a12\n"
        );
        assert_eq!(index["a01"]["rows"], 1);
        assert_eq!(index["c02"]["rows"], 2);
        assert_eq!(index["a12"]["rows"], 9, "the new recording's entry stays");
    }

    /// 2026-12-03: `record-agy --only a14` dropped `fixtures/agy-1.5.23/usage.json`, a recording
    /// made apart from the probes. A file of the destination's own beside the index stays; the
    /// index is the run's.
    #[test]
    fn only_keeps_the_destinations_other_files() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("fixtures");
        let staging = tmp.path().join("staging");
        for dir in [dest.join("stream"), staging.join("stream")] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(dest.join("index.json"), r#"{"version":"1","probes":{}}"#).unwrap();
        fs::write(dest.join("usage.json"), "usage\n").unwrap();
        fs::write(staging.join("index.json"), "new index\n").unwrap();
        let mut index = BTreeMap::new();
        keep_others(&dest, &staging, &[], &mut index).unwrap();
        assert_eq!(
            fs::read_to_string(staging.join("usage.json")).unwrap(),
            "usage\n"
        );
        assert_eq!(
            fs::read_to_string(staging.join("index.json")).unwrap(),
            "new index\n"
        );
    }

    /// A first recording into an empty destination has nothing to keep.
    #[test]
    fn only_into_a_new_destination_keeps_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let staging = tmp.path().join("staging");
        fs::create_dir_all(staging.join("stream")).unwrap();
        let mut index = BTreeMap::new();
        keep_others(&tmp.path().join("none"), &staging, &[], &mut index).unwrap();
        assert!(index.is_empty());
    }

    /// 7b.36: an MCP server's question names its server as `serverName`, the key the remote control
    /// status names the machine under: the probe's own server's name stays, any other goes.
    #[test]
    fn the_probes_own_mcp_server_keeps_its_name() {
        let config = vec![
            "mcp_servers.hive-ask.command=\"node\"".to_owned(),
            "mcp_servers.hive-ask.args=[\"hive-ask-mcp.mjs\"]".to_owned(),
            "model=\"x\"".to_owned(),
        ];
        let ours = mcp_servers(&config);
        assert_eq!(ours, ["hive-ask"]);
        let asked = json!({"method": "mcpServer/elicitation/request", "params": {"serverName": "hive-ask"}});
        assert_eq!(
            scrub_keyed(&asked, &ours)["params"]["serverName"],
            "hive-ask"
        );
        let status =
            json!({"method": "remoteControl/status/changed", "params": {"serverName": "a-host"}});
        assert_eq!(
            scrub_keyed(&status, &ours)["params"]["serverName"],
            "MACHINE"
        );
        assert_eq!(scrub_keyed(&asked, &[])["params"]["serverName"], "MACHINE");
    }

    #[test]
    fn keyed_values_are_replaced_wherever_they_sit() {
        let row = json!({"msg": {"method": "remoteControl/status/changed", "params": {"serverName": "geekman", "installationId": "0c62", "nested": [{"email": "me@x.example"}]}}});
        let scrubbed = scrub_keyed(&row, &[]);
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
    fn a_question_card_is_answered_with_each_first_option() {
        let answers = BTreeMap::from([(
            "item/tool/requestUserInput".to_owned(),
            json!("firstOption"),
        )]);
        let params = json!({"questions": [
            {"id": "colour", "header": "Colour", "question": "Which?", "options": [{"label": "Red"}, {"label": "Blue"}]},
            {"id": "size", "header": "Size", "question": "How big?"}
        ]});
        assert_eq!(
            answer_for(&answers, "item/tool/requestUserInput", &params),
            json!({"answers": {"colour": {"answers": ["Red"]}, "size": {"answers": ["yes"]}}})
        );
        assert_eq!(
            answer_for(&answers, "item/commandExecution/requestApproval", &params),
            json!({}),
            "a method without an answer gets an empty one"
        );
    }

    /// 7b.38: ACP's permission request is answered with the option of the kind the probe names, or
    /// cancelled when it offers none.
    #[test]
    fn a_permission_is_answered_with_the_option_of_its_kind() {
        let answers = BTreeMap::from([(
            "session/request_permission".to_owned(),
            json!({"pickKind": "reject_once"}),
        )]);
        let params = json!({"options": [
            {"optionId": "a1", "name": "Allow", "kind": "allow_once"},
            {"optionId": "r1", "name": "Reject", "kind": "reject_once"}
        ]});
        assert_eq!(
            answer_for(&answers, "session/request_permission", &params),
            json!({"outcome": {"outcome": "selected", "optionId": "r1"}})
        );
        assert_eq!(
            answer_for(
                &answers,
                "session/request_permission",
                &json!({"options": []})
            ),
            json!({"outcome": {"outcome": "cancelled"}})
        );
    }

    #[test]
    fn a_wait_matches_the_values_it_names() {
        let msg = json!({"method": "session/update", "params": {"update": {"sessionUpdate": "agent_message_chunk"}}});
        assert!(matches(&msg, &Value::Null));
        assert!(matches(
            &msg,
            &json!({"params.update.sessionUpdate": "agent_message_chunk"})
        ));
        assert!(!matches(
            &msg,
            &json!({"params.update.sessionUpdate": "usage_update"})
        ));
    }

    #[test]
    fn codex_gets_its_config_as_flags_before_the_subcommand() {
        assert_eq!(
            app_server(&["model=\"x\"".to_owned()]),
            ["-c", "model=\"x\"", "app-server"]
        );
        assert_eq!(app_server(&[]), ["app-server"]);
    }

    #[test]
    fn every_thread_path_is_found_once() {
        let mut found = Vec::new();
        rollouts_in(
            &json!({"result": {"thread": {"id": "a", "path": "C:/r/a.jsonl"}}}),
            &mut found,
        );
        rollouts_in(
            &json!({"method": "thread/started", "params": {"thread": {"path": "C:/r/b.jsonl"}, "again": {"thread": {"path": "C:/r/a.jsonl"}}}}),
            &mut found,
        );
        rollouts_in(
            &json!({"method": "item/completed", "params": {"item": {"type": "collabAgentToolCall", "receiverThreadIds": ["child-1"]}}}),
            &mut found,
        );
        assert_eq!(found, ["C:/r/a.jsonl", "C:/r/b.jsonl", "child-1"]);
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
