//! A Codex thread's rollout file (7b.28): `rollout-<time>-<thread id>.jsonl` under Codex's
//! sessions folder (`hive_core::codex_paths`), one JSON object a line, appended as the thread
//! goes and again when it is resumed. Each line is `{timestamp, type, payload}`.
//!
//! What Hive reads, as recorded on 0.167.2 (`fixtures/codex-0.167.2/rollout`): the first line's
//! `session_meta` (the thread, its folder, its parent when it is a subagent's), the
//! `event_msg` lines `task_started`, `task_complete`, `turn_aborted`, `item_completed` (whose
//! item ids are the live stream's, so a live session joins its history) and `token_count`.
//! The `response_item` lines (the model's own input and output), `turn_context`, `world_state`
//! and the rest read as [`Line::Other`]; a known line whose payload does not read is
//! [`Line::Unreadable`]. Reading never fails and never panics.

use serde_json::Value;

use super::{ThreadItem, TokenCounts};

/// A rollout line with its timestamp, as Codex wrote it.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub time: Option<String>,
    pub line: Line,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Meta(Meta),
    TurnStarted {
        turn_id: String,
        context_window: Option<u64>,
    },
    /// A turn's end: completed, or aborted (`interrupted`, as Stop ends one).
    TurnEnded {
        turn_id: String,
        aborted: Option<String>,
        duration_ms: Option<u64>,
        last_message: Option<String>,
    },
    Item {
        turn_id: Option<String>,
        item: ThreadItem,
    },
    Tokens {
        total: TokenCounts,
        last: TokenCounts,
        context_window: Option<u64>,
    },
    /// A turn's settings (`turn_context`): the model it ran on, and the preset its approval
    /// policy and sandbox make (7b.29; `None` for a pairing that is none of the three).
    TurnContext {
        turn_id: Option<String>,
        model: Option<String>,
        preset: Option<super::Preset>,
    },
    /// A tool call as the model made it (`response_item` `function_call` or `custom_tool_call`):
    /// how an older Codex keeps the calls it wrote no typed item for (0.104 writes none).
    ModelToolCall {
        name: Option<String>,
        /// What its output names it by.
        call_id: Option<String>,
    },
    /// A tool call's output as the model was given it (`function_call_output` or
    /// `custom_tool_call_output`): its call, and how many pictures it holds (`input_image`), which
    /// is how an image Codex viewed reaches the model (0.177.3, the user's rollouts of 2026-11-25).
    ModelToolOutput {
        call_id: Option<String>,
        images: u32,
    },
    /// A line Hive does not read: its `type` (and an `event_msg`'s payload type, `event_msg:x`).
    Other {
        kind: String,
    },
    /// Not JSON, or a line Hive reads whose payload did not.
    Unreadable {
        why: String,
    },
}

/// The thread a rollout file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meta {
    pub id: String,
    pub cwd: Option<String>,
    pub cli_version: Option<String>,
    /// The client that started it (`codex_vscode`, `hive`, `hive-recorder`...).
    pub originator: Option<String>,
    /// For a subagent's thread: the thread that spawned it, or the one Codex's own reviewer
    /// answers approvals for.
    pub parent: Option<String>,
    pub model_provider: Option<String>,
}

/// The thread id in a rollout file's name (`rollout-2026-11-12T08-06-42-<uuid>.jsonl`).
pub fn thread_id_of(file_name: &str) -> Option<&str> {
    let stem = file_name.strip_prefix("rollout-")?.strip_suffix(".jsonl")?;
    let id = stem.get(stem.len().checked_sub(36)?..)?;
    let shaped = id.len() == 36
        && id.char_indices().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                c == '-'
            } else {
                c.is_ascii_hexdigit()
            }
        });
    shaped.then_some(id)
}

/// Reads one rollout line.
pub fn read(line: &str) -> Entry {
    let value: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => {
            return Entry {
                time: None,
                line: Line::Unreadable { why: e.to_string() },
            };
        }
    };
    let time = value
        .get("timestamp")
        .and_then(Value::as_str)
        .map(str::to_owned);
    Entry {
        time,
        line: line_of(&value),
    }
}

fn line_of(value: &Value) -> Line {
    let kind = value.get("type").and_then(Value::as_str).unwrap_or("");
    let payload = value.get("payload").unwrap_or(&Value::Null);
    let s = |key: &str| payload.get(key).and_then(Value::as_str).map(str::to_owned);
    let unreadable = |what: &str| Line::Unreadable {
        why: format!("a {what} line that does not read"),
    };
    match kind {
        "session_meta" => match s("id") {
            Some(id) => Line::Meta(Meta {
                id,
                cwd: s("cwd"),
                cli_version: s("cli_version"),
                originator: s("originator"),
                parent: payload
                    .pointer("/source/subagent/thread_spawn/parent_thread_id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .or_else(|| {
                        // One Codex runs itself (`guardian`, its AI reviewer) names it here only.
                        payload.pointer("/source/subagent")?;
                        s("parent_thread_id")
                    }),
                model_provider: s("model_provider"),
            }),
            None => unreadable("session_meta"),
        },
        "event_msg" => {
            let event = s("type").unwrap_or_default();
            let u64_of = |key: &str| payload.get(key).and_then(Value::as_u64);
            match event.as_str() {
                "task_started" => match s("turn_id") {
                    Some(turn_id) => Line::TurnStarted {
                        turn_id,
                        context_window: u64_of("model_context_window"),
                    },
                    None => unreadable("task_started"),
                },
                "task_complete" | "turn_aborted" => match s("turn_id") {
                    Some(turn_id) => Line::TurnEnded {
                        turn_id,
                        aborted: if event == "turn_aborted" {
                            Some(s("reason").unwrap_or_default())
                        } else {
                            None
                        },
                        duration_ms: u64_of("duration_ms"),
                        last_message: s("last_agent_message"),
                    },
                    None => unreadable(&event),
                },
                "item_completed" => match payload.get("item") {
                    Some(item) if item.is_object() => Line::Item {
                        turn_id: s("turn_id"),
                        item: ThreadItem::read_rollout(item),
                    },
                    _ => unreadable("item_completed"),
                },
                "token_count" => {
                    let info = payload.get("info");
                    match info {
                        Some(info) if info.is_object() => {
                            let counts = |key: &str| {
                                info.get(key)
                                    .and_then(|c| serde_json::from_value(c.clone()).ok())
                                    .unwrap_or_default()
                            };
                            Line::Tokens {
                                total: counts("total_token_usage"),
                                last: counts("last_token_usage"),
                                context_window: info
                                    .get("model_context_window")
                                    .and_then(Value::as_u64),
                            }
                        }
                        // A token_count with no info carries only the rate limits.
                        _ => Line::Other {
                            kind: "event_msg:token_count".into(),
                        },
                    }
                }
                _ => Line::Other {
                    kind: format!("event_msg:{event}"),
                },
            }
        }
        "turn_context" => Line::TurnContext {
            turn_id: s("turn_id"),
            model: s("model"),
            preset: s("approval_policy")
                .zip(
                    payload
                        .pointer("/sandbox_policy/type")
                        .and_then(Value::as_str),
                )
                .and_then(|(approval, sandbox)| super::Preset::recorded(&approval, sandbox)),
        },
        "response_item" => match s("type").as_deref() {
            Some("function_call" | "custom_tool_call") => Line::ModelToolCall {
                name: s("name"),
                call_id: s("call_id"),
            },
            Some("function_call_output" | "custom_tool_call_output") => Line::ModelToolOutput {
                call_id: s("call_id"),
                images: payload
                    .get("output")
                    .and_then(Value::as_array)
                    .map_or(0, |parts| {
                        let n = parts
                            .iter()
                            .filter(|p| {
                                p.get("type").and_then(Value::as_str) == Some("input_image")
                            })
                            .count();
                        u32::try_from(n).unwrap_or(u32::MAX)
                    }),
            },
            Some(kind) => Line::Other {
                kind: format!("response_item:{kind}"),
            },
            None => Line::Other {
                kind: "response_item".into(),
            },
        },
        other => Line::Other {
            kind: other.to_owned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codex::FileChange;
    use std::path::PathBuf;

    fn fixtures() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/codex-0.167.2/rollout")
    }

    fn lines_of(probe: &str) -> Vec<Entry> {
        let dir = fixtures().join(probe);
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        files.sort();
        std::fs::read_to_string(&files[0])
            .unwrap()
            .lines()
            .map(read)
            .collect()
    }

    #[test]
    fn a_rollout_names_its_thread() {
        assert_eq!(
            thread_id_of("rollout-2026-11-12T08-06-42-01a1d04b-f7dd-7913-81b3-7030f6da6ff3.jsonl"),
            Some("01a1d04b-f7dd-7913-81b3-7030f6da6ff3")
        );
        assert_eq!(thread_id_of("rollout-x.jsonl"), None);
        assert_eq!(
            thread_id_of("notes-2026-11-12T08-06-42-01a1d04b-f7dd-7913-81b3-7030f6da6ff3.jsonl"),
            None
        );
        assert_eq!(
            thread_id_of("rollout-2026-11-12T08-06-42-01a1d04bxf7dd-7913-81b3-7030f6da6ff3.jsonl"),
            None,
            "a dash out of place"
        );
    }

    /// Every tested version's rollouts (7b.32: 0.169.0 joined 0.167.2).
    #[test]
    fn every_recorded_line_reads_and_none_is_unreadable() {
        let probes = crate::codex::TESTED.iter().flat_map(|version| {
            let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../fixtures/codex-{version}/rollout"));
            std::fs::read_dir(dir).unwrap()
        });
        for probe in probes {
            let dir = probe.unwrap().path();
            for file in std::fs::read_dir(&dir).unwrap() {
                let file = file.unwrap().path();
                for (n, line) in std::fs::read_to_string(&file).unwrap().lines().enumerate() {
                    let entry = read(line);
                    assert!(
                        !matches!(entry.line, Line::Unreadable { .. }),
                        "{}:{}: {:?}",
                        file.display(),
                        n + 1,
                        entry.line
                    );
                    assert!(entry.time.is_some(), "{}:{}", file.display(), n + 1);
                    if let Line::Item { item, .. } = &entry.line {
                        assert!(
                            !matches!(item, ThreadItem::Other { .. }),
                            "{}:{}: an item read as Other: {item:?}",
                            file.display(),
                            n + 1
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_first_line_is_the_thread_and_its_folder() {
        let lines = lines_of("c01-text");
        let Line::Meta(meta) = &lines[0].line else {
            panic!("{:?}", lines[0])
        };
        assert_eq!(meta.id, "01a1d04b-f7dd-7913-81b3-7030f6da6ff3");
        assert_eq!(
            meta.cwd.as_deref(),
            Some("E:\\Development\\Hive-codex-sandbox")
        );
        assert_eq!(meta.cli_version.as_deref(), Some("0.167.2"));
        assert_eq!(meta.parent, None);
    }

    #[test]
    fn a_turn_its_items_and_its_end_read_as_recorded() {
        let lines: Vec<Line> = lines_of("c02-command-approval")
            .into_iter()
            .map(|e| e.line)
            .collect();
        assert!(lines.iter().any(|l| matches!(
            l,
            Line::TurnStarted {
                context_window: Some(258400),
                ..
            }
        )));
        let command = lines
            .iter()
            .find_map(|l| match l {
                Line::Item {
                    item: item @ ThreadItem::CommandExecution { .. },
                    ..
                } => Some(item.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            command,
            ThreadItem::CommandExecution {
                id: "exec-b2b4375a-30e3-4af4-be28-b77e099835b0".into(),
                command: "\"C:\\Program Files\\PowerShell\\7\\pwsh.exe\" -Command \"echo hive\""
                    .into(),
                cwd: Some("E:/Development/Hive-codex-sandbox".into()),
                status: Some("completed".into()),
                output: Some("hive\r\n".into()),
                exit_code: Some(0),
            }
        );
        let reply = lines.iter().rev().find_map(|l| match l {
            Line::Item {
                item: ThreadItem::AgentMessage { text, phase, .. },
                ..
            } => Some((text.clone(), phase.clone())),
            _ => None,
        });
        assert_eq!(
            reply,
            Some((
                "It printed:\n\n```text\nhive\n```".into(),
                Some("final_answer".into())
            ))
        );
        assert!(
            lines
                .iter()
                .any(|l| matches!(l, Line::TurnEnded { aborted: None, .. }))
        );
        assert!(
            lines
                .iter()
                .any(|l| matches!(l, Line::Tokens { total, .. } if total.input_tokens > 0))
        );
    }

    #[test]
    fn an_interrupted_turn_ends_aborted() {
        let ended = lines_of("c03-interrupt")
            .into_iter()
            .find_map(|e| match e.line {
                Line::TurnEnded { aborted, .. } => Some(aborted),
                _ => None,
            });
        assert_eq!(ended, Some(Some("interrupted".into())));
    }

    #[test]
    fn a_file_change_reads_by_path() {
        let change = lines_of("c05-file-change-approval")
            .into_iter()
            .find_map(|e| match e.line {
                Line::Item {
                    item: ThreadItem::FileChange { changes, .. },
                    ..
                } => Some(changes),
                _ => None,
            });
        assert_eq!(
            change,
            Some(vec![FileChange {
                path: "E:\\Development\\Hive-codex-sandbox\\c05.txt".into(),
                kind: "add".into(),
                diff: "hive\n".into(),
            }])
        );
    }

    #[test]
    fn a_reviewers_thread_names_the_thread_it_reviews() {
        // Codex's own AI reviewer (0.180.0), from a real first line: a subagent no call spawned.
        // Hive listed it as a session of its own, which made its folder a project (7b.55).
        let parent = |source: &str, more: &str| {
            let line = format!(
                r#"{{"timestamp":"t","type":"session_meta","payload":{{"id":"child","cwd":"E:\\w","source":{source}{more}}}}}"#
            );
            match read(&line).line {
                Line::Meta(meta) => meta.parent,
                other => panic!("{other:?}"),
            }
        };
        let named = r#","parent_thread_id":"the-session","thread_source":"guardian_review""#;
        let guardian = r#"{"subagent":{"other":"guardian"}}"#;
        assert_eq!(parent(guardian, named).as_deref(), Some("the-session"));
        // A thread of the user's own stays a session, whatever it names.
        assert_eq!(parent(r#""vscode""#, named), None);
        assert_eq!(parent(guardian, ""), None);
    }

    #[test]
    fn a_subagent_names_its_child_and_the_child_its_parent() {
        let dir = fixtures().join("c07-subagent");
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        files.sort();
        let read_all = |f: &PathBuf| -> Vec<Line> {
            std::fs::read_to_string(f)
                .unwrap()
                .lines()
                .map(|l| read(l).line)
                .collect()
        };
        let (parent, child) = (read_all(&files[0]), read_all(&files[1]));
        let Line::Meta(parent_meta) = &parent[0] else {
            panic!()
        };
        let Line::Meta(child_meta) = &child[0] else {
            panic!()
        };
        assert_eq!(child_meta.parent.as_deref(), Some(parent_meta.id.as_str()));
        let spawn = parent.iter().find_map(|l| match l {
            Line::Item {
                item:
                    ThreadItem::CollabAgentToolCall {
                        tool,
                        receiver_thread_ids,
                        ..
                    },
                ..
            } => Some((tool.clone(), receiver_thread_ids.clone())),
            _ => None,
        });
        assert_eq!(
            spawn,
            Some(("spawnAgent".into(), vec![child_meta.id.clone()]))
        );
    }

    /// 7b.29: each turn's preset reads back from its turn_context as the turn ran: c10 Read
    /// only and c11 Full access. c04 asked thread/start for workspace-write, yet its turn ran
    /// read-only, as Codex records it, since Codex's Windows sandbox was not set up
    /// (`windowsSandbox/readiness`: `notConfigured`); c12 is the same turn once it was (`ready`,
    /// 2026-11-12), which wrote its file with no approval and reads back as the default.
    #[test]
    fn a_turns_preset_reads_from_its_context() {
        for (probe, preset) in [
            ("c04-workspace-write", super::super::Preset::ReadOnly),
            ("c12-workspace-write-ready", super::super::Preset::Default),
            ("c10-turn-overrides", super::super::Preset::ReadOnly),
            ("c11-full-access", super::super::Preset::FullAccess),
        ] {
            let presets: Vec<_> = lines_of(probe)
                .into_iter()
                .filter_map(|e| match e.line {
                    Line::TurnContext { preset, .. } => Some(preset),
                    _ => None,
                })
                .collect();
            assert_eq!(presets, [Some(preset)], "{probe}");
        }
        // c23's two turns, sandboxed with nothing asked (the user's request, 2026-12-15).
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/codex-0.177.3/rollout/c23-workspace-never");
        let file = std::fs::read_dir(&dir)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let presets: Vec<_> = std::fs::read_to_string(file)
            .unwrap()
            .lines()
            .map(read)
            .filter_map(|e| match e.line {
                Line::TurnContext { preset, .. } => Some(preset),
                _ => None,
            })
            .collect();
        assert_eq!(presets, [Some(super::super::Preset::Sandboxed); 2]);
        // c02 ran untrusted, which is none of the three.
        assert!(
            lines_of("c02-command-approval")
                .into_iter()
                .all(|e| !matches!(
                    e.line,
                    Line::TurnContext {
                        preset: Some(_),
                        ..
                    }
                ))
        );
    }

    #[test]
    fn a_turns_model_and_the_models_own_tool_calls_read() {
        let lines: Vec<Line> = lines_of("c02-command-approval")
            .into_iter()
            .map(|e| e.line)
            .collect();
        assert!(
            lines.iter().any(
                |l| matches!(l, Line::TurnContext { model: Some(m), .. } if m == "gpt-5.6-luna")
            )
        );
        assert!(
            lines
                .iter()
                .any(|l| matches!(l, Line::ModelToolCall { name: Some(_), .. }))
        );
        assert_eq!(
            read(r#"{"type":"response_item","payload":{"type":"function_call","name":"shell","call_id":"c"}}"#).line,
            Line::ModelToolCall {
                name: Some("shell".into()),
                call_id: Some("c".into())
            }
        );
        assert_eq!(
            read(r#"{"type":"response_item","payload":{"type":"message","role":"user"}}"#).line,
            Line::Other {
                kind: "response_item:message".into()
            }
        );
    }

    #[test]
    fn a_resumed_thread_appends_its_second_turn_to_the_same_file() {
        let turns = lines_of("c08-resume")
            .iter()
            .filter(|e| matches!(e.line, Line::TurnStarted { .. }))
            .count();
        assert_eq!(turns, 2);
    }

    #[test]
    fn what_does_not_read_is_kept_and_never_panics() {
        assert!(matches!(read("not json").line, Line::Unreadable { .. }));
        assert!(matches!(
            read(r#"{"type":"event_msg","payload":{"type":"task_started"}}"#).line,
            Line::Unreadable { .. }
        ));
        assert!(matches!(
            read(r#"{"type":"event_msg","payload":{"type":"item_completed","item":"x"}}"#).line,
            Line::Unreadable { .. }
        ));
        assert_eq!(
            read(r#"{"timestamp":"t","type":"world_state","payload":{}}"#),
            Entry {
                time: Some("t".into()),
                line: Line::Other {
                    kind: "world_state".into()
                }
            }
        );
        assert_eq!(
            read(r#"{"type":"event_msg","payload":{"type":"brand_new"}}"#).line,
            Line::Other {
                kind: "event_msg:brand_new".into()
            }
        );
        let Line::Item { item, .. } = read(
            r#"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"WebSearch","id":"w"}}}"#,
        )
        .line
        else {
            panic!()
        };
        assert!(matches!(item, ThreadItem::Other { ref kind, .. } if kind == "WebSearch"));
    }
}
