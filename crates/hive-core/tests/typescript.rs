//! The UI's generated TypeScript matches hive-core's types, and what core serializes has the
//! shape those types describe.

use std::path::Path;

use hive_core::render::{
    Command, Compaction, Handback, Item, ItemBody, Notice, PayloadRef, Preview, Prompt, Reply,
    ReplyBlock, ToolCall, Unreadable,
};
use hive_core::typescript::{OUTPUT, typescript};
use serde_json::Value;

#[test]
fn the_committed_typescript_is_current() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(OUTPUT);
    let committed = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}; run `cargo xtask ts`", path.display()));
    // A Windows checkout may turn the file's newlines into CRLF.
    assert!(
        committed.replace("\r\n", "\n") == typescript(),
        "{} is stale: run `cargo xtask ts` and commit the result",
        path.display()
    );
}

fn preview() -> Preview {
    Preview {
        text: "t".into(),
        full_len: 1,
        source: PayloadRef {
            offset: 0,
            len: 1,
            block: 0,
            part: None,
        },
    }
}

/// Every item body's own fields stay clear of `kind`, the tag the body is merged with; a
/// clash would write the key twice.
#[test]
fn no_body_field_collides_with_the_tag() {
    let bodies = [
        ItemBody::Prompt(Prompt {
            text: "p".into(),
            attachments: Vec::new(),
            queued: false,
            source: Some("u".into()),
            told: Some("Agent a asks: Run a command".into()),
        }),
        ItemBody::Reply(Reply {
            model: None,
            context: None,
            blocks: vec![
                ReplyBlock::Tool(Box::new(ToolCall {
                    id: "t".into(),
                    name: "Bash".into(),
                    subject: None,
                    agent: None,
                    asked_model: None,
                    background: false,
                    job: None,
                    job_state: None,
                    time: None,
                    input: preview(),
                    result: None,
                    reports: Vec::new(),
                    resumed_call: None,
                    script: None,
                })),
                ReplyBlock::Unknown { block_type: None },
            ],
            api_error: None,
        }),
        ItemBody::Command(Command {
            name: "/x".into(),
            args: String::new(),
            output: Some(preview()),
            errors: None,
            source: Some("u".into()),
        }),
        ItemBody::Compaction(Compaction {
            trigger: None,
            summary: None,
        }),
        ItemBody::Notice(Notice {
            subtype: "api_error".into(),
            level: None,
            text: "x".into(),
            count: 1,
        }),
        ItemBody::Handback(Handback {
            agent: None,
            name: None,
            report: "r".into(),
            call: None,
        }),
        ItemBody::Unreadable(Unreadable {
            reason: "x".into(),
            len: 0,
        }),
    ];
    for body in bodies {
        let item = Item {
            id: "i".into(),
            pos: 0,
            time: None,
            abandoned: false,
            body,
        };
        let text = serde_json::to_string(&item.body).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        let tags = text.matches("\"kind\"").count();
        let nested = match &item.body {
            ItemBody::Reply(r) => r.blocks.len(),
            _ => 0,
        };
        assert_eq!(tags, 1 + nested, "{text}");
        assert!(value["kind"].is_string(), "{text}");
    }
}

#[test]
fn field_names_are_camel_case() {
    let block = serde_json::to_value(ReplyBlock::Unknown {
        block_type: Some("x".into()),
    })
    .unwrap();
    assert_eq!(
        block,
        serde_json::json!({"kind": "unknown", "blockType": "x"})
    );
    let preview = serde_json::to_value(preview()).unwrap();
    assert!(preview.get("fullLen").is_some(), "{preview}");
}
