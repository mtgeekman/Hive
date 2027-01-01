//! The Codex session's state machine alone (7b.28): what it sends for each answer and line,
//! which fake-codex, matching lines by method only, cannot check.

use super::*;
use hive_protocol::codex::parse;
use std::collections::BTreeMap;

fn session() -> (CodexSession, LiveSession) {
    let mut codex = CodexSession::new(Begin::Start, "E:/p", TurnSettings::default());
    let mut live = LiveSession::new("t", Instant::now());
    let _ = codex.spawned(&mut live, 7);
    (codex, live)
}

/// The thread made ready: initialize answered, then thread/resume (a new thread would wait for a
/// message, 7b.29).
fn ready() -> (CodexSession, LiveSession) {
    ready_on("th-1")
}

/// `ready` on the thread a recording's lines name.
fn ready_on(thread: &str) -> (CodexSession, LiveSession) {
    let mut codex = CodexSession::new(
        Begin::Resume(thread.into()),
        "E:/p",
        TurnSettings::default(),
    );
    let mut live = LiveSession::new("t", Instant::now());
    let _ = codex.spawned(&mut live, 7);
    let now = Instant::now();
    let _ = codex.on_message(&mut live, parse(r#"{"id":1,"result":{}}"#), now);
    let answer = json!({"id": 2, "result": {"thread": {"id": thread}, "model": "gpt-5.6-luna"}});
    let effects = codex.on_message(&mut live, parse(&answer.to_string()), now);
    assert!(effects.contains(&CodexEffect::Thread(thread.into())));
    (codex, live)
}

fn sent(effects: &[CodexEffect]) -> Vec<Value> {
    effects
        .iter()
        .filter_map(|e| match e {
            CodexEffect::Send(line) => Some(line.to_value()),
            _ => None,
        })
        .collect()
}

fn card(codex: &mut CodexSession, live: &mut LiveSession, line: &str) -> String {
    let _ = codex.on_message(live, parse(line), Instant::now());
    live.state.cards.last().expect("a card").request_id.clone()
}

const COMMAND: &str = r#"{"method":"item/commandExecution/requestApproval","id":5,"params":{"threadId":"th-1","turnId":"u","itemId":"exec-1","command":"echo hive","cwd":"E:/p","reason":"May I?"}}"#;

/// 7b.29: a new thread starts with the draft's first message, never on a warm process alone, so
/// a draft's tab that is never used leaves no thread.
#[test]
fn a_new_thread_starts_with_its_first_message_and_a_resume_at_once() {
    let (mut codex, mut live) = session();
    let now = Instant::now();
    let effects = codex.on_message(&mut live, parse(r#"{"id":1,"result":{}}"#), now);
    let lines = sent(&effects);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0]["method"], "initialized");
    let lines = sent(&codex.prompt(&mut live, "u1", "hello", now));
    assert_eq!(lines[0]["method"], "thread/start");
    assert_eq!(lines[0]["params"]["approvalPolicy"], "on-request");
    assert_eq!(lines[0]["params"]["sandbox"], "workspace-write");
    assert_eq!(lines[0]["params"]["cwd"], "E:/p");
    assert!(
        sent(&codex.prompt(&mut live, "u2", "again", now)).is_empty(),
        "one thread/start, whatever waits"
    );
    let mut resumed = CodexSession::new(
        Begin::Resume("th-9".into()),
        "E:/p",
        TurnSettings::default(),
    );
    let _ = resumed.spawned(&mut live, 7);
    let lines =
        sent(&resumed.on_message(&mut live, parse(r#"{"id":1,"result":{}}"#), Instant::now()));
    assert_eq!(lines[1]["method"], "thread/resume");
    assert_eq!(lines[1]["params"]["threadId"], "th-9");
}

/// Review of 7b.50, finding 4: a message Codex refuses outright is a failure its caller reads,
/// with why and none of the reply before it.
#[test]
fn a_refused_message_is_the_last_reply_as_a_failure() {
    let (mut codex, mut live) = ready();
    live.last_reply = Some(("An earlier answer.".into(), false));
    let now = Instant::now();
    let id = sent(&codex.prompt(&mut live, "u1", "hello", now))[0]["id"].clone();
    let refusal = json!({"id": id, "error": {"code": -32600, "message": "model not found"}});
    let _ = codex.on_message(&mut live, parse(&refusal.to_string()), now);
    assert_eq!(live.last_reply, Some(("model not found".into(), true)));
}

/// A new agent's session asked to run sandboxed if it can, its first message waiting and
/// `initialize` answered: what that answer sent, `windowsSandbox/readiness` being id 3.
fn held(refresh: bool) -> (CodexSession, LiveSession, Vec<Value>) {
    let mut codex = CodexSession::new(Begin::Start, "E:/p", TurnSettings::default());
    let mut live = LiveSession::new("t", Instant::now());
    codex.set_refresh(refresh);
    codex.sandboxed_if_ready(Instant::now());
    let _ = codex.spawned(&mut live, 7);
    let now = Instant::now();
    assert!(sent(&codex.prompt(&mut live, "u1", "hello", now)).is_empty());
    let lines = sent(&codex.on_message(&mut live, parse(r#"{"id":1,"result":{}}"#), now));
    (codex, live, lines)
}

/// 7b.50: an agent that would run sandboxed waits for this process's word on the sandbox, and
/// its thread starts on the preset the answer allows.
#[test]
fn a_held_thread_starts_on_what_the_sandboxs_readiness_allows() {
    for (answer, approval, told) in [
        (r#"{"id":3,"result":{"status":"ready"}}"#, "never", true),
        (
            r#"{"id":3,"result":{"status":"notConfigured"}}"#,
            "on-request",
            false,
        ),
        (
            r#"{"id":3,"error":{"code":-32601,"message":"no such method"}}"#,
            "on-request",
            false,
        ),
    ] {
        let (mut codex, mut live, lines) = held(true);
        let methods: Vec<_> = lines.iter().map(|l| l["method"].clone()).collect();
        assert_eq!(
            methods,
            ["initialized", "model/list", "windowsSandbox/readiness"],
            "no thread before the answer"
        );
        let effects = codex.on_message(&mut live, parse(answer), Instant::now());
        assert_eq!(effects.contains(&CodexEffect::Sandboxed), told, "{answer}");
        let lines = sent(&effects);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert_eq!(lines[0]["method"], "thread/start");
        assert_eq!(lines[0]["params"]["approvalPolicy"], approval, "{answer}");
        assert_eq!(lines[0]["params"]["sandbox"], "workspace-write");
        let later = Instant::now() + SANDBOX_WAIT * 2;
        assert!(codex.tick(later).is_empty(), "started once");
    }
}

/// 7b.50: readiness that never comes starts the thread on the preset that asks, and an answer
/// after that changes nothing.
#[test]
fn a_held_thread_starts_asking_when_no_answer_comes() {
    let (mut codex, mut live, _) = held(true);
    let now = Instant::now();
    assert!(codex.tick(now).is_empty(), "still waiting");
    let lines = sent(&codex.tick(now + SANDBOX_WAIT));
    assert_eq!(lines[0]["method"], "thread/start");
    assert_eq!(lines[0]["params"]["approvalPolicy"], "on-request");
    let late = parse(r#"{"id":3,"result":{"status":"ready"}}"#);
    assert!(codex.on_message(&mut live, late, now).is_empty());
    assert_eq!(codex.settings_mut().preset, Preset::Default);
}

/// 7b.50: a preset the user picks while the thread is held is the one it starts on.
#[test]
fn a_held_thread_keeps_the_preset_the_user_picked() {
    let (mut codex, mut live, _) = held(true);
    codex.set_preset(Preset::ReadOnly);
    let ready = parse(r#"{"id":3,"result":{"status":"ready"}}"#);
    let effects = codex.on_message(&mut live, ready, Instant::now());
    assert!(!effects.contains(&CodexEffect::Sandboxed));
    assert_eq!(sent(&effects)[0]["params"]["sandbox"], "read-only");
}

/// 7b.50: a process that does not ask for readiness holds nothing.
#[test]
fn a_process_that_asks_no_readiness_holds_no_thread() {
    let (_, _, lines) = held(false);
    assert_eq!(lines[1]["method"], "thread/start");
}

#[test]
fn a_message_waits_for_the_thread_and_for_the_turn_that_runs() {
    let (mut codex, mut live) = session();
    let now = Instant::now();
    assert!(
        sent(&codex.prompt(&mut live, "u1", "first", now)).is_empty(),
        "no thread yet"
    );
    let _ = codex.on_message(&mut live, parse(r#"{"id":1,"result":{}}"#), now);
    let effects = codex.on_message(
        &mut live,
        parse(r#"{"id":2,"result":{"thread":{"id":"th-1"}}}"#),
        now,
    );
    let lines = sent(&effects);
    assert_eq!(
        lines[0]["method"], "turn/start",
        "sent once the thread is ready"
    );
    assert_eq!(lines[0]["params"]["input"][0]["text"], "first");
    assert!(live.working());
    assert!(
        sent(&codex.prompt(&mut live, "u2", "second", now)).is_empty(),
        "a turn runs"
    );
    let done = codex.on_message(
        &mut live,
        parse(r#"{"method":"turn/completed","params":{"threadId":"th-1","turn":{"id":"t1","status":"completed"}}}"#),
        now,
    );
    assert_eq!(sent(&done)[0]["params"]["input"][0]["text"], "second");
    assert_eq!(live.state.turns, 1);
}

#[test]
fn allow_always_and_deny_answer_a_command_as_codex_reads_them() {
    for (choice, decision) in [
        (Choice::Allow, "accept"),
        (Choice::Always, "acceptForSession"),
        (Choice::Deny { message: None }, "decline"),
    ] {
        let (mut codex, mut live) = ready();
        let id = card(&mut codex, &mut live, COMMAND);
        let card = &live.state.cards[0];
        assert_eq!(card.tool, "Bash");
        assert_eq!(card.description.as_deref(), Some("May I?"));
        assert_eq!(card.tool_use_id.as_deref(), Some("exec-1"));
        let lines = sent(
            &codex
                .answer(&mut live, &id, choice, Instant::now())
                .unwrap(),
        );
        assert_eq!(
            lines[0],
            json!({"jsonrpc": "2.0", "id": 5, "result": {"decision": decision}})
        );
        assert!(live.state.cards.is_empty());
        assert!(
            codex
                .answer(&mut live, &id, Choice::Allow, Instant::now())
                .is_err(),
            "once"
        );
    }
}

#[test]
fn a_file_change_card_shows_the_change_its_item_started_with() {
    let (mut codex, mut live) = ready();
    let now = Instant::now();
    let _ = codex.on_message(
        &mut live,
        parse(r#"{"method":"item/started","params":{"threadId":"th-1","turnId":"u","item":{"type":"fileChange","id":"exec-2","changes":[{"path":"E:/p/a.txt","kind":{"type":"add"},"diff":"hive\n"}],"status":"inProgress"}}}"#),
        now,
    );
    let id = card(
        &mut codex,
        &mut live,
        r#"{"method":"item/fileChange/requestApproval","id":6,"params":{"threadId":"th-1","turnId":"u","itemId":"exec-2"}}"#,
    );
    assert_eq!(live.state.cards[0].tool, "Edit");
    assert!(live.state.cards[0].input.contains("a.txt"));
    let lines = sent(&codex.answer(&mut live, &id, Choice::Allow, now).unwrap());
    assert_eq!(lines[0]["result"], json!({"decision": "accept"}));
}

#[test]
fn a_question_is_answered_by_its_ids_and_a_skip_answers_nothing() {
    let question = r#"{"method":"item/tool/requestUserInput","id":7,"params":{"threadId":"th-1","turnId":"u","itemId":"c","isBlocking":true,"questions":[{"id":"color","header":"Color","question":"Which color?","options":[{"label":"Red"},{"label":"Blue"}]}]}}"#;
    let (mut codex, mut live) = ready();
    let id = card(&mut codex, &mut live, question);
    let q = &live.state.cards[0].questions[0];
    assert_eq!(q.question, "Which color?");
    assert_eq!(q.options.len(), 2);
    let answers = BTreeMap::from([("color".to_owned(), "Blue".to_owned())]);
    let choice = Choice::Answers {
        answers,
        notes: BTreeMap::new(),
    };
    let lines = sent(
        &codex
            .answer(&mut live, &id, choice, Instant::now())
            .unwrap(),
    );
    assert_eq!(
        lines[0]["result"],
        json!({"answers": {"color": {"answers": ["Blue"]}}})
    );
    let id = card(&mut codex, &mut live, question);
    let lines = sent(
        &codex
            .answer(
                &mut live,
                &id,
                Choice::Deny { message: None },
                Instant::now(),
            )
            .unwrap(),
    );
    assert_eq!(lines[0]["result"], json!({"answers": {}}));
}

/// 7b.42, item 4: Codex names each question by an id, and two may ask the same words under
/// different headers. Keyed by their text, the second answer wrote over the first and one id
/// went unanswered.
#[test]
fn two_questions_of_the_same_words_are_each_answered_by_their_own_id() {
    let question = r#"{"method":"item/tool/requestUserInput","id":7,"params":{"threadId":"th-1","turnId":"u","itemId":"c","isBlocking":true,"questions":[{"id":"fg","header":"Text","question":"Which color?","options":[{"label":"Red"},{"label":"Blue"}]},{"id":"bg","header":"Page","question":"Which color?","options":[{"label":"Red"},{"label":"Blue"}]}]}}"#;
    let (mut codex, mut live) = ready();
    let id = card(&mut codex, &mut live, question);
    // The card says each question's id, which keys its answer.
    let shown = serde_json::to_value(&live.state.cards[0].questions).unwrap();
    assert_eq!(shown[0]["id"], "fg");
    assert_eq!(shown[1]["id"], "bg");
    let answers = BTreeMap::from([
        ("fg".to_owned(), "Red".to_owned()),
        ("bg".to_owned(), "Blue".to_owned()),
    ]);
    let choice = Choice::Answers {
        answers,
        notes: BTreeMap::new(),
    };
    let lines = sent(
        &codex
            .answer(&mut live, &id, choice, Instant::now())
            .unwrap(),
    );
    assert_eq!(
        lines[0]["result"],
        json!({"answers": {"fg": {"answers": ["Red"]}, "bg": {"answers": ["Blue"]}}})
    );
}

/// The example was an MCP server's question until 7b.36 served it (below).
#[test]
fn a_request_hive_does_not_serve_is_refused_not_left_waiting() {
    let (mut codex, mut live) = ready();
    let effects = codex.on_message(
        &mut live,
        parse(r#"{"method":"attestation/generate","id":8,"params":{}}"#),
        Instant::now(),
    );
    let lines = sent(&effects);
    assert_eq!(lines[0]["id"], 8);
    assert!(
        lines[0]["error"]["message"]
            .as_str()
            .unwrap()
            .contains("attestation/generate")
    );
    assert!(live.state.cards.is_empty());
}

/// The `mcpServer/elicitation/request` lines probe c19 recorded (Codex 0.169.0), by their id: 0
/// the server's question outside a turn, 2 Codex's approval of the MCP tool in a turn, 3 the
/// server's question in that turn.
fn c19(id: u64) -> String {
    let file = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/codex-0.169.0/stream/c19-mcp-elicitation.jsonl");
    std::fs::read_to_string(file)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .find(|r| r["msg"]["method"] == "mcpServer/elicitation/request" && r["msg"]["id"] == id)
        .map(|r| r["msg"].to_string())
        .unwrap_or_else(|| panic!("c19 holds request {id}"))
}

fn value(name: &str, value: crate::elicit::Value_) -> crate::elicit::FieldValue {
    crate::elicit::FieldValue {
        name: name.into(),
        value,
    }
}

/// 7b.36 (deferred from 7b.35): an MCP server's question in a Codex session is the question card
/// a Claude session's is; the form, checked, is sent as Codex takes it, as the recording's
/// answers were.
#[test]
fn an_mcp_servers_question_is_a_card_answered_in_codexs_terms() {
    use crate::elicit::{ElicitReply, Value_};
    let (mut codex, mut live) = ready();
    let now = Instant::now();
    assert!(codex.on_message(&mut live, parse(&c19(3)), now).is_empty());
    assert!(live.state.cards.is_empty(), "a question, not a permission");
    let card = live.state.elicitations[0].clone();
    assert_eq!(card.server, "hive-ask");
    assert_eq!(card.message, "Which colour should the probe use?");
    let names: Vec<&str> = card.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["colour", "loud", "note"]);
    // A required field left out is refused, and the card stays.
    let none = codex.answer_elicitation(
        &mut live,
        &card.request_id,
        ElicitReply::Accept { values: vec![] },
        now,
    );
    assert!(none.is_err());
    assert_eq!(live.state.elicitations.len(), 1);
    let filled = ElicitReply::Accept {
        values: vec![
            value("colour", Value_::Text("blue".into())),
            value("loud", Value_::Boolean(true)),
        ],
    };
    let lines = sent(
        &codex
            .answer_elicitation(&mut live, &card.request_id, filled, now)
            .unwrap(),
    );
    assert_eq!(lines[0]["id"], 3);
    assert_eq!(
        lines[0]["result"],
        json!({"action": "accept", "content": {"colour": "blue", "loud": true}, "_meta": null})
    );
    assert!(live.state.elicitations.is_empty());

    // Declined, outside a turn (request 0).
    let _ = codex.on_message(&mut live, parse(&c19(0)), now);
    let card = live.state.elicitations[0].request_id.clone();
    let lines = sent(
        &codex
            .answer_elicitation(&mut live, &card, ElicitReply::Decline, now)
            .unwrap(),
    );
    assert_eq!(lines[0]["id"], 0);
    assert_eq!(
        lines[0]["result"],
        json!({"action": "decline", "content": null, "_meta": null})
    );
    assert!(
        codex
            .answer_elicitation(&mut live, &card, ElicitReply::Decline, now)
            .is_err(),
        "answered once"
    );
}

/// 7b.36: Codex asks its approval of an MCP tool as an MCP question with an empty form, marked in
/// `_meta` (c19's request 2): a permission card naming the tool, Allow and Deny only.
#[test]
fn codexs_approval_of_an_mcp_tool_is_a_permission_card() {
    let (mut codex, mut live) = ready();
    let id = card(&mut codex, &mut live, &c19(2));
    assert!(live.state.elicitations.is_empty());
    let made = &live.state.cards[0];
    assert_eq!(made.tool, "mcp__hive-ask__ask");
    assert_eq!(
        made.description.as_deref(),
        Some("Allow the hive-ask MCP server to run tool \"ask\"?")
    );
    // Codex offers `persist: [session, always]`: Always, for this session (c20).
    assert_eq!(made.rule.as_deref(), Some(FOR_THIS_SESSION));
    let lines = sent(
        &codex
            .answer(&mut live, &id, Choice::Allow, Instant::now())
            .unwrap(),
    );
    assert_eq!(lines[0]["id"], 2);
    assert_eq!(
        lines[0]["result"],
        json!({"action": "accept", "content": {}, "_meta": null})
    );
    let id = card(&mut codex, &mut live, &c19(2));
    let lines = sent(
        &codex
            .answer(
                &mut live,
                &id,
                Choice::Deny { message: None },
                Instant::now(),
            )
            .unwrap(),
    );
    assert_eq!(
        lines[0]["result"],
        json!({"action": "decline", "content": null, "_meta": null})
    );
}

/// The turn c19's request 3 was asked in.
const C19_TURN: &str = "01a21383-c3bb-7a13-879f-17fdf16b7feb";

fn turn_ends(turn: &str) -> String {
    format!(
        r#"{{"method":"turn/completed","params":{{"threadId":"th-1","turn":{{"id":"{turn}","status":"completed","items":[]}}}}}}"#
    )
}

/// Codex's `error` notification, as 0.180.0's c22 recorded it.
fn codex_error(message: &str, will_retry: bool) -> String {
    json!({"method": "error", "params": {"error": {"message": message,
        "codexErrorInfo": {"responseStreamDisconnected": {"httpStatusCode": 429}}},
        "willRetry": will_retry, "threadId": "th-1", "turnId": "tu-1"}})
    .to_string()
}

/// A message sent ends what went wrong before, as on a Claude session.
#[test]
fn a_message_sent_takes_the_last_notice() {
    let now = Instant::now();
    let (mut codex, mut live) = ready();
    let _ = codex.on_message(&mut live, parse(&codex_error("stream lost", false)), now);
    assert_eq!(live.state.notice.as_deref(), Some("Codex: stream lost"));
    let hives = format!("{}: news]", crate::agent_runs::FROM_HIVE);
    let _ = codex.prompt(&mut live, "u0", &hives, now);
    assert!(live.state.notice.is_some(), "Hive's own message: unread");
    let _ = codex.prompt(&mut live, "u1", "go on", now);
    assert_eq!(live.state.notice, None);

    // Codex is still retrying: its notice waits for the turn to go on.
    let _ = codex.on_message(
        &mut live,
        parse(&codex_error("Reconnecting... 1/5", true)),
        now,
    );
    let _ = codex.prompt(&mut live, "u2", "and this", now);
    assert!(live.state.notice.is_some(), "still reconnecting");
}

/// Codex goes on after a lost connection without saying so: its "Reconnecting" goes with the
/// turn's next sign of life, and an error it does not retry stays.
#[test]
fn a_reconnecting_notice_goes_once_the_turn_goes_on() {
    let now = Instant::now();
    let item = r#"{"method":"item/started","params":{"threadId":"th-1","turnId":"tu-1","item":{"type":"agentMessage","id":"m1","text":""}}}"#;
    let delta = r#"{"method":"item/agentMessage/delta","params":{"threadId":"th-1","turnId":"tu-1","itemId":"m1","delta":"Hi"}}"#;
    let end = turn_ends("tu-1");
    for next in [item, delta, end.as_str()] {
        let (mut codex, mut live) = ready();
        let _ = codex.on_message(
            &mut live,
            parse(&codex_error("Reconnecting... 1/5", true)),
            now,
        );
        assert_eq!(
            live.state.notice.as_deref(),
            Some("Codex: Reconnecting... 1/5")
        );
        let _ = codex.on_message(
            &mut live,
            parse(&codex_error("Reconnecting... 2/5", true)),
            now,
        );
        live.changed = false;
        let _ = codex.on_message(&mut live, parse(next), now);
        assert_eq!(live.state.notice, None, "{next}");
        assert!(live.changed, "{next}");
    }

    let (mut codex, mut live) = ready();
    let _ = codex.on_message(
        &mut live,
        parse(&codex_error("Reconnecting... 5/5", true)),
        now,
    );
    let _ = codex.on_message(&mut live, parse(&codex_error("stream lost", false)), now);
    let _ = codex.on_message(&mut live, parse(item), now);
    assert_eq!(live.state.notice.as_deref(), Some("Codex: stream lost"));

    // Another notice that came since is not the retry's to take.
    let (mut codex, mut live) = ready();
    let _ = codex.on_message(
        &mut live,
        parse(&codex_error("Reconnecting... 1/5", true)),
        now,
    );
    live.state.notice = Some("another".into());
    let _ = codex.on_message(&mut live, parse(item), now);
    assert_eq!(live.state.notice.as_deref(), Some("another"));
}

/// A process Hive ends says nothing of its own, so the retry's notice goes with it.
#[test]
fn a_reconnecting_notice_goes_with_its_process() {
    let now = Instant::now();
    let (mut codex, mut live) = ready();
    let _ = codex.on_message(
        &mut live,
        parse(&codex_error("Reconnecting... 2/5", true)),
        now,
    );
    codex.exited(&mut live);
    assert_eq!(live.state.notice, None);

    let (mut codex, mut live) = ready();
    let _ = codex.on_message(&mut live, parse(&codex_error("stream lost", false)), now);
    codex.exited(&mut live);
    assert_eq!(live.state.notice.as_deref(), Some("Codex: stream lost"));
}

/// A subagent's thread runs on its parent's process: its errors are not the parent's.
#[test]
fn a_subagents_error_is_not_its_parents() {
    let now = Instant::now();
    for will_retry in [true, false] {
        let (mut codex, mut live) = ready_on("parent");
        let _ = codex.on_message(&mut live, parse(&codex_error("lost", will_retry)), now);
        assert_eq!(live.state.notice, None, "{will_retry}");
    }
    // One that names no thread is the session's.
    let (mut codex, mut live) = ready_on("parent");
    let unnamed = codex_error("lost", false).replace("threadId", "other");
    let _ = codex.on_message(&mut live, parse(&unnamed), now);
    assert_eq!(live.state.notice.as_deref(), Some("Codex: lost"));
}

/// 7b.36 review finding 3: a turn's end takes the questions that turn asked, and leaves one asked
/// outside any turn (c19's request 0, turnId null) waiting for the user's answer; a question
/// taken away is cancelled, so its server is not left waiting.
#[test]
fn a_turns_end_takes_its_own_questions_and_answers_them_cancelled() {
    let (mut codex, mut live) = ready();
    let now = Instant::now();
    let _ = codex.on_message(&mut live, parse(&c19(0)), now);
    let _ = codex.on_message(&mut live, parse(&c19(3)), now);
    assert_eq!(live.state.elicitations.len(), 2);
    let lines = sent(&codex.on_message(&mut live, parse(&turn_ends(C19_TURN)), now));
    assert_eq!(
        live.state.elicitations.len(),
        1,
        "the one outside the turn stays"
    );
    assert_eq!(live.state.elicitations[0].request_id, "codex-1");
    let cancelled: Vec<&Value> = lines.iter().filter(|l| l["id"] == 3).collect();
    assert_eq!(cancelled.len(), 1, "{lines:?}");
    assert_eq!(
        cancelled[0]["result"],
        json!({"action": "cancel", "content": null, "_meta": null})
    );
    // Another turn's end leaves it too.
    let _ = codex.on_message(&mut live, parse(&turn_ends("other")), now);
    assert_eq!(live.state.elicitations.len(), 1);
}

/// 7b.36 (deferred at its close, done in it): Always on Codex's approval of an MCP tool answers
/// accept with `_meta.persist: session`, which probe c20 (0.169.0) shows Codex keeps: the
/// tool's second call in the turn asked no approval.
#[test]
fn always_on_an_mcp_tools_approval_asks_codex_to_remember_it_for_the_session() {
    let file = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/codex-0.169.0/stream/c20-mcp-approval-persist.jsonl");
    let rows: Vec<Value> = std::fs::read_to_string(file)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let asked: Vec<&Value> = rows
        .iter()
        .filter(|r| r["msg"]["method"] == "mcpServer/elicitation/request")
        .map(|r| &r["msg"])
        .collect();
    let approvals = asked
        .iter()
        .filter(|m| m["params"]["_meta"]["codex_approval_kind"] == "mcp_tool_call")
        .count();
    assert_eq!(
        (approvals, asked.len()),
        (1, 3),
        "remembered: one approval, two questions"
    );

    let (mut codex, mut live) = ready();
    let id = card(&mut codex, &mut live, &asked[0].to_string());
    let lines = sent(
        &codex
            .answer(&mut live, &id, Choice::Always, Instant::now())
            .unwrap(),
    );
    assert_eq!(
        lines[0]["result"],
        json!({"action": "accept", "content": {}, "_meta": {"persist": "session"}})
    );
    // An approval that offers no persist gets no Always.
    let bare = asked[0]
        .to_string()
        .replace(r#""persist":["session","always"],"#, "");
    assert!(!bare.contains("persist"));
    let _ = card(&mut codex, &mut live, &bare);
    assert_eq!(live.state.cards.last().unwrap().rule, None);
}

/// 7b.36: a question goes with its turn's end, when Codex settles it elsewhere, and with the
/// process; one in a mode Hive shows no card for is declined at once, and said.
#[test]
fn a_question_goes_with_its_turn_its_settling_or_its_process() {
    let (mut codex, mut live) = ready();
    let now = Instant::now();
    let _ = codex.on_message(&mut live, parse(&c19(3)), now);
    let _ = codex.on_message(&mut live, parse(&turn_ends(C19_TURN)), now);
    assert!(live.state.elicitations.is_empty(), "the turn's end");
    let _ = codex.on_message(&mut live, parse(&c19(0)), now);
    let _ = codex.on_message(
        &mut live,
        parse(r#"{"method":"serverRequest/resolved","params":{"threadId":"th-1","requestId":0}}"#),
        now,
    );
    assert!(live.state.elicitations.is_empty(), "settled elsewhere");
    let _ = codex.on_message(&mut live, parse(&c19(0)), now);
    codex.exited(&mut live);
    assert!(codex.elicits.is_empty(), "the process's end");

    let url = c19(0).replace(r#""mode":"form""#, r#""mode":"url""#);
    let lines = sent(&codex.on_message(&mut live, parse(&url), now));
    assert_eq!(
        lines[0]["result"],
        json!({"action": "decline", "content": null, "_meta": null})
    );
    assert!(live.state.notice.as_deref().unwrap().contains("url mode"));
}

#[test]
fn a_sent_message_takes_its_items_id_and_its_reply_streams_under_its_own() {
    let (mut codex, mut live) = ready();
    let now = Instant::now();
    let _ = codex.prompt(&mut live, "hive-1", "hello", now);
    let _ = codex.on_message(
        &mut live,
        parse(r#"{"method":"item/started","params":{"threadId":"th-1","turnId":"u","item":{"type":"userMessage","id":"item-9","content":[]}}}"#),
        now,
    );
    assert_eq!(live.state.sent[0].uuid, "item-9", "its row is the item's");
    let effects = codex.on_message(
        &mut live,
        parse(r#"{"method":"item/agentMessage/delta","params":{"threadId":"th-1","turnId":"u","itemId":"msg_1","delta":"o"}}"#),
        now,
    );
    let CodexEffect::Text(delta) = &effects[0] else {
        panic!("{effects:?}")
    };
    assert_eq!(delta.message_id.as_deref(), Some("codex:msg_1"));
    assert_eq!(delta.text, "o");
    assert!(
        codex
            .on_message(
                &mut live,
                parse(r#"{"method":"item/completed","params":{"threadId":"th-1","turnId":"u","item":{"type":"agentMessage","id":"msg_1","text":"o"}}}"#),
                now,
            )
            .contains(&CodexEffect::Grew),
        "the rollout grew"
    );
}

#[test]
fn a_stop_before_the_turn_starts_waits_for_it() {
    let (mut codex, mut live) = ready();
    let now = Instant::now();
    let _ = codex.prompt(&mut live, "u1", "go", now);
    assert!(
        sent(&codex.interrupt(&mut live, now).unwrap()).is_empty(),
        "held"
    );
    let started = codex.on_message(
        &mut live,
        parse(r#"{"method":"turn/started","params":{"threadId":"th-1","turn":{"id":"t1","status":"inProgress"}}}"#),
        now,
    );
    let lines = sent(&started);
    assert_eq!(lines[0]["method"], "turn/interrupt");
    assert_eq!(lines[0]["params"]["turnId"], "t1");
    let again = sent(&codex.interrupt(&mut live, now).unwrap());
    assert_eq!(
        again[0]["method"], "turn/interrupt",
        "a running turn stops at once"
    );
}

#[test]
fn a_thread_that_does_not_start_fails_the_session() {
    let (mut codex, mut live) = session();
    let now = Instant::now();
    let _ = codex.prompt(&mut live, "u1", "hello", now);
    let _ = codex.on_message(&mut live, parse(r#"{"id":1,"result":{}}"#), now);
    let effects = codex.on_message(
        &mut live,
        parse(r#"{"id":2,"error":{"code":-1,"message":"not logged in"}}"#),
        now,
    );
    assert!(matches!(&effects[0], CodexEffect::Failed(why) if why.contains("not logged in")));
}

/// Review finding 1: a Stop held for a turn Codex then refuses goes with it, and the refused
/// message's copy goes as a Claude session's does, so the next turn is not stopped.
#[test]
fn a_refused_turn_takes_its_held_stop_and_its_copy() {
    let (mut codex, mut live) = ready();
    let now = Instant::now();
    let _ = codex.prompt(&mut live, "u1", "first", now);
    assert!(
        sent(&codex.interrupt(&mut live, now).unwrap()).is_empty(),
        "held"
    );
    let _ = codex.on_message(
        &mut live,
        parse(r#"{"id":3,"error":{"code":-1,"message":"busy"}}"#),
        now,
    );
    assert!(!live.working());
    let _ = codex.prompt(&mut live, "u2", "second", now);
    let started = codex.on_message(
        &mut live,
        parse(r#"{"method":"turn/started","params":{"threadId":"th-1","turn":{"id":"t2","status":"inProgress"}}}"#),
        now,
    );
    assert!(
        sent(&started).is_empty(),
        "no Stop for the next turn: {started:?}"
    );
    live.tick(
        now + std::time::Duration::from_secs(11),
        std::time::Duration::from_secs(60),
    );
    assert!(
        live.state.sent.iter().all(|s| s.uuid != "u1"),
        "the refused copy went: {:?}",
        live.state.sent
    );
}

/// Review finding 3: a message still waiting for its turn keeps its copy when another turn ends.
#[test]
fn a_waiting_message_keeps_its_copy_when_another_turn_ends() {
    let (mut codex, mut live) = ready();
    let now = Instant::now();
    let _ = codex.prompt(&mut live, "u1", "first", now);
    let _ = codex.on_message(
        &mut live,
        parse(r#"{"id":3,"result":{"turn":{"id":"t1"}}}"#),
        now,
    );
    let _ = codex.prompt(&mut live, "u2", "second", now);
    let _ = codex.prompt(&mut live, "u3", "third", now);
    let _ = codex.on_message(
        &mut live,
        parse(r#"{"method":"turn/completed","params":{"threadId":"th-1","turn":{"id":"t1","status":"completed"}}}"#),
        now,
    );
    live.tick(
        now + std::time::Duration::from_secs(11),
        std::time::Duration::from_secs(60),
    );
    let left: Vec<&str> = live.state.sent.iter().map(|s| s.uuid.as_str()).collect();
    assert!(left.contains(&"u3"), "still waiting, still shown: {left:?}");
}

/// Review finding 4: a question's answer is one, commas and all.
#[test]
fn an_answer_with_a_comma_is_one_answer() {
    let question = r#"{"method":"item/tool/requestUserInput","id":7,"params":{"threadId":"th-1","turnId":"u","itemId":"c","isBlocking":true,"questions":[{"id":"q","header":"Q","question":"Overwrite?","options":[{"label":"Yes, overwrite it"},{"label":"No"}]}]}}"#;
    let (mut codex, mut live) = ready();
    let id = card(&mut codex, &mut live, question);
    let answers = BTreeMap::from([("q".to_owned(), "Yes, overwrite it".to_owned())]);
    let lines = sent(
        &codex
            .answer(
                &mut live,
                &id,
                Choice::Answers {
                    answers,
                    notes: BTreeMap::new(),
                },
                Instant::now(),
            )
            .unwrap(),
    );
    assert_eq!(
        lines[0]["result"],
        json!({"answers": {"q": {"answers": ["Yes, overwrite it"]}}})
    );
}

/// Review finding 2: a thread that ran no turn has no rollout, so it cannot be resumed; the
/// failure says so in the user's terms.
#[test]
fn a_thread_with_no_rollout_says_why_it_cannot_resume() {
    let mut codex = CodexSession::new(
        Begin::Resume("th-9".into()),
        "E:/p",
        TurnSettings::default(),
    );
    let mut live = LiveSession::new("th-9", Instant::now());
    let _ = codex.spawned(&mut live, 7);
    let now = Instant::now();
    let _ = codex.on_message(&mut live, parse(r#"{"id":1,"result":{}}"#), now);
    let effects = codex.on_message(
        &mut live,
        parse(r#"{"id":2,"error":{"code":-1,"message":"no rollout found for thread id th-9"}}"#),
        now,
    );
    assert!(
        matches!(&effects[0], CodexEffect::Failed(why) if why.contains("before its first message") && !why.contains("  ")),
        "{effects:?}"
    );
}

/// 7b.29: the thread starts on the draft's model and preset, and each turn carries the settings
/// as they are when it starts, so a pick between turns reaches the next one.
#[test]
fn each_turn_runs_on_the_settings_as_they_are_then() {
    let settings = TurnSettings {
        model: Some("gpt-5.6-luna".into()),
        effort: Some("low".into()),
        preset: Preset::ReadOnly,
    };
    let mut codex = CodexSession::new(Begin::Start, "E:/p", settings);
    let mut live = LiveSession::new("t", Instant::now());
    let now = Instant::now();
    let _ = codex.spawned(&mut live, 7);
    let _ = codex.on_message(&mut live, parse(r#"{"id":1,"result":{}}"#), now);
    let start = sent(&codex.prompt(&mut live, "u1", "first", now));
    assert_eq!(start[0]["params"]["model"], "gpt-5.6-luna");
    assert_eq!(start[0]["params"]["sandbox"], "read-only");
    // Codex's answer names its default; the session's own choice is what shows.
    let turn = sent(&codex.on_message(
        &mut live,
        parse(r#"{"id":2,"result":{"thread":{"id":"th-1"},"model":"gpt-6-luna"}}"#),
        now,
    ));
    assert_eq!(live.state.model.as_deref(), Some("gpt-5.6-luna"));
    assert_eq!(turn[0]["params"]["effort"], "low");
    assert_eq!(
        turn[0]["params"]["sandboxPolicy"],
        json!({"type": "readOnly"})
    );
    *codex.settings_mut() = TurnSettings {
        model: Some("gpt-5.6-terra".into()),
        effort: None,
        preset: Preset::FullAccess,
    };
    let _ = codex.prompt(&mut live, "u2", "second", now);
    let next = sent(&codex.on_message(
        &mut live,
        parse(r#"{"method":"turn/completed","params":{"threadId":"th-1","turn":{"id":"t1","status":"completed"}}}"#),
        now,
    ));
    assert_eq!(next[0]["method"], "turn/start");
    assert_eq!(next[0]["params"]["model"], "gpt-5.6-terra");
    assert!(next[0]["params"].get("effort").is_none());
    assert_eq!(next[0]["params"]["approvalPolicy"], "never");
    assert_eq!(
        next[0]["params"]["sandboxPolicy"],
        json!({"type": "dangerFullAccess"})
    );
}

/// 7b.29: a process that ends before its thread started leaves nothing waiting, and a new one
/// asks for the thread again once initialized and a message waits.
#[test]
fn a_draft_process_that_ended_asks_for_its_thread_again() {
    let (mut codex, mut live) = session();
    let now = Instant::now();
    let _ = codex.on_message(&mut live, parse(r#"{"id":1,"result":{}}"#), now);
    let _ = codex.prompt(&mut live, "u1", "hello", now);
    assert!(codex.waiting());
    codex.exited(&mut live);
    assert!(!codex.waiting());
    let _ = codex.spawned(&mut live, 8);
    let _ = codex.prompt(&mut live, "u2", "hello again", now);
    assert!(
        sent(&codex.prompt(&mut live, "u3", "x", now)).is_empty(),
        "not before initialize"
    );
    let lines = sent(&codex.on_message(&mut live, parse(r#"{"id":3,"result":{}}"#), now));
    assert_eq!(lines[1]["method"], "thread/start");
}

/// Phase 7b.30: Hive's tools in a Codex session, the session's half (the owner's routing is in
/// `tests/phase7b30.rs`, on fake-codex replaying c13).
mod tools {
    use super::*;
    use crate::engine::session::Effect;
    use crate::preview_tools::Outcome;

    /// c13's call, as Codex asked it.
    const CALL: &str = r#"{"method":"item/tool/call","id":0,"params":{"threadId":"th-1","turnId":"u","callId":"exec-1","namespace":"hive-preview","tool":"list_tabs","arguments":{}}}"#;

    fn served() -> (CodexSession, LiveSession) {
        let (mut codex, live) = ready();
        codex.set_tools(vec![crate::preview_tools::codex_tools()]);
        (codex, live)
    }

    /// The call as the owner gets it: the server, the request id and the message.
    fn tool_effect(effects: Vec<CodexEffect>) -> (String, String, Value) {
        let [
            CodexEffect::Tool {
                server,
                request_id,
                message,
            },
        ] = effects.as_slice()
        else {
            panic!("one tool call: {effects:?}");
        };
        (server.clone(), request_id.clone(), message.clone())
    }

    fn answer_of(effects: &[Effect]) -> Answer {
        match effects {
            [Effect::Send(hive_protocol::Outbound::Answer(answer))] => answer.clone(),
            other => panic!("one answer: {other:?}"),
        }
    }

    #[test]
    fn a_new_thread_names_hives_tools_and_a_resume_names_none() {
        let (mut codex, mut live) = session();
        codex.set_tools(vec![crate::preview_tools::codex_tools()]);
        let now = Instant::now();
        let _ = codex.on_message(&mut live, parse(r#"{"id":1,"result":{}}"#), now);
        let lines = sent(&codex.prompt(&mut live, "u1", "hello", now));
        let tools = &lines[0]["params"]["dynamicTools"];
        assert_eq!(tools[0]["name"], "hive-preview");
        assert!(
            tools[0]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["name"] == "list_tabs")
        );
        let mut resumed = CodexSession::new(
            Begin::Resume("th-9".into()),
            "E:/p",
            TurnSettings::default(),
        );
        resumed.set_tools(vec![crate::preview_tools::codex_tools()]);
        let _ = resumed.spawned(&mut live, 7);
        let lines = sent(&resumed.on_message(&mut live, parse(r#"{"id":1,"result":{}}"#), now));
        assert_eq!(lines[1]["method"], "thread/resume");
        assert!(lines[1]["params"].get("dynamicTools").is_none());
    }

    /// A call runs as a Claude session's preview call, and its result answers Codex's request
    /// once, under its own id.
    #[test]
    fn a_call_runs_as_the_preview_tools_call_and_its_result_answers_codex() {
        let (mut codex, mut live) = served();
        let (server, request_id, message) =
            tool_effect(codex.on_message(&mut live, parse(CALL), Instant::now()));
        assert_eq!(server, "hive-preview");
        assert_eq!(message["method"], "tools/call");
        assert_eq!(message["params"]["name"], "list_tabs");
        let effects = live.host_message(&server, &request_id, &message);
        assert!(
            matches!(effects.as_slice(), [Effect::Preview { request_id: r, .. }] if *r == request_id),
            "{effects:?}"
        );
        let done = live
            .preview_done(&request_id, &Outcome::Text("Tab 1: docs".into()))
            .unwrap();
        let out = codex.tool_answer(&answer_of(&done)).unwrap().unwrap();
        assert_eq!(
            out.to_value()["result"],
            json!({"contentItems": [{"type": "inputText", "text": "Tab 1: docs"}], "success": true})
        );
        assert_eq!(out.to_value()["id"], 0);
        assert!(
            codex.tool_answer(&answer_of(&done)).is_err(),
            "answered once"
        );
    }

    /// A namespace this run serves none of (a resumed thread keeps its old ones) is refused at
    /// once, so the turn never waits on it; a server named but not hosted is refused by the
    /// session, in Codex's terms too.
    #[test]
    fn a_call_on_tools_not_served_is_refused_in_codexs_terms() {
        let (mut codex, mut live) = served();
        let other = CALL.replace("hive-preview", "hive-project");
        let lines = sent(&codex.on_message(&mut live, parse(&other), Instant::now()));
        assert_eq!(lines[0]["id"], 0);
        assert_eq!(lines[0]["result"]["success"], false);
        assert!(
            lines[0]["result"]["contentItems"][0]["text"]
                .as_str()
                .unwrap()
                .contains("hive-project")
        );
        codex.set_tools(vec![crate::project_tools::codex_tools(
            crate::project_tools::Served::ALL,
        )]);
        let (server, request_id, message) =
            tool_effect(codex.on_message(&mut live, parse(&other), Instant::now()));
        let refused = answer_of(&live.host_message(&server, &request_id, &message));
        let out = codex.tool_answer(&refused).unwrap().unwrap().to_value();
        assert_eq!(
            out["result"]["success"], false,
            "no notes are served: {out}"
        );
    }

    /// Codex settling a call Hive has not answered withdraws it: its site card goes, the
    /// server's word on the withdrawal goes nowhere, and a late answer is said, not sent.
    #[test]
    fn a_call_codex_settles_first_is_withdrawn_with_its_card() {
        let (mut codex, mut live) = served();
        let navigate = CALL.replace("list_tabs", "navigate").replace(
            r#""arguments":{}"#,
            r#""arguments":{"url":"https://example.test/"}"#,
        );
        let (server, request_id, message) =
            tool_effect(codex.on_message(&mut live, parse(&navigate), Instant::now()));
        // The shell is asked first whether the page may leave, then the host waits on a card.
        let effects = live.host_message(&server, &request_id, &message);
        assert!(
            matches!(
                effects.as_slice(),
                [Effect::Preview {
                    tool: crate::preview_tools::PreviewTool::MayLeave,
                    ..
                }]
            ),
            "{effects:?}"
        );
        let effects = live
            .preview_done(&request_id, &Outcome::Text("it may".into()))
            .unwrap();
        assert!(effects.is_empty(), "a site card waits: {effects:?}");
        assert_eq!(live.state.sites.len(), 1);
        let resolved =
            r#"{"method":"serverRequest/resolved","params":{"threadId":"th-1","requestId":0}}"#;
        let (server, withdrawal, cancel) =
            tool_effect(codex.on_message(&mut live, parse(resolved), Instant::now()));
        assert_eq!(cancel["method"], "notifications/cancelled");
        let word = answer_of(&live.host_message(&server, &withdrawal, &cancel));
        assert!(live.state.sites.is_empty(), "the card went with the call");
        assert_eq!(codex.tool_answer(&word), Ok(None));
        let late = Answer::mcp(
            &request_id,
            json!({"jsonrpc": "2.0", "id": 0, "result": {}}),
        );
        assert!(codex.tool_answer(&late).is_err());
        assert!(
            codex
                .on_message(&mut live, parse(resolved), Instant::now())
                .is_empty(),
            "settled once"
        );
    }

    /// A turn that ends leaves no call waiting; one already answered is not withdrawn.
    #[test]
    fn a_turns_end_withdraws_what_it_left_waiting() {
        let (mut codex, mut live) = served();
        let _ = codex.on_message(&mut live, parse(CALL), Instant::now());
        let ended = r#"{"method":"turn/completed","params":{"threadId":"th-1","turn":{"id":"u","status":"interrupted"}}}"#;
        let effects = codex.on_message(&mut live, parse(ended), Instant::now());
        let withdrawals = effects
            .iter()
            .filter(|e| matches!(e, CodexEffect::Tool { message, .. } if message["method"] == "notifications/cancelled"))
            .count();
        assert_eq!(withdrawals, 1);
        let effects = codex.on_message(&mut live, parse(ended), Instant::now());
        assert!(
            !effects
                .iter()
                .any(|e| matches!(e, CodexEffect::Tool { .. }))
        );
    }
}

/// 7b.30: the ChatGPT plan's limits Codex reports after a turn go to the owner, read as the top
/// bar shows them; a report naming no window says nothing.
#[test]
fn a_rate_limits_report_is_the_plans_usage() {
    let (mut codex, mut live) = ready();
    // As c13 recorded it on the user's free plan.
    let line = r#"{"method":"account/rateLimits/updated","params":{"rateLimits":{"limitId":"codex","primary":{"usedPercent":2,"windowDurationMins":43200,"resetsAt":1797038548},"secondary":null,"planType":"free"}}}"#;
    let effects = codex.on_message(&mut live, parse(line), Instant::now());
    let [CodexEffect::Usage(usage)] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    let primary = usage.primary.expect("a primary window");
    assert!((primary.used - 0.02).abs() < 1e-9);
    assert_eq!(primary.minutes, Some(43_200));
    assert_eq!(primary.resets_at, Some(1_797_038_548));
    assert_eq!(usage.secondary, None);
    assert_eq!(usage.plan.as_deref(), Some("free"));
    assert!(usage.seen_ms > 0);
    let none = r#"{"method":"account/rateLimits/updated","params":{"rateLimits":{"primary":null,"secondary":null}}}"#;
    assert!(
        codex
            .on_message(&mut live, parse(none), Instant::now())
            .is_empty()
    );
    // A share past 100 percent is held to it.
    let over = serde_json::json!({"primary": {"usedPercent": 140}});
    assert_eq!(
        super::super::CodexUsage::read(&over, 1)
            .unwrap()
            .primary
            .unwrap()
            .used,
        1.0
    );
}

/// 7b.42, item 19: Codex settling a request of its own takes the card that asked it, as it takes
/// an MCP server's question. The card stayed up until the turn's end, to be answered to nobody.
#[test]
fn a_request_codex_settled_itself_takes_its_card() {
    let (mut codex, mut live) = ready();
    let id = card(&mut codex, &mut live, COMMAND);
    let resolved =
        r#"{"method":"serverRequest/resolved","params":{"threadId":"th-1","requestId":5}}"#;
    let _ = codex.on_message(&mut live, parse(resolved), Instant::now());
    assert!(live.state.cards.is_empty(), "{:?}", live.state.cards);
    // Review finding 10: how it went is kept, as for a card answered here.
    let kept: Vec<(&str, Option<&str>)> = live
        .state
        .decisions
        .iter()
        .map(|d| (d.choice.as_str(), d.tool_use_id.as_deref()))
        .collect();
    assert_eq!(kept, [("elsewhere", Some("exec-1"))]);
    assert!(
        codex
            .answer(&mut live, &id, Choice::Allow, Instant::now())
            .is_err(),
        "nothing left to answer"
    );
    // Another request's settling leaves a card where it is.
    let id = card(&mut codex, &mut live, COMMAND);
    let other =
        r#"{"method":"serverRequest/resolved","params":{"threadId":"th-1","requestId":99}}"#;
    let _ = codex.on_message(&mut live, parse(other), Instant::now());
    assert_eq!(live.state.cards.len(), 1);
    assert!(
        codex
            .answer(&mut live, &id, Choice::Allow, Instant::now())
            .is_ok()
    );
}

/// 7b.47 (t721), probe c21 on 0.177.3: the context is the last request's total; Hive's own
/// compaction is `thread/compact/start`, refused while a turn runs or one is asked, and runs as a
/// turn whose `contextCompaction` item names the row to tag.
#[test]
fn t721_a_compaction_runs_as_a_turn_and_names_its_row_when_hives_own() {
    let file = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/codex-0.177.3/stream/c21-compact.jsonl");
    let rows: Vec<Value> = std::fs::read_to_string(file)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let asked = rows
        .iter()
        .position(|r| r["msg"]["method"] == "thread/compact/start")
        .expect("c21 compacts");
    let thread = "01a26b4b-3770-7523-987d-54943af431fc";
    let (mut codex, mut live) = ready_on(thread);
    let now = Instant::now();
    let usage = rows[..asked]
        .iter()
        .find(|r| r["msg"]["method"] == "thread/tokenUsage/updated")
        .unwrap();
    let _ = codex.on_message(&mut live, parse(&usage["msg"].to_string()), now);
    assert_eq!(live.context, Some(10_952));

    live.state.turn = Turn::Working { since_ms: 0 };
    assert!(codex.compact(&mut live, now).is_err(), "a turn runs");
    live.state.turn = Turn::Idle;
    let effects = codex.compact(&mut live, now).unwrap();
    assert_eq!(
        sent(&effects),
        vec![
            json!({"jsonrpc": "2.0", "id": 3, "method": "thread/compact/start", "params": {"threadId": thread}})
        ]
    );
    assert!(live.working());
    live.state.turn = Turn::Idle;
    assert!(
        codex.compact(&mut live, now).is_err(),
        "one is asked already"
    );
    live.state.turn = Turn::Working { since_ms: 0 };
    live.auto_pending = Some(10);
    let _ = codex.on_message(&mut live, parse(r#"{"id":3,"result":{}}"#), now);
    // Codex's lines from the request's answer to the compaction's turn's end.
    for row in rows[asked + 1..].iter().filter(|r| r["dir"] == "out") {
        let msg = &row["msg"];
        if msg.get("method").is_none() {
            continue;
        }
        let _ = codex.on_message(&mut live, parse(&msg.to_string()), now);
        if msg["method"] == "turn/completed" {
            break;
        }
    }
    let row = "codex:01a26b4b-41f7-7de3-ad37-44e6e333d99b".to_owned();
    assert_eq!(
        live.state.auto_compacted,
        BTreeMap::from([(row.clone(), 10)])
    );
    assert_eq!(live.auto_named, vec![(row, 10)]);
    assert_eq!((live.auto_pending, live.working()), (None, false));

    // The user's message lets Hive compact again later.
    live.auto_done = true;
    let _ = codex.prompt(&mut live, "u2", "hello", now);
    assert!(!live.auto_done);
}

/// 7b.47 (t721): a compaction Codex refuses says why, ends the turn Hive showed and tags nothing;
/// one that ends without its item tags no later compaction.
#[test]
fn t721_a_refused_compaction_says_why_and_tags_nothing() {
    let (mut codex, mut live) = ready();
    // The user's last use stands, refused or run (7b.47 close): the owner keeps it as it asks.
    let used = live.last_used;
    let now = used + std::time::Duration::from_secs(600);
    let _ = codex.compact(&mut live, now).unwrap();
    live.auto_pending = Some(10);
    live.auto_kept = Some(used);
    let _ = codex.on_message(
        &mut live,
        parse(r#"{"id":3,"error":{"code":-32600,"message":"no"}}"#),
        now,
    );
    assert_eq!(
        live.state.notice.as_deref(),
        Some("Codex did not compact the thread: no")
    );
    assert_eq!((live.auto_pending, live.working()), (None, false));
    assert_eq!((live.last_used, live.auto_kept), (used, None));

    let _ = codex.compact(&mut live, now).unwrap();
    live.auto_pending = Some(10);
    live.auto_kept = Some(used);
    let _ = codex.on_message(&mut live, parse(&turn_ends("t9")), now);
    assert_eq!(live.auto_pending, None);
    assert_eq!((live.last_used, live.auto_kept), (used, None));
    let compacted = r#"{"method":"item/completed","params":{"threadId":"th-1","turnId":"t10","item":{"type":"contextCompaction","id":"c-later"}}}"#;
    let _ = codex.on_message(&mut live, parse(compacted), now);
    assert!(live.state.auto_compacted.is_empty());
}

/// 7b.47 review: a subagent's thread runs on its parent's process (c07), and its notifications
/// went to the parent as its own: its turn's end set the parent idle mid-turn, its turn became the
/// one Stop interrupts, and its token usage became the parent's context, which auto compact reads.
#[test]
fn a_subagents_notifications_are_not_its_parents() {
    let file = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/codex-0.177.3/stream/c07-subagent.jsonl");
    let parent = "01a26b03-77d8-7b52-9fbf-04fc3b7184a9";
    let (mut codex, mut live) = ready_on(parent);
    let now = Instant::now();
    let mut parents = 0;
    for line in std::fs::read_to_string(file).unwrap().lines() {
        let row: Value = serde_json::from_str(line).unwrap();
        let msg = &row["msg"];
        if row["dir"] != "out" || msg.get("method").is_none() {
            continue;
        }
        let _ = codex.on_message(&mut live, parse(&msg.to_string()), now);
        let own = msg["params"]["threadId"] == parent;
        match msg["method"].as_str().unwrap() {
            "thread/tokenUsage/updated" if own => {
                parents += 1;
                assert_eq!(
                    live.context,
                    msg["params"]["tokenUsage"]["last"]["totalTokens"].as_u64()
                );
            }
            "thread/tokenUsage/updated" => assert_eq!(live.context, Some(13_308), "the parent's"),
            "turn/completed" if !own => assert!(live.working(), "the parent's turn runs on"),
            "turn/started" if !own => {
                assert_eq!(
                    codex.turn.as_deref(),
                    Some("01a26b03-7814-7a92-ba5c-c1bc8574b771")
                )
            }
            _ => {}
        }
    }
    assert_eq!(
        (parents, live.context, live.working()),
        (4, Some(13_560), false)
    );
}

/// Probe c22 on 0.177.3: the recording's lines and its thread.
fn c22() -> (Vec<Value>, &'static str) {
    let file = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/codex-0.177.3/stream/c22-steer.jsonl");
    let rows = std::fs::read_to_string(file)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    (rows, "01a27777-49a6-7922-88b6-cb8cbb4ab0f3")
}

/// Codex's lines of `rows` from `from`, up to and including the first that `last` picks.
fn play_until(
    codex: &mut CodexSession,
    live: &mut LiveSession,
    rows: &[Value],
    from: usize,
    last: impl Fn(&Value) -> bool,
) -> (usize, Vec<CodexEffect>) {
    let mut effects = Vec::new();
    for (i, row) in rows.iter().enumerate().skip(from) {
        if row["dir"] != "out" {
            continue;
        }
        effects.extend(codex.on_message(live, parse(&row["msg"].to_string()), Instant::now()));
        if last(&row["msg"]) {
            return (i + 1, effects);
        }
    }
    panic!("the recording ended first")
}

fn turn_started(turn: &str) -> String {
    json!({"method": "turn/started", "params": {"threadId": "th-1", "turn": {"id": turn, "status": "inProgress"}}}).to_string()
}

/// The user's request (2026-12-14), probe c22 on 0.177.3: a message sent while a turn runs is
/// slipped into it with turn/steer, as Codex took it there; the turn takes it at its next step
/// and its row is the steered userMessage item, and no turn of its own follows.
#[test]
fn c22_a_message_sent_while_a_turn_runs_is_slipped_into_it() {
    let (rows, thread) = c22();
    let (mut codex, mut live) = ready_on(thread);
    let now = Instant::now();
    let first = sent(&codex.prompt(
        &mut live,
        "u1",
        "Write the numbers from 1 to 400, one per line, with nothing else.",
        now,
    ));
    assert_eq!(first[0]["method"], "turn/start");
    let (at, _) = play_until(&mut codex, &mut live, &rows, 0, |m| {
        m["method"] == "item/agentMessage/delta"
    });
    let asked = rows
        .iter()
        .position(|r| r["msg"]["method"] == "turn/steer")
        .unwrap();
    let steer = sent(&codex.prompt(
        &mut live,
        "u2",
        "Stop counting now. Reply with just the word heather.",
        now,
    ));
    assert_eq!(steer, vec![rows[asked]["msg"].clone()], "as recorded");
    assert_eq!(
        codex.queued(),
        1,
        "a steer not answered may yet want a turn"
    );
    let (at, answered) = play_until(&mut codex, &mut live, &rows, at, |m| m["id"] == 4);
    assert!(
        answered.contains(&CodexEffect::Joined {
            uuid: "u2".into(),
            ended: false
        }),
        "{answered:?}"
    );
    assert_eq!(codex.queued(), 0);
    let u2 = live.state.sent.iter().find(|s| s.uuid == "u2").unwrap();
    assert!(u2.joined_turn);
    let (_, ended) = play_until(&mut codex, &mut live, &rows, at, |m| {
        m["method"] == "turn/completed"
    });
    assert!(sent(&ended).is_empty(), "no turn of its own: {ended:?}");
    assert_eq!((live.state.turns, live.working()), (1, false));
    assert!(
        live.state
            .sent
            .iter()
            .any(|s| s.uuid == "01a27777-8ec4-7743-93dd-2261d2381231"),
        "the steered row is its item's: {:?}",
        live.state.sent
    );
}

/// c22: a steer answered "no active turn to steer" after the turn ended goes as the next turn,
/// its copy kept meanwhile, and nothing goes ahead of it.
#[test]
fn c22_a_steer_the_ended_turn_refused_goes_as_the_next_turn() {
    let (rows, _) = c22();
    let refused = rows.last().unwrap()["msg"].clone();
    assert_eq!(refused["error"]["message"], "no active turn to steer");
    let (mut codex, mut live) = ready();
    let now = Instant::now();
    let _ = codex.prompt(&mut live, "u1", "first", now);
    let _ = codex.on_message(&mut live, parse(&turn_started("t1")), now);
    assert_eq!(
        sent(&codex.prompt(&mut live, "u2", "second", now))[0]["method"],
        "turn/steer"
    );
    assert!(codex.waiting(), "a steer not answered may yet want a turn");
    assert!(
        sent(&codex.prompt(&mut live, "u3", "third", now)).is_empty(),
        "behind the steer"
    );
    let ended = codex.on_message(
        &mut live,
        parse(r#"{"method":"turn/completed","params":{"threadId":"th-1","turn":{"id":"t1","status":"completed"}}}"#),
        now,
    );
    assert!(
        sent(&ended).is_empty(),
        "the steer's answer first: {ended:?}"
    );
    assert!(codex.waiting());
    let mut answer = refused;
    answer["id"] = json!(4);
    let next = sent(&codex.on_message(&mut live, parse(&answer.to_string()), now));
    assert_eq!(next[0]["method"], "turn/start");
    assert_eq!(next[0]["params"]["input"][0]["text"], "second");
    live.tick(
        now + std::time::Duration::from_secs(11),
        std::time::Duration::from_secs(60),
    );
    let left: Vec<&str> = live.state.sent.iter().map(|s| s.uuid.as_str()).collect();
    assert!(left.contains(&"u2") && left.contains(&"u3"), "{left:?}");
}

/// c22: a turn that refuses a steer while it runs takes no other; the messages wait for the next
/// turn, in their order.
#[test]
fn c22_a_turn_that_refuses_a_steer_takes_no_more() {
    let (mut codex, mut live) = ready();
    let now = Instant::now();
    let _ = codex.prompt(&mut live, "u1", "first", now);
    let _ = codex.on_message(&mut live, parse(&turn_started("t1")), now);
    let _ = codex.prompt(&mut live, "u2", "second", now);
    let refused = codex.on_message(
        &mut live,
        parse(r#"{"id":4,"error":{"code":-32600,"message":"active turn not steerable"}}"#),
        now,
    );
    assert!(sent(&refused).is_empty(), "not asked again: {refused:?}");
    assert!(sent(&codex.prompt(&mut live, "u3", "third", now)).is_empty());
    let ended = codex.on_message(
        &mut live,
        parse(r#"{"method":"turn/completed","params":{"threadId":"th-1","turn":{"id":"t1","status":"completed"}}}"#),
        now,
    );
    assert_eq!(sent(&ended)[0]["params"]["input"][0]["text"], "second");
    // The next turn takes a steer again: third goes into it.
    let steer = sent(&codex.on_message(&mut live, parse(&turn_started("t2")), now));
    assert_eq!(steer[0]["method"], "turn/steer");
    assert_eq!(steer[0]["params"]["expectedTurnId"], "t2");
    assert_eq!(steer[0]["params"]["input"][0]["text"], "third");
}

/// c22: a message sent before Codex names the turn is slipped in once it does; none goes into a
/// turn a Stop is ending, nor into Hive's own compaction, which takes no steer.
#[test]
fn c22_a_steer_waits_for_the_turns_name_and_never_meets_a_stop_or_a_compaction() {
    let (mut codex, mut live) = ready();
    let now = Instant::now();
    let _ = codex.prompt(&mut live, "u1", "first", now);
    assert!(
        sent(&codex.prompt(&mut live, "u2", "second", now)).is_empty(),
        "no turn named"
    );
    let started = sent(&codex.on_message(&mut live, parse(&turn_started("t1")), now));
    assert_eq!(started[0]["method"], "turn/steer");
    assert_eq!(started[0]["params"]["expectedTurnId"], "t1");
    assert_eq!(started[0]["params"]["input"][0]["text"], "second");

    let (mut codex, mut live) = ready();
    let _ = codex.prompt(&mut live, "u1", "first", now);
    let _ = codex.on_message(&mut live, parse(&turn_started("t1")), now);
    assert_eq!(
        sent(&codex.interrupt(&mut live, now).unwrap())[0]["method"],
        "turn/interrupt"
    );
    assert!(
        sent(&codex.prompt(&mut live, "u2", "second", now)).is_empty(),
        "a Stop ends it"
    );

    // After a turn of the user's, as auto compact while idle runs.
    let (mut codex, mut live) = ready();
    let _ = codex.prompt(&mut live, "u1", "first", now);
    let _ = codex.on_message(&mut live, parse(&turn_started("t0")), now);
    let _ = codex.on_message(&mut live, parse(&turn_ends("t0")), now);
    let _ = codex.compact(&mut live, now).unwrap();
    // c21's order: the request is answered before the compaction's turn starts (7b.48 review).
    let _ = codex.on_message(&mut live, parse(r#"{"id":4,"result":{}}"#), now);
    let _ = codex.on_message(&mut live, parse(&turn_started("t1")), now);
    assert!(
        sent(&codex.prompt(&mut live, "u2", "after", now)).is_empty(),
        "a compaction"
    );
}

const T1_ENDS: &str = r#"{"method":"turn/completed","params":{"threadId":"th-1","turn":{"id":"t1","status":"completed"}}}"#;

/// 7b.48 review finding 1: a model, effort or preset picked while a turn runs is for the next
/// turn, as the composer says, so a message sent after it is no steer of the running turn, which
/// keeps its settings: it goes as the next turn, on the new ones.
#[test]
fn r1_a_message_after_a_settings_change_waits_for_the_next_turn() {
    let (mut codex, mut live) = ready();
    let now = Instant::now();
    let _ = codex.prompt(&mut live, "u1", "first", now);
    let _ = codex.on_message(&mut live, parse(&turn_started("t1")), now);
    codex.settings_mut().preset = Preset::FullAccess;
    assert!(
        sent(&codex.prompt(&mut live, "u2", "now write the file", now)).is_empty(),
        "not into a turn on the old settings"
    );
    let next = sent(&codex.on_message(&mut live, parse(T1_ENDS), now));
    assert_eq!(next[0]["method"], "turn/start");
    assert_eq!(next[0]["params"]["input"][0]["text"], "now write the file");
    assert_eq!(next[0]["params"]["approvalPolicy"], "never");
    // A turn on the settings as they are takes a steer again.
    let _ = codex.on_message(&mut live, parse(&turn_started("t2")), now);
    assert_eq!(
        sent(&codex.prompt(&mut live, "u3", "more", now))[0]["method"],
        "turn/steer"
    );
}

/// 7b.48 review finding 3: a steer Codex takes, answered after the turn's end, still lets its
/// copy go once its row is read, as every message the turn took does.
#[test]
fn r3_a_steer_answered_after_the_turns_end_keeps_its_copy_only_until_landed() {
    let (mut codex, mut live) = ready();
    let now = Instant::now();
    let _ = codex.prompt(&mut live, "u1", "first", now);
    let _ = codex.on_message(&mut live, parse(&turn_started("t1")), now);
    let _ = codex.prompt(&mut live, "u2", "second", now);
    let _ = codex.on_message(&mut live, parse(T1_ENDS), now);
    let _ = codex.on_message(
        &mut live,
        parse(r#"{"id":4,"result":{"turnId":"t1"}}"#),
        now,
    );
    live.tick(
        now + std::time::Duration::from_secs(11),
        std::time::Duration::from_secs(60),
    );
    assert!(
        live.state.sent.iter().all(|s| s.uuid != "u2"),
        "{:?}",
        live.state.sent
    );
}

/// 7b.48 re-review finding 1: a steer answered after the turn's end says so, since the message
/// behind it has started the next turn by the time the owner hears of it, and the steered one
/// joined the turn that ended.
#[test]
fn rr1_a_steer_answered_after_the_turns_end_says_its_turn_ended() {
    let (mut codex, mut live) = ready();
    let now = Instant::now();
    let _ = codex.prompt(&mut live, "u1", "first", now);
    let _ = codex.on_message(&mut live, parse(&turn_started("t1")), now);
    let _ = codex.prompt(&mut live, "u2", "second", now);
    let _ = codex.prompt(&mut live, "u3", "third", now);
    let _ = codex.on_message(&mut live, parse(T1_ENDS), now);
    let answered = codex.on_message(
        &mut live,
        parse(r#"{"id":4,"result":{"turnId":"t1"}}"#),
        now,
    );
    assert!(
        answered.contains(&CodexEffect::Joined {
            uuid: "u2".into(),
            ended: true
        }),
        "{answered:?}"
    );
    assert!(live.working(), "u3 went as the next turn");
}

/// 7b.48 re-review finding 4: between a turn's end and the answer to a steer sent in it, the
/// message may yet want a turn of its own, so no compaction starts ahead of it.
#[test]
fn rr4_no_compaction_starts_while_a_steer_waits_for_its_answer() {
    let (mut codex, mut live) = ready();
    let now = Instant::now();
    let _ = codex.prompt(&mut live, "u1", "first", now);
    let _ = codex.on_message(&mut live, parse(&turn_started("t1")), now);
    let _ = codex.prompt(&mut live, "u2", "second", now);
    let _ = codex.on_message(&mut live, parse(T1_ENDS), now);
    assert!(!live.working());
    assert!(codex.compact(&mut live, now).is_err());
}

/// 7b.48 review finding 4: a steer Codex took whose turn ended with no item for it (a Stop before
/// the model's next step) names no later message's item.
#[test]
fn r4_a_steer_with_no_item_names_no_later_message() {
    let (mut codex, mut live) = ready();
    let now = Instant::now();
    let _ = codex.prompt(&mut live, "u1", "first", now);
    let _ = codex.on_message(
        &mut live,
        parse(r#"{"method":"item/started","params":{"threadId":"th-1","turnId":"t1","item":{"type":"userMessage","id":"item-1","content":[]}}}"#),
        now,
    );
    let _ = codex.on_message(&mut live, parse(&turn_started("t1")), now);
    let _ = codex.prompt(&mut live, "u2", "second", now);
    let _ = codex.on_message(
        &mut live,
        parse(r#"{"id":4,"result":{"turnId":"t1"}}"#),
        now,
    );
    let _ = codex.on_message(&mut live, parse(T1_ENDS), now);
    let _ = codex.prompt(&mut live, "u3", "third", now);
    let _ = codex.on_message(
        &mut live,
        parse(r#"{"method":"item/started","params":{"threadId":"th-1","turnId":"t2","item":{"type":"userMessage","id":"item-3","content":[]}}}"#),
        now,
    );
    let named: Vec<&str> = live.state.sent.iter().map(|s| s.uuid.as_str()).collect();
    assert!(
        named.contains(&"item-3") && !named.contains(&"u3"),
        "u3 takes its item: {named:?}"
    );
}
