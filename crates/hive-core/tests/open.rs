//! Opening a transcript tail first, reading its history and what the CLI appends, and fetching
//! a whole payload back from disk.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use hive_core::render::{Change, Item, ItemBody, PREVIEW_BYTES, ReplyBlock};
use hive_core::transcript::open::{OpenTranscript, Payload};
use serde_json::{Value, json};

fn line(value: Value) -> String {
    let mut text = serde_json::to_string(&value).unwrap();
    text.push('\n');
    text
}

fn envelope(kind: &str, uuid: &str, parent: Option<&str>) -> Value {
    json!({"type": kind, "uuid": uuid, "parentUuid": parent, "isSidechain": false,
           "timestamp": "2026-10-18T10:00:00.000Z", "sessionId": "s"})
}

/// A turn: a prompt, a reply calling a tool, its result, and a closing reply.
fn turn(n: usize, parent: Option<&str>, output: &str) -> (String, String) {
    let p = format!("p{n}");
    let a = format!("a{n}");
    let r = format!("r{n}");
    let b = format!("b{n}");
    let mut text = String::new();
    let mut prompt = envelope("user", &p, parent);
    prompt["message"] = json!({"role": "user", "content": format!("prompt {n}")});
    text += &line(prompt);
    let mut call = envelope("assistant", &a, Some(&p));
    call["message"] = json!({"id": format!("m{n}"), "role": "assistant", "content": [
        {"type": "tool_use", "id": format!("t{n}"), "name": "Bash", "input": {"command": format!("echo {n}")}}
    ]});
    text += &line(call);
    let mut result = envelope("user", &r, Some(&a));
    result["message"] = json!({"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": format!("t{n}"), "content": output}
    ]});
    result["sourceToolAssistantUUID"] = json!(a);
    text += &line(result);
    let mut close = envelope("assistant", &b, Some(&r));
    close["message"] = json!({"id": format!("n{n}"), "role": "assistant", "content": [
        {"type": "text", "text": format!("done {n}")}
    ]});
    text += &line(close);
    (text, b)
}

/// A transcript of `turns` turns; returns its text.
fn transcript(turns: usize) -> String {
    let mut text = String::new();
    let mut parent: Option<String> = None;
    for n in 0..turns {
        let (lines, last) = turn(n, parent.as_deref(), &format!("output {n}"));
        text += &lines;
        parent = Some(last);
    }
    text
}

fn write(dir: &Path, text: &str) -> PathBuf {
    let path = dir.join("s.jsonl");
    fs::write(&path, text).unwrap();
    path
}

#[derive(Default)]
struct Ui(HashMap<String, Item>);

impl Ui {
    fn from(items: Vec<Item>) -> Self {
        Self(items.into_iter().map(|i| (i.id.clone(), i)).collect())
    }

    fn apply(&mut self, changes: Vec<Change>) {
        for change in changes {
            match change {
                Change::Upsert { item } => {
                    self.0.insert(item.id.clone(), item);
                }
                Change::Remove { id } => {
                    self.0.remove(&id);
                }
            }
        }
    }

    fn list(&self) -> Vec<Item> {
        let mut items: Vec<Item> = self.0.values().cloned().collect();
        items.sort_by_key(|i| i.pos);
        items
    }
}

fn full(path: &Path) -> Vec<Item> {
    OpenTranscript::open_with(path, 1 << 20, usize::MAX, u64::MAX)
        .unwrap()
        .model()
        .items()
}

#[test]
fn a_cold_open_reads_only_the_tail() {
    let tmp = tempfile::tempdir().unwrap();
    let path = write(tmp.path(), &transcript(40));
    let open = OpenTranscript::open_with(&path, 512, 6, u64::MAX).unwrap();
    let messages = open.model().messages();
    assert!(
        (6..20).contains(&messages),
        "{messages} messages after the tail"
    );
    assert!(!open.history_done());
    let all = full(&path);
    let tail = open.model().items();
    assert_eq!(
        tail[..],
        all[all.len() - tail.len()..],
        "the tail is the end of the session"
    );
}

#[test]
fn the_tail_stops_at_its_byte_cap() {
    let tmp = tempfile::tempdir().unwrap();
    let path = write(tmp.path(), &transcript(40));
    let open = OpenTranscript::open_with(&path, 512, usize::MAX, 1024).unwrap();
    assert!(open.model().messages() < 20);
    assert!(!open.history_done());
}

#[test]
fn history_read_to_the_start_equals_a_full_read() {
    let tmp = tempfile::tempdir().unwrap();
    let path = write(tmp.path(), &transcript(40));
    let mut open = OpenTranscript::open_with(&path, 512, 6, u64::MAX).unwrap();
    let mut ui = Ui::from(open.model().items());
    let mut steps = 0;
    while !open.history_done() {
        ui.apply(open.read_history().unwrap());
        steps += 1;
        assert!(steps < 1000);
    }
    assert!(open.read_history().unwrap().is_empty());
    assert_eq!(ui.list(), full(&path));
    assert_eq!(open.model().items(), full(&path));
}

#[test]
fn appended_lines_are_read_once_complete() {
    let tmp = tempfile::tempdir().unwrap();
    let path = write(tmp.path(), &transcript(3));
    let mut open = OpenTranscript::open(&path).unwrap();
    let mut ui = Ui::from(open.model().items());
    assert!(open.read_growth().unwrap().is_empty());
    let (more, _) = turn(3, Some("b2"), "output 3");
    let (whole, partial) = more.split_at(more.len() - 10);
    let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
    f.write_all(whole.as_bytes()).unwrap();
    ui.apply(open.read_growth().unwrap());
    let ids: Vec<String> = ui.list().into_iter().map(|i| i.id).collect();
    assert!(ids.contains(&"reply:m3".to_owned()));
    assert!(
        !ids.contains(&"reply:n3".to_owned()),
        "a partial line waits"
    );
    f.write_all(partial.as_bytes()).unwrap();
    ui.apply(open.read_growth().unwrap());
    assert_eq!(ui.list(), full(&path));
    assert_eq!(open.rebuilds(), 0);
}

#[test]
fn a_rewritten_file_is_read_again_from_scratch() {
    let tmp = tempfile::tempdir().unwrap();
    let path = write(tmp.path(), &transcript(5));
    let mut open = OpenTranscript::open(&path).unwrap();
    let mut ui = Ui::from(open.model().items());
    let mut other = envelope("user", "z1", None);
    other["message"] = json!({"role": "user", "content": "a different session"});
    fs::write(&path, line(other)).unwrap();
    ui.apply(open.read_growth().unwrap());
    assert_eq!(open.rebuilds(), 1);
    let items = ui.list();
    assert_eq!(items.len(), 1);
    assert!(matches!(items[0].body, ItemBody::Prompt(ref p) if p.text == "a different session"));
}

#[test]
fn payloads_come_back_whole() {
    let tmp = tempfile::tempdir().unwrap();
    let big = "x".repeat(PREVIEW_BYTES * 3);
    let (mut text, _) = turn(0, None, &big);
    let mut image = envelope("user", "i1", Some("b0"));
    image["message"] = json!({"role": "user", "content": [
        {"type": "text", "text": "see"},
        {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "iVBORw0KGgo="}}
    ]});
    text += &line(image);
    let path = write(tmp.path(), &text);
    let open = OpenTranscript::open(&path).unwrap();
    let items = open.model().items();
    let ItemBody::Reply(reply) = &items[1].body else {
        panic!("{:?}", items[1])
    };
    let ReplyBlock::Tool(call) = &reply.blocks[0] else {
        panic!()
    };
    let result = call.result.as_ref().unwrap();
    assert_eq!(result.text.text.len(), PREVIEW_BYTES);
    assert_eq!(
        open.payload(result.text.source).unwrap(),
        Payload::Text { text: big }
    );
    assert_eq!(
        open.payload(call.input.source).unwrap(),
        Payload::Text {
            text: "{\"command\":\"echo 0\"}".into()
        }
    );
    let ItemBody::Prompt(prompt) = &items[3].body else {
        panic!("{:?}", items[3])
    };
    assert_eq!(
        open.payload(prompt.attachments[0].source).unwrap(),
        Payload::Data {
            media_type: Some("image/png".into()),
            base64: "iVBORw0KGgo=".into()
        }
    );
    let mut wrong = result.text.source;
    wrong.offset += 1;
    assert!(
        open.payload(wrong).is_err(),
        "a reference to the middle of a line"
    );
    let mut missing = result.text.source;
    missing.block = 9;
    assert!(open.payload(missing).is_err());
}

/// Found by the no-write check: a slash command's output written as a `system` line had a
/// payload reference that `payload` refused, and output in a user line came back with its
/// tags while the preview showed it without.
#[test]
fn command_output_payloads_match_their_preview() {
    let tmp = tempfile::tempdir().unwrap();
    let mut command = envelope("user", "c1", None);
    command["message"] = json!({"role": "user", "content": "<command-name>/model</command-name>"});
    let mut from_user = envelope("user", "o1", Some("c1"));
    from_user["message"] = json!({"role": "user", "content": "<local-command-stdout>Set model</local-command-stdout>"});
    let mut command2 = envelope("user", "c2", Some("o1"));
    command2["message"] = json!({"role": "user", "content": "<command-name>/cost</command-name>"});
    let mut from_system = envelope("system", "o2", Some("c2"));
    from_system["subtype"] = json!("local_command");
    from_system["content"] = json!("<local-command-stdout>Total: $1</local-command-stdout>");
    let text = [command, from_user, command2, from_system]
        .map(line)
        .concat();
    let path = write(tmp.path(), &text);
    let open = OpenTranscript::open(&path).unwrap();
    let outputs: Vec<_> = open
        .model()
        .items()
        .into_iter()
        .filter_map(|item| match item.body {
            ItemBody::Command(c) => c.output,
            _ => None,
        })
        .collect();
    assert_eq!(outputs.len(), 2);
    for output in outputs {
        assert_eq!(
            open.payload(output.source).unwrap(),
            Payload::Text {
                text: output.text.clone()
            },
            "{output:?}"
        );
    }
}
