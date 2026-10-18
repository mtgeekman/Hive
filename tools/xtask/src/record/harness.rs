//! The probe harness: runs one probe script against `claude` (or a stand-in) and writes every
//! line each process reads or writes to `<out>/timeline.jsonl`, with the milliseconds since
//! start at which it arrived. Ported from the Phase 0 spike harness (`spike/probe`), with its
//! review fixes kept: lines are read as bytes so one bad UTF-8 line never ends a reader, a
//! decoded replacement is noted, and wind-down is bounded when a descendant holds a pipe.
//!
//! Script shape (`tools/probes/<name>.json`):
//!
//! ```text
//! {
//!   "expect_failure": {"step": 3, "message_contains": "timed out after", "reason": "..."},
//!                                                           // optional, see record::judge
//!   "args": ["-p", "--input-format", "stream-json", ...],  // the "main" process
//!   "env": {"NAME": "value"},                              // added after scrubbing
//!   "steps": [
//!     {"send": {...}},                       // one JSON line to stdin
//!     {"wait": {pattern}, "as": "name", "timeout_ms": 60000},
//!     {"sleep_ms": 500},
//!     {"close_stdin": true},
//!     {"kill": "tree" | "process"},
//!     {"wait_exit": 30000},
//!     {"spawn": {"name": "b", "args": [...], "env": {...}}},
//!     {"exec": ["claude", "agents", "--json"], "as": "name"},
//!     {"note": "free text for the timeline"}
//!   ]
//! }
//! ```
//!
//! Any step may carry `"proc": "<name>"` (default `main`). Processes run in the sandbox.
//!
//! Patterns: every key (a dotted path; numeric segments index arrays) must equal the line's
//! value, or satisfy an operator: `{"$exists": bool}`, `{"$contains": "text"}`, or
//! `{"$any": {pattern}}` (an array element matches). A wait scans from the process's cursor
//! and moves the cursor past the match.
//!
//! Templates, in sent payloads and in arguments: `${name.path}` is the value at `path` in the
//! line captured as `name`; `${uuid}` a fresh v4 UUID; `${uuid:label}` one UUID per label for
//! the whole run (session ids the CLI must not have seen); `${file_base64:REL}` the base64 of a
//! file relative to the probes folder. Inside a longer string a token becomes its text.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{Map, Value, json};

/// Variables a Claude host sets for its own child sessions; a probe started from inside a
/// Claude Code session would otherwise act as that session's child (protocol findings,
/// Spawn environment).
const SCRUB_PREFIXES: &[&str] = &["CLAUDE", "MCP_SERVER_CONNECTION", "MCP_CONNECTION"];
const SCRUB_EXACT: &[&str] = &["ANTHROPIC_BASE_URL", "DISABLE_MICROCOMPACT"];

const POLL: Duration = Duration::from_millis(10);
const WIND_DOWN: Duration = Duration::from_secs(5);

pub struct Options<'a> {
    /// The CLI to run: `claude`, or a stand-in in tests. A script's `exec` of `claude` runs it too.
    pub program: &'a str,
    /// Working directory for every process.
    pub cwd: &'a Path,
    /// Base for `${file_base64:REL}`.
    pub probes_dir: &'a Path,
    /// Where timeline.jsonl, summary.json and `<proc>.stdout.jsonl` go.
    pub out: &'a Path,
    /// Extra environment per process name, applied last (tests point fake-claude here).
    pub proc_env: &'a BTreeMap<String, Vec<(String, String)>>,
}

/// A step that failed: its index and why. The run itself still wound down and wrote its files.
#[derive(Debug, Clone, PartialEq)]
pub struct StepFailure {
    pub step: usize,
    pub message: String,
}

/// A command with the host's Claude variables removed and the CLI's auto-updater held off, so
/// the version under test cannot change mid-recording.
pub fn scrubbed_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    for (key, _) in std::env::vars_os() {
        let upper = key.to_string_lossy().to_uppercase();
        if SCRUB_PREFIXES.iter().any(|p| upper.starts_with(p))
            || SCRUB_EXACT.contains(&upper.as_str())
        {
            cmd.env_remove(&key);
        }
    }
    cmd.env("DISABLE_AUTOUPDATER", "1");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Runs `script`. `Err` means the run could not start (bad script, output folder, or the main
/// process failing to spawn); a failed step is reported in the `Ok` value.
pub fn run(script: &Value, opts: &Options) -> Result<Option<StepFailure>, String> {
    std::fs::create_dir_all(opts.out)
        .map_err(|e| format!("cannot create {}: {e}", opts.out.display()))?;
    let timeline_path = opts.out.join("timeline.jsonl");
    let file = File::create(&timeline_path)
        .map_err(|e| format!("cannot create {}: {e}", timeline_path.display()))?;
    let timeline = Arc::new(Timeline {
        start: Instant::now(),
        file: Mutex::new(file),
    });
    let mut ctx = Context {
        captures: HashMap::new(),
        labels: HashMap::new(),
        probes_dir: opts.probes_dir.to_path_buf(),
    };
    let mut procs: BTreeMap<String, Proc> = BTreeMap::new();

    let main_spec = json!({
        "name": "main",
        "program": script.get("program").cloned().unwrap_or(json!(opts.program)),
        "args": script.get("args").cloned().unwrap_or(json!([])),
        "env": script.get("env").cloned().unwrap_or(json!({})),
    });
    let main = spawn(&main_spec, opts, &mut ctx, &timeline)?;
    procs.insert("main".into(), main);

    let steps = script
        .get("steps")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut failure = None;
    for (i, step) in steps.iter().enumerate() {
        if let Err(e) = run_step(step, &mut procs, &mut ctx, opts, &timeline) {
            let message = format!("step {i} failed: {e}");
            timeline.record("harness", "note", &message);
            failure = Some(StepFailure { step: i, message });
            break;
        }
    }
    wind_down(&mut procs, &timeline);
    write_summary(opts.out, &procs, failure.as_ref())?;
    Ok(failure)
}

struct Timeline {
    start: Instant,
    file: Mutex<File>,
}

impl Timeline {
    fn ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    fn record(&self, proc_name: &str, dir: &str, line: &str) -> u64 {
        let t = self.ms();
        let entry = json!({"t_ms": t, "proc": proc_name, "dir": dir, "line": line});
        let mut f = self.file.lock().unwrap();
        // A timeline that cannot be written is a broken recording; the run must stop loudly.
        writeln!(f, "{entry}").expect("timeline write failed");
        t
    }
}

struct Context {
    captures: HashMap<String, Value>,
    labels: HashMap<String, String>,
    probes_dir: PathBuf,
}

struct Proc {
    pid: u32,
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Arc<Mutex<Vec<(u64, Value)>>>,
    stdout_eof: Arc<AtomicBool>,
    cursor: usize,
    exit_code: Option<i32>,
    readers: Vec<JoinHandle<()>>,
}

fn run_step(
    step: &Value,
    procs: &mut BTreeMap<String, Proc>,
    ctx: &mut Context,
    opts: &Options,
    timeline: &Arc<Timeline>,
) -> Result<(), String> {
    let proc_name = step
        .get("proc")
        .and_then(Value::as_str)
        .unwrap_or("main")
        .to_string();

    if let Some(spec) = step.get("spawn") {
        let name = spec
            .get("name")
            .and_then(Value::as_str)
            .ok_or("spawn needs a name")?;
        let p = spawn(spec, opts, ctx, timeline)?;
        procs.insert(name.to_string(), p);
        return Ok(());
    }
    if let Some(note) = step.get("note").and_then(Value::as_str) {
        timeline.record(&proc_name, "note", note);
        return Ok(());
    }
    if let Some(ms) = step.get("sleep_ms").and_then(Value::as_u64) {
        std::thread::sleep(Duration::from_millis(ms));
        return Ok(());
    }
    if let Some(argv) = step.get("exec").and_then(Value::as_array) {
        let argv: Vec<String> = argv
            .iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect();
        let (prog, rest) = argv.split_first().ok_or("exec needs a program")?;
        let prog = if prog == "claude" {
            opts.program
        } else {
            prog.as_str()
        };
        let started = timeline.ms();
        let output = scrubbed_command(prog)
            .args(rest)
            .current_dir(opts.cwd)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("exec {argv:?}: {e}"))?;
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let took = timeline.ms() - started;
        timeline.record(
            &proc_name,
            "note",
            &format!(
                "exec {argv:?} exit={:?} took_ms={took}",
                output.status.code()
            ),
        );
        timeline.record(&proc_name, "exec_out", &stdout);
        timeline.record(
            &proc_name,
            "exec_err",
            &String::from_utf8_lossy(&output.stderr),
        );
        if let Some(name) = step.get("as").and_then(Value::as_str) {
            let v = serde_json::from_str(&stdout).unwrap_or(Value::String(stdout));
            ctx.captures.insert(name.to_string(), v);
        }
        return Ok(());
    }

    let p = procs
        .get_mut(&proc_name)
        .ok_or_else(|| format!("no process named {proc_name}"))?;
    if let Some(payload) = step.get("send") {
        let line = serde_json::to_string(&render(payload, ctx)?).expect("JSON value serializes");
        let stdin = p.stdin.as_mut().ok_or("stdin already closed")?;
        stdin
            .write_all(line.as_bytes())
            .and_then(|()| stdin.write_all(b"\n"))
            .and_then(|()| stdin.flush())
            .map_err(|e| format!("writing to stdin: {e}"))?;
        timeline.record(&proc_name, "in", &line);
        return Ok(());
    }
    if step.get("close_stdin").is_some() {
        p.stdin.take();
        timeline.record(&proc_name, "note", "stdin closed");
        return Ok(());
    }
    if let Some(how) = step.get("kill").and_then(Value::as_str) {
        timeline.record(&proc_name, "note", &format!("kill {how} pid={}", p.pid));
        return match how {
            "tree" => {
                kill_tree(p.pid);
                Ok(())
            }
            "process" => p.child.kill().map_err(|e| format!("kill: {e}")),
            other => Err(format!("unknown kill mode {other}")),
        };
    }
    if let Some(ms) = step.get("wait_exit").and_then(Value::as_u64) {
        let status = wait_with_timeout(&mut p.child, Duration::from_millis(ms))
            .map_err(|e| format!("waiting for exit: {e}"))?
            .ok_or_else(|| format!("process did not exit within {ms} ms"))?;
        p.exit_code = status.code();
        timeline.record(&proc_name, "note", &format!("exited: {status}"));
        return Ok(());
    }
    if let Some(pattern) = step.get("wait") {
        let timeout = Duration::from_millis(
            step.get("timeout_ms")
                .and_then(Value::as_u64)
                .unwrap_or(120_000),
        );
        let deadline = Instant::now() + timeout;
        loop {
            match poll_wait(&p.lines, &p.stdout_eof, p.cursor, pattern, || {}) {
                Poll::Matched(idx, t, v) => {
                    p.cursor = idx + 1;
                    if let Some(name) = step.get("as").and_then(Value::as_str) {
                        ctx.captures.insert(name.to_string(), v);
                    }
                    timeline.record(
                        &proc_name,
                        "note",
                        &format!("wait matched {pattern} at line {idx} (t_ms={t})"),
                    );
                    return Ok(());
                }
                Poll::Closed => {
                    return Err(format!("stdout closed before a line matched {pattern}"));
                }
                Poll::Pending => {}
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "timed out after {} ms waiting for {pattern}",
                    timeout.as_millis()
                ));
            }
            std::thread::sleep(POLL);
        }
    }
    Err(format!("unrecognized step {step}"))
}

enum Poll {
    /// Index, arrival time and value of the first matching line at or after the cursor.
    Matched(usize, u64, Value),
    /// stdout is closed and no line from the cursor on matches.
    Closed,
    Pending,
}

/// One look for a line matching `pattern`. The EOF flag is read before the lines: the reader
/// pushes every line before it sets the flag, so a flag seen set means no line is still on its
/// way, and a last line that arrives together with EOF is matched rather than missed. `between`
/// runs between the two reads; it does nothing in a run and plays the reader thread in tests.
fn poll_wait(
    lines: &Mutex<Vec<(u64, Value)>>,
    eof: &AtomicBool,
    cursor: usize,
    pattern: &Value,
    between: impl FnOnce(),
) -> Poll {
    let closed = eof.load(Ordering::SeqCst);
    between();
    let lines = lines.lock().unwrap();
    if let Some(off) = lines[cursor..]
        .iter()
        .position(|(_, v)| matches(v, pattern))
    {
        let idx = cursor + off;
        let (t, v) = lines[idx].clone();
        return Poll::Matched(idx, t, v);
    }
    if closed { Poll::Closed } else { Poll::Pending }
}

fn spawn(
    spec: &Value,
    opts: &Options,
    ctx: &mut Context,
    timeline: &Arc<Timeline>,
) -> Result<Proc, String> {
    let name = spec
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("main")
        .to_string();
    let program = spec
        .get("program")
        .and_then(Value::as_str)
        .unwrap_or(opts.program);
    let mut args = Vec::new();
    for arg in spec
        .get("args")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        match render(arg, ctx)? {
            Value::String(s) => args.push(s),
            other => return Err(format!("argument {arg} rendered to a non-string {other}")),
        }
    }
    let mut cmd = scrubbed_command(program);
    cmd.args(&args)
        .current_dir(opts.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in spec
        .get("env")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        cmd.env(k, v.as_str().unwrap_or_default());
    }
    for (k, v) in opts.proc_env.get(&name).into_iter().flatten() {
        cmd.env(k, v);
    }

    timeline.record(&name, "note", &format!("program {program}"));
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("spawning {program} {args:?}: {e}"))?;
    let pid = child.id();
    // The sanitizer reads the args each process really ran with from this note.
    let args_json = serde_json::to_string(&args).expect("strings serialize");
    timeline.record(
        &name,
        "note",
        &format!("spawned pid={pid} args={args_json}"),
    );

    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let stdin = child.stdin.take();
    let lines = Arc::new(Mutex::new(Vec::new()));
    let stdout_eof = Arc::new(AtomicBool::new(false));
    let raw_path = opts.out.join(format!("{name}.stdout.jsonl"));
    let mut raw = File::create(&raw_path)
        .map_err(|e| format!("cannot create {}: {e}", raw_path.display()))?;

    let out_reader = {
        let (lines, eof, tl, name) = (
            lines.clone(),
            stdout_eof.clone(),
            timeline.clone(),
            name.clone(),
        );
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf) {
                    Ok(0) => break,
                    Ok(_) => {}
                    Err(e) => {
                        tl.record(&name, "note", &format!("stdout read error: {e}"));
                        break;
                    }
                }
                let line = decode_line(&buf, &tl, &name, "stdout");
                let t = tl.record(&name, "out", &line);
                if let Err(e) = raw.write_all(&buf) {
                    tl.record(&name, "note", &format!("raw stdout copy failed: {e}"));
                }
                let v = serde_json::from_str(&line).unwrap_or(Value::String(line));
                lines.lock().unwrap().push((t, v));
            }
            tl.record(&name, "note", "stdout eof");
            eof.store(true, Ordering::SeqCst);
        })
    };
    let err_reader = {
        let (tl, name) = (timeline.clone(), name.clone());
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stderr);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf) {
                    Ok(0) => break,
                    Ok(_) => {}
                    Err(e) => {
                        tl.record(&name, "note", &format!("stderr read error: {e}"));
                        break;
                    }
                }
                let line = decode_line(&buf, &tl, &name, "stderr");
                tl.record(&name, "err", &line);
            }
        })
    };

    Ok(Proc {
        pid,
        child,
        stdin,
        lines,
        stdout_eof,
        cursor: 0,
        exit_code: None,
        readers: vec![out_reader, err_reader],
    })
}

/// Closes stdin, gives each process a moment, then kills its tree. A descendant that inherited
/// the pipes (a background shell, an MCP server) can keep a reader open past its parent's exit;
/// the wait for readers is bounded and an abandoned reader is noted. Killing descendants
/// reliably needs a Job Object, which belongs to Hive's own process driver (Phase 2).
fn wind_down(procs: &mut BTreeMap<String, Proc>, timeline: &Timeline) {
    for (name, p) in procs.iter_mut() {
        if p.exit_code.is_none() {
            p.stdin.take();
            match wait_with_timeout(&mut p.child, WIND_DOWN) {
                Ok(Some(status)) => {
                    p.exit_code = status.code();
                    timeline.record(name, "note", &format!("exited after stdin close: {status}"));
                }
                _ => {
                    kill_tree(p.pid);
                    p.exit_code = p.child.wait().ok().and_then(|s| s.code());
                    timeline.record(name, "note", "killed at harness exit");
                }
            }
        }
        let deadline = Instant::now() + WIND_DOWN;
        while p.readers.iter().any(|r| !r.is_finished()) && Instant::now() < deadline {
            std::thread::sleep(POLL);
        }
        if p.readers.iter().any(|r| !r.is_finished()) {
            timeline.record(
                name,
                "note",
                "reader still open 5 s after exit: a descendant holds the pipe; abandoned",
            );
        }
        p.readers.clear();
    }
}

fn write_summary(
    out: &Path,
    procs: &BTreeMap<String, Proc>,
    failure: Option<&StepFailure>,
) -> Result<(), String> {
    let mut summary = Map::new();
    summary.insert("failure".into(), json!(failure.map(|f| &f.message)));
    for (name, p) in procs {
        let lines = p.lines.lock().unwrap();
        let mut types: BTreeMap<String, usize> = BTreeMap::new();
        for (_, v) in lines.iter() {
            let key = match (
                v.get("type").and_then(Value::as_str),
                v.get("subtype").and_then(Value::as_str),
            ) {
                (Some(t), Some(s)) => format!("{t}/{s}"),
                (Some(t), None) => t.to_string(),
                _ => "<non-json>".to_string(),
            };
            *types.entry(key).or_default() += 1;
        }
        summary.insert(
            name.clone(),
            json!({
                "pid": p.pid,
                "exit_code": p.exit_code,
                "stdout_lines": lines.len(),
                "first_stdout_ms": lines.first().map(|(t, _)| *t),
                "types": types,
            }),
        );
    }
    let path = out.join("summary.json");
    let text = serde_json::to_string_pretty(&Value::Object(summary)).expect("summary serializes");
    std::fs::write(&path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn wait_with_timeout(
    child: &mut Child,
    timeout: Duration,
) -> std::io::Result<Option<std::process::ExitStatus>> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        std::thread::sleep(POLL);
    }
}

fn kill_tree(pid: u32) {
    #[cfg(windows)]
    let mut cmd = {
        let mut c = Command::new("taskkill");
        c.args(["/T", "/F", "/PID", &pid.to_string()]);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = Command::new("kill");
        c.args(["-9", &pid.to_string()]);
        c
    };
    // Best effort: the process may already be gone, which is what was wanted.
    let _ = cmd.stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// One line without its terminator, decoded lossily. A replacement is noted in the timeline so
/// a decoded line is never mistaken for what the process wrote.
fn decode_line(buf: &[u8], tl: &Timeline, proc_name: &str, stream: &str) -> String {
    let mut bytes = buf.strip_suffix(b"\n").unwrap_or(buf);
    bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(e) => {
            tl.record(
                proc_name,
                "note",
                &format!("{stream} line was not valid UTF-8 ({e}); decoded lossily"),
            );
            String::from_utf8_lossy(bytes).into_owned()
        }
    }
}

fn get_path<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(v, |acc, seg| match acc {
        Value::Object(m) => m.get(seg),
        Value::Array(a) => seg.parse::<usize>().ok().and_then(|i| a.get(i)),
        _ => None,
    })
}

fn matches(line: &Value, pattern: &Value) -> bool {
    let Some(pat) = pattern.as_object() else {
        return false;
    };
    pat.iter().all(|(path, want)| {
        let got = get_path(line, path);
        if let Some(op) = want.as_object() {
            if let Some(e) = op.get("$exists") {
                return got.is_some() == e.as_bool().unwrap_or(true);
            }
            if let Some(s) = op.get("$contains").and_then(Value::as_str) {
                return got.and_then(Value::as_str).is_some_and(|g| g.contains(s));
            }
            if let Some(sub) = op.get("$any") {
                return got
                    .and_then(Value::as_array)
                    .is_some_and(|a| a.iter().any(|el| matches(el, sub)));
            }
        }
        got == Some(want)
    })
}

fn render(v: &Value, ctx: &mut Context) -> Result<Value, String> {
    Ok(match v {
        Value::String(s) => render_str(s, ctx)?,
        Value::Array(a) => {
            Value::Array(a.iter().map(|x| render(x, ctx)).collect::<Result<_, _>>()?)
        }
        Value::Object(m) => {
            let mut out = Map::new();
            for (k, x) in m {
                out.insert(k.clone(), render(x, ctx)?);
            }
            Value::Object(out)
        }
        other => other.clone(),
    })
}

fn render_str(s: &str, ctx: &mut Context) -> Result<Value, String> {
    if s.starts_with("${") && s.ends_with('}') && s.matches("${").count() == 1 {
        return resolve(&s[2..s.len() - 1], ctx);
    }
    let mut result = String::new();
    let mut rest = s;
    while let Some(start) = rest.find("${") {
        result.push_str(&rest[..start]);
        let end = rest[start..]
            .find('}')
            .ok_or_else(|| format!("unclosed token in {s}"))?
            + start;
        match resolve(&rest[start + 2..end], ctx)? {
            Value::String(x) => result.push_str(&x),
            other => result.push_str(&other.to_string()),
        }
        rest = &rest[end + 1..];
    }
    result.push_str(rest);
    Ok(Value::String(result))
}

fn resolve(token: &str, ctx: &mut Context) -> Result<Value, String> {
    if token == "uuid" {
        return Ok(Value::String(uuid::Uuid::new_v4().to_string()));
    }
    if let Some(label) = token.strip_prefix("uuid:") {
        let id = ctx
            .labels
            .entry(label.to_string())
            .or_insert_with(|| uuid::Uuid::new_v4().to_string());
        return Ok(Value::String(id.clone()));
    }
    if let Some(rel) = token.strip_prefix("file_base64:") {
        let path = ctx.probes_dir.join(rel);
        let bytes = std::fs::read(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
        return Ok(Value::String(
            base64::engine::general_purpose::STANDARD.encode(bytes),
        ));
    }
    let (name, path) = token.split_once('.').unwrap_or((token, ""));
    let cap = ctx
        .captures
        .get(name)
        .ok_or_else(|| format!("no capture named {name}"))?;
    let v = if path.is_empty() {
        Some(cap)
    } else {
        get_path(cap, path)
    };
    v.cloned()
        .ok_or_else(|| format!("capture {name} has no path {path}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Context {
        Context {
            captures: HashMap::new(),
            labels: HashMap::new(),
            probes_dir: PathBuf::from("."),
        }
    }

    #[test]
    fn patterns_match_paths_and_operators() {
        let line = json!({"type": "control_request", "request": {"subtype": "can_use_tool", "tags": [{"k": 1}]}});
        assert!(matches(
            &line,
            &json!({"type": "control_request", "request.subtype": "can_use_tool"})
        ));
        assert!(matches(&line, &json!({"request.tags.0.k": 1})));
        assert!(matches(
            &line,
            &json!({"request.missing": {"$exists": false}})
        ));
        assert!(matches(
            &line,
            &json!({"request.subtype": {"$contains": "use"}})
        ));
        assert!(matches(&line, &json!({"request.tags": {"$any": {"k": 1}}})));
        assert!(!matches(&line, &json!({"type": "result"})));
    }

    #[test]
    fn captures_render_whole_values_and_inside_strings() {
        let mut c = ctx();
        c.captures.insert(
            "req".into(),
            json!({"request_id": "r-9", "request": {"input": {"command": "ls"}}}),
        );
        let out = render(&json!({"id": "${req.request_id}", "input": "${req.request.input}", "msg": "id=${req.request_id}"}), &mut c).unwrap();
        assert_eq!(
            out,
            json!({"id": "r-9", "input": {"command": "ls"}, "msg": "id=r-9"})
        );
        assert!(render(&json!("${nope.x}"), &mut c).is_err());
    }

    #[test]
    fn labelled_uuids_repeat_within_a_run_and_plain_ones_do_not() {
        let mut c = ctx();
        let a = render(
            &json!(["${uuid:session}", "${uuid:session}", "${uuid}", "${uuid}"]),
            &mut c,
        )
        .unwrap();
        assert_eq!(a[0], a[1]);
        assert_ne!(a[2], a[3]);
        assert_ne!(a[0], a[2]);
        assert_eq!(a[0].as_str().unwrap().len(), 36);
    }

    fn poll_kind(p: Poll) -> String {
        match p {
            Poll::Matched(i, t, _) => format!("matched {i} at {t}"),
            Poll::Closed => "closed".into(),
            Poll::Pending => "pending".into(),
        }
    }

    #[test]
    fn f2_a_last_line_that_arrives_with_eof_is_still_matched() {
        let lines = Mutex::new(Vec::new());
        let eof = AtomicBool::new(false);
        let pattern = json!({"type": "result"});
        // The reader thread pushes the final line and marks EOF at the worst moment.
        let poll = poll_wait(&lines, &eof, 0, &pattern, || {
            lines.lock().unwrap().push((5, json!({"type": "result"})));
            eof.store(true, Ordering::SeqCst);
        });
        assert_eq!(poll_kind(poll), "matched 0 at 5");
    }

    #[test]
    fn poll_outcomes_for_settled_states() {
        let pattern = json!({"type": "result"});
        let empty = Mutex::new(Vec::new());
        assert_eq!(
            poll_kind(poll_wait(
                &empty,
                &AtomicBool::new(false),
                0,
                &pattern,
                || {}
            )),
            "pending"
        );
        assert_eq!(
            poll_kind(poll_wait(
                &empty,
                &AtomicBool::new(true),
                0,
                &pattern,
                || {}
            )),
            "closed"
        );
        let full = Mutex::new(vec![
            (1, json!({"type": "x"})),
            (2, json!({"type": "result"})),
        ]);
        assert_eq!(
            poll_kind(poll_wait(&full, &AtomicBool::new(true), 0, &pattern, || {})),
            "matched 1 at 2"
        );
        assert_eq!(
            poll_kind(poll_wait(&full, &AtomicBool::new(true), 2, &pattern, || {})),
            "closed"
        );
    }

    #[test]
    fn file_tokens_read_relative_to_the_probes_folder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.bin"), b"hi").unwrap();
        let mut c = ctx();
        c.probes_dir = dir.path().to_path_buf();
        assert_eq!(
            render(&json!("${file_base64:a.bin}"), &mut c).unwrap(),
            json!("aGk=")
        );
    }
}
