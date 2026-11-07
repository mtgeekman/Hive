//! Phase 7b.23 in core: a forked skill's sheet shows its fork while it runs (item 240), from
//! probe p47's recording (2.1.318) as the files stood before the Skill's result was written.

use std::fs;
use std::path::{Path, PathBuf};

use hive_core::claude_paths::ClaudeRoot;
use hive_core::state::{SkillView, State, Window};

const SESSION: &str = "eabc0b6d-18b6-4061-9842-167be40a9f84";
const CALL: &str = "toolu_014UfEjJCscKunkGpHewVH6t";
const FORK: &str = "ac1c22bf31c4bce83";

fn recorded() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/cli-2.1.318/transcripts/p47-forked-skill")
}

/// The session's transcript up to the line before the Skill's result, and its first fork, in a
/// Claude data folder under `dir`; `with_result` keeps the result line too.
fn running(dir: &Path, with_result: bool) -> Window {
    let main = fs::read_to_string(recorded().join(format!("{SESSION}.jsonl"))).unwrap();
    let mut kept = Vec::new();
    for line in main.lines() {
        let result = line.contains(&format!("\"tool_use_id\":\"{CALL}\""));
        if result && !with_result {
            break;
        }
        kept.push(line);
        if result {
            break;
        }
    }
    let project = dir.join("claude/projects/E--p");
    let agents = project.join(SESSION).join("subagents");
    fs::create_dir_all(&agents).unwrap();
    fs::write(
        project.join(format!("{SESSION}.jsonl")),
        kept.join("\n") + "\n",
    )
    .unwrap();
    for ext in ["jsonl", "meta.json"] {
        let name = format!("agent-{FORK}.{ext}");
        fs::copy(
            recorded().join(SESSION).join("subagents").join(&name),
            agents.join(&name),
        )
        .unwrap();
    }
    let window = Window::new(State::open(
        ClaudeRoot::at(dir.join("claude")),
        &dir.join("Hive"),
    ));
    window.open_session(SESSION).unwrap();
    window
}

#[test]
fn a_running_forked_skill_opens_its_fork() {
    let dir = tempfile::tempdir().unwrap();
    let window = running(dir.path(), false);
    let Ok(SkillView::Forked { page }) = window.open_skill(SESSION, CALL, None) else {
        panic!("{:?}", window.open_skill(SESSION, CALL, None))
    };
    assert_eq!(page.session, format!("agent:{FORK}"));
}

#[test]
fn once_its_result_is_read_the_result_names_the_same_fork() {
    let dir = tempfile::tempdir().unwrap();
    let window = running(dir.path(), true);
    let Ok(SkillView::Forked { page }) = window.open_skill(SESSION, CALL, None) else {
        panic!("{:?}", window.open_skill(SESSION, CALL, None))
    };
    assert_eq!(page.session, format!("agent:{FORK}"));
}

#[test]
fn a_running_skill_with_no_fork_shows_its_turn() {
    let dir = tempfile::tempdir().unwrap();
    let window = running(dir.path(), false);
    let agents = dir
        .path()
        .join("claude/projects/E--p")
        .join(SESSION)
        .join("subagents");
    fs::remove_dir_all(&agents).unwrap();
    assert!(matches!(
        window.open_skill(SESSION, CALL, None),
        Ok(SkillView::Turn(_))
    ));
}

/// Item 238: a skill's job says whether it forked once its result is read, so the active agents
/// pane lists forks and not skills run in the session; before the result it says nothing.
#[test]
fn a_skill_job_says_whether_it_forked_once_its_result_is_read() {
    let forked = |window: &Window| {
        let facts = window.facts(SESSION).unwrap();
        facts.jobs.iter().find(|j| j.id == CALL).map(|j| j.forked)
    };
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(forked(&running(dir.path(), false)), Some(None));
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(forked(&running(dir.path(), true)), Some(Some(true)));
}

/// Item 238: how long an ended agent keeps its tab, 10 to 30 minutes, kept across a restart.
#[test]
fn the_minutes_an_ended_agent_keeps_its_tab_are_kept_within_their_range() {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(tmp.path().join("claude/projects")).unwrap();
    let root = ClaudeRoot::at(tmp.path().join("claude"));
    let dir = tmp.path().join("Hive");
    let mut state = State::open(root.clone(), &dir);
    assert_eq!(state.settings().agents_recent, None);
    assert!(state.set_agents_recent(Some(9)).is_err());
    assert!(state.set_agents_recent(Some(31)).is_err());
    assert_eq!(state.settings().agents_recent, None);
    assert_eq!(
        state.set_agents_recent(Some(25)).unwrap().agents_recent,
        Some(25)
    );
    assert_eq!(
        State::open(root.clone(), &dir).settings().agents_recent,
        Some(25)
    );
    assert_eq!(state.set_agents_recent(None).unwrap().agents_recent, None);
}
