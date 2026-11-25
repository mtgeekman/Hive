//! Every tested Codex version's recordings (`codex::TESTED`, a fixtures folder for each), read
//! through Hive's stream parser (7b.32, when 0.169.0 joined 0.167.2). A version's own tests pin
//! its recorded values; these hold for every version, so a new one is read whole before it is
//! listed.

use std::collections::BTreeSet;
use std::path::PathBuf;

use hive_protocol::codex::{Message, Notification, TESTED, ThreadItem, parse};

fn stream_files(version: &str) -> Vec<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../fixtures/codex-{version}/stream"));
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    files
}

/// Every line Codex wrote reads, none as unreadable; the item kinds Hive keeps whole (`Other`)
/// are exactly these, so a kind a new version adds, or one Hive types going `Other`, fails here.
#[test]
fn every_versions_stream_reads_and_its_untyped_items_are_known() {
    let mut untyped: BTreeSet<String> = BTreeSet::new();
    for version in TESTED {
        let files = stream_files(version);
        assert!(!files.is_empty(), "codex-{version} has recordings");
        for file in files {
            for (n, line) in std::fs::read_to_string(&file).unwrap().lines().enumerate() {
                let row: serde_json::Value = serde_json::from_str(line).unwrap();
                if row["dir"] != "out" {
                    continue;
                }
                let message = parse(&row["msg"].to_string());
                assert!(
                    !matches!(message, Message::Unreadable { .. }),
                    "{}:{}: {message:?}",
                    file.display(),
                    n + 1
                );
                if let Message::Notification(
                    Notification::ItemStarted { item, .. }
                    | Notification::ItemCompleted { item, .. },
                ) = &message
                    && let ThreadItem::Other { kind, .. } = item
                {
                    untyped.insert(format!("{version} {kind}"));
                }
            }
        }
    }
    let untyped: Vec<&str> = untyped.iter().map(String::as_str).collect();
    assert_eq!(
        untyped,
        Vec::<&str>::new(),
        "the item kinds Hive keeps whole"
    );
}

/// A generated image reads with its prompt and saved file, and the picture known to be in the
/// line, but not kept (0.169.0, c18).
#[test]
fn a_generated_image_reads_without_its_picture() {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/codex-0.169.0/stream/c18-image-generation.jsonl");
    let mut seen = Vec::new();
    for line in std::fs::read_to_string(file).unwrap().lines() {
        let row: serde_json::Value = serde_json::from_str(line).unwrap();
        if let Message::Notification(
            Notification::ItemStarted { item, .. } | Notification::ItemCompleted { item, .. },
        ) = parse(&row["msg"].to_string())
            && let ThreadItem::ImageGeneration { .. } = item
        {
            seen.push(item);
        }
    }
    assert_eq!(seen.len(), 2, "started, then completed: {seen:?}");
    let ThreadItem::ImageGeneration {
        status,
        revised_prompt,
        saved_path,
        has_image,
        failure,
        ..
    } = &seen[1]
    else {
        unreachable!()
    };
    assert_eq!(status.as_deref(), Some("completed"));
    assert!(
        revised_prompt
            .as_deref()
            .is_some_and(|p| p.contains("hexagon"))
    );
    assert!(
        saved_path
            .as_deref()
            .is_some_and(|p| p.contains("generated_images") && p.ends_with(".png")),
        "{saved_path:?}"
    );
    assert!(*has_image);
    assert_eq!(failure, &None);
    let ThreadItem::ImageGeneration {
        status, has_image, ..
    } = &seen[0]
    else {
        unreachable!()
    };
    assert_eq!(status.as_deref(), Some("in_progress"));
    assert!(!has_image, "no picture while it is made");
}

/// An MCP server's tool call (0.169.0, c19, 7b.36) reads, in the stream and in the rollout, as a
/// call on the server's tool, answered with its text: running first, then done.
#[test]
fn an_mcp_tool_call_reads_as_a_call_on_its_servers_tool() {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/codex-0.169.0");
    let mut stream = Vec::new();
    for line in std::fs::read_to_string(fixtures.join("stream/c19-mcp-elicitation.jsonl"))
        .unwrap()
        .lines()
    {
        let row: serde_json::Value = serde_json::from_str(line).unwrap();
        if let Message::Notification(
            Notification::ItemStarted { item, .. } | Notification::ItemCompleted { item, .. },
        ) = parse(&row["msg"].to_string())
            && let ThreadItem::DynamicToolCall { .. } = item
        {
            stream.push(item);
        }
    }
    let answered = r#"ANSWERED {"action":"accept","content":{"colour":"blue"}}"#;
    let [started, done] = stream.as_slice() else {
        panic!("started, then completed: {stream:?}");
    };
    for item in [started, done] {
        let ThreadItem::DynamicToolCall {
            namespace, tool, ..
        } = item
        else {
            unreachable!()
        };
        assert_eq!(
            (namespace.as_deref(), tool.as_str()),
            (Some("hive-ask"), "ask")
        );
    }
    let ThreadItem::DynamicToolCall {
        success, output, ..
    } = started
    else {
        unreachable!()
    };
    assert_eq!((success, output.len()), (&None, 0), "running");
    let ThreadItem::DynamicToolCall {
        success,
        output,
        status,
        ..
    } = done
    else {
        unreachable!()
    };
    assert_eq!(
        (success, status.as_deref()),
        (&Some(true), Some("completed"))
    );
    assert_eq!(output, &[answered]);

    let rollouts = std::fs::read_dir(fixtures.join("rollout/c19-mcp-elicitation")).unwrap();
    let mut read = Vec::new();
    for file in rollouts {
        for line in std::fs::read_to_string(file.unwrap().path())
            .unwrap()
            .lines()
        {
            if let hive_protocol::codex::rollout::Line::Item { item, .. } =
                hive_protocol::codex::rollout::read(line).line
                && let ThreadItem::DynamicToolCall {
                    namespace,
                    output,
                    success,
                    ..
                } = item
            {
                read.push((namespace, output, success));
            }
        }
    }
    assert_eq!(
        read,
        [(
            Some("hive-ask".to_owned()),
            vec![answered.to_owned()],
            Some(true)
        )]
    );
}
