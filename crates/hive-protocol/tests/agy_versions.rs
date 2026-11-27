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
