//! The Antigravity session's state machine alone (7b.38), fed agy's recorded lines (1.5.24, the
//! newest tested, since 7b.45): what it sends, the cards it raises, and the rows it writes to its
//! log.

use super::*;
use hive_protocol::acp::parse;
use std::path::Path;

/// The agent's lines of a recorded probe on the newest tested agy, in order.
fn agent_lines(probe: &str) -> Vec<String> {
    agent_lines_of("1.5.24", probe)
}

/// The agent's lines of a probe recorded on agy `version`, in order.
fn agent_lines_of(version: &str, probe: &str) -> Vec<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../fixtures/agy-{version}/stream"))
        .join(format!("{probe}.jsonl"));
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter_map(|l| {
            let row: Value = serde_json::from_str(l).unwrap();
            (row["dir"] == "out").then(|| row["msg"].to_string())
        })
        .collect()
}

fn sent(effects: &[AgyEffect]) -> Vec<Value> {
    effects
        .iter()
        .filter_map(|e| match e {
            AgyEffect::Send(line) => Some(line.to_value()),
            _ => None,
        })
        .collect()
}

fn entries(log: &Log) -> Vec<Entry> {
    log.from(0)
        .split(|b| *b == b'\n')
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_slice(l).unwrap())
        .collect()
}

/// a03 as Hive will run it: the first message waits for the session; once agy names it, the
/// model and thinking level go, then the prompt, its row written as it goes; the command's
/// permission is a card, Allow sends agy's allow option; the call and the reply are rows once
/// they end, and the turn ends idle. The ids Hive sends are the probe's, 1 to 5.
#[test]
fn a03_runs_as_recorded() {
    let settings = AgySettings {
        model: Some("gemini-4-hydrogen".into()),
        thought: Some("low".into()),
        mode: None,
    };
    let log = Log::new();
    let mut agy = AgySession::new(Begin::New, "E:/p", settings, log.clone());
    let mut live = LiveSession::new("draft", Instant::now());
    let now = Instant::now();
    let mut out = sent(&agy.spawned(&mut live, 7));
    out.extend(sent(&agy.prompt(
        &mut live,
        "u1",
        vec![PromptBlock::Text("Run echo hive".into())],
        now,
    )));
    let mut opened = None;
    let mut lists = None;
    let mut settled = 0;
    for line in agent_lines("a03-permission-allow") {
        let effects = agy.on_message(&mut live, parse(&line), now);
        for e in &effects {
            if let AgyEffect::Session(id) = e {
                opened = Some(id.clone());
            }
            if let AgyEffect::Options(options) = e {
                lists = Some(crate::agy_sessions::AgyChoices::read(options));
            }
            if matches!(e, AgyEffect::Settled) {
                settled += 1;
            }
        }
        out.extend(sent(&effects));
        if let Some(card) = live.state.cards.last().map(|c| c.request_id.clone()) {
            out.extend(sent(
                &agy.answer(&mut live, &card, Choice::Allow, now).unwrap(),
            ));
        }
    }
    let methods: Vec<String> = out
        .iter()
        .map(|m| {
            m["method"]
                .as_str()
                .map_or_else(|| format!("answer {}", m["id"]), str::to_owned)
        })
        .collect();
    assert_eq!(
        methods,
        [
            "initialize",
            "session/new",
            "session/set_config_option",
            "session/set_config_option",
            "session/prompt",
            "answer \"1\""
        ]
    );
    let ids: Vec<&Value> = out.iter().take(5).map(|m| &m["id"]).collect();
    assert_eq!(ids, [1, 2, 3, 4, 5]);
    assert_eq!(out[5]["result"]["outcome"]["optionId"], "allow");
    assert!(opened.is_some(), "agy named the session");
    // The pickers' lists, as agy said them, go to the shell to keep (7b.38).
    // The turn's end says the rows have settled, for Hive's copy of them (the user's choice of
    // 2026-12-02); a new session's opening does not.
    assert_eq!(settled, 1);
    let lists = lists.expect("agy's options were passed on");
    assert!(
        lists.models.iter().any(|m| m.value == "gemini-4-neon"),
        "{lists:?}"
    );
    assert!(lists.thought.iter().any(|t| t.value == "low"), "{lists:?}");
    let rows = entries(&log);
    assert!(matches!(&rows[0], Entry::Prompt { id, .. } if id == "u1"));
    // The call's row as it ended, the last of its rows (one is written as it runs, 7b.45).
    let tool = rows
        .iter()
        .rev()
        .find_map(|r| match r {
            Entry::Tool { output, failed, .. } => Some((output.clone(), *failed)),
            _ => None,
        })
        .expect("the call is a row");
    assert!(tool.0.unwrap().contains("hive"));
    assert!(!tool.1);
    assert!(matches!(rows.last(), Some(Entry::Reply { .. })));
    assert_eq!(live.state.turn, Turn::Idle);
    assert!(live.state.cards.is_empty());
    // 1.5.23 takes the model and the level the probe asked for (1.5.21's recording asked for a
    // model it had dropped: a03_on_1_5_21_a_refused_model_is_said keeps that case).
    assert_eq!(live.state.model.as_deref(), Some("gemini-4-hydrogen"));
    assert_eq!(live.state.effort.as_deref(), Some("low"));
    assert!(live.state.notice.is_none(), "{:?}", live.state.notice);
}

/// a04: Deny sends agy's reject option; the call is a failed row, its output agy's why.
#[test]
fn a04_a_denied_command_is_a_failed_row() {
    let log = Log::new();
    let settings = AgySettings {
        model: Some("gemini-3.8-flash".into()),
        thought: Some("low".into()),
        mode: None,
    };
    let mut agy = AgySession::new(Begin::New, "E:/p", settings, log.clone());
    let mut live = LiveSession::new("draft", Instant::now());
    let now = Instant::now();
    let _ = agy.spawned(&mut live, 7);
    let _ = agy.prompt(&mut live, "u1", vec![PromptBlock::Text("x".into())], now);
    let mut answer = None;
    for line in agent_lines("a04-permission-deny") {
        let _ = agy.on_message(&mut live, parse(&line), now);
        if let Some(card) = live.state.cards.last().map(|c| c.request_id.clone()) {
            let deny = Choice::Deny { message: None };
            answer = sent(&agy.answer(&mut live, &card, deny, now).unwrap()).pop();
        }
    }
    assert_eq!(answer.unwrap()["result"]["outcome"]["optionId"], "deny");
    let failed = entries(&log).into_iter().any(
        |r| matches!(r, Entry::Tool { failed: true, output: Some(o), .. } if o.contains("denied")),
    );
    assert!(failed);
    assert_eq!(live.state.decisions.last().unwrap().choice, "denied");
}

/// a05: Stop sends session/cancel while the prompt runs, and nothing once it ended; what streamed
/// before the cancel is a reply row.
#[test]
fn a05_stop_cancels_and_what_streamed_stays() {
    let log = Log::new();
    let settings = AgySettings {
        model: Some("gemini-3.8-flash".into()),
        thought: Some("low".into()),
        mode: None,
    };
    let mut agy = AgySession::new(Begin::New, "E:/p", settings, log.clone());
    let mut live = LiveSession::new("draft", Instant::now());
    let now = Instant::now();
    let _ = agy.spawned(&mut live, 7);
    let _ = agy.prompt(
        &mut live,
        "u1",
        vec![PromptBlock::Text("count".into())],
        now,
    );
    assert!(agy.interrupt(&mut live, now).is_err(), "nothing runs yet");
    let mut cancelled = false;
    let mut streamed = Vec::new();
    for line in agent_lines("a05-cancel") {
        for e in agy.on_message(&mut live, parse(&line), now) {
            if let AgyEffect::Text(d) = e {
                streamed.push(d);
            }
        }
        if !cancelled && !streamed.is_empty() {
            let lines = sent(&agy.interrupt(&mut live, now).unwrap());
            assert_eq!(lines[0]["method"], "session/cancel");
            cancelled = true;
        }
    }
    assert!(cancelled);
    assert_eq!(streamed[0].message_id.as_deref(), Some("agy:r1"));
    assert!(matches!(entries(&log).last(), Some(Entry::Reply { id, .. }) if id == "r1"));
    assert!(agy.interrupt(&mut live, now).is_err(), "the turn ended");
}

/// a06: a load replays the session: its prompt and reply are rows before any new one, and a
/// message then goes as a prompt on the loaded session.
#[test]
fn a06_a_load_replays_as_rows() {
    let log = Log::new();
    let begin = Begin::Load("efde7b82-2ef4-459a-b79b-e294dcd72d14".into());
    let mut agy = AgySession::new(begin, "E:/p", AgySettings::default(), log.clone());
    let mut live = LiveSession::new("s", Instant::now());
    let now = Instant::now();
    let mut out = sent(&agy.spawned(&mut live, 7));
    let lines = agent_lines("a06-load");
    // The handshake, the load's replay and its answer.
    let mut fed = 0;
    let mut settled = false;
    for line in &lines {
        let effects = agy.on_message(&mut live, parse(line), now);
        settled |= effects.iter().any(|e| matches!(e, AgyEffect::Settled));
        out.extend(sent(&effects));
        fed += 1;
        if line.contains("\"id\":2") {
            break;
        }
    }
    assert_eq!(out[1]["method"], "session/load");
    // The load's answer, its replay written, says the rows have settled (2026-12-02).
    assert!(settled, "the load's rows were not said settled");
    let rows = entries(&log);
    assert!(matches!(&rows[0], Entry::Prompt { text, .. } if text.contains("heather")));
    assert!(matches!(&rows[1], Entry::Reply { .. }));
    let lines_after = &lines[fed..];
    let next = sent(&agy.prompt(
        &mut live,
        "u2",
        vec![PromptBlock::Text("Which word?".into())],
        now,
    ));
    assert_eq!(next[0]["method"], "session/prompt");
    for line in lines_after {
        let _ = agy.on_message(&mut live, parse(line), now);
    }
    assert!(agy.reply().unwrap().to_lowercase().contains("heather"));
}

/// a11: a conversation another app saved is refused, and the session fails with agy's why.
#[test]
fn a11_another_apps_conversation_fails_with_agys_why() {
    let begin = Begin::Load("3d14c2ec-6158-4ebf-89eb-0fbd33c19739".into());
    let mut agy = AgySession::new(begin, "E:/p", AgySettings::default(), Log::new());
    let mut live = LiveSession::new("s", Instant::now());
    let now = Instant::now();
    let _ = agy.spawned(&mut live, 7);
    let mut failed = None;
    let lines = agent_lines("a11-load-other-app");
    let handshake = lines[0].clone();
    let refusal = lines
        .iter()
        .find(|l| l.contains("-32002"))
        .unwrap()
        .replace("\"id\":3", "\"id\":2");
    for line in [handshake, refusal] {
        for e in agy.on_message(&mut live, parse(&line), now) {
            if let AgyEffect::Failed(why) = e {
                failed = Some(why);
            }
        }
    }
    let why = failed.expect("the load fails");
    assert!(why.contains("belongs to another app"), "{why}");
}

/// A message sent ends what went wrong before, as on a Claude session.
#[test]
fn a_message_sent_takes_the_last_notice() {
    let now = Instant::now();
    let mut agy = AgySession::new(Begin::New, "E:/p", AgySettings::default(), Log::new());
    let mut live = LiveSession::new("t", now);
    live.state.notice = Some("Antigravity refused the message: busy".into());
    let hives = format!("{}: news]", crate::agent_runs::FROM_HIVE);
    let _ = agy.prompt(&mut live, "u0", vec![PromptBlock::Text(hives)], now);
    assert!(live.state.notice.is_some(), "Hive's own message: unread");
    let _ = agy.prompt(
        &mut live,
        "u1",
        vec![PromptBlock::Text("go on".into())],
        now,
    );
    assert_eq!(live.state.notice, None);
}

/// 7b.50: a prompt agy ends with an error (a spent quota, say) leaves why as the session's last
/// reply, with what had come of its own, which an agent's caller is told.
#[test]
fn a_prompt_that_fails_says_why_as_its_reply() {
    let mut agy = AgySession::new(Begin::New, "E:/p", AgySettings::default(), Log::new());
    let mut live = LiveSession::new("draft", Instant::now());
    let now = Instant::now();
    let _ = agy.spawned(&mut live, 7);
    let _ = agy.prompt(
        &mut live,
        "u1",
        vec![PromptBlock::Text("Say ok".into())],
        now,
    );
    for line in agent_lines("a02-text") {
        let mut row: Value = serde_json::from_str(&line).unwrap();
        if row["result"]["stopReason"].is_string() {
            row = serde_json::json!({"jsonrpc": "2.0", "id": row["id"],
                "error": {"code": -32000, "message": "Quota exceeded"}});
        }
        let _ = agy.on_message(&mut live, parse(&row.to_string()), now);
    }
    let (text, failed) = live.last_reply.clone().expect("the turn ended");
    assert!(failed);
    assert!(text.contains("Quota exceeded"), "{text}");
    assert!(text.contains("What it had said:"), "{text}");
}

/// A request Hive does not serve is refused at once, so no turn waits on it.
#[test]
fn an_unserved_request_is_refused() {
    let mut agy = AgySession::new(Begin::New, "E:/p", AgySettings::default(), Log::new());
    let mut live = LiveSession::new("s", Instant::now());
    let effects = agy.on_message(
        &mut live,
        parse(r#"{"jsonrpc":"2.0","id":"9","method":"fs/read_text_file","params":{}}"#),
        Instant::now(),
    );
    let lines = sent(&effects);
    assert_eq!(lines[0]["error"]["code"], -32601);
    assert!(live.state.cards.is_empty());
}

/// A load of a session whose log already holds its conversation (it ran this run, then its
/// process stopped) writes nothing of the replay: its rows stay as they were, with no copy.
#[test]
fn a_load_into_a_log_that_holds_the_conversation_writes_no_copy() {
    let log = Log::new();
    log.push(&Entry::Prompt {
        id: "u1".into(),
        text: "Remember the word heather.".into(),
        images: 0,
    });
    log.push(&Entry::Reply {
        id: "r1".into(),
        text: "ok".into(),
    });
    let before = log.len();
    let begin = Begin::Load("ea322cd7-5f32-4c0f-b49a-cd807cd85cb1".into());
    let mut agy = AgySession::new(begin, "E:/p", AgySettings::default(), log.clone());
    let mut live = LiveSession::new("s", Instant::now());
    let now = Instant::now();
    let _ = agy.spawned(&mut live, 7);
    for line in agent_lines("a06-load") {
        let effects = agy.on_message(&mut live, parse(&line), now);
        if effects.iter().any(|e| matches!(e, AgyEffect::Session(_))) {
            break;
        }
    }
    assert_eq!(log.len(), before, "the replay wrote nothing");
}

/// 7b.38: the session's tool servers are named in session/new, and a permission agy asks for one
/// of Hive's own tools is allowed with no card, as in a Claude or Codex session; another tool's
/// still makes one.
#[test]
fn hives_own_tools_are_named_and_allowed_with_no_card() {
    let mut agy = AgySession::new(Begin::New, "E:/p", AgySettings::default(), Log::new());
    let server = hive_protocol::acp::bridge_server("hive-preview", "hive-app.exe", "pipe", "tok");
    agy.set_servers(vec![server.clone()]);
    let mut live = LiveSession::new("draft", Instant::now());
    let now = Instant::now();
    let _ = agy.spawned(&mut live, 7);
    let _ = agy.on_message(
        &mut live,
        parse(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#),
        now,
    );
    let lines = sent(&agy.prompt(&mut live, "u1", vec![PromptBlock::Text("x".into())], now));
    assert_eq!(lines[0]["method"], "session/new");
    assert_eq!(lines[0]["params"]["mcpServers"][0], server);
    let ask = |name: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","id":"9","method":"session/request_permission","params":{{"sessionId":"s","toolCall":{{"toolCallId":"c","name":"{name}","status":"pending"}},"options":[{{"optionId":"allow","name":"Allow","kind":"allow_once"}},{{"optionId":"deny","name":"Deny","kind":"reject_once"}}]}}}}"#
        )
    };
    let answered =
        sent(&agy.on_message(&mut live, parse(&ask("mcp_hive-preview_screenshot")), now));
    assert_eq!(answered[0]["result"]["outcome"]["optionId"], "allow");
    assert!(live.state.cards.is_empty());
    let _ = agy.on_message(&mut live, parse(&ask("mcp_hive-previewer_x")), now);
    let _ = agy.on_message(&mut live, parse(&ask("run_command")), now);
    assert_eq!(
        live.state.cards.len(),
        2,
        "another server's tool and agy's own each ask"
    );
}

/// An agent the user lets run with full access (2026-12-16): every request agy asks is allowed
/// once with no card; one offering no one-time allow still asks, since what agy's lasting allow
/// covers is not known. Off, agy's own command asks as before.
#[test]
fn an_agent_with_full_access_is_allowed_every_request_with_no_card() {
    let mut agy = AgySession::new(Begin::New, "E:/p", AgySettings::default(), Log::new());
    let mut live = LiveSession::new("draft", Instant::now());
    let now = Instant::now();
    let _ = agy.spawned(&mut live, 7);
    let ask = |id: &str, options: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","id":"{id}","method":"session/request_permission","params":{{"sessionId":"s","toolCall":{{"toolCallId":"c{id}","name":"run_command","status":"pending"}},"options":[{options}]}}}}"#
        )
    };
    let once = r#"{"optionId":"allow","name":"Allow","kind":"allow_once"},{"optionId":"deny","name":"Deny","kind":"reject_once"}"#;
    let _ = agy.on_message(&mut live, parse(&ask("1", once)), now);
    assert_eq!(live.state.cards.len(), 1, "off, agy's command asks");
    agy.allow_all = true;
    let answered = sent(&agy.on_message(&mut live, parse(&ask("2", once)), now));
    assert_eq!(answered[0]["result"]["outcome"]["optionId"], "allow");
    assert_eq!(live.state.cards.len(), 1, "no card for the allowed one");
    let lasting = r#"{"optionId":"always","name":"Always","kind":"allow_always"},{"optionId":"deny","name":"Deny","kind":"reject_once"}"#;
    let _ = agy.on_message(&mut live, parse(&ask("3", lasting)), now);
    assert_eq!(live.state.cards.len(), 2, "no one-time allow, a card asks");
}

// --- The 7b.38 code review's findings (2026-12-03), each test naming the one it pins. ---

/// Finding 1: a session that starts again on a log already holding rows (a pool stop's restart,
/// or a message to a past session opened from Hive's copy) writes new rows under ids no earlier
/// row holds, or the chat merges a new reply into an old one.
#[test]
fn r1_a_restart_on_a_log_with_rows_writes_no_id_already_there() {
    let log = Log::new();
    for entry in [
        Entry::Prompt {
            id: "u1".into(),
            text: "hello".into(),
            images: 0,
        },
        Entry::Thought {
            id: "t2".into(),
            text: "hm".into(),
        },
        Entry::Reply {
            id: "r3".into(),
            text: "hi".into(),
        },
    ] {
        log.push(&entry);
    }
    let held: Vec<String> = entries(&log).iter().map(|e| e.id().to_owned()).collect();
    let mut agy = AgySession::new(
        Begin::Load("s".into()),
        "E:/p",
        AgySettings::default(),
        log.clone(),
    );
    for prefix in ["u", "t", "r"] {
        let id = agy.next_item(prefix);
        assert!(!held.contains(&id), "{id} is already a row's id ({held:?})");
    }
}
/// Finding 2: the process ending (a crash, Stop from the tab, the pool, Hive quitting) says the
/// rows settled, so what streamed reaches Hive's copy, once agy has answered the session (that
/// side, and a load cut short, are rr1's); a draft agy never named says nothing.
#[test]
fn r2_a_draft_agy_never_named_says_nothing_settled() {
    let mut live = LiveSession::new("s", Instant::now());
    let mut unnamed = AgySession::new(Begin::New, "E:/p", AgySettings::default(), Log::new());
    let effects = unnamed.exited(&mut live);
    assert!(!effects.iter().any(|e| matches!(e, AgyEffect::Settled)));
}
/// Finding 4: Stop while a card waits answers agy's permission request `cancelled`, as ACP asks
/// of a client after `session/cancel`, and the card goes.
#[test]
fn r4_stop_answers_a_waiting_permission_cancelled_and_its_card_goes() {
    let settings = AgySettings {
        model: Some("gemini-4-hydrogen".into()),
        thought: Some("low".into()),
        mode: None,
    };
    let mut agy = AgySession::new(Begin::New, "E:/p", settings, Log::new());
    let mut live = LiveSession::new("draft", Instant::now());
    let now = Instant::now();
    let _ = agy.spawned(&mut live, 7);
    let _ = agy.prompt(
        &mut live,
        "u1",
        vec![PromptBlock::Text("Run echo hive".into())],
        now,
    );
    for line in agent_lines("a03-permission-allow") {
        let _ = agy.on_message(&mut live, parse(&line), now);
        if !live.state.cards.is_empty() {
            break;
        }
    }
    assert_eq!(live.state.cards.len(), 1, "the card is up");
    let effects = agy.interrupt(&mut live, now).unwrap();
    let out = sent(&effects);
    assert!(
        out.iter().any(|m| m["method"] == "session/cancel"),
        "{out:?}"
    );
    let answer = out
        .iter()
        .find(|m| m["method"].is_null())
        .expect("the permission request is answered");
    assert_eq!(answer["result"]["outcome"]["outcome"], "cancelled");
    assert!(live.state.cards.is_empty(), "the card went");
}

/// Finding 4, the turn's end: a card still up when agy ends the prompt itself goes, its request
/// answered `cancelled`, so no card answers a request nobody waits on.
#[test]
fn r4_a_turns_end_takes_a_waiting_card_with_it() {
    let settings = AgySettings {
        model: Some("gemini-4-hydrogen".into()),
        thought: Some("low".into()),
        mode: None,
    };
    let mut agy = AgySession::new(Begin::New, "E:/p", settings, Log::new());
    let mut live = LiveSession::new("draft", Instant::now());
    let now = Instant::now();
    let _ = agy.spawned(&mut live, 7);
    let mut out = sent(&agy.prompt(
        &mut live,
        "u1",
        vec![PromptBlock::Text("Run echo hive".into())],
        now,
    ));
    for line in agent_lines("a03-permission-allow") {
        out.extend(sent(&agy.on_message(&mut live, parse(&line), now)));
        if !live.state.cards.is_empty() {
            break;
        }
    }
    let prompt = out
        .iter()
        .find(|m| m["method"] == "session/prompt")
        .expect("the prompt went")["id"]
        .clone();
    let end =
        serde_json::json!({"jsonrpc": "2.0", "id": prompt, "result": {"stopReason": "end_turn"}});
    let out = sent(&agy.on_message(&mut live, parse(&end.to_string()), now));
    assert!(live.state.cards.is_empty(), "the card went");
    assert!(
        out.iter()
            .any(|m| m["result"]["outcome"]["outcome"] == "cancelled"),
        "{out:?}"
    );
}
/// Finding 6, as the re-review's RR3 settled it (the user's choice of 2026-12-03, option A: fail
/// closed): with no one-time option, Deny takes agy's lasting reject, never `cancelled`, which
/// ends the turn; Allow sends nothing, says why and leaves the card up, so only the user's Always
/// grants the call for the rest of the session.
#[test]
fn r6_with_no_one_time_option_deny_rejects_for_good_and_allow_waits_on_always() {
    let request = |id: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","id":"{id}","method":"session/request_permission","params":{{"sessionId":"s","toolCall":{{"toolCallId":"c-{id}","title":"Run x","kind":"execute"}},"options":[{{"optionId":"always","name":"Always","kind":"allow_always"}},{{"optionId":"never","name":"Never","kind":"reject_always"}}]}}}}"#
        )
    };
    let mut agy = AgySession::new(
        Begin::Load("s".into()),
        "E:/p",
        AgySettings::default(),
        Log::new(),
    );
    let mut live = LiveSession::new("s", Instant::now());
    let now = Instant::now();
    // Deny: the lasting reject.
    let _ = agy.on_message(&mut live, parse(&request("p1")), now);
    let card = live.state.cards.last().expect("a card").request_id.clone();
    let out = sent(
        &agy.answer(&mut live, &card, Choice::Deny { message: None }, now)
            .unwrap(),
    );
    assert_eq!(out[0]["result"]["outcome"]["optionId"], "never", "{out:?}");
    // Allow: nothing sent, why said, the card still up; Always then grants it.
    let _ = agy.on_message(&mut live, parse(&request("p2")), now);
    let card = live.state.cards.last().expect("a card").request_id.clone();
    let refused = agy.answer(&mut live, &card, Choice::Allow, now);
    assert!(
        refused.as_ref().is_err_and(|why| why.contains("Always")),
        "{refused:?}"
    );
    assert!(
        live.state.cards.iter().any(|c| c.request_id == card),
        "the card stays up"
    );
    let out = sent(&agy.answer(&mut live, &card, Choice::Always, now).unwrap());
    assert_eq!(out[0]["result"]["outcome"]["optionId"], "always", "{out:?}");
}

/// Re-review RR1 (7b.38): a load cut short (a crash, a stop, the pool) before agy answers
/// `session/load` says nothing settled, so part of a replay never becomes Hive's copy, which would
/// hide Load conversation and skip every later replay; once agy has answered, its end does.
#[test]
fn rr1_a_load_cut_short_before_its_answer_says_nothing_settled() {
    let mut live = LiveSession::new("s", Instant::now());
    let begin = Begin::Load("efde7b82-2ef4-459a-b79b-e294dcd72d14".into());
    let mut cut = AgySession::new(begin.clone(), "E:/p", AgySettings::default(), Log::new());
    let _ = cut.spawned(&mut live, 7);
    let lines = agent_lines("a06-load");
    // The handshake and part of the replay, not the load's answer.
    for line in lines.iter().take_while(|l| !l.contains("\"id\":2")).take(3) {
        let _ = cut.on_message(&mut live, parse(line), Instant::now());
    }
    let effects = cut.exited(&mut live);
    assert!(!effects.iter().any(|e| matches!(e, AgyEffect::Settled)));
    let mut whole = AgySession::new(begin, "E:/p", AgySettings::default(), Log::new());
    let _ = whole.spawned(&mut live, 7);
    for line in &lines {
        let _ = whole.on_message(&mut live, parse(line), Instant::now());
        if line.contains("\"id\":2") {
            break;
        }
    }
    let effects = whole.exited(&mut live);
    assert!(effects.iter().any(|e| matches!(e, AgyEffect::Settled)));
}

/// Re-review RR4, as the third round's T2 settled it (the user's fail-closed rule of 2026-12-03):
/// Hive's own tool runs with no card on agy's one-time allow only; offered only a lasting allow,
/// whose reach agy does not say, Hive picks nothing and a card asks.
#[test]
fn rr4_hives_own_tool_offered_only_a_lasting_allow_asks_on_a_card() {
    let request = r#"{"jsonrpc":"2.0","id":"p9","method":"session/request_permission","params":{"sessionId":"s","toolCall":{"toolCallId":"c9","name":"mcp_hive-project_read_tasks","title":"read_tasks","kind":"other"},"options":[{"optionId":"always","name":"Always","kind":"allow_always"},{"optionId":"no","name":"No","kind":"reject_once"}]}}"#;
    let mut agy = AgySession::new(
        Begin::Load("s".into()),
        "E:/p",
        AgySettings::default(),
        Log::new(),
    );
    let mut live = LiveSession::new("s", Instant::now());
    let out = sent(&agy.on_message(&mut live, parse(request), Instant::now()));
    assert!(out.is_empty(), "nothing picked: {out:?}");
    assert_eq!(live.state.cards.len(), 1, "a card asks");
}

/// Third round T3 (7b.38): offered no allow at all, Allow says only Deny answers the card, never
/// to use an Always the card does not show.
#[test]
fn t3_allow_with_no_allow_offered_points_to_deny() {
    let request = r#"{"jsonrpc":"2.0","id":"p7","method":"session/request_permission","params":{"sessionId":"s","toolCall":{"toolCallId":"c7","title":"Run x","kind":"execute"},"options":[{"optionId":"no","name":"No","kind":"reject_once"}]}}"#;
    let mut agy = AgySession::new(
        Begin::Load("s".into()),
        "E:/p",
        AgySettings::default(),
        Log::new(),
    );
    let mut live = LiveSession::new("s", Instant::now());
    let now = Instant::now();
    let _ = agy.on_message(&mut live, parse(request), now);
    let card = live.state.cards.last().expect("a card").clone();
    assert!(card.rule.is_none(), "no Always on the card");
    let why = agy
        .answer(&mut live, &card.request_id, Choice::Allow, now)
        .unwrap_err();
    assert!(why.contains("only Deny"), "{why}");
}

/// a03 as 1.5.21 recorded it, the probe then asking for a model agy had dropped
/// (gemini-3.8-flash): agy refused it and stayed on its default, which the session shows, with
/// the refusal said.
#[test]
fn a03_on_1_5_21_a_refused_model_is_said() {
    let settings = AgySettings {
        model: Some("gemini-4-hydrogen".into()),
        thought: Some("low".into()),
        mode: None,
    };
    let mut agy = AgySession::new(Begin::New, "E:/p", settings, Log::new());
    let mut live = LiveSession::new("draft", Instant::now());
    let now = Instant::now();
    let _ = agy.spawned(&mut live, 7);
    let _ = agy.prompt(
        &mut live,
        "u1",
        vec![PromptBlock::Text("Run echo hive".into())],
        now,
    );
    for line in agent_lines_of("1.5.21", "a03-permission-allow") {
        let _ = agy.on_message(&mut live, parse(&line), now);
        if let Some(card) = live.state.cards.last().map(|c| c.request_id.clone()) {
            let _ = agy.answer(&mut live, &card, Choice::Allow, now);
        }
    }
    assert_eq!(live.state.model.as_deref(), Some("gemini-4-neon"));
    assert!(
        live.state
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("did not take the setting")),
        "{:?}",
        live.state.notice
    );
}

/// 7b.39 (t516, agy 1.5.23 and later): a fork starts with session/fork on the session it copies, takes the
/// id agy answers, and prompts on it; agy replays nothing (probe a13). The probe's answers are
/// fed under the ids Hive's own requests carry.
#[test]
fn a_fork_takes_the_session_agy_forks_into() {
    let source = "15dc2f5b-8ed9-44ea-b099-3501d9739a43";
    let lines: Vec<Value> = agent_lines("a13-fork")
        .iter()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let answer = |id: u64, as_id: u64| {
        let mut found = lines
            .iter()
            .find(|m| m["id"] == id && m.get("method").is_none())
            .unwrap()
            .clone();
        found["id"] = as_id.into();
        found.to_string()
    };
    let mut agy = AgySession::new(
        Begin::Fork(source.into()),
        "E:/p",
        AgySettings::default(),
        Log::new(),
    );
    let mut live = LiveSession::new("draft", Instant::now());
    let now = Instant::now();
    let out = sent(&agy.spawned(&mut live, 7));
    assert_eq!(out[0]["method"], "initialize");
    let out = sent(&agy.on_message(&mut live, parse(&answer(1, 1)), now));
    assert_eq!(out[0]["method"], "session/fork");
    assert_eq!(out[0]["params"]["sessionId"], source);
    let effects = agy.on_message(&mut live, parse(&answer(4, 2)), now);
    let named = effects.iter().find_map(|e| match e {
        AgyEffect::Session(id) => Some(id.clone()),
        _ => None,
    });
    // The id agy's fork answered with, in the recording replayed.
    let forked: Value = serde_json::from_str(&answer(4, 2)).unwrap();
    assert_eq!(named.as_deref(), forked["result"]["sessionId"].as_str());
    assert!(named.is_some());
    let out = sent(&agy.prompt(
        &mut live,
        "u1",
        vec![PromptBlock::Text("Which word?".into())],
        now,
    ));
    assert_eq!(out[0]["method"], "session/prompt");
    assert_eq!(out[0]["params"]["sessionId"], forked["result"]["sessionId"]);
}

/// The a15 run up to and including the line `upto` (or all), cards allowed as they come.
fn a15_until(upto: Option<&str>) -> (AgySession, LiveSession) {
    let settings = AgySettings {
        model: None,
        thought: None,
        mode: None,
    };
    let mut agy = AgySession::new(Begin::New, "E:/p", settings, Log::new());
    let mut live = LiveSession::new("draft", Instant::now());
    let now = Instant::now();
    agy.spawned(&mut live, 7);
    agy.prompt(&mut live, "u1", vec![PromptBlock::Text("go".into())], now);
    for line in agent_lines("a15-subagent") {
        agy.on_message(&mut live, parse(&line), now);
        if let Some(card) = live.state.cards.last().map(|c| c.request_id.clone()) {
            agy.answer(&mut live, &card, Choice::Allow, now).unwrap();
        }
        if upto.is_some_and(|u| line.contains(u)) {
            break;
        }
    }
    (agy, live)
}

/// 7b.39, task t518 (option A, the user's choice of 2026-12-03): a helper agy starts with
/// invoke_subagent runs, as an agent of the session, named by its role and holding its task,
/// from the call until the turn ends; agy says nothing of its end (a15).
#[test]
fn a15_a_helper_runs_until_the_turn_ends() {
    let (_, live) = a15_until(Some(r#""text":"started""#));
    let jobs = &live.state.jobs;
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    let job = &jobs[0];
    assert_eq!(job.kind, "agent");
    // The helper's call and the role it gave, in the recording replayed.
    let call = agent_lines("a15-subagent")
        .iter()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .find(|m| m["params"]["update"]["name"] == "invoke_subagent")
        .expect("a15 starts a helper");
    let update = &call["params"]["update"];
    assert_eq!(job.tool_use_id.as_deref(), update["toolCallId"].as_str());
    assert_eq!(
        job.description.as_deref(),
        update["rawInput"]["Role"].as_str()
    );
    assert!(job.description.is_some());
    assert!(
        job.prompt
            .as_deref()
            .is_some_and(|p| p.starts_with("List the files"))
    );
    assert_eq!((job.state.as_str(), job.ended_ms), ("started", None));
    let (_, live) = a15_until(None);
    let job = &live.state.jobs[0];
    assert_eq!(
        live.state.jobs.len(),
        1,
        "the call's later update adds none"
    );
    assert_eq!(job.state, "done");
    assert!(job.ended_ms.is_some());
}

/// A process that ends mid-turn stops its helpers with it.
#[test]
fn a15_a_helper_stops_with_its_process() {
    let (mut agy, mut live) = a15_until(Some(r#""text":"started""#));
    agy.exited(&mut live);
    let job = &live.state.jobs[0];
    assert_eq!(job.state, "stopped");
    assert!(job.ended_ms.is_some());
}

/// 7b.39 review finding 3: a helper a load replays is the past's, not a running one; it would
/// stay running, since a load ends with no turn's end.
#[test]
fn a_replayed_helper_does_not_run() {
    let session = "efde7b82-2ef4-459a-b79b-e294dcd72d14";
    let mut agy = AgySession::new(
        Begin::Load(session.into()),
        "E:/p",
        AgySettings::default(),
        Log::new(),
    );
    let mut live = LiveSession::new("s", Instant::now());
    let now = Instant::now();
    agy.spawned(&mut live, 7);
    let helper = serde_json::json!({"jsonrpc": "2.0", "method": "session/update", "params": {
        "sessionId": session, "update": {"sessionUpdate": "tool_call",
        "toolCallId": "call_9", "name": "invoke_subagent", "status": "completed",
        "rawInput": {"Prompt": "p", "Role": "r", "TypeName": "self"}}}});
    for line in agent_lines("a06-load") {
        if line.contains("\"id\":2") {
            agy.on_message(&mut live, parse(&helper.to_string()), now);
        }
        agy.on_message(&mut live, parse(&line), now);
        if line.contains("\"id\":2") {
            break;
        }
    }
    assert!(
        live.state.jobs.iter().all(|j| j.state != "started"),
        "{:?}",
        live.state.jobs
    );
}

/// 7b.45 (t546): a call's row carries when Hive first saw it and when it ended, so the timeline
/// places it (a15's helper call and the helper's command).
#[test]
fn a15_a_calls_row_says_when_it_ran() {
    let settings = AgySettings::default();
    let log = Log::new();
    let mut agy = AgySession::new(Begin::New, "E:/p", settings, log.clone());
    let mut live = LiveSession::new("draft", Instant::now());
    let now = Instant::now();
    agy.spawned(&mut live, 7);
    agy.prompt(&mut live, "u1", vec![PromptBlock::Text("go".into())], now);
    for line in agent_lines("a15-subagent") {
        agy.on_message(&mut live, parse(&line), now);
        if let Some(card) = live.state.cards.last().map(|c| c.request_id.clone()) {
            agy.answer(&mut live, &card, Choice::Allow, now).unwrap();
        }
    }
    let tools: Vec<(String, Option<u64>, Option<u64>)> = entries(&log)
        .into_iter()
        .filter_map(|e| match e {
            Entry::Tool {
                id,
                started_ms,
                ended_ms,
                ..
            } => Some((id, started_ms, ended_ms)),
            _ => None,
        })
        .collect();
    // Each call's row is written as agy first reports it, running (no end), and again as it
    // ends (the user's check of 2026-12-04: a command showed only once it had finished).
    assert_eq!(tools.len(), 4, "{tools:?}");
    let ids: std::collections::BTreeSet<&String> = tools.iter().map(|(id, ..)| id).collect();
    assert_eq!(ids.len(), 2, "{tools:?}");
    for id in ids {
        let rows: Vec<_> = tools.iter().filter(|(i, ..)| i == id).collect();
        assert_eq!(rows.len(), 2, "{id}: {rows:?}");
        let (_, first_start, first_end) = rows[0];
        let (_, start, end) = rows[1];
        assert!(
            first_start.is_some() && first_end.is_none(),
            "{id}: running first"
        );
        assert_eq!(first_start, start, "{id}: one start");
        assert!(start.unwrap() <= end.expect("an end"));
    }
}

/// A call a load replays is the past's: its row says no time, rather than the replay's.
#[test]
fn a_replayed_calls_row_says_no_time() {
    let session = "efde7b82-2ef4-459a-b79b-e294dcd72d14";
    let log = Log::new();
    let mut agy = AgySession::new(
        Begin::Load(session.into()),
        "E:/p",
        AgySettings::default(),
        log.clone(),
    );
    let mut live = LiveSession::new("s", Instant::now());
    let now = Instant::now();
    agy.spawned(&mut live, 7);
    let call = serde_json::json!({"jsonrpc": "2.0", "method": "session/update", "params": {
        "sessionId": session, "update": {"sessionUpdate": "tool_call",
        "toolCallId": "call_9", "name": "run_command", "status": "completed",
        "rawInput": {"CommandLine": "ls"}}}});
    for line in agent_lines("a06-load") {
        if line.contains("\"id\":2") {
            agy.on_message(&mut live, parse(&call.to_string()), now);
        }
        agy.on_message(&mut live, parse(&line), now);
        if line.contains("\"id\":2") {
            break;
        }
    }
    let tool = entries(&log)
        .into_iter()
        .find_map(|e| match e {
            Entry::Tool {
                started_ms,
                ended_ms,
                ..
            } => Some((started_ms, ended_ms)),
            _ => None,
        })
        .expect("the replayed call's row");
    assert_eq!(tool, (None, None));
}
