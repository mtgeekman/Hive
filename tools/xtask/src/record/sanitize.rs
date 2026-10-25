//! Turns harness recordings into sanitized fixtures under `fixtures/cli-<version>/`. Ported from
//! the Phase 0 `make_fixtures.py`, keeping its review fixes: identity comes from the CLI's own
//! files, never only from the environment; any email address fails the leak scan; and nothing
//! can cost the committed fixtures, because output is built in a staging folder, scanned, and
//! only then swapped in, with the old folder renamed aside first so a locked file fails cleanly.
//!
//! Output:
//!
//! - `stream/<probe>.jsonl`: one row per stdin or stdout line, `{t_ms, proc, dir, msg}`.
//! - `transcripts/<probe>/...`: the transcripts those sessions wrote, with subagent files.
//! - `index.json`: probe to session ids, the args each process really ran with, row counts.
//!
//! Sanitizing: identity strings and the home folder are replaced, attachment payloads that
//! carry the system prompt, credentials or environment are blanked leaf by leaf (keys and
//! `type` kept), a Remote Control session's link, ids and secret are replaced wherever they
//! appear, and the run fails if anything personal survives anywhere in the output.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

const REDACT_ATTACHMENTS: &[&str] = &[
    "prompt_snapshot",
    "credential_org",
    "environment",
    "session_context",
];
const ZERO_UUID: &str = "00000000-0000-4000-8000-000000000000";
/// Keys whose values name a Remote Control session (Phase 7b.4): its link, the bridge and the
/// environment it runs on, and its secret. Each value found in a recording is replaced wherever
/// it appears, in the stream and in the transcripts, and the leak scan refuses it.
const REMOTE_KEYS: &[&str] = &[
    "session_url",
    "connect_url",
    "environment_id",
    "bridge_session_id",
    "work_secret",
    "reattach_session_id",
];
const REMOTE_URL: &str = "https://example.invalid/remote-control";
const REMOTE_ID: &str = "remote-control-REDACTED";
/// Addresses allowed to survive: the placeholder and the commit-attribution address.
const ALLOWED_EMAILS: &[&str] = &["user@example.com", "noreply@anthropic.com"];
/// Lines of the user's global CLAUDE.md at least this long are canaries for a leaked prompt.
const CANARY_MIN_LEN: usize = 40;

static EMAIL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}").unwrap());
static CC_MSG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"cc-msg-[0-9a-f]+").unwrap());
static SPAWNED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^spawned pid=\d+ args=(\[.*\])$").unwrap());

/// Everything personal the sanitizer replaces or refuses.
pub struct Identity {
    /// (personal string, placeholder), longest first so a value containing another goes first.
    pub values: Vec<(String, String)>,
    pub home: String,
    pub user: String,
    pub canaries: Vec<String>,
}

/// Where identity strings are read from.
pub struct IdentitySources<'a> {
    /// The CLI's config (`~/.claude.json`); its `oauthAccount` is the primary source.
    pub cli_config: &'a Path,
    /// `claude auth status` output, if it ran.
    pub auth_status: Option<&'a Value>,
    /// Desktop session variables; present only inside a Claude Desktop session.
    pub env: &'a dyn Fn(&str) -> Option<String>,
    pub home: &'a str,
    /// The user's global CLAUDE.md, whose long lines become leak canaries.
    pub claude_md: Option<&'a Path>,
}

pub fn identity(src: &IdentitySources) -> Result<Identity, String> {
    let mut values: BTreeMap<String, String> = BTreeMap::new();
    let mut add = |v: Option<&str>, placeholder: &str| {
        if let Some(v) = v.filter(|v| !v.trim().is_empty()) {
            values.insert(v.to_string(), placeholder.to_string());
        }
    };
    if src.cli_config.is_file() {
        let text = fs::read_to_string(src.cli_config)
            .map_err(|e| format!("cannot read {}: {e}", src.cli_config.display()))?;
        let config: Value = serde_json::from_str(&text)
            .map_err(|e| format!("{} is not JSON: {e}", src.cli_config.display()))?;
        let account = &config["oauthAccount"];
        for (key, placeholder) in [
            ("emailAddress", "user@example.com"),
            ("accountUuid", ZERO_UUID),
            ("organizationUuid", ZERO_UUID),
            ("displayName", "Example User"),
            ("fullName", "Example User"),
            ("organizationName", "Example Org"),
        ] {
            add(account[key].as_str(), placeholder);
        }
    }
    if let Some(auth) = src.auth_status {
        add(auth["email"].as_str(), "user@example.com");
        add(auth["orgId"].as_str(), ZERO_UUID);
        add(auth["orgName"].as_str(), "Example Org");
    }
    for key in ["CLAUDE_CODE_ACCOUNT_UUID", "CLAUDE_CODE_ORGANIZATION_UUID"] {
        add((src.env)(key).as_deref(), ZERO_UUID);
    }
    add(
        (src.env)("CLAUDE_CODE_USER_EMAIL").as_deref(),
        "user@example.com",
    );
    if values.is_empty() {
        return Err(format!(
            "no identity strings found ({} has no oauthAccount, auth status gave none, and no Desktop session \
             variables are set), so nothing personal could be scrubbed",
            src.cli_config.display()
        ));
    }
    let mut values: Vec<(String, String)> = values.into_iter().collect();
    values.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));

    let user = Path::new(src.home)
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("cannot name the user from home folder {}", src.home))?
        .to_string();
    let canaries = match src.claude_md.filter(|p| p.is_file()) {
        Some(p) => fs::read_to_string(p)
            .map_err(|e| format!("cannot read {}: {e}", p.display()))?
            .lines()
            .map(str::trim)
            .filter(|l| l.len() >= CANARY_MIN_LEN)
            .map(str::to_string)
            .collect(),
        None => Vec::new(),
    };
    Ok(Identity {
        values,
        home: src.home.to_string(),
        user,
        canaries,
    })
}

/// `id` with every Remote Control value in `timelines` (each a probe's `timeline.jsonl`) added to
/// what is replaced and refused.
pub fn with_remote_values(id: &Identity, timelines: &[String]) -> Identity {
    fn walk(v: &Value, found: &mut BTreeSet<String>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    match x {
                        Value::String(s) if REMOTE_KEYS.contains(&k.as_str()) && !s.is_empty() => {
                            found.insert(s.clone());
                        }
                        _ => walk(x, found),
                    }
                }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, found)),
            _ => {}
        }
    }
    let mut found = BTreeSet::new();
    for text in timelines {
        for raw in text.lines() {
            let Ok(entry) = serde_json::from_str::<Value>(raw) else {
                continue;
            };
            if let Some(Ok(msg)) = entry["line"].as_str().map(serde_json::from_str::<Value>) {
                walk(&msg, &mut found);
            }
        }
    }
    let mut values = id.values.clone();
    for value in found {
        let placeholder = if value.starts_with("http") {
            REMOTE_URL
        } else {
            REMOTE_ID
        };
        values.push((value, placeholder.to_string()));
    }
    values.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
    Identity {
        values,
        home: id.home.clone(),
        user: id.user.clone(),
        canaries: id.canaries.clone(),
    }
}

fn word(user: &str) -> Regex {
    Regex::new(&format!(r"\b{}\b", regex::escape(user)))
        .expect("escaped user name is a valid pattern")
}

pub fn scrub_text(s: &str, id: &Identity) -> String {
    let mut s = s.to_string();
    for (old, new) in &id.values {
        s = s.replace(old, new);
    }
    s = CC_MSG.replace_all(&s, "cc-msg-REDACTED").into_owned();
    // The home folder in raw, JSON-escaped and forward-slash spellings, then the bare user name.
    let placeholder_home = id.home.replace(&id.user, "USER");
    for (home, replacement) in [
        (id.home.clone(), placeholder_home.clone()),
        (
            id.home.replace('\\', "\\\\"),
            placeholder_home.replace('\\', "\\\\"),
        ),
        (
            id.home.replace('\\', "/"),
            placeholder_home.replace('\\', "/"),
        ),
    ] {
        s = s.replace(&home, &replacement);
    }
    word(&id.user).replace_all(&s, "USER").into_owned()
}

fn blank_leaves(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, x)| {
                    (
                        k.clone(),
                        if k == "type" {
                            x.clone()
                        } else {
                            blank_leaves(x)
                        },
                    )
                })
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(blank_leaves).collect()),
        Value::String(_) => Value::String("<redacted>".into()),
        other => other.clone(),
    }
}

/// Blanks the payload of attachments that carry the system prompt, credentials or environment.
pub fn scrub_record(mut obj: Value) -> Value {
    if obj["type"] == "attachment"
        && let Some(att) = obj.get("attachment")
        && att["type"]
            .as_str()
            .is_some_and(|t| REDACT_ATTACHMENTS.contains(&t))
    {
        obj["attachment"] = blank_leaves(att);
    }
    obj
}

/// What found a leak, for the refusal message.
pub fn leaks_in(text: &str, id: &Identity) -> Vec<String> {
    let mut found = Vec::new();
    if word(&id.user).is_match(text) {
        found.push("the user name".to_string());
    }
    for fixed in ["@gmail", "sk-ant", "Bearer ", "AUTH_HEADER"] {
        if text.contains(fixed) {
            found.push(format!("{fixed:?}"));
        }
    }
    if id.values.iter().any(|(v, _)| text.contains(v.as_str())) {
        found.push("an identity string".to_string());
    }
    if id.canaries.iter().any(|c| text.contains(c.as_str())) {
        found.push("a line of the user's CLAUDE.md".to_string());
    }
    if EMAIL
        .find_iter(text)
        .any(|m| !ALLOWED_EMAILS.contains(&m.as_str()))
    {
        found.push("an email address".to_string());
    }
    found
}

pub struct Inputs<'a> {
    /// `<recordings>/<probe>/timeline.jsonl` for each probe.
    pub recordings: &'a Path,
    pub probes: &'a [String],
    /// The CLI's transcripts for the sandbox project (`<projects>/<sandbox folder>`).
    pub transcripts: &'a Path,
    pub cli_version: &'a str,
    pub recorded_on: &'a str,
}

/// Builds the fixtures for `inputs` and swaps them into `dest`. On any refusal or error the
/// existing `dest` is left exactly as it was.
pub fn run(inputs: &Inputs, dest: &Path, id: &Identity) -> Result<usize, String> {
    let missing: Vec<&str> = inputs
        .probes
        .iter()
        .filter(|p| {
            !inputs
                .recordings
                .join(p.as_str())
                .join("timeline.jsonl")
                .is_file()
        })
        .map(String::as_str)
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "no recording for {missing:?}; existing fixtures left untouched"
        ));
    }
    let mut timelines = Vec::new();
    for probe in inputs.probes {
        let timeline = inputs.recordings.join(probe).join("timeline.jsonl");
        timelines.push(
            fs::read_to_string(&timeline).map_err(|e| format!("{}: {e}", timeline.display()))?,
        );
    }
    let id = &with_remote_values(id, &timelines);
    let staging = sibling(dest, "staging");
    if staging.exists() {
        fs::remove_dir_all(&staging)
            .map_err(|e| format!("cannot clear {}: {e}", staging.display()))?;
    }
    if let Err(e) = write_fixtures(inputs, &staging, id) {
        remove_staging(&staging);
        return Err(e);
    }
    let old = sibling(dest, "old");
    if old.exists() {
        fs::remove_dir_all(&old).map_err(|e| format!("cannot clear {}: {e}", old.display()))?;
    }
    if dest.exists() {
        // A rename fails cleanly when a file inside is held open (os error 32), where a
        // recursive delete would stop half-way through.
        if let Err(e) = fs::rename(dest, &old) {
            remove_staging(&staging);
            return Err(format!(
                "could not move the existing fixtures aside ({e}); they are untouched"
            ));
        }
    }
    fs::rename(&staging, dest)
        .map_err(|e| format!("cannot move {} into place: {e}", staging.display()))?;
    if old.exists() {
        fs::remove_dir_all(&old).map_err(|e| {
            format!(
                "new fixtures are in place, but {} remains: {e}",
                old.display()
            )
        })?;
    }
    Ok(count_files(dest))
}

fn sibling(dest: &Path, suffix: &str) -> PathBuf {
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    dest.with_file_name(format!("{name}.{suffix}"))
}

/// A staging folder may hold strings the leak scan refused, so failing to remove it is said.
fn remove_staging(staging: &Path) {
    let _ = fs::remove_dir_all(staging);
    if staging.exists() {
        eprintln!(
            "WARNING: could not remove {}; delete it by hand, it may hold unsanitized data",
            staging.display()
        );
    }
}

fn count_files(dir: &Path) -> usize {
    fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| {
                    if e.path().is_dir() {
                        count_files(&e.path())
                    } else {
                        1
                    }
                })
                .sum()
        })
        .unwrap_or(0)
}

fn write_fixtures(inputs: &Inputs, out: &Path, id: &Identity) -> Result<(), String> {
    let io = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let stream_dir = out.join("stream");
    fs::create_dir_all(&stream_dir).map_err(|e| io(&stream_dir, e))?;
    let mut index =
        json!({ "cli_version": inputs.cli_version, "recorded": inputs.recorded_on, "probes": {} });

    for probe in inputs.probes {
        let timeline = inputs.recordings.join(probe).join("timeline.jsonl");
        let text = fs::read_to_string(&timeline).map_err(|e| io(&timeline, e))?;
        let mut rows = String::new();
        let mut row_count = 0;
        let mut sessions = BTreeSet::new();
        let mut args = serde_json::Map::new();
        for (n, raw) in text.lines().enumerate() {
            let e: Value = serde_json::from_str(raw)
                .map_err(|err| format!("{} line {}: {err}", timeline.display(), n + 1))?;
            let dir = e["dir"].as_str().unwrap_or_default();
            let line = e["line"].as_str().unwrap_or_default();
            if dir == "note"
                && let Some(c) = SPAWNED.captures(line)
            {
                let ran: Value = serde_json::from_str(&c[1])
                    .map_err(|err| format!("{}: bad args note: {err}", timeline.display()))?;
                args.insert(e["proc"].as_str().unwrap_or("main").to_string(), ran);
            }
            if dir != "in" && dir != "out" {
                continue;
            }
            let msg = match serde_json::from_str::<Value>(line) {
                Ok(v @ Value::Object(_)) => {
                    if let Some(sid) = v["session_id"].as_str() {
                        sessions.insert(sid.to_string());
                    }
                    scrub_record(v)
                }
                Ok(other) => other,
                Err(_) => Value::String(line.to_string()),
            };
            let row = json!({ "t_ms": e["t_ms"], "proc": e["proc"], "dir": dir, "msg": msg });
            rows.push_str(&serde_json::to_string(&row).expect("row serializes"));
            rows.push('\n');
            row_count += 1;
        }
        let path = stream_dir.join(format!("{probe}.jsonl"));
        fs::write(&path, scrub_text(&rows, id)).map_err(|e| io(&path, e))?;
        let skipped = copy_transcripts(
            inputs.transcripts,
            &sessions,
            &out.join("transcripts").join(probe),
            id,
        )?;
        for rel in &skipped {
            eprintln!(
                "record-fixtures: {probe}: skipped binary session file {rel} (cannot be leak-scanned)"
            );
        }
        index["probes"][probe.as_str()] = json!({
            "sessions": sessions,
            "args": args,
            "rows": row_count,
            "skipped_binary": skipped,
        });
    }
    let index_path = out.join("index.json");
    let text = serde_json::to_string_pretty(&index).expect("index serializes") + "\n";
    fs::write(&index_path, scrub_text(&text, id)).map_err(|e| io(&index_path, e))?;

    let mut leaks = Vec::new();
    scan(out, out, id, &mut leaks)?;
    if !leaks.is_empty() {
        let shown: Vec<String> = leaks
            .iter()
            .take(20)
            .map(|(f, what)| format!("  {f}: {what}"))
            .collect();
        return Err(format!(
            "personal data survived sanitizing; existing fixtures left untouched\n{}",
            shown.join("\n")
        ));
    }
    Ok(())
}

/// Copies each session's transcript and the files beside it, scrubbed. A file under the session
/// folder that is not UTF-8 (the CLI keeps images and other tool results there) cannot be
/// scrubbed or leak-scanned, so it is left out and returned, as a path relative to the
/// transcripts folder, for index.json to record.
fn copy_transcripts(
    src_root: &Path,
    sessions: &BTreeSet<String>,
    dst_root: &Path,
    id: &Identity,
) -> Result<Vec<String>, String> {
    let io = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let mut skipped = Vec::new();
    for sid in sessions {
        let top = src_root.join(format!("{sid}.jsonl"));
        if !top.is_file() {
            continue;
        }
        let mut files = vec![(top, PathBuf::from(format!("{sid}.jsonl")))];
        let sub = src_root.join(sid);
        if sub.is_dir() {
            collect(&sub, src_root, &mut files).map_err(|e| io(&sub, e))?;
        }
        for (src, rel) in files {
            let dst = dst_root.join(&rel);
            fs::create_dir_all(dst.parent().expect("file has a parent"))
                .map_err(|e| io(&dst, e))?;
            let is_transcript = src.extension().is_some_and(|e| e == "jsonl");
            let bytes = fs::read(&src).map_err(|e| io(&src, e))?;
            let text = match String::from_utf8(bytes) {
                Ok(text) => text,
                // A transcript must be text; anything else beside it may be binary.
                Err(e) if is_transcript => return Err(format!("{}: {e}", src.display())),
                Err(_) => {
                    skipped.push(rel.to_string_lossy().replace('\\', "/"));
                    continue;
                }
            };
            let body = if is_transcript {
                let mut out = String::new();
                for line in text.lines().filter(|l| !l.trim().is_empty()) {
                    let v: Value = serde_json::from_str(line)
                        .map_err(|e| format!("{}: {e}", src.display()))?;
                    out.push_str(
                        &serde_json::to_string(&scrub_record(v)).expect("line serializes"),
                    );
                    out.push('\n');
                }
                out
            } else {
                text
            };
            fs::write(&dst, scrub_text(&body, id)).map_err(|e| io(&dst, e))?;
        }
    }
    Ok(skipped)
}

fn collect(dir: &Path, base: &Path, out: &mut Vec<(PathBuf, PathBuf)>) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            collect(&path, base, out)?;
        } else {
            let rel = path.strip_prefix(base).expect("under base").to_path_buf();
            out.push((path, rel));
        }
    }
    Ok(())
}

fn scan(
    dir: &Path,
    root: &Path,
    id: &Identity,
    leaks: &mut Vec<(String, String)>,
) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            scan(&path, root, id, leaks)?;
            continue;
        }
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        for what in leaks_in(&text, id) {
            leaks.push((rel.clone(), what));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows spelling for the scrub tests, which take the Identity as given.
    const HOME: &str = "C:\\Users\\pquinn";
    /// What `identity` gets in a real run: the home folder in this OS's own spelling.
    const NATIVE_HOME: &str = if cfg!(windows) {
        "C:\\Users\\pquinn"
    } else {
        "/home/pquinn"
    };

    fn ident() -> Identity {
        Identity {
            values: vec![
                ("someone@corp.example.org".into(), "user@example.com".into()),
                (
                    "11111111-2222-4333-8444-555555555555".into(),
                    ZERO_UUID.into(),
                ),
            ],
            home: HOME.into(),
            user: "pquinn".into(),
            canaries: vec!["You are a senior engineer collaborating with a peer on this".into()],
        }
    }

    fn no_env(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn identity_comes_from_the_cli_config_without_desktop_variables() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join(".claude.json");
        let account = json!({
            "emailAddress": "someone@corp.example.org",
            "accountUuid": "11111111-2222-4333-8444-555555555555",
            "organizationUuid": "66666666-7777-4888-9999-000000000000",
            "displayName": "Pat Q",
            "fullName": "Pat Quinn",
            "organizationName": "Quinn Household",
        });
        fs::write(&cfg, json!({ "oauthAccount": account }).to_string()).unwrap();
        let id = identity(&IdentitySources {
            cli_config: &cfg,
            auth_status: None,
            env: &no_env,
            home: NATIVE_HOME,
            claude_md: None,
        })
        .unwrap();
        for v in account.as_object().unwrap().values() {
            assert!(
                id.values.iter().any(|(k, _)| k == v.as_str().unwrap()),
                "{v} would not be scrubbed"
            );
        }
        assert_eq!(id.user, "pquinn");
    }

    #[test]
    fn auth_status_adds_identity_and_longer_values_go_first() {
        let dir = tempfile::tempdir().unwrap();
        let auth = json!({ "email": "pat@mail.example", "orgName": "pat@mail.example's Organization", "orgId": "abc-123" });
        let id = identity(&IdentitySources {
            cli_config: &dir.path().join("absent.json"),
            auth_status: Some(&auth),
            env: &no_env,
            home: NATIVE_HOME,
            claude_md: None,
        })
        .unwrap();
        assert_eq!(id.values[0].0, "pat@mail.example's Organization");
        let out = scrub_text(
            "org: pat@mail.example's Organization, mail pat@mail.example",
            &id,
        );
        assert_eq!(out, "org: Example Org, mail user@example.com");
    }

    #[test]
    fn no_identity_source_refuses() {
        let dir = tempfile::tempdir().unwrap();
        let err = identity(&IdentitySources {
            cli_config: &dir.path().join("absent.json"),
            auth_status: None,
            env: &no_env,
            home: NATIVE_HOME,
            claude_md: None,
        })
        .err()
        .unwrap();
        assert!(err.contains("nothing personal could be scrubbed"), "{err}");
    }

    #[test]
    fn claude_md_long_lines_become_canaries() {
        let dir = tempfile::tempdir().unwrap();
        let md = dir.path().join("CLAUDE.md");
        fs::write(
            &md,
            "# Short\n\nYou are a senior engineer collaborating with a peer on this.\n",
        )
        .unwrap();
        let id = identity(&IdentitySources {
            cli_config: &dir.path().join("absent.json"),
            auth_status: Some(&json!({ "email": "a@b.example" })),
            env: &no_env,
            home: NATIVE_HOME,
            claude_md: Some(&md),
        })
        .unwrap();
        assert_eq!(id.canaries.len(), 1);
        assert_eq!(
            leaks_in(
                "...You are a senior engineer collaborating with a peer on this....",
                &id
            ),
            ["a line of the user's CLAUDE.md"]
        );
    }

    #[test]
    fn scrub_replaces_identity_home_spellings_and_the_user_name() {
        let raw = r#"{"cwd":"C:\\Users\\pquinn\\x","p":"C:/Users/pquinn/y","e":"someone@corp.example.org","n":"pquinn ran it","m":"cc-msg-abc123"}"#;
        let out = scrub_text(raw, &ident());
        assert_eq!(
            out,
            r#"{"cwd":"C:\\Users\\USER\\x","p":"C:/Users/USER/y","e":"user@example.com","n":"USER ran it","m":"cc-msg-REDACTED"}"#
        );
        assert!(leaks_in(&out, &ident()).is_empty());
    }

    #[test]
    fn leak_scan_flags_any_email_but_the_allowed_ones() {
        assert_eq!(
            leaks_in("contact: a.person@somewhere.net", &ident()),
            ["an email address"]
        );
        assert!(leaks_in("user@example.com and noreply@anthropic.com", &ident()).is_empty());
    }

    #[test]
    fn a_remote_control_sessions_link_ids_and_secret_are_replaced_wherever_they_appear() {
        let id = ident();
        let reply = json!({"type": "control_response", "response": {"subtype": "success", "request_id": "rc1",
            "response": {"session_url": "https://claude.ai/code/session_abc123", "connect_url": "https://claude.ai/connect?secret=s3cr3t",
                         "environment_id": "env_77", "bridge_session_id": "session_abc123", "bridge_epoch": 4}}});
        let timeline =
            json!({"t_ms": 1, "proc": "main", "dir": "out", "line": reply.to_string()}).to_string();
        let with = with_remote_values(&id, &[timeline]);
        // In the reply, and anywhere else the same values turn up (a transcript, a message).
        let text = format!("{reply} then env_77 and session_abc123 in a transcript line");
        let scrubbed = scrub_text(&text, &with);
        for secret in [
            "session_abc123",
            "s3cr3t",
            "env_77",
            "claude.ai/code/session",
        ] {
            assert!(!scrubbed.contains(secret), "{secret} survived: {scrubbed}");
        }
        assert!(
            scrubbed.contains(REMOTE_URL) && scrubbed.contains(REMOTE_ID),
            "{scrubbed}"
        );
        assert!(
            scrubbed.contains("\"bridge_epoch\":4"),
            "a number is no secret"
        );
        // The leak scan refuses any of them left.
        assert!(!leaks_in("env_77", &with).is_empty());
        assert!(
            leaks_in("env_77", &id).is_empty(),
            "only once found in a recording"
        );
    }

    #[test]
    fn redacted_attachment_keeps_type_and_keys() {
        let rec = json!({ "type": "attachment", "attachment": { "type": "prompt_snapshot", "text": "secret", "n": 3 } });
        assert_eq!(
            scrub_record(rec)["attachment"],
            json!({ "type": "prompt_snapshot", "text": "<redacted>", "n": 3 })
        );
        let kept =
            json!({ "type": "attachment", "attachment": { "type": "date", "text": "today" } });
        assert_eq!(scrub_record(kept.clone()), kept);
    }

    const RECORDED_ARGS: &str = r#"["-p","--session-id","aaaaaaaa-0000-4000-8000-000000000001"]"#;

    /// Recordings for two probes, and a committed fixture folder marked by keep.txt.
    fn setup(
        extra_out: Option<&str>,
        garbage_in: Option<&str>,
    ) -> (tempfile::TempDir, Vec<String>) {
        let d = tempfile::tempdir().unwrap();
        let probes = vec!["p10".to_string(), "p21-resume-fork".to_string()];
        for p in &probes {
            let dir = d.path().join("rec").join(p);
            fs::create_dir_all(&dir).unwrap();
            let rows = [
                json!({"t_ms": 0, "proc": "main", "dir": "note", "line": format!("spawned pid=1 args={RECORDED_ARGS}")}),
                json!({"t_ms": 1, "proc": "main", "dir": "out", "line": extra_out.unwrap_or(r#"{"type":"result","session_id":"s1"}"#)}),
            ];
            let mut text: String = rows.iter().map(|r| format!("{r}\n")).collect();
            if garbage_in == Some(p.as_str()) {
                text.push_str("not json\n");
            }
            fs::write(dir.join("timeline.jsonl"), text).unwrap();
        }
        let fx = d.path().join("fixtures").join("cli-9.9.9");
        fs::create_dir_all(&fx).unwrap();
        fs::write(fx.join("keep.txt"), "").unwrap();
        (d, probes)
    }

    fn sanitize(d: &Path, probes: &[String]) -> Result<usize, String> {
        let inputs = Inputs {
            recordings: &d.join("rec"),
            probes,
            transcripts: &d.join("no-transcripts"),
            cli_version: "9.9.9",
            recorded_on: "2026-10-18",
        };
        run(&inputs, &d.join("fixtures").join("cli-9.9.9"), &ident())
    }

    #[test]
    fn a_recorded_remote_control_reply_leaves_no_link_or_id_in_the_fixtures() {
        let reply = r#"{"type":"control_response","response":{"subtype":"success","request_id":"rc1","response":{"session_url":"https://claude.ai/code/session_zz9","environment_id":"env_q1"}},"session_id":"s1"}"#;
        let (d, probes) = setup(Some(reply), None);
        sanitize(d.path(), &probes).unwrap();
        let stream =
            fs::read_to_string(d.path().join("fixtures/cli-9.9.9/stream/p10.jsonl")).unwrap();
        assert!(
            !stream.contains("session_zz9") && !stream.contains("env_q1"),
            "{stream}"
        );
        assert!(stream.contains(REMOTE_URL), "{stream}");
    }

    #[test]
    fn f3_binary_session_files_are_skipped_and_recorded() {
        let (d, probes) = setup(None, None);
        let tx = d.path().join("transcripts");
        fs::create_dir_all(tx.join("s1/tool-results")).unwrap();
        fs::create_dir_all(tx.join("s1/subagents")).unwrap();
        fs::write(
            tx.join("s1.jsonl"),
            "{\"type\":\"user\",\"sessionId\":\"s1\"}\n",
        )
        .unwrap();
        fs::write(
            tx.join("s1/tool-results/shot.jpg"),
            [0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x80],
        )
        .unwrap();
        fs::write(
            tx.join("s1/subagents/agent-a.meta.json"),
            "{\"toolUseId\":\"t\"}",
        )
        .unwrap();
        let inputs = Inputs {
            recordings: &d.path().join("rec"),
            probes: &probes,
            transcripts: &tx,
            cli_version: "9.9.9",
            recorded_on: "2026-10-18",
        };
        let fx = d.path().join("fixtures").join("cli-9.9.9");
        run(&inputs, &fx, &ident()).unwrap();
        let p10 = fx.join("transcripts/p10");
        assert!(p10.join("s1.jsonl").is_file());
        assert!(
            p10.join("s1/subagents/agent-a.meta.json").is_file(),
            "text files still copied"
        );
        assert!(
            !p10.join("s1/tool-results/shot.jpg").exists(),
            "binary never copied unscanned"
        );
        let index: Value =
            serde_json::from_str(&fs::read_to_string(fx.join("index.json")).unwrap()).unwrap();
        assert_eq!(
            index["probes"]["p10"]["skipped_binary"],
            json!(["s1/tool-results/shot.jpg"])
        );
    }

    #[test]
    fn index_args_come_from_the_recording() {
        let (d, probes) = setup(None, None);
        sanitize(d.path(), &probes).unwrap();
        let fx = d.path().join("fixtures/cli-9.9.9");
        let index: Value =
            serde_json::from_str(&fs::read_to_string(fx.join("index.json")).unwrap()).unwrap();
        let args: Value = serde_json::from_str(RECORDED_ARGS).unwrap();
        assert_eq!(
            index["probes"]["p21-resume-fork"]["args"],
            json!({ "main": args })
        );
        assert_eq!(index["probes"]["p10"]["sessions"], json!(["s1"]));
        assert!(
            !fx.join("keep.txt").exists(),
            "the old folder was replaced whole"
        );
        assert!(!d.path().join("fixtures/cli-9.9.9.old").exists());
    }

    #[test]
    fn missing_recording_leaves_existing_fixtures() {
        let (d, mut probes) = setup(None, None);
        probes.push("p99".into());
        assert!(
            sanitize(d.path(), &probes)
                .err()
                .unwrap()
                .contains("no recording")
        );
        assert!(d.path().join("fixtures/cli-9.9.9/keep.txt").exists());
    }

    #[test]
    fn leak_refusal_keeps_existing_fixtures() {
        let (d, probes) = setup(
            Some(r#"{"type":"user","note":"stray@elsewhere.example.net"}"#),
            None,
        );
        let err = sanitize(d.path(), &probes).err().unwrap();
        assert!(err.contains("personal data survived"), "{err}");
        assert!(d.path().join("fixtures/cli-9.9.9/keep.txt").exists());
        assert!(
            !d.path().join("fixtures/cli-9.9.9.staging").exists(),
            "staging removed"
        );
    }

    #[test]
    fn bad_input_row_keeps_existing_fixtures() {
        let (d, probes) = setup(None, Some("p21-resume-fork"));
        assert!(sanitize(d.path(), &probes).is_err());
        assert!(d.path().join("fixtures/cli-9.9.9/keep.txt").exists());
    }

    #[cfg(windows)]
    #[test]
    fn a_locked_fixture_file_keeps_every_fixture() {
        let (d, probes) = setup(None, None);
        let fx = d.path().join("fixtures/cli-9.9.9");
        for i in 0..5 {
            fs::write(fx.join(format!("f{i}.txt")), "").unwrap();
        }
        let before: BTreeSet<_> = fs::read_dir(&fx)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        // Held the way an editor or scanner holds it: Rust's default open also shares delete,
        // which would let the rename through and test nothing.
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(fx.join("f4.txt"))
            .unwrap();
        let err = sanitize(d.path(), &probes).err().unwrap();
        drop(held);
        assert!(err.contains("untouched"), "{err}");
        let after: BTreeSet<_> = fs::read_dir(&fx)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(before, after, "fixtures were partly deleted");
        assert!(!d.path().join("fixtures/cli-9.9.9.staging").exists());
    }
}
