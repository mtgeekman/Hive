//! Every tested Antigravity CLI version's recordings (`acp::TESTED`, a fixtures folder for each),
//! read through Hive's ACP parser (7b.38). A new version is read whole before it is listed.

use std::path::PathBuf;

use hive_protocol::acp::{
    AgentRequest, Message, Notification, SessionSetup, TESTED, TurnEnd, Update, parse,
};
use serde_json::Value;

fn fixtures(version: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../fixtures/agy-{version}"))
}

/// Each recorded probe's rows: `(probe, row)`.
fn rows(version: &str) -> Vec<(String, Value)> {
    let dir = fixtures(version).join("stream");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    let mut out = Vec::new();
    for file in files {
        let probe = file.file_stem().unwrap().to_string_lossy().into_owned();
        for line in std::fs::read_to_string(&file).unwrap().lines() {
            out.push((probe.clone(), serde_json::from_str(line).unwrap()));
        }
    }
    out
}

/// The tested set is the recorded folders.
#[test]
fn the_tested_set_is_the_recorded_agy_folders() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let mut folders: Vec<String> = std::fs::read_dir(&root)
        .unwrap()
        .filter_map(|e| {
            e.ok()?
                .file_name()
                .to_str()?
                .strip_prefix("agy-")
                .map(str::to_owned)
        })
        .collect();
    folders.sort();
    assert_eq!(folders, TESTED);
}

/// Every line agy wrote reads as a typed kind: none unreadable, no update or request Hive does
/// not type, so a kind a new version adds fails here before Hive meets it in a session.
#[test]
fn every_recorded_agy_line_is_fully_known() {
    for version in TESTED {
        let rows = rows(version);
        assert!(!rows.is_empty(), "agy-{version} has recordings");
        for (probe, row) in rows {
            if row["dir"] != "out" {
                continue;
            }
            let message = parse(&row["msg"].to_string());
            assert!(message.is_fully_known(), "{version} {probe}: {message:?}");
        }
    }
}

/// What the probes pin, on 1.5.18: a permission offers Allow and Deny once; a cancel ends the
/// prompt `cancelled`; a load replays the user's prompt; the session starts with its model,
/// thinking level and mode as config options.
#[test]
fn the_probes_show_what_hive_needs() {
    let mut permissions = Vec::new();
    let mut ends = Vec::new();
    let mut replayed = false;
    let mut setups = Vec::new();
    let mut requests: std::collections::HashMap<(String, String), String> = Default::default();
    for (probe, row) in rows("1.5.18") {
        let msg = &row["msg"];
        if row["dir"] == "in" {
            if let (Some(id), Some(method)) = (msg.get("id"), msg["method"].as_str()) {
                requests.insert((probe.clone(), id.to_string()), method.to_owned());
            }
            continue;
        }
        match parse(&msg.to_string()) {
            Message::Request {
                request: AgentRequest::Permission { options, .. },
                ..
            } => permissions.push(options.iter().map(|o| o.kind.clone()).collect::<Vec<_>>()),
            Message::Notification(Notification::Update {
                update: Update::UserMessage(_),
                ..
            }) if probe == "a06-load" => replayed = true,
            Message::Response {
                id,
                result: Some(result),
                ..
            } => match requests
                .get(&(probe.clone(), id.to_string()))
                .map(String::as_str)
            {
                Some("session/prompt") => ends.push((probe.clone(), TurnEnd::read(&result))),
                Some("session/new") => setups.push(SessionSetup::read(&result)),
                _ => {}
            },
            _ => {}
        }
    }
    assert_eq!(permissions.len(), 2, "a03 and a04");
    assert!(
        permissions
            .iter()
            .all(|p| p == &["allow_once", "reject_once"])
    );
    let cancelled: Vec<&String> = ends
        .iter()
        .filter(|(_, e)| e.cancelled())
        .map(|(p, _)| p)
        .collect();
    assert_eq!(cancelled, ["a05-cancel"]);
    assert!(replayed, "session/load replays the user's prompt");
    let setup = &setups[0];
    let ids: Vec<&str> = setup.config_options.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(ids, ["model", "thought_level", "mode"]);
    assert_eq!(setup.tier.as_deref(), Some("Google AI Pro"));
}

/// 1.5.21, a09: a stdio MCP server named in session/new is started by agy, its tool called as
/// `mcp_<server>_<tool>` after a permission (Allow or Deny), and its output is in the call's
/// update (1.5.19 added it); a model 1.5.21 no longer offers is refused with -32602.
#[test]
fn an_mcp_servers_tool_is_called_by_its_prefixed_name_with_its_output() {
    let mut calls = Vec::new();
    let mut asked = false;
    let mut refused_model = false;
    for (probe, row) in rows("1.5.21") {
        if row["dir"] != "out" {
            continue;
        }
        match parse(&row["msg"].to_string()) {
            Message::Notification(Notification::Update {
                update: Update::ToolCall { call, .. },
                ..
            }) if probe == "a09-mcp-server" => calls.push(*call),
            Message::Request {
                request: AgentRequest::Permission { call, .. },
                ..
            } if probe == "a09-mcp-server" => {
                asked = call.name.as_deref() == Some("mcp_hive-echo_echo")
            }
            Message::Response { error: Some(e), .. } if e.code == -32602 => refused_model = true,
            _ => {}
        }
    }
    assert!(asked, "the tool asks permission");
    let done = calls.last().expect("the call is reported");
    assert_eq!(done.name.as_deref(), Some("mcp_hive-echo_echo"));
    assert!(done.ended());
    assert_eq!(done.output.as_deref(), Some("ECHO heather"));
    assert!(refused_model, "gemini-3.8-flash is gone on 1.5.21");
}

/// 1.5.21, a11 (no prompt): session/list lists this folder's sessions only, each folder spelled
/// `/E:/...`, and session/load of a conversation the Antigravity desktop app saved is refused
/// upfront with -32002 (since 1.5.20), its message saying why, which Hive shows as it stands.
#[test]
fn another_apps_conversation_is_refused_with_minus_32002() {
    let mut refused = None;
    let mut listed = Vec::new();
    for (probe, row) in rows("1.5.21") {
        if probe != "a11-load-other-app" || row["dir"] != "out" {
            continue;
        }
        match parse(&row["msg"].to_string()) {
            Message::Response { error: Some(e), .. } => refused = Some(e),
            Message::Response {
                result: Some(result),
                ..
            } => {
                for s in result["sessions"].as_array().into_iter().flatten() {
                    listed.push(s["cwd"].as_str().unwrap_or_default().to_owned());
                }
            }
            _ => {}
        }
    }
    let refused = refused.expect("session/load is refused");
    assert_eq!(refused.code, -32002);
    assert!(
        refused.message.contains("belongs to another app"),
        "{}",
        refused.message
    );
    assert!(!listed.is_empty());
    assert!(
        listed
            .iter()
            .all(|c| c.starts_with("/E:/") && c.ends_with("Hive-agy-sandbox")),
        "{listed:?}"
    );
}
