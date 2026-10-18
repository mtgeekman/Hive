//! `cargo xtask synth`: writes a synthetic Claude data root (`<out>/projects/...`) whose
//! top-level transcript sizes follow the distribution measured on the user's machine at
//! kickoff (spec, Performance targets): p50 2.05 MB, p90 15.1 MB, max 262.36 MB, 61 projects,
//! 242 sessions, busiest project 47. CI benches on it because CI cannot read real data.
//!
//! Sizes are placed on a log-normal fitted to p50 and p90 (one session per quantile step),
//! with the largest pinned to the measured maximum. Lines imitate the 2.1.296 transcript
//! shapes in `fixtures/` and the Phase 0 survey (`spike/findings/c-transcripts.md`): queue
//! operations first and `cwd` on line 3; `uuid`/`parentUuid` chains where a parallel tool call
//! branches; one assistant reply spread over several lines sharing `message.id`, with a tool
//! result between them; most bytes in tool results, a few of them very large; metadata lines
//! without `uuid`; and in some files duplicate-`uuid` runs, backwards timestamps, a mid-file
//! `cwd` change or version change, plus `subagents/` transcripts with `.meta.json` sidecars.
//! Text is filler. Output is identical for a given profile and seed; only file mtimes follow
//! the clock.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

use crate::rng::{Rng, normal_quantile};

/// Written to `<out>/synth.json`. Its presence is what allows `--force` to delete `projects/`.
pub const MARKER: &str = "synth.json";
const FORMAT: u64 = 1;

#[derive(Clone, Debug)]
pub struct Profile {
    pub name: &'static str,
    pub projects: usize,
    pub sessions: usize,
    pub busiest: usize,
    pub memory_only: usize,
    pub p50_bytes: f64,
    pub p90_bytes: f64,
    pub max_bytes: u64,
    pub subagent_sessions: usize,
    /// Multiplies line content sizes; below 1 keeps line shapes in small files.
    pub content_scale: f64,
}

pub fn profile(name: &str) -> Option<Profile> {
    match name {
        "measured" => Some(Profile {
            name: "measured",
            projects: 61,
            sessions: 242,
            busiest: 47,
            memory_only: 2,
            p50_bytes: 2.05e6,
            p90_bytes: 15.1e6,
            max_bytes: 262_360_000,
            subagent_sessions: 24,
            content_scale: 1.0,
        }),
        "small" => Some(Profile {
            name: "small",
            projects: 6,
            sessions: 20,
            busiest: 8,
            memory_only: 1,
            p50_bytes: 20_500.0,
            p90_bytes: 151_000.0,
            max_bytes: 2_623_600,
            subagent_sessions: 2,
            content_scale: 0.1,
        }),
        _ => None,
    }
}

/// Target sizes, ascending: one per quantile step of the fitted log-normal, largest pinned.
pub fn session_sizes(p: &Profile) -> Vec<u64> {
    let mu = p.p50_bytes.ln();
    let sigma = (p.p90_bytes.ln() - mu) / normal_quantile(0.9);
    let n = p.sessions as f64;
    let mut sizes: Vec<u64> = (0..p.sessions)
        .map(|i| (mu + sigma * normal_quantile((i as f64 + 0.5) / n)).exp() as u64)
        .collect();
    if let Some(last) = sizes.last_mut() {
        *last = p.max_bytes;
    }
    sizes
}

/// Sessions per project: the busiest first, every other project at least one, the rest
/// handed out on a falling (Zipf-like) curve.
pub fn sessions_per_project(p: &Profile) -> Vec<usize> {
    assert!(p.projects >= 2 && p.sessions >= p.busiest + p.projects - 1);
    let others = p.projects - 1;
    let extra = p.sessions - p.busiest - others;
    let weights: Vec<f64> = (1..=others).map(|j| 1.0 / (j as f64).powf(1.1)).collect();
    let total: f64 = weights.iter().sum();
    let mut counts = vec![p.busiest];
    counts.extend(
        weights
            .iter()
            .map(|w| 1 + (extra as f64 * w / total).floor() as usize),
    );
    let mut j = 1;
    while counts.iter().sum::<usize>() < p.sessions {
        counts[j] += 1;
        j = j % others + 1;
    }
    counts
}

/// The CLI's project folder name: every non-alphanumeric character of the cwd becomes `-`.
pub fn folder_name(cwd: &str) -> String {
    cwd.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

const WORDS: &[&str] = &[
    "atlas", "beacon", "cinder", "delta", "ember", "fjord", "grove", "harbor", "iris", "juniper",
    "kestrel", "lumen", "meadow", "nimbus", "orchid", "pylon", "quartz", "raven", "sable",
    "tundra",
];

/// Working directories in several spellings, so the lossy folder-name mapping is exercised.
fn project_cwd(i: usize) -> String {
    let w = WORDS[i % WORDS.len()];
    match i % 4 {
        0 => format!("E:\\Development\\{w}-{i:02}"),
        1 => format!("E:\\Development\\{w} app {i:02}"),
        2 => format!("C:\\Users\\USER\\src\\{w}.{i:02}"),
        _ => format!("E:\\Development\\{w}_{i:02}\\web"),
    }
}

pub struct Summary {
    pub projects: usize,
    pub sessions: usize,
    pub subagent_files: usize,
    pub total_bytes: u64,
    pub sizes: Vec<u64>,
}

/// Generates the tree under `out`. An existing output is replaced only with `force`, and only
/// when it carries the synth marker, so real data can never be deleted by mistake.
pub fn run(out: &Path, p: &Profile, seed: u64, force: bool) -> Result<Summary, String> {
    let projects_dir = out.join("projects");
    let marker = out.join(MARKER);
    if projects_dir.exists() || marker.exists() {
        if !force {
            return Err(format!(
                "{} already exists; pass --force to replace a previous synth output",
                projects_dir.display()
            ));
        }
        if !marker.is_file() {
            return Err(format!(
                "refusing to replace {}: there is no {MARKER} beside it, so it may be real data",
                projects_dir.display()
            ));
        }
        if projects_dir.exists() {
            fs::remove_dir_all(&projects_dir)
                .map_err(|e| format!("cannot remove {}: {e}", projects_dir.display()))?;
        }
    }
    fs::create_dir_all(&projects_dir)
        .map_err(|e| format!("cannot create {}: {e}", projects_dir.display()))?;
    write_marker(&marker, p, seed, false, None)?;

    let mut rng = Rng::new(seed);
    let corpus = Corpus::new(&mut rng);
    let sorted = session_sizes(p);
    let median = sorted[sorted.len() / 2];
    let mut sizes = sorted;
    rng.shuffle(&mut sizes);
    // Subagents hang off sessions at or above the median: smaller ones may end before their
    // first tool call.
    let mut eligible: Vec<usize> = (0..sizes.len()).filter(|&i| sizes[i] >= median).collect();
    rng.shuffle(&mut eligible);
    eligible.truncate(p.subagent_sessions);
    let counts = sessions_per_project(p);
    let mut subagent_files = 0;
    let mut written = Vec::new();
    let now = SystemTime::now();

    let mut next_session = 0;
    for (i, count) in counts.iter().enumerate() {
        let cwd = project_cwd(i);
        let dir = projects_dir.join(folder_name(&cwd));
        mkdir(&dir)?;
        if i % 2 == 0 {
            write_memory(&dir)?;
        }
        for _ in 0..*count {
            let target = sizes[next_session];
            let with_subagents = eligible.contains(&next_session);
            next_session += 1;
            let session_id = rng.uuid();
            let path = dir.join(format!("{session_id}.jsonl"));
            let opts = SessionOpts {
                session_id: session_id.clone(),
                cwd: cwd.clone(),
                target,
                content_scale: p.content_scale,
                agent_id: None,
                force_agent_call: with_subagents,
            };
            let agent_calls =
                write_session(&path, &opts, &mut rng, &corpus).map_err(|e| io_err(&path, e))?;
            let age = Duration::from_secs(rng.range(0, 60 * 86_400));
            set_mtime(&path, now - age)?;
            if with_subagents {
                for (tool_use_id, agent_id) in agent_calls.iter().take(4) {
                    write_subagent(
                        &dir,
                        &opts,
                        tool_use_id,
                        agent_id,
                        &mut rng,
                        &corpus,
                        now - age,
                    )?;
                    subagent_files += 1;
                }
            }
            let bytes = fs::metadata(&path).map_err(|e| io_err(&path, e))?.len();
            written.push((rel_path(&projects_dir, &path), bytes));
        }
    }
    for k in 0..p.memory_only {
        let dir = projects_dir.join(folder_name(&format!("E:\\Development\\notes-only-{k}")));
        mkdir(&dir)?;
        write_memory(&dir)?;
    }

    let mut sizes: Vec<u64> = written.iter().map(|(_, b)| *b).collect();
    sizes.sort_unstable();
    let summary = Summary {
        projects: counts.len(),
        sessions: written.len(),
        subagent_files,
        total_bytes: sizes.iter().sum(),
        sizes,
    };
    write_marker(&marker, p, seed, true, Some((&summary, &written)))?;
    Ok(summary)
}

/// Nearest-rank percentile of ascending `sizes`.
pub fn percentile(sizes: &[u64], pct: f64) -> u64 {
    let rank = ((pct / 100.0) * sizes.len() as f64).ceil().max(1.0) as usize;
    sizes[rank.min(sizes.len()) - 1]
}

fn write_marker(
    path: &Path,
    p: &Profile,
    seed: u64,
    complete: bool,
    result: Option<(&Summary, &[(String, u64)])>,
) -> Result<(), String> {
    let mut doc = json!({
        "generator": "cargo xtask synth",
        "format": FORMAT,
        "profile": p.name,
        "seed": seed,
        "complete": complete,
    });
    if let Some((s, files)) = result {
        doc["projects"] = json!(s.projects);
        doc["sessions"] = json!(s.sessions);
        doc["subagent_files"] = json!(s.subagent_files);
        doc["total_bytes"] = json!(s.total_bytes);
        doc["size_p50"] = json!(percentile(&s.sizes, 50.0));
        doc["size_p90"] = json!(percentile(&s.sizes, 90.0));
        doc["size_p99"] = json!(percentile(&s.sizes, 99.0));
        doc["size_max"] = json!(s.sizes.last());
        doc["files"] = files
            .iter()
            .map(|(path, bytes)| json!({ "path": path, "bytes": bytes }))
            .collect();
    }
    let text = serde_json::to_string_pretty(&doc).expect("marker serializes");
    fs::write(path, text + "\n").map_err(|e| io_err(path, e))
}

fn mkdir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| io_err(dir, e))
}

fn write_memory(project_dir: &Path) -> Result<(), String> {
    let dir = project_dir.join("memory");
    mkdir(&dir)?;
    let path = dir.join("MEMORY.md");
    fs::write(
        &path,
        "- [Build commands](build.md) - how this project builds\n",
    )
    .map_err(|e| io_err(&path, e))
}

fn set_mtime(path: &Path, when: SystemTime) -> Result<(), String> {
    File::options()
        .write(true)
        .open(path)
        .and_then(|f| f.set_modified(when))
        .map_err(|e| io_err(path, e))
}

fn rel_path(base: &Path, path: &Path) -> String {
    path.strip_prefix(base)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn io_err(path: &Path, e: io::Error) -> String {
    format!("{}: {e}", path.display())
}

/// ASCII filler text, sliced for every string so generation stays fast.
struct Corpus(String);

impl Corpus {
    const LEN: usize = 256 * 1024;

    fn new(rng: &mut Rng) -> Self {
        const VOCAB: &[&str] = &[
            "the", "file", "returns", "a", "value", "when", "error", "build", "test", "function",
            "config", "path", "line", "read", "write", "session", "index", "parse", "render",
            "token", "cache", "result", "check", "module", "crate", "string", "update", "is",
        ];
        let mut s = String::with_capacity(Self::LEN + 16);
        while s.len() < Self::LEN {
            s.push_str(rng.pick::<&str>(VOCAB));
            s.push(if rng.chance(0.08) { '\n' } else { ' ' });
        }
        s.truncate(Self::LEN);
        Self(s)
    }

    fn text(&self, rng: &mut Rng, len: usize) -> String {
        let len = len.max(1);
        let start = rng.range(0, Self::LEN as u64) as usize;
        let mut out = String::with_capacity(len);
        let mut at = start;
        while out.len() < len {
            let take = (len - out.len()).min(Self::LEN - at);
            out.push_str(&self.0[at..at + take]);
            at = (at + take) % Self::LEN;
        }
        out
    }
}

struct SessionOpts {
    session_id: String,
    cwd: String,
    target: u64,
    content_scale: f64,
    /// Set for a subagent transcript: lines are sidechain and carry `agentId`.
    agent_id: Option<String>,
    /// Make the first tool call an Agent call, so subagent files have a parent to link to.
    force_agent_call: bool,
}

const TOOLS: &[&str] = &[
    "Bash", "Read", "Edit", "Grep", "Glob", "Write", "Read", "Bash",
];
const ATTACHMENTS: &[&str] = &[
    "total_tokens_reminder",
    "date",
    "deferred_tools_delta",
    "skill_listing",
    "model",
];
const VERSIONS: &[&str] = &["2.1.287", "2.1.290", "2.1.293", "2.1.295", "2.1.296"];

/// Writes one transcript; returns each Agent call as (tool_use_id, agent id).
fn write_session(
    path: &Path,
    opts: &SessionOpts,
    rng: &mut Rng,
    corpus: &Corpus,
) -> io::Result<Vec<(String, String)>> {
    let file = File::create(path)?;
    let mut w = Writer::new(BufWriter::with_capacity(1 << 20, file), opts, rng);
    w.preamble(rng, corpus)?;
    let mut agent_calls = Vec::new();
    let mut first = opts.force_agent_call;
    while !w.full() {
        w.turn(rng, corpus, &mut agent_calls, &mut first)?;
    }
    w.out.flush()?;
    Ok(agent_calls)
}

fn write_subagent(
    project_dir: &Path,
    parent: &SessionOpts,
    tool_use_id: &str,
    agent_id: &str,
    rng: &mut Rng,
    corpus: &Corpus,
    mtime: SystemTime,
) -> Result<(), String> {
    let dir = project_dir.join(&parent.session_id).join("subagents");
    mkdir(&dir)?;
    let path = dir.join(format!("agent-{agent_id}.jsonl"));
    let size = rng
        .lognormal(395_000.0 * parent.content_scale, 0.9)
        .clamp(2_000.0, 11.78e6) as u64;
    let opts = SessionOpts {
        session_id: parent.session_id.clone(),
        cwd: parent.cwd.clone(),
        target: size,
        content_scale: parent.content_scale,
        agent_id: Some(agent_id.to_string()),
        force_agent_call: false,
    };
    write_session(&path, &opts, rng, corpus).map_err(|e| io_err(&path, e))?;
    set_mtime(&path, mtime)?;
    let meta = dir.join(format!("agent-{agent_id}.meta.json"));
    let body = json!({ "agentType": "general-purpose", "toolUseId": tool_use_id, "description": "Synthetic subagent task" });
    fs::write(&meta, body.to_string()).map_err(|e| io_err(&meta, e))
}

struct Writer<'a> {
    out: BufWriter<File>,
    opts: &'a SessionOpts,
    bytes: u64,
    ts_ms: i64,
    last_uuid: Option<String>,
    cwd: String,
    version: &'static str,
    cwd_change_at: Option<u64>,
    version_change_at: Option<u64>,
    duplicates: bool,
    recent: VecDeque<Value>,
}

impl<'a> Writer<'a> {
    fn new(out: BufWriter<File>, opts: &'a SessionOpts, rng: &mut Rng) -> Self {
        let frac = |rng: &mut Rng| (opts.target as f64 * (0.2 + 0.6 * rng.unit())) as u64;
        Self {
            out,
            opts,
            bytes: 0,
            // 2026-01-01T00:00:00Z plus up to 200 days.
            ts_ms: 1_767_225_600_000 + rng.range(0, 200 * 86_400_000) as i64,
            last_uuid: None,
            cwd: opts.cwd.clone(),
            version: *rng.pick(VERSIONS),
            cwd_change_at: rng.chance(0.28).then(|| frac(rng)),
            version_change_at: rng.chance(0.27).then(|| frac(rng)),
            duplicates: rng.chance(0.06),
            recent: VecDeque::with_capacity(32),
        }
    }

    fn full(&self) -> bool {
        self.bytes >= self.opts.target
    }

    fn remaining(&self) -> usize {
        self.opts.target.saturating_sub(self.bytes) as usize
    }

    fn scaled(&self, rng: &mut Rng, median: f64, sigma: f64, max: f64) -> usize {
        (rng.lognormal(median * self.opts.content_scale, sigma)
            .clamp(1.0, max)) as usize
    }

    fn filler(&self, rng: &mut Rng, corpus: &Corpus, median: f64, sigma: f64, max: f64) -> String {
        let len = self.scaled(rng, median, sigma, max);
        corpus.text(rng, len)
    }

    fn emit(&mut self, value: Value) -> io::Result<()> {
        let line = serde_json::to_vec(&value)?;
        self.out.write_all(&line)?;
        self.out.write_all(b"\n")?;
        self.bytes += line.len() as u64 + 1;
        if self.recent.len() == 32 {
            self.recent.pop_front();
        }
        self.recent.push_back(value);
        if self.cwd_change_at.is_some_and(|at| self.bytes >= at) {
            self.cwd.push_str("\\packages\\core");
            self.cwd_change_at = None;
        }
        if self.version_change_at.is_some_and(|at| self.bytes >= at) {
            self.version = "2.1.296";
            self.version_change_at = None;
        }
        Ok(())
    }

    fn tick(&mut self, rng: &mut Rng) -> String {
        if rng.chance(0.02) {
            self.ts_ms -= rng.range(1, 500) as i64;
        } else {
            self.ts_ms += rng.range(5, 4_000) as i64;
        }
        timestamp(self.ts_ms)
    }

    /// The fields every conversation line carries; `parent` defaults to the previous line.
    fn envelope(&mut self, rng: &mut Rng, kind: &str, parent: Option<String>) -> (Value, String) {
        let uuid = rng.uuid();
        let parent = parent.or_else(|| self.last_uuid.clone());
        let mut v = json!({
            "parentUuid": parent,
            "isSidechain": self.opts.agent_id.is_some(),
            "type": kind,
            "uuid": uuid,
            "timestamp": self.tick(rng),
            "userType": "external",
            "entrypoint": "cli",
            "cwd": self.cwd,
            "sessionId": self.opts.session_id,
            "version": self.version,
            "gitBranch": "main",
        });
        if let Some(agent) = &self.opts.agent_id {
            v["agentId"] = json!(agent);
        }
        self.last_uuid = Some(uuid.clone());
        (v, uuid)
    }

    fn meta(&mut self, kind: &str, extra: Value) -> io::Result<()> {
        let mut v = json!({ "type": kind, "sessionId": self.opts.session_id });
        if let (Value::Object(m), Value::Object(e)) = (&mut v, extra) {
            m.extend(e);
        }
        self.emit(v)
    }

    fn preamble(&mut self, rng: &mut Rng, corpus: &Corpus) -> io::Result<()> {
        let prompt = self.filler(rng, corpus, 300.0, 1.0, 11_000.0);
        let ts = self.tick(rng);
        self.meta(
            "queue-operation",
            json!({ "operation": "enqueue", "timestamp": ts, "content": prompt }),
        )?;
        let ts = self.tick(rng);
        self.meta(
            "queue-operation",
            json!({ "operation": "dequeue", "timestamp": ts }),
        )?;
        self.user_prompt(rng, prompt)?;
        for kind in ["environment", "model", "skill_listing", "date"] {
            self.attachment(rng, corpus, kind)?;
        }
        Ok(())
    }

    fn user_prompt(&mut self, rng: &mut Rng, text: String) -> io::Result<()> {
        let (mut v, _) = self.envelope(rng, "user", None);
        v["promptId"] = json!(rng.uuid());
        v["message"] = json!({ "role": "user", "content": text });
        v["permissionMode"] = json!("default");
        self.emit(v)
    }

    fn attachment(&mut self, rng: &mut Rng, corpus: &Corpus, kind: &str) -> io::Result<()> {
        let len = match kind {
            "skill_listing" | "deferred_tools_delta" => self.scaled(rng, 6_000.0, 0.5, 40_000.0),
            _ => self.scaled(rng, 120.0, 0.6, 2_000.0),
        };
        let (mut v, _) = self.envelope(rng, "attachment", None);
        let text = corpus.text(rng, len);
        v["attachment"] = json!({ "type": kind, "content": text });
        v["rendered"] =
            json!([{ "content": format!("<system-reminder>\n{text}\n</system-reminder>") }]);
        v["renderedRole"] = json!("system");
        self.emit(v)
    }

    fn assistant(
        &mut self,
        rng: &mut Rng,
        msg_id: &str,
        block: Value,
        stop: Option<&str>,
        parent: Option<String>,
    ) -> io::Result<String> {
        let (mut v, uuid) = self.envelope(rng, "assistant", parent);
        v["message"] = json!({
            "model": "claude-sonnet-5-5",
            "id": msg_id,
            "type": "message",
            "role": "assistant",
            "content": [block],
            "stop_reason": stop,
            "stop_sequence": null,
            "usage": { "input_tokens": rng.range(1, 50), "output_tokens": rng.range(10, 4_000), "cache_read_input_tokens": rng.range(1_000, 200_000) },
        });
        v["requestId"] = json!(format!("req_{}", rng.hex(24)));
        self.emit(v)?;
        Ok(uuid)
    }

    fn tool_result(
        &mut self,
        rng: &mut Rng,
        corpus: &Corpus,
        tool_use_id: &str,
        source: &str,
        agent: Option<&str>,
    ) -> io::Result<()> {
        let huge = rng.chance(0.004);
        let len = if huge {
            rng.range(100_000, 1_980_000) as usize
        } else {
            self.scaled(rng, 1_500.0, 1.4, 400_000.0)
        };
        let len = len.min(self.remaining().max(256));
        let (mut v, _) = self.envelope(rng, "user", Some(source.to_string()));
        let content = corpus.text(rng, len);
        let is_error = rng.chance(0.03);
        v["message"] = json!({ "role": "user", "content": [{ "tool_use_id": tool_use_id, "type": "tool_result", "content": content, "is_error": is_error }] });
        v["toolUseResult"] = match agent {
            Some(id) => {
                json!({ "agentId": id, "status": "completed", "totalDurationMs": rng.range(2_000, 600_000) })
            }
            None => json!({ "stdout": "", "stderr": "", "interrupted": false }),
        };
        v["sourceToolAssistantUUID"] = json!(source);
        self.emit(v)
    }

    fn turn(
        &mut self,
        rng: &mut Rng,
        corpus: &Corpus,
        agent_calls: &mut Vec<(String, String)>,
        force_agent: &mut bool,
    ) -> io::Result<()> {
        let prompt = self.filler(rng, corpus, 300.0, 1.0, 20_000.0);
        if rng.chance(0.4) {
            let ts = self.tick(rng);
            self.meta(
                "queue-operation",
                json!({ "operation": "enqueue", "timestamp": ts, "content": prompt }),
            )?;
        }
        self.user_prompt(rng, prompt.clone())?;
        for _ in 0..rng.range(0, 3) {
            let kind = *rng.pick(ATTACHMENTS);
            self.attachment(rng, corpus, kind)?;
        }
        self.meta("last-prompt", json!({ "lastPrompt": prompt.chars().take(200).collect::<String>(), "leafUuid": self.last_uuid }))?;
        self.meta("atis-latch", json!({ "atis": "" }))?;

        for _ in 0..rng.range(0, 6) {
            if self.full() {
                return Ok(());
            }
            let msg_id = format!("msg_{}", rng.hex(24));
            if rng.chance(0.5) {
                let thinking = self.filler(rng, corpus, 800.0, 1.0, 30_000.0);
                let signature = rng.hex(64);
                self.assistant(
                    rng,
                    &msg_id,
                    json!({ "type": "thinking", "thinking": thinking, "signature": signature }),
                    None,
                    None,
                )?;
            }
            if rng.chance(0.6) {
                let text = self.filler(rng, corpus, 400.0, 1.0, 20_000.0);
                self.assistant(
                    rng,
                    &msg_id,
                    json!({ "type": "text", "text": text }),
                    None,
                    None,
                )?;
            }
            let parallel = if rng.chance(0.15) { 2 } else { 1 };
            let mut calls = Vec::new();
            for k in 0..parallel {
                let agent = std::mem::take(force_agent)
                    || (self.opts.agent_id.is_none() && rng.chance(0.01));
                let name = if agent { "Agent" } else { *rng.pick(TOOLS) };
                let tool_use_id = format!("toolu_{}", rng.hex(24));
                let input = self.filler(rng, corpus, 200.0, 1.0, 50_000.0);
                let block = json!({ "type": "tool_use", "id": tool_use_id, "name": name, "input": { "command": input } });
                let uuid = self.assistant(rng, &msg_id, block, Some("tool_use"), None)?;
                let agent_id = agent.then(|| rng.hex(17));
                if let Some(id) = &agent_id {
                    agent_calls.push((tool_use_id.clone(), id.clone()));
                }
                // A parallel call branches: the first result hangs off the first tool_use
                // line and lands between the two lines of the same message.id.
                if parallel == 2 && k == 0 {
                    self.tool_result(rng, corpus, &tool_use_id, &uuid, agent_id.as_deref())?;
                    self.last_uuid = Some(uuid);
                } else {
                    calls.push((tool_use_id, uuid, agent_id));
                }
            }
            for (tool_use_id, uuid, agent_id) in calls {
                self.tool_result(rng, corpus, &tool_use_id, &uuid, agent_id.as_deref())?;
            }
            for (p, kind) in [
                (0.05, "mode"),
                (0.04, "custom-title"),
                (0.03, "agent-name"),
                (0.02, "bridge-session"),
            ] {
                if rng.chance(p) {
                    let extra = match kind {
                        "mode" => json!({ "mode": "default" }),
                        "custom-title" => json!({ "customTitle": corpus.text(rng, 40) }),
                        "agent-name" => json!({ "agentName": "synth" }),
                        _ => json!({ "bridgeSessionId": rng.uuid() }),
                    };
                    self.meta(kind, extra)?;
                }
            }
            if rng.chance(0.01) {
                let (mut v, _) = self.envelope(rng, "system", None);
                v["subtype"] = json!("api_error");
                v["level"] = json!("error");
                v["retryAttempt"] = json!(1);
                self.emit(v)?;
            }
        }
        if self.full() {
            return Ok(());
        }
        let msg_id = format!("msg_{}", rng.hex(24));
        let text = self.filler(rng, corpus, 600.0, 1.0, 30_000.0);
        let leaf = self.assistant(
            rng,
            &msg_id,
            json!({ "type": "text", "text": text }),
            Some("end_turn"),
            None,
        )?;
        self.meta("last-prompt", json!({ "lastPrompt": "", "leafUuid": leaf }))?;
        if self.duplicates && rng.chance(0.1) {
            self.replay_recent(rng)?;
        }
        Ok(())
    }

    /// A resume artifact: re-writes recent lines, most byte-identical, some with changed text.
    fn replay_recent(&mut self, rng: &mut Rng) -> io::Result<()> {
        let n = (rng.range(5, 20) as usize).min(self.recent.len());
        let copies: Vec<Value> = self
            .recent
            .iter()
            .skip(self.recent.len() - n)
            .cloned()
            .collect();
        for mut v in copies {
            if v.get("uuid").is_some() && rng.chance(0.4) {
                v["timestamp"] = json!(timestamp(self.ts_ms + 1));
            }
            self.emit(v)?;
        }
        Ok(())
    }
}

/// RFC 3339 UTC with milliseconds, from milliseconds since the Unix epoch.
fn timestamp(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let millis = ms.rem_euclid(1000);
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{millis:03}Z",
        tod / 3600,
        tod / 60 % 60,
        tod % 60
    )
}

/// Howard Hinnant's days-to-civil conversion.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Where `run` puts the projects tree.
pub fn projects_dir(out: &Path) -> PathBuf {
    out.join("projects")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measured_sizes_hit_the_kickoff_distribution() {
        let p = profile("measured").unwrap();
        let sizes = session_sizes(&p);
        assert_eq!(sizes.len(), 242);
        let (p50, p90) = (
            percentile(&sizes, 50.0) as f64,
            percentile(&sizes, 90.0) as f64,
        );
        assert!((p50 / 2.05e6 - 1.0).abs() < 0.03, "p50 {p50}");
        assert!((p90 / 15.1e6 - 1.0).abs() < 0.03, "p90 {p90}");
        assert_eq!(*sizes.last().unwrap(), 262_360_000);
        let total: u64 = sizes.iter().sum();
        // The real top-level total was 1,748.8 MB.
        assert!((1.4e9..2.1e9).contains(&(total as f64)), "total {total}");
    }

    #[test]
    fn measured_project_counts() {
        let p = profile("measured").unwrap();
        let counts = sessions_per_project(&p);
        assert_eq!(counts.len(), 61);
        assert_eq!(counts.iter().sum::<usize>(), 242);
        assert_eq!(counts[0], 47);
        assert!(
            counts.iter().skip(1).all(|c| (1..47).contains(c)),
            "{counts:?}"
        );
        let mut sorted = counts.clone();
        sorted.sort_unstable();
        assert!(
            sorted[30] <= 2,
            "most projects hold one or two sessions: {sorted:?}"
        );
    }

    #[test]
    fn folder_names_follow_the_cli_mapping() {
        assert_eq!(folder_name("E:\\Development\\Hive"), "E--Development-Hive");
        assert_eq!(
            folder_name("C:\\Users\\USER\\src\\iris.08"),
            "C--Users-USER-src-iris-08"
        );
        assert_eq!(
            folder_name("E:\\Development\\beacon app 01"),
            "E--Development-beacon-app-01"
        );
    }

    #[test]
    fn timestamps_format_as_rfc3339() {
        assert_eq!(timestamp(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(timestamp(1_767_225_600_123), "2026-01-01T00:00:00.123Z");
        assert_eq!(timestamp(1_792_257_563_306), "2026-10-17T17:19:23.306Z");
    }

    fn generate(seed: u64) -> (tempfile::TempDir, Summary) {
        let tmp = tempfile::tempdir().unwrap();
        let summary = run(tmp.path(), &profile("small").unwrap(), seed, false).unwrap();
        (tmp, summary)
    }

    fn session_files(projects: &Path) -> Vec<PathBuf> {
        let mut files = Vec::new();
        for project in fs::read_dir(projects).unwrap() {
            for f in fs::read_dir(project.unwrap().path()).unwrap() {
                let p = f.unwrap().path();
                if p.extension().is_some_and(|e| e == "jsonl") {
                    files.push(p);
                }
            }
        }
        files.sort();
        files
    }

    #[test]
    fn small_profile_tree_has_the_cli_layout_and_valid_lines() {
        let (tmp, summary) = generate(1);
        assert_eq!((summary.projects, summary.sessions), (6, 20));
        let projects = projects_dir(tmp.path());
        let files = session_files(&projects);
        assert_eq!(files.len(), 20);
        for f in &files {
            let text = fs::read_to_string(f).unwrap();
            let lines: Vec<Value> = text
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect();
            assert!(text.ends_with('\n'));
            assert_eq!(lines[0]["type"], "queue-operation");
            assert_eq!(lines[1]["type"], "queue-operation");
            assert_eq!(lines[2]["type"], "user");
            assert!(lines[2]["cwd"].as_str().is_some(), "cwd on line 3");
            let session = f.file_stem().unwrap().to_str().unwrap();
            assert!(lines.iter().all(|l| l["sessionId"] == session));
        }
        // Memory-only folders and memory/ subfolders exist beside sessions.
        let folders = fs::read_dir(&projects).unwrap().count();
        assert_eq!(folders, 7);
    }

    #[test]
    fn files_reach_their_target_without_running_far_past_it() {
        let (tmp, summary) = generate(2);
        let marker: Value =
            serde_json::from_str(&fs::read_to_string(tmp.path().join(MARKER)).unwrap()).unwrap();
        assert_eq!(marker["complete"], true);
        let mut targets = session_sizes(&profile("small").unwrap());
        targets.sort_unstable();
        // Sorted actual sizes track sorted targets: at least the target, at most one round over.
        for (actual, target) in summary.sizes.iter().zip(&targets) {
            assert!(actual >= target, "{actual} < {target}");
            assert!(*actual <= target + 60_000, "{actual} far past {target}");
        }
    }

    #[test]
    fn the_same_seed_writes_the_same_bytes() {
        let (a, _) = generate(5);
        let (b, _) = generate(5);
        let (fa, fb) = (
            session_files(&projects_dir(a.path())),
            session_files(&projects_dir(b.path())),
        );
        assert_eq!(fa.len(), fb.len());
        for (x, y) in fa.iter().zip(&fb) {
            assert_eq!(x.file_name(), y.file_name());
            assert_eq!(fs::read(x).unwrap(), fs::read(y).unwrap());
        }
    }

    #[test]
    fn subagent_files_link_back_to_an_agent_call() {
        let (tmp, summary) = generate(1);
        assert!(summary.subagent_files > 0);
        let projects = projects_dir(tmp.path());
        let mut checked = 0;
        for project in fs::read_dir(&projects).unwrap() {
            for entry in fs::read_dir(project.unwrap().path()).unwrap() {
                let sub = entry.unwrap().path().join("subagents");
                if !sub.is_dir() {
                    continue;
                }
                let parent_text =
                    fs::read_to_string(sub.parent().unwrap().with_extension("jsonl")).unwrap();
                for f in fs::read_dir(&sub).unwrap() {
                    let p = f.unwrap().path();
                    if p.to_string_lossy().ends_with(".meta.json") {
                        let meta: Value =
                            serde_json::from_str(&fs::read_to_string(&p).unwrap()).unwrap();
                        let id = meta["toolUseId"].as_str().unwrap();
                        assert!(
                            parent_text.contains(id),
                            "parent has the Agent tool_use {id}"
                        );
                        checked += 1;
                    } else {
                        let first: Value = serde_json::from_str(
                            fs::read_to_string(&p).unwrap().lines().nth(2).unwrap(),
                        )
                        .unwrap();
                        assert_eq!(first["isSidechain"], true);
                    }
                }
            }
        }
        assert_eq!(checked, summary.subagent_files);
    }

    #[test]
    fn replacing_needs_force_and_the_marker() {
        let (tmp, _) = generate(1);
        assert!(run(tmp.path(), &profile("small").unwrap(), 1, false).is_err());
        run(tmp.path(), &profile("small").unwrap(), 1, true).unwrap();

        let real = tempfile::tempdir().unwrap();
        fs::create_dir_all(real.path().join("projects/E--Development-Hive")).unwrap();
        let err = run(real.path(), &profile("small").unwrap(), 1, true)
            .err()
            .unwrap();
        assert!(err.contains("may be real data"), "{err}");
        assert!(
            real.path().join("projects/E--Development-Hive").is_dir(),
            "real data untouched"
        );
    }
}
