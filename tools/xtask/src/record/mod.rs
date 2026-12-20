//! `cargo xtask record-fixtures`: re-records `fixtures/cli-<version>/` from the real CLI.
//!
//! Run it on the user's machine after a CLI upgrade (it needs the CLI's login and spends a few
//! Haiku turns). Steps:
//!
//! 1. Read the CLI version (`claude --version`) and require `claude auth status` to say
//!    logged in; its `projectsDirectory` is where the sandbox's transcripts will appear.
//! 2. Prepare the sandbox project (default: `Hive-sandbox` beside the repository) with the
//!    `hive-probe` skill. Before each probe, remove what earlier runs left there: the CLI's
//!    `.claude/settings.local.json` (p13's "always allow" rule would stop p13 prompting) and the
//!    `hive-probe-*.txt` files the probes create.
//! 3. Run every script in `tools/probes` through the harness into
//!    `target/fixture-recording/<version>/<probe>/`. A probe must end the way its script says:
//!    no failed step, or exactly the failed step its `expect_failure` names with a failure
//!    message containing its `message_contains`. Any other outcome means the CLI behaves
//!    differently from the last recording; the run stops before sanitizing and the fixtures stay
//!    untouched.
//! 4. Sanitize into the fixture folder (see [`sanitize`]).
//!
//! `--add` records only new probes and puts them beside a version's recorded ones: it refuses a
//! probe the version folder already holds, sanitizes into a scratch folder, then copies the new
//! probes' files in and adds them to `index.json`, each with the date it was recorded. The
//! probes already there, and so the tests on them, stay byte-identical.
//!
//! The sandbox is a throwaway project the recorder owns; Hive itself never writes there.

pub mod agy;
pub mod codex;
pub mod harness;
pub mod sanitize;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde_json::Value;

use crate::layout::folder_name;

const SKILL: &str = "---\nname: hive-probe\ndescription: Probe skill for the Hive Phase 0 spike. \
Use when asked to run hive-probe.\n---\n\nReply with exactly: PROBE-SKILL-OK\n";

/// The forked skill p47 runs (7b.23, item 240): `context: fork` makes the CLI run it as a
/// subagent. It uses no tool, since a permission card would stall the probe.
const FORK_SKILL: &str = "---\nname: hive-probe-fork\ndescription: Forked probe skill for Hive's \
recordings. Use when asked to run hive-probe-fork.\ncontext: fork\n---\n\nCount from 1 to 20, \
one number per line, then on its own line write exactly: PROBE-FORK-OK\n";

/// The memory file p42 loads, so its context breakdown has one to list.
const PROBE_MEMORY: &str = "This project is a sandbox for Hive's recordings.
";

/// The slow stand-in MCP server p26 starts from the sandbox (`node hive-slow-mcp.mjs`).
const SLOW_MCP: &str = include_str!("../../../probes/assets/hive-slow-mcp.mjs");
/// Probe p54's server (7b.35): a tool that asks the user through MCP elicitation.
pub(crate) const ASK_MCP: &str = include_str!("../../../probes/assets/hive-ask-mcp.mjs");

pub struct Args {
    pub repo: PathBuf,
    pub probes_dir: PathBuf,
    pub only: Option<Vec<String>>,
    /// New probes to add to an existing version folder (`--add`).
    pub add: Option<Vec<String>>,
    pub sandbox: PathBuf,
    pub dest: Option<PathBuf>,
    pub program: String,
    /// One of Hive's local servers the probes marked `"local": true` run on (7b.31), by its id.
    pub local: Option<String>,
}

/// What recording on a local server needs: the environment a Hive session on it gets, and the
/// strings of it no fixture may keep (its key, its address), each with its placeholder.
struct Local {
    env: Vec<(String, String)>,
    secrets: Vec<(String, String)>,
}

/// The placeholders a local server's address and key leave in the fixtures.
pub const LOCAL_HOST: &str = "local.example";
pub const LOCAL_URL: &str = "https://local.example";
pub const LOCAL_KEY: &str = "local-key";

/// Server `id` as the user's Hive keeps it (`%APPDATA%\Hive`, or `HIVE_DATA`), its key from Hive's
/// Credential Manager entry: the key is handed to the probes' processes and never shown.
fn local_server(id: &str) -> Result<Local, String> {
    let dir = match std::env::var_os("HIVE_DATA") {
        Some(dir) => PathBuf::from(dir),
        None => std::env::var_os("APPDATA")
            .map(|d| PathBuf::from(d).join("Hive"))
            .ok_or("APPDATA is not set, so Hive's settings cannot be found")?,
    };
    local_server_in(&dir, id)
}

/// [`local_server`] from the settings in `dir`, read only: Hive's own loader moves a file it
/// cannot read aside, which a recorder must never do to the user's (7b.31 review finding 4).
fn local_server_in(dir: &Path, id: &str) -> Result<Local, String> {
    let path = dir.join("settings.json");
    let text = fs::read_to_string(&path).map_err(|e| {
        format!(
            "Hive's settings ({}) could not be read: {e}",
            path.display()
        )
    })?;
    let settings: hive_core::settings::Settings = serde_json::from_str(&text)
        .map_err(|e| format!("Hive's settings ({}) did not read: {e}", path.display()))?;
    let server = settings
        .local_servers
        .iter()
        .find(|s| s.id == id)
        .cloned()
        .ok_or_else(|| format!("Hive keeps no local server {id}"))?;
    let key = hive_platform::read_key(id)
        .map_err(|e| format!("the key of {id} could not be read from the Credential Manager: {e}"))?
        .filter(|k| !k.is_empty());
    let env = hive_core::local::LocalEnv::for_server(&server, key.clone());
    Ok(Local {
        env: env.vars().to_vec(),
        secrets: local_secrets(&server.url, key.as_deref()),
    })
}

/// A server's address, its host and its key, each with what replaces it in the fixtures.
fn local_secrets(url: &str, key: Option<&str>) -> Vec<(String, String)> {
    let host = url
        .split_once("://")
        .map_or(url, |(_, rest)| rest)
        .split(['/', ':'])
        .next()
        .unwrap_or_default();
    let mut secrets = vec![(url.to_string(), LOCAL_URL.to_string())];
    // The host alone only when it is a name of the user's (a domain): replaced in every
    // recording of the run, `localhost`, an address or a bare word would rewrite other probes'
    // text, as any `localhost:5173` (7b.31 review finding 3). The whole address goes either way.
    let named = host.contains('.') && host.parse::<std::net::IpAddr>().is_err();
    if named {
        secrets.push((host.to_string(), LOCAL_HOST.to_string()));
    }
    if let Some(key) = key.filter(|k| *k != hive_core::local::NO_KEY) {
        secrets.push((key.to_string(), LOCAL_KEY.to_string()));
    }
    secrets
}

/// Whether a probe runs on a local server (`"local": true` at its top, 7b.31).
fn is_local(script: &Value) -> bool {
    script.get("local").and_then(Value::as_bool) == Some(true)
}

/// The local probes among `probes` when no server was named to run them on: on the CLI's login
/// they would spend the plan's turns on its default model and record the wrong engine.
fn local_without_server(
    probes_dir: &Path,
    probes: &[String],
    local: Option<&str>,
) -> Result<(), String> {
    if local.is_some() {
        return Ok(());
    }
    let mut named = Vec::new();
    for probe in probes {
        if is_local(&load_script(probes_dir, probe)?) {
            named.push(probe.clone());
        }
    }
    if named.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} run on a local server: name one of Hive's with --local <server-id>, or leave them out",
            named.join(", ")
        ))
    }
}

pub fn run(args: &Args) -> Result<(), String> {
    let chosen = args.only.as_deref().or(args.add.as_deref());
    let probes = select_probes(&args.probes_dir, chosen)?;
    local_without_server(&args.probes_dir, &probes, args.local.as_deref())?;
    let local = args.local.as_deref().map(local_server).transpose()?;
    let version = cli_version(&args.program)?;
    let auth = auth_status(&args.program)?;
    let projects_dir = auth["projectsDirectory"]
        .as_str()
        .map(PathBuf::from)
        .ok_or("claude auth status gave no projectsDirectory")?;

    let default_dest = args.repo.join("fixtures").join(format!("cli-{version}"));
    let dest = args.dest.clone().unwrap_or_else(|| default_dest.clone());
    if args.only.is_some() {
        require_scratch_dest(&dest, &default_dest)?;
    }
    if args.add.is_some() {
        require_new_probes(&dest, &version, &probes)?;
    }

    prepare_sandbox(&args.sandbox)?;
    let sandbox = plain_absolute(&args.sandbox)?;
    let recordings = args
        .repo
        .join("target")
        .join("fixture-recording")
        .join(&version);
    let mut unexpected = Vec::new();
    for probe in &probes {
        reset_sandbox(&sandbox)?;
        let script = load_script(&args.probes_dir, probe)?;
        let out = recordings.join(probe);
        if out.exists() {
            fs::remove_dir_all(&out).map_err(|e| format!("cannot clear {}: {e}", out.display()))?;
        }
        println!("record-fixtures: running {probe}");
        let opts = harness::Options {
            program: &args.program,
            cwd: &sandbox,
            probes_dir: &args.probes_dir,
            out: &out,
            // A local probe on the server's environment; every other probe on the CLI's login.
            env: match &local {
                Some(l) if is_local(&script) => l.env.as_slice(),
                _ => &[],
            },
            proc_env: &BTreeMap::new(),
        };
        let failure = harness::run(&script, &opts)?;
        match judge(&script, failure.as_ref()) {
            Ok(note) => println!("record-fixtures: {probe}: {note}"),
            Err(problem) => {
                println!("record-fixtures: {probe}: {problem}");
                unexpected.push(format!("{probe}: {problem}"));
            }
        }
    }
    if !unexpected.is_empty() {
        return Err(format!(
            "{} probe(s) did not end as their scripts expect, so the CLI's behavior has changed; fixtures left \
             untouched, recordings kept in {}\n  {}",
            unexpected.len(),
            recordings.display(),
            unexpected.join("\n  ")
        ));
    }

    let home = home_dir()?;
    let home_str = home.to_string_lossy().into_owned();
    let env = |k: &str| std::env::var(k).ok();
    let mut id = sanitize::identity(&sanitize::IdentitySources {
        cli_config: &home.join(".claude.json"),
        auth_status: Some(&auth),
        env: &env,
        home: &home_str,
        claude_md: Some(&home.join(".claude").join("CLAUDE.md")),
    })?;
    // A local server's address and key are replaced, and the key is a canary too: a fixture
    // holding it fails the run (7b.31).
    if let Some(local) = &local {
        for (value, placeholder) in &local.secrets {
            id.values.push((value.clone(), placeholder.clone()));
        }
        id.values
            .sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        if let Some((key, _)) = local.secrets.iter().find(|(_, p)| p == LOCAL_KEY) {
            id.canaries.push(key.clone());
        }
    }
    let sandbox_str = sandbox.to_string_lossy();
    let inputs = sanitize::Inputs {
        recordings: &recordings,
        probes: &probes,
        transcripts: &projects_dir.join(folder_name(&sandbox_str)),
        cli_version: &version,
        recorded_on: &crate::time::today(),
    };
    let files = if args.add.is_some() {
        let staged = recordings.with_file_name(format!("{version}.added"));
        sanitize::run(&inputs, &staged, &id)?;
        add_to_fixtures(&staged, &dest, &probes)?
    } else {
        sanitize::run(&inputs, &dest, &id)?
    };
    println!(
        "record-fixtures: wrote {files} files under {}; leak scan clean",
        dest.display()
    );
    Ok(())
}

/// A partial recording (`--only`) must stay out of the committed fixtures: a version folder is
/// always recorded whole, so index.json covers every probe, and sanitizing replaces the
/// destination folder wholesale. So the destination may be neither the fixtures folder (the
/// default destination's parent), nor inside it, nor around it.
fn require_scratch_dest(dest: &Path, default_dest: &Path) -> Result<(), String> {
    let fixtures = default_dest.parent().unwrap_or(default_dest);
    let (d, f) = (resolved(dest), resolved(fixtures));
    if d.starts_with(&f) || f.starts_with(&d) {
        return Err(format!(
            "--only needs a --dest outside {}: a version's fixture folder is always recorded whole, so \
             index.json covers every probe",
            fixtures.display()
        ));
    }
    Ok(())
}

/// `--add` puts new probes beside a version's recorded ones, so the version folder must exist,
/// be that version's, and hold none of them yet: changing a recorded probe means re-recording the
/// version whole.
fn require_new_probes(dest: &Path, version: &str, probes: &[String]) -> Result<(), String> {
    let index = read_json(&dest.join("index.json"))
        .map_err(|e| format!("--add needs a recorded version folder: {e}"))?;
    if index["cli_version"] != version {
        return Err(format!(
            "--add: {} holds CLI {}, not {version}",
            dest.display(),
            index["cli_version"]
        ));
    }
    let present: Vec<&String> = probes
        .iter()
        .filter(|p| {
            index["probes"].get(p.as_str()).is_some()
                || dest.join("stream").join(format!("{p}.jsonl")).exists()
                || dest.join("transcripts").join(p).exists()
        })
        .collect();
    if !present.is_empty() {
        return Err(format!(
            "--add records only new probes; {present:?} already in {}; re-record the version whole \
             to change them",
            dest.display()
        ));
    }
    Ok(())
}

/// Copies the sanitized new probes from `staged` into the version folder `dest` and adds them to
/// its `index.json`, each with the date it was recorded, and returns how many files it wrote.
/// Nothing of the probes already there is touched. The index is written last, through a
/// temporary file; a copy or write that fails takes back everything this call copied (review
/// R15), so the folder holds no fixture its index does not list.
fn add_to_fixtures(staged: &Path, dest: &Path, probes: &[String]) -> Result<usize, String> {
    let mut placed = Vec::new();
    let added = add_files(staged, dest, probes, &mut placed);
    let Err(why) = added else {
        return added;
    };
    let left = take_back(&placed);
    if left.is_empty() {
        Err(why)
    } else {
        Err(format!(
            "{why}; and it could not take back what it copied, so remove these by hand: {}",
            left.join("; ")
        ))
    }
}

/// Removes `placed`, newest first, and names each path that could not be removed, so a later
/// --add refusing the probe as already present can be understood (third round T6).
fn take_back(placed: &[PathBuf]) -> Vec<String> {
    let mut left = Vec::new();
    for path in placed.iter().rev().filter(|p| p.exists()) {
        let removed = if path.is_dir() {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        };
        if let Err(e) = removed {
            left.push(format!("{}: {e}", path.display()));
        }
    }
    left
}

/// [`add_to_fixtures`]' work, noting in `placed` each path it created.
fn add_files(
    staged: &Path,
    dest: &Path,
    probes: &[String],
    placed: &mut Vec<PathBuf>,
) -> Result<usize, String> {
    let index_path = dest.join("index.json");
    let before =
        fs::read_to_string(&index_path).map_err(|e| format!("{}: {e}", index_path.display()))?;
    let mut index: Value = serde_json::from_str(&before)
        .map_err(|e| format!("{} is not JSON: {e}", index_path.display()))?;
    let added = read_json(&staged.join("index.json"))?;
    let mut files = 0;
    let mut place = |from: PathBuf, to: PathBuf| -> Result<usize, String> {
        if to.exists() {
            return Err(format!("{} already exists", to.display()));
        }
        // Noted before copying, so a copy that stops part-way is taken back too.
        placed.push(to.clone());
        copy_new(&from, &to)
    };
    for probe in probes {
        let stream = Path::new("stream").join(format!("{probe}.jsonl"));
        files += place(staged.join(&stream), dest.join(&stream))?;
        let transcripts = Path::new("transcripts").join(probe);
        if staged.join(&transcripts).exists() {
            files += place(staged.join(&transcripts), dest.join(&transcripts))?;
        }
        let mut entry = added["probes"][probe.as_str()].clone();
        entry["recorded"] = added["recorded"].clone();
        index["probes"][probe.as_str()] = entry;
    }
    // The file keeps its own ending, so what was there before keeps every byte.
    let mut text = serde_json::to_string_pretty(&index).expect("index serializes");
    if before.ends_with('\n') {
        text.push('\n');
    }
    let temporary = dest.join("index.json.new");
    placed.push(temporary.clone());
    fs::write(&temporary, text).map_err(|e| format!("{}: {e}", temporary.display()))?;
    fs::rename(&temporary, &index_path)
        .map_err(|e| format!("cannot replace {}: {e}", index_path.display()))?;
    Ok(files + 1)
}

/// Copies a file, or a folder and everything in it, to a path that must not exist yet; returns
/// how many files it copied.
fn copy_new(from: &Path, to: &Path) -> Result<usize, String> {
    if to.exists() {
        return Err(format!("{} already exists", to.display()));
    }
    if from.is_dir() {
        fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
        let mut copied = 0;
        for entry in fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
            let entry = entry.map_err(|e| e.to_string())?;
            copied += copy_new(&entry.path(), &to.join(entry.file_name()))?;
        }
        return Ok(copied);
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    fs::copy(from, to).map_err(|e| format!("cannot copy {}: {e}", from.display()))?;
    Ok(1)
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{} is not JSON: {e}", path.display()))
}

/// One spelling per place, for comparing paths that may not exist yet: absolute, `.` and `..`
/// resolved, the deepest existing ancestor canonicalized (so junctions and subst drives are seen
/// through) without Windows' `\\?\` prefix, then lowercased on Windows, whose paths ignore case.
fn resolved(p: &Path) -> PathBuf {
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let mut lexical = PathBuf::new();
    for c in abs.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                lexical.pop();
            }
            other => lexical.push(other),
        }
    }
    let mut existing = lexical.clone();
    let mut missing = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name().map(|n| n.to_os_string()) else {
            break;
        };
        missing.push(name);
        existing.pop();
    }
    let canonical = fs::canonicalize(&existing).unwrap_or(existing);
    let text = canonical.to_string_lossy();
    let mut out = PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text));
    for name in missing.into_iter().rev() {
        out.push(name);
    }
    if cfg!(windows) {
        PathBuf::from(out.to_string_lossy().to_lowercase())
    } else {
        out
    }
}

/// Whether a probe ended the way its script says it should. An expected failure names its step and a piece of its message, so a different failure at
/// the same step (a crash where a timeout was expected) is caught as a change.
fn judge(script: &Value, failure: Option<&harness::StepFailure>) -> Result<String, String> {
    let expected = script["expect_failure"]["step"]
        .as_u64()
        .map(|s| s as usize);
    let wanted = script["expect_failure"]["message_contains"].as_str();
    if expected.is_some() && wanted.is_none_or(str::is_empty) {
        return Err("expect_failure must name the failure with message_contains".into());
    }
    match (expected, failure) {
        (None, None) => Ok("ok".into()),
        (Some(step), Some(f)) if f.step == step => match wanted {
            Some(text) if f.message.contains(text) => {
                Ok(format!("failed at step {step} as expected ({})", f.message))
            }
            _ => Err(format!(
                "expected step {step} to fail with {wanted:?}, but {}",
                f.message
            )),
        },
        (Some(step), Some(f)) => Err(format!("expected step {step} to fail, but {}", f.message)),
        (Some(step), None) => Err(format!(
            "expected step {step} to fail, but every step passed"
        )),
        (None, Some(f)) => Err(f.message.clone()),
    }
}

fn select_probes(dir: &Path, only: Option<&[String]>) -> Result<Vec<String>, String> {
    let mut all: Vec<String> = fs::read_dir(dir)
        .map_err(|e| format!("cannot list {}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter_map(|p| p.file_stem().and_then(|s| s.to_str()).map(str::to_string))
        .collect();
    all.sort();
    if all.is_empty() {
        return Err(format!("no probe scripts in {}", dir.display()));
    }
    let Some(only) = only else { return Ok(all) };
    let unknown: Vec<&String> = only.iter().filter(|p| !all.contains(p)).collect();
    if !unknown.is_empty() {
        return Err(format!(
            "no probe script for {unknown:?} in {}",
            dir.display()
        ));
    }
    Ok(all.into_iter().filter(|p| only.contains(p)).collect())
}

fn load_script(dir: &Path, probe: &str) -> Result<Value, String> {
    let path = dir.join(format!("{probe}.json"));
    let text =
        fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{} is not JSON: {e}", path.display()))
}

fn cli_version(program: &str) -> Result<String, String> {
    let out = harness::scrubbed_command(program)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run {program} --version: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    // Hive's own reading, so a recording is never made under a folder name Hive cannot parse.
    match hive_protocol::Version::parse(&text) {
        Some(version) if out.status.success() => Ok(version.to_string()),
        _ => Err(format!(
            "{program} --version gave {:?}, not a version",
            text.trim()
        )),
    }
}

/// `claude auth status`, failing unless the CLI is logged in. The smoke script checks the same.
pub(crate) fn auth_status(program: &str) -> Result<Value, String> {
    let out = harness::scrubbed_command(program)
        .args(["auth", "status"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run {program} auth status: {e}"))?;
    let status: Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("{program} auth status did not print JSON ({e})"))?;
    if status["loggedIn"] != true {
        return Err(format!(
            "the CLI is not logged in; run `{program} auth login` first"
        ));
    }
    Ok(status)
}

pub(crate) fn prepare_sandbox(sandbox: &Path) -> Result<(), String> {
    let skill_dir = sandbox.join(".claude").join("skills").join("hive-probe");
    fs::create_dir_all(&skill_dir)
        .map_err(|e| format!("cannot create {}: {e}", skill_dir.display()))?;
    let path = skill_dir.join("SKILL.md");
    fs::write(&path, SKILL).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    let fork_dir = sandbox
        .join(".claude")
        .join("skills")
        .join("hive-probe-fork");
    fs::create_dir_all(&fork_dir)
        .map_err(|e| format!("cannot create {}: {e}", fork_dir.display()))?;
    let path = fork_dir.join("SKILL.md");
    fs::write(&path, FORK_SKILL).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    let path = sandbox.join("hive-slow-mcp.mjs");
    fs::write(&path, SLOW_MCP).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    let path = sandbox.join("hive-ask-mcp.mjs");
    fs::write(&path, ASK_MCP).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    // A memory file only p42 loads, by `--add-dir`: the other probes' sessions never see it.
    let memory = sandbox.join("probe-memory");
    fs::create_dir_all(&memory).map_err(|e| format!("cannot create {}: {e}", memory.display()))?;
    let path = memory.join("CLAUDE.md");
    fs::write(&path, PROBE_MEMORY).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

pub(crate) fn reset_sandbox(sandbox: &Path) -> Result<(), String> {
    let mut stale = vec![sandbox.join(".claude").join("settings.local.json")];
    for entry in
        fs::read_dir(sandbox).map_err(|e| format!("cannot list {}: {e}", sandbox.display()))?
    {
        let path = entry.map_err(|e| e.to_string())?.path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if name.starts_with("hive-probe-") && name.ends_with(".txt") {
            stale.push(path);
        }
    }
    for path in stale.into_iter().filter(|p| p.is_file()) {
        fs::remove_file(&path).map_err(|e| format!("cannot remove {}: {e}", path.display()))?;
    }
    Ok(())
}

/// An absolute path with no `..` and no Windows `\\?\` prefix: the form the CLI sees as its
/// working directory, and so the form its project folder name is made from.
pub(crate) fn plain_absolute(path: &Path) -> Result<PathBuf, String> {
    let canonical =
        fs::canonicalize(path).map_err(|e| format!("cannot resolve {}: {e}", path.display()))?;
    let text = canonical.to_string_lossy();
    Ok(PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text)))
}

fn home_dir() -> Result<PathBuf, String> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .ok_or_else(|| "neither USERPROFILE nor HOME is set".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{fake_claude, repo};
    use serde_json::json;

    /// 7b.31: a local server's address, host and key are what the fixtures may not keep; a
    /// server run without a key leaves none to replace.
    #[test]
    fn a_local_servers_address_and_key_are_secrets() {
        let secrets = local_secrets("https://llama.home.example:8443/api", Some("sk-123"));
        assert_eq!(
            secrets,
            vec![
                (
                    "https://llama.home.example:8443/api".into(),
                    LOCAL_URL.into()
                ),
                ("llama.home.example".into(), LOCAL_HOST.into()),
                ("sk-123".into(), LOCAL_KEY.into()),
            ]
        );
        // 7b.31 review finding 3: a host that is no name of the user's (localhost, an address,
        // a bare word) is common text: replaced everywhere, it would rewrite other probes'
        // fixtures. Only the whole address is replaced then.
        for url in [
            "http://localhost:8080",
            "http://127.0.0.1:8080",
            "http://llama:8080",
            "http://[::1]:8080",
        ] {
            assert_eq!(
                local_secrets(url, Some(hive_core::local::NO_KEY)),
                vec![(url.into(), LOCAL_URL.into())],
                "{url}"
            );
        }
    }

    /// 7b.31 review finding 4: the recorder reads the user's settings and never moves them, as
    /// Hive's own loader does a file it cannot read.
    #[test]
    fn review_f4_settings_that_do_not_read_stay_where_they_are() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        fs::write(&file, "{ not json").unwrap();
        let why = local_server_in(dir.path(), "llama").err().unwrap();
        assert!(why.contains("did not read"), "{why}");
        assert_eq!(fs::read_to_string(&file).unwrap(), "{ not json");
        let names: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["settings.json"]);
        // A file that reads, but keeps no such server, says so.
        fs::write(&file, r#"{"version": 25, "localServers": []}"#).unwrap();
        assert!(
            local_server_in(dir.path(), "llama")
                .err()
                .unwrap()
                .contains("no local server llama")
        );
    }

    /// 7b.31: a local probe is never recorded on the CLI's login; one named with no server, or a
    /// whole re-record without one, is refused before anything runs.
    #[test]
    fn a_local_probe_needs_a_server() {
        let dir = repo().join("tools/probes");
        let all = select_probes(&dir, None).unwrap();
        let why = local_without_server(&dir, &all, None).unwrap_err();
        assert!(
            why.starts_with(
                "p51-local-thinking, p52-local-compact, p56-local-agent-tool run on a local server"
            ),
            "{why}"
        );
        assert!(local_without_server(&dir, &all, Some("llama")).is_ok());
        let plain = vec!["p10".to_string()];
        assert!(local_without_server(&dir, &plain, None).is_ok());
        assert!(is_local(&load_script(&dir, "p52-local-compact").unwrap()));
        assert!(!is_local(&load_script(&dir, "p10").unwrap()));
    }

    fn fixture_rows(probe: &str) -> Vec<Value> {
        let path = repo().join(format!("fixtures/cli-2.1.296/stream/{probe}.jsonl"));
        fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(|l| {
                let mut row: Value = serde_json::from_str(l).unwrap();
                row.as_object_mut().unwrap().remove("t_ms");
                row
            })
            .collect()
    }

    /// Records `probe`'s script against fake-claude replaying that probe's own fixture, then
    /// sanitizes, and returns the new stream rows without times.
    fn rerecord(probe: &str, procs: &[&str]) -> Vec<Value> {
        let tmp = tempfile::tempdir().unwrap();
        let fixture = repo().join(format!("fixtures/cli-2.1.296/stream/{probe}.jsonl"));
        let proc_env: BTreeMap<String, Vec<(String, String)>> = procs
            .iter()
            .map(|p| {
                let env = vec![
                    (
                        "FAKE_CLAUDE_FIXTURE".to_string(),
                        fixture.to_string_lossy().into_owned(),
                    ),
                    ("FAKE_CLAUDE_PROC".to_string(), p.to_string()),
                ];
                (p.to_string(), env)
            })
            .collect();
        let program = fake_claude();
        let probes_dir = repo().join("tools/probes");
        let out = tmp.path().join("rec").join(probe);
        let opts = harness::Options {
            program: program.to_str().unwrap(),
            cwd: tmp.path(),
            probes_dir: &probes_dir,
            out: &out,
            env: &[],
            proc_env: &proc_env,
        };
        let script = load_script(&probes_dir, probe).unwrap();
        let failure = harness::run(&script, &opts).unwrap();
        assert_eq!(failure, None, "{probe}");

        let id = sanitize::Identity {
            values: vec![("nobody@example.invalid".into(), "user@example.com".into())],
            home: "C:\\Users\\tester".into(),
            user: "tester".into(),
            canaries: Vec::new(),
        };
        let inputs = sanitize::Inputs {
            recordings: &tmp.path().join("rec"),
            probes: &[probe.to_string()],
            transcripts: &tmp.path().join("no-transcripts"),
            cli_version: "2.1.296",
            recorded_on: "2026-10-18",
        };
        let dest = tmp.path().join("fixtures");
        sanitize::run(&inputs, &dest, &id).unwrap();
        fs::read_to_string(dest.join(format!("stream/{probe}.jsonl")))
            .unwrap()
            .lines()
            .map(|l| {
                let mut row: Value = serde_json::from_str(l).unwrap();
                row.as_object_mut().unwrap().remove("t_ms");
                row
            })
            .collect()
    }

    /// Asserts that `got` has the same rows as `want` for each of `procs`, each direction in
    /// order. Directions are compared apart because their interleaving is thread timing: the
    /// child writes the lines after a can_use_tool at once, and under load the harness can log
    /// its answer before the stdout thread logs those lines. Across processes, rows interleave
    /// in recorded time order too.
    fn assert_same_rows(got: &[Value], want: &[Value], procs: &[&str]) {
        for p in procs {
            for dir in ["in", "out"] {
                let only = |rows: &[Value]| {
                    rows.iter()
                        .filter(|r| r["proc"] == *p && r["dir"] == dir)
                        .cloned()
                        .collect::<Vec<_>>()
                };
                assert_eq!(only(got), only(want), "process {p}, {dir} rows");
            }
        }
        assert_eq!(got.len(), want.len(), "no rows outside those processes");
    }

    #[test]
    fn recording_p11_against_its_own_replay_reproduces_the_fixture() {
        let got = rerecord("p11-permission-allow", &["main"]);
        assert_same_rows(&got, &fixture_rows("p11-permission-allow"), &["main"]);
    }

    #[test]
    fn recording_a_three_process_probe_reproduces_the_fixture() {
        // p21 spawns b and c with --resume ${uuid:session}.
        let procs = ["main", "b", "c"];
        let got = rerecord("p21-resume-fork", &procs);
        assert_same_rows(&got, &fixture_rows("p21-resume-fork"), &procs);
    }

    #[test]
    fn rows_in_another_interleaving_are_the_same_rows() {
        let row = |dir: &str, n: u32| serde_json::json!({"proc": "main", "dir": dir, "msg": n});
        let recorded = [row("out", 1), row("out", 2), row("in", 3), row("out", 4)];
        let reordered = [row("out", 1), row("in", 3), row("out", 2), row("out", 4)];
        assert_same_rows(&reordered, &recorded, &["main"]);
    }

    #[test]
    #[should_panic(expected = "out rows")]
    fn rows_out_of_order_within_a_direction_differ() {
        let row = |dir: &str, n: u32| serde_json::json!({"proc": "main", "dir": dir, "msg": n});
        let recorded = [row("out", 1), row("out", 2), row("in", 3)];
        let swapped = [row("out", 2), row("out", 1), row("in", 3)];
        assert_same_rows(&swapped, &recorded, &["main"]);
    }

    #[test]
    fn f4_judge_requires_the_expected_kind_of_failure() {
        let expects = json!({ "expect_failure": { "step": 3, "message_contains": "timed out after", "reason": "no prompt" } });
        let failed = |message: &str| harness::StepFailure {
            step: 3,
            message: message.to_string(),
        };
        let crashed =
            failed("step 3 failed: stdout closed before a line matched {\"type\":\"result\"}");
        assert!(
            judge(&expects, Some(&crashed))
                .unwrap_err()
                .contains("timed out after")
        );
        // Old valid outcome: the timeout the script expects.
        assert!(
            judge(
                &expects,
                Some(&failed(
                    "step 3 failed: timed out after 120000 ms waiting for x"
                ))
            )
            .is_ok()
        );
        // An expectation that does not say which failure is a script error, not a pass.
        let vague = json!({ "expect_failure": { "step": 3, "reason": "no prompt" } });
        assert!(
            judge(&vague, Some(&crashed))
                .unwrap_err()
                .contains("message_contains")
        );
    }

    #[test]
    fn f4_shipped_expectations_name_their_failure() {
        let dir = repo().join("tools/probes");
        let mut with_expectation = Vec::new();
        for probe in select_probes(&dir, None).unwrap() {
            let script = load_script(&dir, &probe).unwrap();
            if script.get("expect_failure").is_some() {
                let text = script["expect_failure"]["message_contains"]
                    .as_str()
                    .unwrap_or("");
                assert!(
                    !text.is_empty(),
                    "{probe}: expect_failure without message_contains"
                );
                with_expectation.push(probe);
            }
        }
        assert_eq!(
            with_expectation,
            ["p14-interrupt-tool", "p18-background-shell"]
        );
    }

    #[test]
    fn r2_only_dest_may_not_contain_or_sit_inside_the_fixtures() {
        let tmp = tempfile::tempdir().unwrap();
        let fixtures = tmp.path().join("repo").join("fixtures");
        let default = fixtures.join("cli-2.1.296");
        fs::create_dir_all(&default).unwrap();
        assert!(
            require_scratch_dest(&fixtures, &default).is_err(),
            "the fixtures folder itself"
        );
        assert!(
            require_scratch_dest(&tmp.path().join("repo"), &default).is_err(),
            "an ancestor"
        );
        assert!(
            require_scratch_dest(&default.join("x"), &default).is_err(),
            "inside the version folder"
        );
        assert!(
            require_scratch_dest(&fixtures.join("cli-9.9.9"), &default).is_err(),
            "another version"
        );
        assert!(require_scratch_dest(&tmp.path().join("scratch"), &default).is_ok());
    }

    /// A version folder with one recorded probe, `p10`, written the way sanitizing writes it.
    fn recorded_version(root: &Path) -> PathBuf {
        let dest = root.join("cli-2.1.296");
        fs::create_dir_all(dest.join("stream")).unwrap();
        fs::write(dest.join("stream/p10.jsonl"), "{\"t_ms\":1}\n").unwrap();
        let index = json!({"cli_version": "2.1.296", "recorded": "2026-10-17",
            "probes": {"p10": {"sessions": ["s"], "args": {"main": ["-p"]}, "rows": 1}}});
        let text = serde_json::to_string_pretty(&index).unwrap() + "\n";
        fs::write(dest.join("index.json"), text).unwrap();
        dest
    }

    #[test]
    fn add_refuses_a_probe_the_version_already_holds() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = recorded_version(tmp.path());
        let err = require_new_probes(&dest, "2.1.296", &["p10".into()]).unwrap_err();
        assert!(err.contains("already in"), "{err}");
        fs::create_dir_all(dest.join("transcripts/p23")).unwrap();
        let err = require_new_probes(&dest, "2.1.296", &["p23".into()]).unwrap_err();
        assert!(
            err.contains("already in"),
            "a transcripts folder alone: {err}"
        );
        assert!(require_new_probes(&dest, "2.1.297", &["p24".into()]).is_err());
        assert!(require_new_probes(&tmp.path().join("cli-none"), "2.1.296", &[]).is_err());
        // Old valid input: a probe the folder does not hold.
        assert!(require_new_probes(&dest, "2.1.296", &["p24".into()]).is_ok());
    }

    #[test]
    fn add_copies_the_new_probes_and_leaves_the_recorded_ones_byte_identical() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = recorded_version(tmp.path());
        let index_before = fs::read_to_string(dest.join("index.json")).unwrap();
        let staged = tmp.path().join("staged");
        fs::create_dir_all(staged.join("stream")).unwrap();
        fs::create_dir_all(staged.join("transcripts/p23/s2/subagents")).unwrap();
        fs::write(staged.join("stream/p23.jsonl"), "new\n").unwrap();
        fs::write(staged.join("transcripts/p23/s2.jsonl"), "t\n").unwrap();
        fs::write(staged.join("transcripts/p23/s2/subagents/a.jsonl"), "a\n").unwrap();
        let added = json!({"cli_version": "2.1.296", "recorded": "2026-10-20",
            "probes": {"p23": {"sessions": ["s2"], "args": {}, "rows": 1}}});
        fs::write(staged.join("index.json"), added.to_string()).unwrap();

        assert_eq!(add_to_fixtures(&staged, &dest, &["p23".into()]).unwrap(), 4);
        assert_eq!(
            fs::read_to_string(dest.join("stream/p10.jsonl")).unwrap(),
            "{\"t_ms\":1}\n"
        );
        assert_eq!(
            fs::read_to_string(dest.join("stream/p23.jsonl")).unwrap(),
            "new\n"
        );
        assert_eq!(
            fs::read_to_string(dest.join("transcripts/p23/s2/subagents/a.jsonl")).unwrap(),
            "a\n"
        );
        let index = read_json(&dest.join("index.json")).unwrap();
        assert_eq!(index["recorded"], "2026-10-17");
        assert_eq!(index["probes"]["p23"]["recorded"], "2026-10-20");
        assert_eq!(index["probes"]["p23"]["sessions"], json!(["s2"]));
        // The recorded probe's entry, and the index's text up to the new entry, are unchanged.
        let index_after = fs::read_to_string(dest.join("index.json")).unwrap();
        let kept = index_before.find("\"rows\": 1").unwrap() + "\"rows\": 1\n    }".len();
        assert!(
            index_after.starts_with(&index_before[..kept]),
            "{index_after}"
        );
        assert!(
            index_after.ends_with("}\n"),
            "the file's own ending is kept"
        );
        assert!(!dest.join("index.json.new").exists());
        // A second add of the same probe is refused before anything is copied.
        assert!(
            copy_new(
                &staged.join("stream/p23.jsonl"),
                &dest.join("stream/p23.jsonl")
            )
            .is_err()
        );
    }

    /// Review R15: a copy that fails part-way takes back what it copied, so the version folder
    /// holds no fixture its index does not list, and the probe can be added again.
    #[test]
    fn r15_a_failed_add_leaves_the_version_folder_as_it_was() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = recorded_version(tmp.path());
        let index_before = fs::read_to_string(dest.join("index.json")).unwrap();
        let staged = tmp.path().join("staged");
        fs::create_dir_all(staged.join("stream")).unwrap();
        fs::create_dir_all(staged.join("transcripts/p24")).unwrap();
        fs::write(
            staged.join("stream/p23.jsonl"),
            "a
",
        )
        .unwrap();
        fs::write(
            staged.join("stream/p24.jsonl"),
            "b
",
        )
        .unwrap();
        fs::write(
            staged.join("transcripts/p24/s.jsonl"),
            "t
",
        )
        .unwrap();
        let added = json!({"cli_version": "2.1.296", "recorded": "2026-10-20",
            "probes": {"p23": {"sessions": [], "args": {}, "rows": 1},
                       "p24": {"sessions": ["s"], "args": {}, "rows": 1}}});
        fs::write(staged.join("index.json"), added.to_string()).unwrap();
        // Something already sits where p24's transcripts go: its copy fails.
        fs::create_dir_all(dest.join("transcripts")).unwrap();
        fs::write(dest.join("transcripts/p24"), "in the way").unwrap();

        let err = add_to_fixtures(&staged, &dest, &["p23".into(), "p24".into()]).unwrap_err();
        assert!(err.contains("already exists"), "{err}");
        assert!(
            !dest.join("stream/p23.jsonl").exists(),
            "p23's copy is taken back"
        );
        assert!(
            !dest.join("stream/p24.jsonl").exists(),
            "p24's copy is taken back"
        );
        assert_eq!(
            fs::read_to_string(dest.join("transcripts/p24")).unwrap(),
            "in the way"
        );
        assert_eq!(
            fs::read_to_string(dest.join("index.json")).unwrap(),
            index_before
        );
    }

    /// Third round T6: a path the rollback cannot remove is named, not dropped. Windows only: a
    /// file held open without delete sharing cannot be removed there.
    #[cfg(windows)]
    #[test]
    fn t6_a_path_that_cannot_be_taken_back_is_named() {
        use std::os::windows::fs::OpenOptionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let held = tmp.path().join("held.jsonl");
        let free = tmp.path().join("free.jsonl");
        fs::write(
            &held, "a
",
        )
        .unwrap();
        fs::write(
            &free, "b
",
        )
        .unwrap();
        let open = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&held)
            .unwrap();
        let left = take_back(&[held.clone(), free.clone()]);
        drop(open);
        assert_eq!(left.len(), 1, "{left:?}");
        assert!(left[0].contains("held.jsonl"), "{left:?}");
        assert!(!free.exists(), "the rest is still taken back");
        // Old valid input: nothing in the way, nothing named.
        assert!(take_back(std::slice::from_ref(&held)).is_empty());
        assert!(!held.exists());
    }

    #[test]
    fn the_committed_index_is_rewritten_byte_for_byte() {
        // add_to_fixtures re-serializes index.json; every entry already there must come out as it
        // went in (serde_json keeps key order here, `preserve_order`).
        let path = repo().join("fixtures/cli-2.1.296/index.json");
        let text = fs::read_to_string(&path).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            serde_json::to_string_pretty(&value).unwrap(),
            text.trim_end()
        );
    }

    #[test]
    fn f1_only_guard_sees_through_path_spellings() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        fs::create_dir_all(repo.join("tools/xtask")).unwrap();
        let default = repo.join("fixtures").join("cli-2.1.296");
        fs::create_dir_all(&default).unwrap();
        let dotted = repo
            .join("tools")
            .join("xtask")
            .join("..")
            .join("..")
            .join("fixtures")
            .join("cli-2.1.296");
        assert!(
            require_scratch_dest(&dotted, &default).is_err(),
            "dotted spelling"
        );
        if cfg!(windows) {
            let shouted = repo.join("FIXTURES").join("CLI-2.1.296");
            assert!(
                require_scratch_dest(&shouted, &default).is_err(),
                "case spelling"
            );
        }
        // A version folder that does not exist yet, spelled two ways.
        let new_default = repo.join("fixtures").join("cli-9.9.9");
        let new_dotted = repo.join("fixtures").join("x").join("..").join("cli-9.9.9");
        assert!(
            require_scratch_dest(&new_dotted, &new_default).is_err(),
            "not-yet-created folder"
        );
        // Old valid input: a real scratch folder passes.
        assert!(require_scratch_dest(&tmp.path().join("scratch"), &default).is_ok());
    }

    #[test]
    fn judge_accepts_only_the_expected_outcome() {
        let plain = json!({ "steps": [] });
        let expects = json!({ "expect_failure": { "step": 3, "message_contains": "timed out", "reason": "no prompt" } });
        let at = |step| harness::StepFailure {
            step,
            message: format!("step {step} failed: timed out"),
        };
        assert!(judge(&plain, None).is_ok());
        assert!(judge(&plain, Some(&at(3))).is_err());
        assert!(judge(&expects, Some(&at(3))).is_ok());
        assert!(judge(&expects, Some(&at(2))).is_err());
        assert!(
            judge(&expects, None)
                .unwrap_err()
                .contains("every step passed")
        );
    }

    #[test]
    fn probe_selection_and_the_whole_folder_rule() {
        let dir = repo().join("tools/probes");
        let all = select_probes(&dir, None).unwrap();
        // 45 since 7b.31's p51 and p52, recorded on a local server; 46 with 7b.32's p53, on Fable;
        // 47 with 7b.35's p54, an MCP server's elicitation; 48 with 7b.47's p55, prompt suggestions;
        // 49 with p56 (2026-12-20), a local agent's hive-agent.
        assert_eq!(all.len(), 49);
        // The newest tested version is recorded with every probe; an older one may lack the
        // probes added after it (2.1.296 has none from p27 on).
        let newest = hive_protocol::TESTED.iter().max().unwrap();
        let fixtures: Vec<String> =
            fs::read_dir(repo().join(format!("fixtures/cli-{newest}/stream")))
                .unwrap()
                .map(|e| {
                    e.unwrap()
                        .path()
                        .file_stem()
                        .unwrap()
                        .to_string_lossy()
                        .into_owned()
                })
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
        assert_eq!(all, fixtures, "one probe script per committed fixture");
        assert!(select_probes(&dir, Some(&["p99".into()])).is_err());
        assert_eq!(select_probes(&dir, Some(&["p10".into()])).unwrap(), ["p10"]);
    }

    #[test]
    fn sandbox_reset_removes_only_probe_leftovers() {
        let tmp = tempfile::tempdir().unwrap();
        let s = tmp.path();
        prepare_sandbox(s).unwrap();
        fs::write(s.join(".claude/settings.local.json"), "{}").unwrap();
        fs::write(s.join("hive-probe-always.txt"), "").unwrap();
        fs::write(s.join("notes.txt"), "keep").unwrap();
        reset_sandbox(s).unwrap();
        assert!(!s.join(".claude/settings.local.json").exists());
        assert!(!s.join("hive-probe-always.txt").exists());
        assert!(s.join("notes.txt").exists());
        assert!(s.join(".claude/skills/hive-probe/SKILL.md").exists());
        assert!(s.join(".claude/skills/hive-probe-fork/SKILL.md").exists());
    }
}
