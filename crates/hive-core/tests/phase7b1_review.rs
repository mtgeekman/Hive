//! Phase 7b.1 review findings on core's reads: a subagent's transcript opened again after it grew
//! (RV3), or after it was written again (re-review RR6).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use hive_core::claude_paths::ClaudeRoot;
use hive_core::state::{State, Window};
use serde_json::Value;

/// A Claude root holding p16's session (2.1.305) and its subagent; the session's id, the call
/// that started the subagent, and the subagent's transcript.
fn p16(dir: &Path) -> (String, String, PathBuf) {
    let from = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/cli-2.1.305/transcripts/p16-subagent");
    let project = dir.join("claude/projects/E--Development-Hive-sandbox");
    let mut session = String::new();
    let mut agent = PathBuf::new();
    let mut call = String::new();
    for entry in fs::read_dir(&from).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            fs::create_dir_all(&project).unwrap();
            fs::copy(&path, project.join(path.file_name().unwrap())).unwrap();
            session = path.file_stem().unwrap().to_string_lossy().into_owned();
            continue;
        }
        let agents = project.join(path.file_name().unwrap()).join("subagents");
        fs::create_dir_all(&agents).unwrap();
        for file in fs::read_dir(path.join("subagents")).unwrap() {
            let file = file.unwrap().path();
            let to = agents.join(file.file_name().unwrap());
            fs::copy(&file, &to).unwrap();
            let name = to.to_string_lossy().into_owned();
            if name.ends_with(".meta.json") {
                let meta: Value = serde_json::from_slice(&fs::read(&to).unwrap()).unwrap();
                call = meta["toolUseId"].as_str().unwrap().to_owned();
            } else if name.ends_with(".jsonl") {
                agent = to;
            }
        }
    }
    (session, call, agent)
}

/// RV3: the subagent went on after its sheet first opened it (the sheet was closed, so nothing
/// followed it). Opening it again shows what it wrote since, though it no longer runs.
#[test]
fn rv3_a_subagent_opened_again_shows_what_it_wrote_since() {
    let dir = tempfile::tempdir().unwrap();
    let (session, call, agent) = p16(dir.path());
    let window = Window::new(State::open(
        ClaudeRoot::at(dir.path().join("claude")),
        &dir.path().join("Hive"),
    ));
    let first = window.open_agent(&session, &call).unwrap();
    // A last reply, as the CLI appends one: the same shape, a new id.
    let text = fs::read_to_string(&agent).unwrap();
    let last: Value = text
        .lines()
        .rev()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .find(|l| l["type"] == "assistant")
        .unwrap();
    let mut more = last.clone();
    more["uuid"] = "rv3-reply".into();
    more["parentUuid"] = last["uuid"].clone();
    more["message"]["id"] = "msg_rv3".into();
    more["message"]["content"] =
        serde_json::json!([{"type": "text", "text": "And one more thing."}]);
    let mut file = fs::OpenOptions::new().append(true).open(&agent).unwrap();
    writeln!(file, "{more}").unwrap();
    drop(file);

    let again = window.open_agent(&session, &call).unwrap();
    assert_eq!(again.items.len(), first.items.len() + 1);
    assert!(format!("{:?}", again.items.last().unwrap()).contains("And one more thing."));
}

/// RR6: a transcript found rewritten is opened again from its tail; read whole before it is
/// handed back, as every open is, so no page says there is more.
#[test]
fn rr6_a_subagent_written_again_is_read_whole() {
    let dir = tempfile::tempdir().unwrap();
    let (session, call, agent) = p16(dir.path());
    let window = Window::new(State::open(
        ClaudeRoot::at(dir.path().join("claude")),
        &dir.path().join("Hive"),
    ));
    window.open_agent(&session, &call).unwrap();
    // Written again with more messages than an open's tail holds (50).
    let lines: Vec<Value> = fs::read_to_string(&agent)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let prompt = lines.iter().find(|l| l["type"] == "user").unwrap().clone();
    let reply = lines
        .iter()
        .find(|l| l["type"] == "assistant")
        .unwrap()
        .clone();
    let mut text = String::new();
    let mut parent = Value::Null;
    for i in 0..80 {
        let mut p = prompt.clone();
        p["uuid"] = format!("rr6-p{i}").into();
        p["parentUuid"] = parent.clone();
        p["message"]["content"] = format!("Question {i}").into();
        let mut r = reply.clone();
        r["uuid"] = format!("rr6-r{i}").into();
        r["parentUuid"] = p["uuid"].clone();
        r["message"]["id"] = format!("msg_rr6_{i}").into();
        parent = r["uuid"].clone();
        text.push_str(&format!("{p}\n{r}\n"));
    }
    fs::write(&agent, text).unwrap();

    let page = window.open_agent(&session, &call).unwrap();
    assert!(page.complete && !page.more, "read whole");
    assert_eq!(page.items.len(), 160);
}
