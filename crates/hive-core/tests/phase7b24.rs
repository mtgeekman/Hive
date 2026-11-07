//! Phase 7b.24 in core: a background agent resumed with SendMessage runs again (item 245), from
//! probe p48's recording (2.1.318): an Agent call launched it and its notice ended it, then a
//! SendMessage resumed it (`resumedAgentId` in the result) and a second notice, naming the
//! SendMessage call, ended it again.

use std::fs;
use std::path::{Path, PathBuf};

use hive_core::render::{Change, Item, ItemBody, ReplyBlock};
use hive_core::transcript::open::OpenTranscript;

const SESSION: &str = "741ca0c5-c22a-4d3a-b803-a82cb1012832";
const RESUME: &str = "toolu_01HWqLwL7iBYus68zjbjnz3q";

fn recorded() -> Vec<String> {
    let path: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/cli-2.1.318/transcripts/p48-agent-resume")
        .join(format!("{SESSION}.jsonl"));
    fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// The recording's lines up to and including the first that `stop` picks.
fn until(stop: impl Fn(&str) -> bool) -> String {
    let mut kept = String::new();
    for line in recorded() {
        kept.push_str(&line);
        kept.push('\n');
        if stop(&line) {
            break;
        }
    }
    kept
}

/// The SendMessage result that resumed the agent.
fn resume_result(line: &str) -> bool {
    line.contains(&format!("\"tool_use_id\":\"{RESUME}\"")) && line.contains("resumedAgentId")
}

/// The first notice that ended the agent (its Agent call's).
fn first_end(line: &str) -> bool {
    line.contains("\"type\":\"user\"") && line.contains("<task-notification>")
}

fn open(text: &str) -> (tempfile::TempDir, PathBuf, OpenTranscript) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(format!("{SESSION}.jsonl"));
    fs::write(&path, text).unwrap();
    let open = OpenTranscript::open(&path).unwrap();
    (dir, path, open)
}

/// The Agent call's row: its job's state.
fn agent_row(items: &[Item]) -> Option<String> {
    items.iter().find_map(|i| match &i.body {
        ItemBody::Reply(r) => r.blocks.iter().find_map(|b| match b {
            ReplyBlock::Tool(call) if call.name == "Agent" => call.job_state.clone(),
            _ => None,
        }),
        _ => None,
    })
}

#[test]
fn a_resumed_agent_runs_until_its_resume_ends() {
    let (_dir, _path, open) = open(&until(resume_result));
    let jobs = open.model().facts().jobs;
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    let job = &jobs[0];
    assert_eq!(
        (job.kind.as_str(), job.state.as_str(), job.resumes),
        ("agent", "started", Some(1))
    );
    assert_eq!(job.ended, None);
    assert_eq!(agent_row(&open.model().items()).as_deref(), Some("started"));
}

#[test]
fn a_resumed_agent_ends_at_the_notice_naming_its_resume() {
    let all = recorded().join("\n") + "\n";
    let (_dir, _path, open) = open(&all);
    let jobs = open.model().facts().jobs;
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    let job = &jobs[0];
    assert_eq!(
        (job.state.as_str(), job.resumes),
        ("done", Some(1)),
        "{job:?}"
    );
    // The second notice's line, not the first's.
    let second = recorded()
        .into_iter()
        .filter(|l| first_end(l))
        .nth(1)
        .unwrap();
    let at: serde_json::Value = serde_json::from_str(&second).unwrap();
    assert_eq!(job.ended.as_deref(), at["timestamp"].as_str());
}

/// Before any resume the job is the launch's, ended by its notice: an old valid input.
#[test]
fn an_agent_never_resumed_ends_at_its_own_notice() {
    let (_dir, _path, open) = open(&until(first_end));
    let jobs = open.model().facts().jobs;
    assert_eq!(
        (jobs[0].state.as_str(), jobs[0].resumes),
        ("done", None),
        "{jobs:?}"
    );
}

/// The resume's result read after the row: the Agent call's row comes again, running.
#[test]
fn a_resume_read_later_updates_the_agent_row() {
    let (_dir, path, mut open) = open(&until(first_end));
    let mut ui: Vec<Item> = open.model().items();
    assert_eq!(agent_row(&ui).as_deref(), Some("done"));
    fs::write(&path, until(resume_result)).unwrap();
    for change in open.read_growth().unwrap() {
        match change {
            Change::Upsert { item } => {
                ui.retain(|i| i.id != item.id);
                ui.push(item);
            }
            Change::Remove { id } => ui.retain(|i| i.id != id),
        }
    }
    ui.sort_by_key(|i| i.pos);
    assert_eq!(agent_row(&ui).as_deref(), Some("started"));
    // And the resume's own notice, read later still, ends it again.
    let all = recorded().join("\n") + "\n";
    fs::write(&path, all).unwrap();
    for change in open.read_growth().unwrap() {
        match change {
            Change::Upsert { item } => {
                ui.retain(|i| i.id != item.id);
                ui.push(item);
            }
            Change::Remove { id } => ui.retain(|i| i.id != id),
        }
    }
    assert_eq!(agent_row(&ui).as_deref(), Some("done"));
}

/// The SendMessage row names the call whose job it ran again, so its Open shows that job.
#[test]
fn the_resumes_row_names_the_agents_call() {
    let (_dir, _path, open) = open(&until(resume_result));
    let named: Vec<(String, Option<String>)> = open
        .model()
        .items()
        .iter()
        .flat_map(|i| match &i.body {
            ItemBody::Reply(r) => r
                .blocks
                .iter()
                .filter_map(|b| match b {
                    ReplyBlock::Tool(call) if call.name != "ToolSearch" => {
                        Some((call.name.clone(), call.resumed_call.clone()))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        })
        .collect();
    assert_eq!(
        named,
        [
            ("Agent".to_owned(), None),
            (
                "SendMessage".to_owned(),
                Some("toolu_01VL6VpiPph1p1SeuUHVoMrB".to_owned())
            ),
        ]
    );
}

/// Item 243: the shell a new terminal tab runs is kept across a restart, and only one Hive runs.
#[test]
fn the_default_shell_is_kept_and_checked() {
    use hive_core::claude_paths::ClaudeRoot;
    use hive_core::state::State;
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(tmp.path().join("claude/projects")).unwrap();
    let root = ClaudeRoot::at(tmp.path().join("claude"));
    let dir = tmp.path().join("Hive");
    let mut state = State::open(root.clone(), &dir);
    assert_eq!(state.settings().default_shell, None);
    assert!(state.set_default_shell(Some("fish".into())).is_err());
    assert_eq!(
        state
            .set_default_shell(Some("bash".into()))
            .unwrap()
            .default_shell
            .as_deref(),
        Some("bash")
    );
    assert_eq!(
        State::open(root, &dir).settings().default_shell.as_deref(),
        Some("bash")
    );
    assert_eq!(state.set_default_shell(None).unwrap().default_shell, None);
}
