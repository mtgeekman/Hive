//! Strict replay of one recorded process against whatever is driving fake-claude.
//!
//! The recorded `out` lines are written in order. At each recorded `in` line, replay blocks
//! for the caller's next stdin line and checks it has the same shape as the recording (see
//! [`signature`]). Recorded output is never invented or reordered, so a caller that strays
//! from the recording gets an error instead of a plausible reply.
//!
//! Request ids: the CLI answers a request with the id the caller chose, so replay learns
//! "recorded id -> caller's id" from each incoming `control_request` and rewrites the
//! matching `control_response` lines it writes. Requests the CLI starts (`can_use_tool`) are
//! written with their recorded id, and the caller's answer must echo that id exactly.

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{self, BufRead, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::script::{Dir, Step};
use crate::transcript::Transcript;

#[derive(Debug)]
pub enum ReplayError {
    /// A stdin line did not match the recorded `in` line at fixture step `step`.
    Mismatch {
        line: usize,
        step: usize,
        detail: String,
    },
    /// stdin had a non-blank line after the recording's last `in` line.
    Unexpected {
        line: usize,
    },
    /// stdin closed while the recording still expected input at fixture step `step`.
    EarlyEof {
        step: usize,
        expected: String,
    },
    Io(io::Error),
}

impl std::fmt::Display for ReplayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Mismatch { line, step, detail } => {
                write!(
                    f,
                    "stdin line {line} does not match fixture step {step}: {detail}"
                )
            }
            Self::Unexpected { line } => {
                write!(
                    f,
                    "stdin line {line} arrived after the fixture's last input"
                )
            }
            Self::EarlyEof { step, expected } => {
                write!(
                    f,
                    "stdin closed while fixture step {step} still expected {expected}"
                )
            }
            Self::Io(e) => write!(f, "I/O error: {e}"),
        }
    }
}

impl From<io::Error> for ReplayError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// Replays `steps`, reading the caller's lines from `input` and writing to `output`.
///
/// `speed` paces the `out` lines: 0 writes them as fast as possible; otherwise each waits for
/// the recorded gap since the previous step divided by `speed` (1.0 is real time). With a
/// `transcript`, the session's transcript grows in step (see [`crate::transcript`]). With
/// `taken`, a line is added to that file for each line of input the recording accepted, so a
/// test can wait for the caller's answers to have arrived.
pub fn replay<R: BufRead, W: Write>(
    steps: &[Step],
    input: R,
    mut output: W,
    speed: f64,
    mut transcript: Option<&mut Transcript>,
    taken: Option<&Path>,
) -> Result<(), ReplayError> {
    let mut ids: HashMap<String, String> = HashMap::new();
    let mut lines = input
        .lines()
        .enumerate()
        .filter_map(|(n, line)| match line {
            Ok(text) if text.trim().is_empty() => None,
            other => Some((n + 1, other)),
        });
    let mut clock = Pacer::new(speed);

    for (step_no, step) in steps.iter().enumerate() {
        match step.dir {
            Dir::Out => {
                clock.wait_until(step.t_ms);
                let mut msg = step.msg.clone();
                rewrite_response_id(&mut msg, &ids);
                write_line(&mut output, &msg)?;
                if let Some(t) = transcript.as_deref_mut() {
                    t.on_out(&msg);
                }
            }
            Dir::In => {
                let Some((line_no, text)) = lines.next() else {
                    return Err(ReplayError::EarlyEof {
                        step: step_no,
                        expected: signature(&step.msg),
                    });
                };
                let text = text?;
                check(&step.msg, &text).map_err(|detail| ReplayError::Mismatch {
                    line: line_no,
                    step: step_no,
                    detail,
                })?;
                learn_request_id(&step.msg, &text, &mut ids);
                if let Some(path) = taken {
                    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
                    writeln!(file, "{step_no}")?;
                }
                if let Some(t) = transcript.as_deref_mut()
                    && let Ok(sent) = serde_json::from_str::<Value>(&text)
                {
                    t.on_in(&sent);
                }
                clock.mark(step.t_ms);
            }
        }
    }
    if let Some((line_no, text)) = lines.next() {
        text?;
        return Err(ReplayError::Unexpected { line: line_no });
    }
    Ok(())
}

fn write_line<W: Write>(output: &mut W, msg: &Value) -> io::Result<()> {
    match msg {
        // A recorded line that was not JSON is replayed as the same raw text.
        Value::String(raw) => output.write_all(raw.as_bytes())?,
        other => serde_json::to_writer(&mut *output, other)?,
    }
    output.write_all(b"\n")?;
    output.flush()
}

/// Checks a caller's stdin line against the recorded `in` message.
fn check(recorded: &Value, text: &str) -> Result<(), String> {
    if let Value::String(raw) = recorded {
        return if raw == text {
            Ok(())
        } else {
            Err(format!("expected the raw line {raw:?}"))
        };
    }
    let got: Value = serde_json::from_str(text).map_err(|e| format!("not JSON ({e})"))?;
    let (want_sig, got_sig) = (signature(recorded), signature(&got));
    if want_sig != got_sig {
        return Err(format!("expected {want_sig}, got {got_sig}"));
    }
    // An answer to a request the CLI started must carry that request's id unchanged.
    if str_at(recorded, "/type") == "control_response" {
        let (want, got) = (
            str_at(recorded, "/response/request_id"),
            str_at(&got, "/response/request_id"),
        );
        if want != got {
            return Err(format!("expected request_id {want:?}, got {got:?}"));
        }
    }
    Ok(())
}

/// The shape a stdin line must share with the recording.
///
/// - `control_request`: the request subtype.
/// - `control_response`: the subtype, the permission `behavior`, and the key set of the
///   permission answer, so an "always allow" (which adds `updatedPermissions`) is not
///   mistaken for a plain allow.
/// - `user`: string content, or the type of each content block in order (attachments).
/// - anything else: the `type`.
///
/// Free text (prompts, tool inputs, deny messages) is not compared.
pub fn signature(msg: &Value) -> String {
    let ty = str_at(msg, "/type");
    match ty {
        "control_request" => format!("control_request/{}", str_at(msg, "/request/subtype")),
        "control_response" => {
            let mut keys: Vec<&str> = msg
                .pointer("/response/response")
                .and_then(Value::as_object)
                .map(|o| o.keys().map(String::as_str).collect())
                .unwrap_or_default();
            keys.sort_unstable();
            format!(
                "control_response/{}/{}/[{}]",
                str_at(msg, "/response/subtype"),
                str_at(msg, "/response/response/behavior"),
                keys.join(",")
            )
        }
        "user" => match msg.pointer("/message/content") {
            Some(Value::String(_)) => "user/text".to_string(),
            Some(Value::Array(blocks)) => {
                let kinds: Vec<&str> = blocks.iter().map(|b| str_at(b, "/type")).collect();
                format!("user/[{}]", kinds.join(","))
            }
            _ => "user/<no content>".to_string(),
        },
        "" => "<no type>".to_string(),
        other => other.to_string(),
    }
}

fn str_at<'a>(msg: &'a Value, pointer: &str) -> &'a str {
    msg.pointer(pointer).and_then(Value::as_str).unwrap_or("")
}

fn learn_request_id(recorded: &Value, text: &str, ids: &mut HashMap<String, String>) {
    if str_at(recorded, "/type") != "control_request" {
        return;
    }
    let Ok(got) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let (want, got) = (str_at(recorded, "/request_id"), str_at(&got, "/request_id"));
    if !want.is_empty() {
        ids.insert(want.to_string(), got.to_string());
    }
}

fn rewrite_response_id(msg: &mut Value, ids: &HashMap<String, String>) {
    if str_at(msg, "/type") != "control_response" {
        return;
    }
    if let Some(slot) = msg.pointer_mut("/response/request_id")
        && let Some(actual) = slot.as_str().and_then(|recorded| ids.get(recorded))
    {
        *slot = Value::String(actual.clone());
    }
}

/// Paces output to the recorded timeline, measured from the last step handled.
struct Pacer {
    speed: f64,
    last_t_ms: Option<u64>,
    last_at: Instant,
}

impl Pacer {
    fn new(speed: f64) -> Self {
        Self {
            speed,
            last_t_ms: None,
            last_at: Instant::now(),
        }
    }

    fn wait_until(&mut self, t_ms: u64) {
        if let Some(prev) = self.last_t_ms {
            let target = self.last_at + gap(prev, t_ms, self.speed);
            let now = Instant::now();
            if target > now {
                std::thread::sleep(target - now);
            }
        }
        self.mark(t_ms);
    }

    fn mark(&mut self, t_ms: u64) {
        self.last_t_ms = Some(t_ms);
        self.last_at = Instant::now();
    }
}

/// The wait between two recorded steps at `speed`; zero when pacing is off.
fn gap(prev_t_ms: u64, t_ms: u64, speed: f64) -> Duration {
    if speed <= 0.0 {
        return Duration::ZERO;
    }
    Duration::from_secs_f64(t_ms.saturating_sub(prev_t_ms) as f64 / 1000.0 / speed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn step(t_ms: u64, dir: Dir, msg: Value) -> Step {
        Step { t_ms, dir, msg }
    }

    fn run(steps: &[Step], input: &str) -> (Result<(), ReplayError>, Vec<Value>) {
        let mut out = Vec::new();
        let result = replay(steps, input.as_bytes(), &mut out, 0.0, None, None);
        let lines = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap_or_else(|_| Value::String(l.into())))
            .collect();
        (result, lines)
    }

    fn init_steps() -> Vec<Step> {
        vec![
            step(
                0,
                Dir::In,
                json!({"type": "control_request", "request_id": "init", "request": {"subtype": "initialize"}}),
            ),
            step(
                5,
                Dir::Out,
                json!({"type": "control_response", "response": {"subtype": "success", "request_id": "init", "response": {}}}),
            ),
        ]
    }

    #[test]
    fn a_response_carries_the_id_the_caller_chose() {
        let input = r#"{"type":"control_request","request_id":"hive-7","request":{"subtype":"initialize"}}"#;
        let (result, out) = run(&init_steps(), input);
        result.unwrap();
        assert_eq!(out[0]["response"]["request_id"], "hive-7");
    }

    #[test]
    fn a_wrong_request_subtype_is_a_mismatch() {
        let input =
            r#"{"type":"control_request","request_id":"x","request":{"subtype":"interrupt"}}"#;
        let (result, out) = run(&init_steps(), input);
        let err = result.unwrap_err().to_string();
        assert!(err.contains("control_request/initialize"), "{err}");
        assert!(out.is_empty(), "nothing is written after a mismatch");
    }

    #[test]
    fn blank_stdin_lines_are_ignored() {
        let input = "\n  \n{\"type\":\"control_request\",\"request_id\":\"a\",\"request\":{\"subtype\":\"initialize\"}}\n\n";
        run(&init_steps(), input).0.unwrap();
    }

    #[test]
    fn input_after_the_last_recorded_input_is_unexpected() {
        let input = "{\"type\":\"control_request\",\"request_id\":\"a\",\"request\":{\"subtype\":\"initialize\"}}\n{\"type\":\"user\"}\n";
        let err = run(&init_steps(), input).0.unwrap_err();
        assert!(matches!(err, ReplayError::Unexpected { line: 2 }), "{err}");
    }

    #[test]
    fn closing_stdin_early_names_what_was_still_expected() {
        let err = run(&init_steps(), "").0.unwrap_err();
        match err {
            ReplayError::EarlyEof { step, expected } => {
                assert_eq!(step, 0);
                assert_eq!(expected, "control_request/initialize");
            }
            other => panic!("{other}"),
        }
    }

    #[test]
    fn a_permission_answer_must_echo_the_cli_request_id() {
        let steps = vec![step(
            0,
            Dir::In,
            json!({"type": "control_response", "response": {"subtype": "success", "request_id": "cli-1", "response": {"behavior": "allow", "updatedInput": {}}}}),
        )];
        let wrong = r#"{"type":"control_response","response":{"subtype":"success","request_id":"cli-2","response":{"behavior":"allow","updatedInput":{}}}}"#;
        let err = run(&steps, wrong).0.unwrap_err().to_string();
        assert!(err.contains("cli-1"), "{err}");
        let right = wrong.replace("cli-2", "cli-1");
        run(&steps, &right).0.unwrap();
    }

    #[test]
    fn always_allow_and_plain_allow_have_different_signatures() {
        let allow = json!({"type": "control_response", "response": {"subtype": "success", "request_id": "r", "response": {"behavior": "allow", "updatedInput": {}}}});
        let always = json!({"type": "control_response", "response": {"subtype": "success", "request_id": "r", "response": {"behavior": "allow", "updatedInput": {}, "updatedPermissions": []}}});
        assert_ne!(signature(&allow), signature(&always));
        assert_eq!(
            signature(&always),
            "control_response/success/allow/[behavior,updatedInput,updatedPermissions]"
        );
    }

    #[test]
    fn user_signatures_follow_content_block_types() {
        let text = json!({"type": "user", "message": {"role": "user", "content": "hi"}});
        let blocks =
            json!({"type": "user", "message": {"content": [{"type": "image"}, {"type": "text"}]}});
        assert_eq!(signature(&text), "user/text");
        assert_eq!(signature(&blocks), "user/[image,text]");
    }

    #[test]
    fn raw_recorded_lines_are_replayed_and_matched_verbatim() {
        let steps = vec![
            step(0, Dir::In, Value::String("hello".into())),
            step(1, Dir::Out, Value::String("plain words".into())),
        ];
        let (result, out) = run(&steps, "hello\n");
        result.unwrap();
        assert_eq!(out, vec![Value::String("plain words".into())]);
        assert!(run(&steps, "hello!\n").0.is_err());
    }

    #[test]
    fn non_json_input_is_a_mismatch() {
        let err = run(&init_steps(), "not json\n").0.unwrap_err().to_string();
        assert!(err.contains("not JSON"), "{err}");
    }

    #[test]
    fn pacing_gap_scales_with_speed_and_is_off_at_zero() {
        assert_eq!(gap(100, 600, 0.0), Duration::ZERO);
        assert_eq!(gap(100, 600, 1.0), Duration::from_millis(500));
        assert_eq!(gap(100, 600, 2.0), Duration::from_millis(250));
        assert_eq!(
            gap(600, 100, 1.0),
            Duration::ZERO,
            "a backwards step never waits"
        );
    }
}
