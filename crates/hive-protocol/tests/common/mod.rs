//! Reading the recorded fixtures under `fixtures/cli-<version>/`.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use hive_protocol::{
    Annotation, Attachment, CliRequest, CliRequestKind, PermissionAnswer, Request, UserInput,
};
use serde_json::Value;

pub fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every `fixtures/cli-<version>` folder, sorted.
pub fn fixture_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(repo().join("fixtures"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("cli-"))
        })
        .collect();
    dirs.sort();
    assert!(!dirs.is_empty(), "no fixtures/cli-* folders");
    dirs
}

/// One recorded line of one process.
pub struct Row {
    /// `<version folder>/<probe>`, for messages.
    pub probe: String,
    pub proc_name: String,
    /// `in` (Hive to CLI) or `out` (CLI to Hive).
    pub dir: String,
    pub msg: Value,
}

/// Every row of every stream fixture in `dir`, in file order.
pub fn rows(dir: &Path) -> Vec<Row> {
    let mut paths: Vec<PathBuf> = fs::read_dir(dir.join("stream"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    paths.sort();
    let version = dir.file_name().unwrap().to_string_lossy().into_owned();
    let mut out = Vec::new();
    for path in paths {
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        for line in fs::read_to_string(&path).unwrap().lines() {
            let mut row: Value = serde_json::from_str(line).unwrap();
            out.push(Row {
                probe: format!("{version}/{stem}"),
                proc_name: row["proc"].as_str().unwrap().to_owned(),
                dir: row["dir"].as_str().unwrap().to_owned(),
                msg: row["msg"].take(),
            });
        }
    }
    out
}

/// The request a recorded `control_request` in line carried. `None` for p03's
/// `no_such_subtype`, which probed the CLI's answer to a request Hive never sends.
pub fn request_from(msg: &Value) -> Option<Request> {
    let field = |name: &str| msg["request"][name].as_str().unwrap().to_owned();
    Some(match msg["request"]["subtype"].as_str().unwrap() {
        "initialize" => Request::Initialize {
            host_servers: msg["request"]["sdkMcpServers"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|s| s.as_str().unwrap().to_owned())
                .collect(),
        },
        // Send now (p50, 2.1.322) is an interrupt naming the message it is for.
        "interrupt" if msg["request"]["send_now"] == true => Request::SendNow {
            message: msg["request"]["message_uuid"].as_str().unwrap().to_owned(),
        },
        "interrupt" => Request::Interrupt,
        "cancel_async_message" => Request::CancelQueued {
            message: msg["request"]["message_uuid"].as_str().unwrap().to_owned(),
        },
        "set_permission_mode" => Request::SetPermissionMode {
            mode: field("mode"),
        },
        "set_model" => Request::SetModel {
            model: field("model"),
        },
        "apply_flag_settings" => Request::SetEffort {
            level: msg["request"]["settings"]["effortLevel"]
                .as_str()
                .unwrap()
                .to_owned(),
        },
        "get_settings" => Request::GetSettings,
        "get_context_usage" => Request::GetContextUsage,
        "mcp_status" => Request::McpStatus,
        "remote_control" => Request::RemoteControl {
            enabled: msg["request"]["enabled"].as_bool().unwrap(),
            name: msg["request"]["name"].as_str().map(str::to_owned),
        },
        "no_such_subtype" => return None,
        other => panic!("unrecorded request {other}"),
    })
}

/// The answer a recorded `control_response` in line gave to an MCP server's question (p54).
pub fn elicit_answer_from(msg: &Value) -> hive_protocol::ElicitAnswer {
    let said = &msg["response"]["response"];
    match said["action"].as_str() {
        Some("accept") => hive_protocol::ElicitAnswer::Accept(
            said["content"].as_object().cloned().unwrap_or_default(),
        ),
        Some("cancel") => hive_protocol::ElicitAnswer::Cancel,
        Some("decline") => hive_protocol::ElicitAnswer::Decline,
        other => panic!("an unrecorded elicitation answer {other:?}"),
    }
}

/// The permission answer a recorded `control_response` in line gave to `request`.
pub fn answer_from(msg: &Value, request: &CliRequest) -> PermissionAnswer {
    let CliRequestKind::CanUseTool(permission) = &request.kind else {
        panic!("answered a {:?}", request.kind)
    };
    let response = &msg["response"]["response"];
    if let Some(answers) = response["updatedInput"].get("answers") {
        let texts = |v: &Value| -> BTreeMap<String, String> {
            v.as_object()
                .into_iter()
                .flatten()
                .map(|(q, a)| (q.clone(), a.as_str().unwrap().to_owned()))
                .collect()
        };
        let annotations: BTreeMap<String, Annotation> = response["updatedInput"]["annotations"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(q, a)| {
                let text = |name: &str| a.get(name).map(|v| v.as_str().unwrap().to_owned());
                let annotation = Annotation {
                    notes: text("notes"),
                    preview: text("preview"),
                };
                (q.clone(), annotation)
            })
            .collect();
        return PermissionAnswer::answers(permission, &texts(answers), &annotations).unwrap();
    }
    match (
        response["behavior"].as_str().unwrap(),
        response.get("updatedPermissions").is_some(),
    ) {
        ("allow", false) => PermissionAnswer::allow(permission),
        ("allow", true) => PermissionAnswer::allow_always(permission),
        ("deny", _) => PermissionAnswer::deny(response["message"].as_str().unwrap()),
        other => panic!("unrecorded answer {other:?}"),
    }
}

/// The user message a recorded `user` in line carried, with the id it was sent with (p28).
pub fn user_input_from(msg: &Value) -> UserInput {
    let mut input = content_from(msg);
    input.uuid = msg["uuid"].as_str().map(str::to_owned);
    input
}

fn content_from(msg: &Value) -> UserInput {
    let blocks = match &msg["message"]["content"] {
        Value::String(text) => return UserInput::text(text.clone()),
        Value::Array(blocks) => blocks,
        other => panic!("unrecorded content {other}"),
    };
    let mut input = UserInput::text("");
    for block in blocks {
        let source = &block["source"];
        let text = |v: &Value| v.as_str().unwrap().to_owned();
        match block["type"].as_str().unwrap() {
            "text" => input.text = text(&block["text"]),
            "image" => input.attachments.push(Attachment::Image {
                media_type: text(&source["media_type"]),
                data_base64: text(&source["data"]),
            }),
            "document" if source["type"] == "base64" => {
                input.attachments.push(Attachment::PdfDocument {
                    title: block["title"].as_str().map(str::to_owned),
                    data_base64: text(&source["data"]),
                })
            }
            "document" => input.attachments.push(Attachment::TextDocument {
                title: block["title"].as_str().map(str::to_owned),
                text: text(&source["data"]),
            }),
            other => panic!("unrecorded block {other}"),
        }
    }
    input
}
