//! Phase 7b.22 in core: each test names the item it pins.

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::live::Live;
use hive_core::overview::Overview;
use hive_core::state::State;

struct Root {
    tmp: tempfile::TempDir,
}

const KEY: &str = "E:\\p";
const OTHER: &str = "E:\\q";
const ONE: &str = "11111111-1111-4111-8111-111111111111";
const TWO: &str = "22222222-2222-4222-8222-222222222222";

impl Root {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("claude").join("projects")).unwrap();
        fs::create_dir_all(tmp.path().join("Hive")).unwrap();
        let root = Self { tmp };
        root.session("E--p", "E:\\\\p", ONE);
        root.session("E--q", "E:\\\\q", TWO);
        root
    }

    fn session(&self, folder: &str, cwd_json: &str, id: &str) {
        let project = self.tmp.path().join("claude/projects").join(folder);
        fs::create_dir_all(&project).unwrap();
        let line = format!(
            "{{\"type\":\"user\",\"uuid\":\"u\",\"parentUuid\":null,\"isSidechain\":false,\"cwd\":\"{cwd_json}\",\"message\":{{\"role\":\"user\",\"content\":\"hello\"}}}}\n"
        );
        fs::write(project.join(format!("{id}.jsonl")), line).unwrap();
    }

    fn open(&self) -> State {
        let mut state = State::open(
            ClaudeRoot::at(self.tmp.path().join("claude")),
            &self.tmp.path().join("Hive"),
        );
        state.set_live(Live::Listed(Vec::new()));
        state
    }

    /// Both projects' only sessions go, as the shell's move to the Recycle Bin leaves them.
    fn delete_all(&self, state: &mut State) -> Overview {
        fs::remove_file(
            self.tmp
                .path()
                .join(format!("claude/projects/E--p/{ONE}.jsonl")),
        )
        .unwrap();
        fs::remove_file(
            self.tmp
                .path()
                .join(format!("claude/projects/E--q/{TWO}.jsonl")),
        )
        .unwrap();
        state.sessions_moved(OTHER, &[TWO.to_owned()]);
        state.sessions_moved(KEY, &[ONE.to_owned()])
    }
}

fn tile_keys(overview: &Overview) -> Vec<&str> {
    overview.tiles.iter().map(|t| t.key.as_str()).collect()
}

/// Item 219: a project never touched goes with its last session, as before.
#[test]
fn an_untouched_project_goes_with_its_last_session() {
    let r = Root::new();
    let mut state = r.open();
    let overview = r.delete_all(&mut state);
    assert!(
        tile_keys(&overview).is_empty(),
        "{:?}",
        tile_keys(&overview)
    );
}

/// Item 219: a name the user gave keeps the tile, empty, at its cell, with its path for New session.
#[test]
fn a_named_project_keeps_its_tile_with_no_sessions() {
    let r = Root::new();
    let mut state = r.open();
    let before = state.set_alias(KEY, Some("Mine")).unwrap();
    let cell = before.tiles.iter().find(|t| t.key == KEY).unwrap().cell;
    let overview = r.delete_all(&mut state);
    assert_eq!(tile_keys(&overview), [KEY], "the untouched one goes");
    let tile = &overview.tiles[0];
    assert_eq!(tile.name, "Mine");
    assert_eq!(tile.path.as_deref(), Some(KEY));
    assert_eq!(tile.cell, cell);
    assert!(tile.sessions.is_empty());
    drop(state);
    let again = r.open();
    assert_eq!(tile_keys(&again.overview()), [KEY], "kept across a restart");
}

/// Item 219: each other way of touching a project keeps it too.
#[test]
fn a_pin_a_group_a_sub_project_or_notes_keep_a_tile() {
    for how in ["pin", "group", "parent", "child", "notes", "region"] {
        let r = Root::new();
        let mut state = r.open();
        match how {
            "pin" => {
                state.set_pinned(KEY, true);
            }
            "group" => {
                let groups = state.create_group("Work").unwrap().groups;
                state.set_group(KEY, Some(&groups[0].id)).unwrap();
            }
            "parent" => {
                state.set_parent(KEY, Some(OTHER)).unwrap();
            }
            "child" => {
                state.set_parent(OTHER, Some(KEY)).unwrap();
            }
            "notes" => {
                state.set_notes(KEY, "Where it stands.".into(), "").unwrap();
            }
            "region" => {
                let cell = state
                    .overview()
                    .tiles
                    .iter()
                    .find(|t| t.key == KEY)
                    .unwrap()
                    .cell;
                state.create_region("Area", &[cell]).unwrap();
            }
            _ => unreachable!(),
        }
        let overview = r.delete_all(&mut state);
        let keys = tile_keys(&overview);
        assert!(keys.contains(&KEY), "{how}: {keys:?}");
    }
}

/// Item 219: a kept tile goes once the last thing that kept it does.
#[test]
fn an_empty_tile_goes_when_its_name_is_taken_away() {
    let r = Root::new();
    let mut state = r.open();
    state.set_alias(KEY, Some("Mine")).unwrap();
    r.delete_all(&mut state);
    let overview = state.set_alias(KEY, None).unwrap();
    assert!(
        tile_keys(&overview).is_empty(),
        "{:?}",
        tile_keys(&overview)
    );
}

/// Item 219: a session that comes back lands in the kept project, not beside it.
#[test]
fn a_new_session_joins_the_kept_tile() {
    let r = Root::new();
    let mut state = r.open();
    state.set_alias(KEY, Some("Mine")).unwrap();
    r.delete_all(&mut state);
    r.session("E--p", "E:\\\\p", TWO);
    let overview = state.rescan().unwrap();
    let mine: Vec<_> = overview.tiles.iter().filter(|t| t.key == KEY).collect();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].sessions.len(), 1);
}

fn base(kind: &str, uuid: &str, parent: Option<&str>) -> serde_json::Value {
    serde_json::json!({"type": kind, "uuid": uuid, "parentUuid": parent, "isSidechain": false,
           "timestamp": "2026-11-02T10:00:00.000Z", "cwd": "E:/r", "sessionId": "s1"})
}

fn with(mut v: serde_json::Value, more: serde_json::Value) -> serde_json::Value {
    for (k, x) in more.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

/// A session holding one review's report.
fn reviewed() -> (tempfile::TempDir, hive_core::state::Window) {
    use serde_json::json;
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("claude/projects/E--r");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    let finding = json!({"file": "src/deep.rs", "line": 3, "short_summary": "Quincunx in the head",
        "category": "correctness", "verdict": "CONFIRMED"});
    let input = json!({"level": "high", "findings": [finding]});
    let lines = [
        with(
            base("user", "p1", None),
            json!({"message": {"role": "user", "content": "go"}}),
        ),
        with(
            base("assistant", "a1", Some("p1")),
            json!({"message": {"id": "m1", "role": "assistant", "content": [
                {"type": "tool_use", "id": "t1", "name": "ReportFindings", "input": input}]}}),
        ),
        with(
            base("user", "r1", Some("a1")),
            json!({"message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1",
                       "content": "1 findings reported."}]},
                   "sourceToolAssistantUUID": "a1",
                   "toolUseResult": {"count": 1, "level": "high", "findings": [finding]}}),
        ),
    ];
    let text: Vec<String> = lines.iter().map(serde_json::Value::to_string).collect();
    fs::write(project.join("s1.jsonl"), text.join("\n") + "\n").unwrap();
    let state = State::open(
        ClaudeRoot::at(tmp.path().join("claude")),
        &tmp.path().join("Hive"),
    );
    let window = hive_core::state::Window::new(state);
    let (_, shared) = window.open_session("s1").unwrap();
    hive_core::state::read_history(&shared).unwrap();
    (tmp, window)
}

/// Item 227: a report's row is searched by what it shows, and only that.
#[test]
fn a_reports_search_text_is_what_its_row_shows() {
    let (_tmp, window) = reviewed();
    let found = |q: &str| !window.search("s1", q).unwrap().hits.is_empty();
    for shown in [
        "Review",
        "1 finding · high",
        "correctness",
        "CONFIRMED",
        "src/deep.rs:3",
        "Quincunx",
    ] {
        assert!(found(shown), "shown, so found: {shown}");
    }
    for hidden in ["ReportFindings", "findings reported"] {
        assert!(!found(hidden), "not shown, so not found: {hidden}");
    }
}

/// The bodies of the items a transcript of these user lines reads as, each line
/// `(uuid, parent, content)` with content a string or a list of blocks.
fn bodies_of(lines: &[(&str, Option<&str>, serde_json::Value)]) -> Vec<serde_json::Value> {
    let tmp = tempfile::tempdir().unwrap();
    let text: String = lines
        .iter()
        .map(|(uuid, parent, content)| {
            let mut l = base("user", uuid, *parent);
            l["message"] = serde_json::json!({"role": "user", "content": content});
            l.to_string() + "\n"
        })
        .collect();
    let path = tmp.path().join("s.jsonl");
    fs::write(&path, text).unwrap();
    let open = hive_core::transcript::open::OpenTranscript::open(&path).unwrap();
    open.model()
        .items()
        .into_iter()
        .map(|item| serde_json::to_value(&item.body).unwrap())
        .collect()
}

/// Item 223: a `!` command's output joins its row through an injected line between them.
#[test]
fn a_bang_commands_output_joins_it_past_an_injected_line() {
    use serde_json::json;
    let bodies = bodies_of(&[
        ("b1", None, json!("<bash-input>ls</bash-input>")),
        (
            "x1",
            Some("b1"),
            json!("<system-reminder>injected</system-reminder>"),
        ),
        (
            "b2",
            Some("x1"),
            json!("<bash-stdout>a.txt</bash-stdout><bash-stderr></bash-stderr>"),
        ),
    ]);
    assert_eq!(bodies.len(), 1, "{bodies:?}");
    assert_eq!(bodies[0]["kind"], "command");
    assert_eq!(bodies[0]["args"], "ls");
    assert_eq!(bodies[0]["output"]["text"], "a.txt");
}

/// Item 223: output with no command above it stays on its own, as before.
#[test]
fn output_with_no_command_above_it_is_not_filed_under_another_row() {
    use serde_json::json;
    let bodies = bodies_of(&[
        ("p1", None, json!("hello")),
        ("b2", Some("p1"), json!("<bash-stdout>a.txt</bash-stdout>")),
    ]);
    assert_eq!(bodies[0]["kind"], "prompt");
    assert_eq!(bodies[0]["text"], "hello");
}

/// Item 224: a `<bash-input>` block after the user's text is shown as the command, in the prompt.
#[test]
fn a_bash_input_block_after_text_reads_as_its_command_in_the_prompt() {
    use serde_json::json;
    let bodies = bodies_of(&[(
        "p1",
        None,
        json!([{"type": "text", "text": "look"}, {"type": "text", "text": "<bash-input>ls</bash-input>"}]),
    )]);
    assert_eq!(bodies.len(), 1, "{bodies:?}");
    assert_eq!(bodies[0]["kind"], "prompt");
    assert_eq!(bodies[0]["text"], "look\n! ls");
}

/// Item 224: beside an image it stays a prompt, so the image is kept.
#[test]
fn a_bash_input_block_beside_an_image_keeps_the_image() {
    use serde_json::json;
    let image = json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AAAA"}});
    let bodies = bodies_of(&[(
        "p1",
        None,
        json!([image, {"type": "text", "text": "<bash-input>ls</bash-input>"}]),
    )]);
    assert_eq!(bodies.len(), 1, "{bodies:?}");
    assert_eq!(bodies[0]["kind"], "prompt");
    assert_eq!(bodies[0]["text"], "! ls");
    assert_eq!(bodies[0]["attachments"].as_array().map(Vec::len), Some(1));
}

/// Item 224: a prompt that only mentions the tag keeps the user's words.
#[test]
fn a_prompt_mentioning_the_tag_keeps_its_words() {
    use serde_json::json;
    let said = "what does <bash-input>ls</bash-input> mean";
    let bodies = bodies_of(&[("p1", None, json!(said))]);
    assert_eq!(bodies[0]["text"], said);
}

/// Item 221: a skill a subagent ran is read from the subagent's transcript. 253 Skill calls ran in
/// the user's subagents (2026-11-05), every one inline (`commandName`, no fork), so its turn is in
/// that transcript.
#[test]
fn a_skill_a_subagent_ran_opens_from_the_subagents_transcript() {
    use serde_json::json;
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("claude/projects/E--r");
    let agents = project.join("s1/subagents");
    fs::create_dir_all(&agents).unwrap();
    fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    let write = |path: std::path::PathBuf, lines: &[serde_json::Value]| {
        let text: String = lines.iter().map(|l| l.to_string() + "\n").collect();
        fs::write(path, text).unwrap();
    };
    write(
        project.join("s1.jsonl"),
        &[
            with(
                base("user", "p1", None),
                json!({"message": {"role": "user", "content": "go"}}),
            ),
            with(
                base("assistant", "a1", Some("p1")),
                json!({"message": {"id": "m1", "role": "assistant", "content": [
                    {"type": "tool_use", "id": "t1", "name": "Agent", "input": {"description": "d", "prompt": "do it"}}]}}),
            ),
        ],
    );
    fs::write(agents.join("agent-abc.meta.json"), r#"{"toolUseId":"t1"}"#).unwrap();
    let side = |kind: &str, uuid: &str, parent: Option<&str>| {
        let mut l = base(kind, uuid, parent);
        l["isSidechain"] = json!(true);
        l["agentId"] = json!("abc");
        l
    };
    write(
        agents.join("agent-abc.jsonl"),
        &[
            with(
                side("user", "q1", None),
                json!({"message": {"role": "user", "content": "do it"}}),
            ),
            with(
                side("assistant", "q2", Some("q1")),
                json!({"message": {"id": "n1", "role": "assistant", "content": [
                    {"type": "tool_use", "id": "k1", "name": "Skill", "input": {"skill": "tidy"}}]}}),
            ),
            with(
                side("user", "q3", Some("q2")),
                json!({"message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "k1",
                        "content": "Launching skill: tidy"}]},
                       "toolUseResult": {"success": true, "commandName": "tidy"}}),
            ),
            with(
                side("assistant", "q4", Some("q3")),
                json!({"message": {"id": "n2", "role": "assistant", "content": [{"type": "text", "text": "Tidied."}]}}),
            ),
        ],
    );
    let state = State::open(
        ClaudeRoot::at(tmp.path().join("claude")),
        &tmp.path().join("Hive"),
    );
    let window = hive_core::state::Window::new(state);
    let page = window.open_agent("s1", "t1").unwrap();
    assert_eq!(page.session, "agent:abc");
    let Ok(hive_core::state::SkillView::Turn(turn)) = window.open_skill("agent:abc", "k1", None)
    else {
        panic!("{:?}", window.open_skill("agent:abc", "k1", None));
    };
    let text = serde_json::to_string(&turn.items).unwrap();
    assert!(text.contains("Tidied."), "{text}");
}

/// Item 214: a command output cut to its preview is searched whole, and a match past the cut says
/// which output holds it, so the UI can open it.
#[test]
fn a_cut_command_output_is_searched_whole() {
    use serde_json::json;
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("claude/projects/E--r");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    let long = format!(
        "early words {} zephyrine",
        "x".repeat(hive_core::render::PREVIEW_BYTES * 2)
    );
    let lines = [
        with(
            base("user", "b1", None),
            json!({"message": {"role": "user", "content": "<bash-input>ls</bash-input>"}}),
        ),
        with(
            base("user", "b2", Some("b1")),
            json!({"message": {"role": "user", "content": format!("<bash-stdout>{long}</bash-stdout><bash-stderr></bash-stderr>")}}),
        ),
    ];
    let text: String = lines.iter().map(|l| l.to_string() + "\n").collect();
    fs::write(project.join("s1.jsonl"), text).unwrap();
    let state = State::open(
        ClaudeRoot::at(tmp.path().join("claude")),
        &tmp.path().join("Hive"),
    );
    let window = hive_core::state::Window::new(state);
    let (_, shared) = window.open_session("s1").unwrap();
    hive_core::state::read_history(&shared).unwrap();
    let past = window.search("s1", "zephyrine").unwrap();
    assert_eq!(past.hits.len(), 1, "found past the cut");
    assert!(
        past.hits[0].whole.is_some(),
        "and says which output to open"
    );
    let early = window.search("s1", "early words").unwrap();
    assert_eq!(early.hits.len(), 1);
    assert!(
        early.hits[0].whole.is_none(),
        "a match the row shows needs nothing opened"
    );
}

/// Item 220: the file pane writes only in the folder of a project Hive lists; the UI cannot name
/// another.
#[test]
fn the_file_pane_writes_only_in_a_listed_projects_folder() {
    use serde_json::json;
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("work");
    let other = tmp.path().join("other");
    fs::create_dir_all(&work).unwrap();
    fs::create_dir_all(&other).unwrap();
    let cwd = work.to_string_lossy().into_owned();
    let folder = hive_core::index::encode(&cwd);
    let project = tmp.path().join("claude/projects").join(&folder);
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    let mut line = base("user", "u1", None);
    line["cwd"] = json!(cwd);
    line["message"] = json!({"role": "user", "content": "hi"});
    fs::write(project.join("s1.jsonl"), line.to_string() + "\n").unwrap();
    let state = State::open(
        ClaudeRoot::at(tmp.path().join("claude")),
        &tmp.path().join("Hive"),
    );
    let writable = state.writable(&cwd).expect("a listed project's folder");
    writable.make_folder("", "made").unwrap();
    assert!(work.join("made").is_dir());
    let refused = state
        .writable(&other.to_string_lossy())
        .err()
        .expect("not a project's folder");
    assert!(refused.contains("not the folder of a project"), "{refused}");
}

/// Item 211: the spend limits are kept in the settings, each optional, and a nonsense one refused.
#[test]
fn the_spend_limits_are_kept_and_checked() {
    use hive_core::settings::{SPEND_LIMIT_MAX, SpendLimits};
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(tmp.path().join("claude/projects")).unwrap();
    fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    let open = || {
        State::open(
            ClaudeRoot::at(tmp.path().join("claude")),
            &tmp.path().join("Hive"),
        )
    };
    let mut state = open();
    assert_eq!(state.settings().spend_limits, SpendLimits::default());
    let limits = SpendLimits {
        day: Some(5_000_000),
        week: None,
        month: Some(100_000_000),
    };
    assert_eq!(state.set_spend_limits(limits).unwrap().spend_limits, limits);
    for bad in [0, SPEND_LIMIT_MAX + 1] {
        assert!(
            state
                .set_spend_limits(SpendLimits {
                    week: Some(bad),
                    ..limits
                })
                .is_err(),
            "{bad}"
        );
    }
    drop(state);
    assert_eq!(
        open().settings().spend_limits,
        limits,
        "kept across a restart"
    );
}
