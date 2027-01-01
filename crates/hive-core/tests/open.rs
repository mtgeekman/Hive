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

/// Item 146: a `!` command, from a real 2.1.316 session's two lines, is one row with its output
/// read back and is none of the user's messages.
#[test]
fn a_bang_command_is_one_row_and_not_a_message() {
    let tmp = tempfile::tempdir().unwrap();
    let user = |uuid: &str, parent: Option<&str>, content: &str| {
        let mut l = envelope("user", uuid, parent);
        l["message"] = json!({"role": "user", "content": content});
        line(l)
    };
    let text = [
        user("b1", None, "<bash-input>git push -u origin main</bash-input>"),
        user(
            "b2",
            Some("b1"),
            "<bash-stdout>To https://gitlab.example/x.git\n   a2900b5..fdd6cd1  main -&gt; main</bash-stdout><bash-stderr></bash-stderr>",
        ),
        user("b3", Some("b2"), "<bash-input>false > x</bash-input>"),
        user(
            "b4",
            Some("b3"),
            "<bash-stdout></bash-stdout><bash-stderr>a &lt;b&gt; &amp;gt;</bash-stderr><bash-exit-code>1</bash-exit-code>",
        ),
        user("b5", Some("b4"), "<bash-input>true</bash-input>"),
        user(
            "b6",
            Some("b5"),
            "<bash-stdout>fine</bash-stdout><bash-stderr></bash-stderr><bash-exit-code>0</bash-exit-code>",
        ),
    ]
    .concat();
    let path = write(tmp.path(), &text);
    let open = OpenTranscript::open(&path).unwrap();
    let bodies: Vec<serde_json::Value> = open
        .model()
        .items()
        .into_iter()
        .map(|item| serde_json::to_value(&item.body).unwrap())
        .collect();
    assert_eq!(bodies.len(), 3, "{bodies:?}");
    assert_eq!(bodies[0]["kind"], "command");
    assert_eq!(bodies[0]["name"], "!");
    assert_eq!(bodies[0]["args"], "git push -u origin main");
    assert_eq!(
        bodies[0]["output"]["text"],
        "To https://gitlab.example/x.git\n   a2900b5..fdd6cd1  main -> main"
    );
    assert!(bodies[0]["errors"].is_null());
    assert!(bodies[1]["output"].is_null());
    assert_eq!(bodies[1]["args"], "false > x");
    assert_eq!(bodies[1]["errors"]["text"], "Exit code 1\na <b> &gt;");
    assert_eq!(bodies[2]["output"]["text"], "fine");
    assert!(
        bodies[2]["errors"].is_null(),
        "an exit code of 0 is not said"
    );
    assert!(open.model().user_messages().is_empty());
    // The whole payload reads as the row does, without its tags.
    let items = open.model().items();
    let ItemBody::Command(first) = &items[0].body else {
        panic!("not a command");
    };
    let output = first.output.clone().unwrap();
    assert_eq!(
        open.payload(output.source).unwrap(),
        Payload::Text { text: output.text }
    );
}

/// Review 1, 3, 5, 6: the lines as the CLI's own writer makes them (2.1.316's source): the input
/// raw; stdout and stderr escaped, but a persisted output's stdout not; each block's first line
/// keeping its indent; and stdout and stderr each with a whole of its own.
#[test]
fn a_bang_commands_lines_read_as_the_cli_writes_them() {
    let tmp = tempfile::tempdir().unwrap();
    let user = |uuid: &str, parent: Option<&str>, content: &str| {
        let mut l = envelope("user", uuid, parent);
        l["message"] = json!({"role": "user", "content": content});
        line(l)
    };
    let text = [
        user("a1", None, "<bash-input>grep '&gt;' page.html</bash-input>"),
        user("a2", Some("a1"), "<bash-stdout> M a.rs\n M b.rs\n</bash-stdout><bash-stderr></bash-stderr>"),
        user("c1", Some("a2"), "<bash-input>true</bash-input>"),
        user("c2", Some("c1"), "<bash-stdout>   \n</bash-stdout><bash-stderr>\t</bash-stderr>"),
        user("b1", Some("c2"), "<bash-input>grep '</bash-input>' x</bash-input>"),
        user(
            "b2",
            Some("b1"),
            "<bash-stdout><persisted-output>\nOutput too large, saved.\nPreview: a &lt; b </bash-stdout> c\n</persisted-output></bash-stdout><bash-stderr>warned</bash-stderr>",
        ),
    ]
    .concat();
    let path = write(tmp.path(), &text);
    let open = OpenTranscript::open(&path).unwrap();
    let items = open.model().items();
    assert_eq!(items.len(), 3, "{items:?}");
    let command = |at: usize| match &items[at].body {
        ItemBody::Command(c) => c.clone(),
        other => panic!("not a command: {other:?}"),
    };
    let (first, blank, second) = (command(0), command(1), command(2));
    assert!(
        blank.output.is_none() && blank.errors.is_none(),
        "{blank:?}"
    );
    assert_eq!(
        first.args, "grep '&gt;' page.html",
        "the input is not escaped"
    );
    assert_eq!(
        first.output.unwrap().text,
        " M a.rs\n M b.rs",
        "its indent stays"
    );
    assert_eq!(second.args, "grep '</bash-input>' x");
    let output = second.output.unwrap();
    assert_eq!(
        output.text, "Output too large, saved.\nPreview: a &lt; b </bash-stdout> c",
        "a persisted output is not unescaped, and its wrapper goes"
    );
    let errors = second.errors.unwrap();
    assert_eq!(errors.text, "warned");
    assert_eq!(
        open.payload(output.source).unwrap(),
        Payload::Text { text: output.text },
        "stdout's whole is stdout"
    );
    assert_eq!(
        open.payload(errors.source).unwrap(),
        Payload::Text { text: errors.text },
        "stderr's whole is stderr"
    );
}

/// Item 146: a prompt that holds such a tag with words beside it, or an open one, stays a prompt.
#[test]
fn a_prompt_mentioning_a_bang_tag_stays_a_prompt() {
    for typed in [
        "<bash-input>ls</bash-input> what does this do?",
        "what is <bash-input>ls</bash-input>",
        "<bash-input>never closed",
        "<bash-stdout>x</bash-stdout> why did this print?",
        "<bash-stdout>never closed",
        "<bash-stdout>x</bash-stdout><other>y</other>",
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let mut l = envelope("user", "p1", None);
        l["message"] = json!({"role": "user", "content": typed});
        let path = write(tmp.path(), &line(l));
        let open = OpenTranscript::open(&path).unwrap();
        let items = open.model().items();
        assert_eq!(items.len(), 1, "{typed}");
        assert!(matches!(items[0].body, ItemBody::Prompt(_)), "{typed}");
    }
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

/// Skimming a history, whose changes nobody takes, leaves the same rows as reading it (7b.55),
/// and a line read after it still says what changed.
#[test]
fn a_skimmed_history_leaves_the_rows_a_read_one_does() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/cli-2.1.358/transcripts");
    let mut compared = 0;
    let probes = std::fs::read_dir(path).unwrap().flatten();
    for entry in probes.flat_map(|probe| std::fs::read_dir(probe.path()).unwrap().flatten()) {
        let file = entry.path();
        if file.extension().is_none_or(|e| e != "jsonl") {
            continue;
        }
        let open = || OpenTranscript::open_with(&file, 700, 1, 1).unwrap();
        let (mut read, mut skimmed) = (open(), open());
        while !read.history_done() {
            read.read_history().unwrap();
        }
        while !skimmed.history_done() {
            skimmed.skim_history().unwrap();
        }
        assert_eq!(read.model().items(), skimmed.model().items(), "{file:?}");
        assert_eq!(read.model().facts(), skimmed.model().facts(), "{file:?}");
        compared += 1;
    }
    assert!(compared > 5, "only {compared} transcripts compared");
}
