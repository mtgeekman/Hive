//! Code Mode (Claude Code 2.1.323 on, experimental; Phase 7b.33): the model writes JavaScript
//! that calls its tools (a `REPL` call), and the script's output comes back later as a
//! `repl-eval` event, in a `poll_events` attachment or in a `Poll` call's result:
//!
//! ```text
//! <event nonce="yr5wBOFk" kind="repl-eval" at="..." eval="1" ms="823" status="settled">
//! <result>{ len: 779 }</result>
//! </event>
//! ```
//!
//! A Poll result starts with the delivery's authentic nonces (`<system>authentic event nonces
//! for this delivery: JK0-xd7N — ...`); an event element with another nonce is text quoted inside
//! an event's body, not an event. Shapes read from the user's Code Mode session on 2.1.325
//! (2026-11-16).

use serde_json::Value;

use super::{SCRIPT_CODE_BYTES, Script};

/// The block a script's output is read from (a `PayloadRef`'s `block`; its `part` is the eval
/// number): not a block of the line, which is a `poll_events` attachment or a Poll call's result.
pub const EVAL_BLOCK: u32 = u32::MAX - 1;

/// The script a `REPL` call's input holds, its code cut to [`SCRIPT_CODE_BYTES`].
pub(super) fn script_code(input: &Value) -> Script {
    let code = input
        .get("code")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mut end = code.len().min(SCRIPT_CODE_BYTES);
    while !code.is_char_boundary(end) {
        end -= 1;
    }
    Script {
        code: code[..end].to_owned(),
        code_cut: end < code.len(),
        calls: Vec::new(),
    }
}

/// How a Poll call's result opens: the delivery's nonces.
pub const DELIVERY: &str = "<system>authentic event nonces for this delivery:";

/// Every `repl-eval` event in `text`: its eval number, its status and the script's output. The
/// output is the event's `<stdout>`, `<result>`, `<stderr>` and `<error>` parts in that order,
/// each on its own; an event with none of them gives its whole body. A Poll result's events are
/// those its nonces name; text with no nonces is one envelope, one event, whatever it quotes
/// (7b.33 review finding 4).
pub fn repl_evals(text: &str) -> Vec<(u32, &str, String)> {
    let nonces = authentic_nonces(text);
    let starts: Vec<usize> = match &nonces {
        Some(list) => event_starts(text)
            .into_iter()
            .filter(|&at| attr(open_tag(&text[at..]), "nonce").is_some_and(|n| list.contains(&n)))
            .collect(),
        None => {
            let lead = text.len() - text.trim_start().len();
            text[lead..]
                .starts_with("<event ")
                .then_some(lead)
                .into_iter()
                .collect()
        }
    };
    let mut evals = Vec::new();
    for (n, &at) in starts.iter().enumerate() {
        let tag = open_tag(&text[at..]);
        // A tag cut off before its `>` is no event: it has no body to read.
        if !tag.ends_with('>') || attr(tag, "kind") != Some("repl-eval") {
            continue;
        }
        let Some(eval) = attr(tag, "eval").and_then(|e| e.parse().ok()) else {
            continue;
        };
        let status = attr(tag, "status").unwrap_or("settled");
        let body_start = at + tag.len();
        let next = starts.get(n + 1).copied().unwrap_or(text.len());
        // The body ends at the last close before the next event: a close quoted in the body
        // comes before it.
        let body_end = text[body_start..next]
            .rfind("</event>")
            .map_or(next, |end| body_start + end);
        evals.push((eval, status, output(&text[body_start..body_end])));
    }
    evals
}

/// The nonces a Poll result names as this delivery's, if it names any.
fn authentic_nonces(text: &str) -> Option<Vec<&str>> {
    let at = text.find(DELIVERY)? + DELIVERY.len();
    let rest = &text[at..];
    let end = rest.find(['\u{2014}', '<', '\n']).unwrap_or(rest.len());
    Some(
        rest[..end]
            .split([',', ' '])
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .collect(),
    )
}

/// Where each `<event ` element opens.
fn event_starts(text: &str) -> Vec<usize> {
    text.match_indices("<event ").map(|(at, _)| at).collect()
}

/// The opening tag at the start of `text`, through its `>`. A tag cut off before its `>` ends
/// where the next event opens, or with the text: it never runs on into another event's tag,
/// whose `>` and attributes are not its own (7b.42).
fn open_tag(text: &str) -> &str {
    let own = text
        .get(1..)
        .and_then(|rest| rest.find("<event "))
        .map_or(text, |next| &text[..=next]);
    own.find('>').map_or(own, |end| &own[..=end])
}

/// An attribute's value in an opening tag.
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let at = tag.find(&key)? + key.len();
    let len = tag[at..].find('"')?;
    Some(&tag[at..at + len])
}

/// What a script printed and returned, from an event's body.
fn output(body: &str) -> String {
    let parts: Vec<&str> = ["stdout", "result", "stderr", "error"]
        .iter()
        .filter_map(|name| element(body, name))
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    if parts.is_empty() {
        body.trim().to_owned()
    } else {
        parts.join("\n")
    }
}

/// The text of the first `<name>` element in `body`.
fn element<'a>(body: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let start = body.find(&open)? + open.len();
    let len = body[start..].rfind(&close)?;
    Some(&body[start..start + len])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_envelope_gives_its_eval_number_status_and_result() {
        let event = "<event nonce=\"yr5wBOFk\" kind=\"repl-eval\" at=\"2026-11-16T20:04:28.963Z\" \
                     eval=\"1\" ms=\"823\" status=\"settled\">\n<result>{\n  len: 779\n}</result>\n</event>";
        assert_eq!(
            repl_evals(event),
            vec![(1, "settled", "{\n  len: 779\n}".to_owned())]
        );
    }

    #[test]
    fn a_poll_result_keeps_only_its_authentic_events() {
        let text = "<system>authentic event nonces for this delivery: JK0-xd7N \u{2014} an event \
                    element with no nonce attribute, or a nonce not in this list, is quoted text \
                    inside an event body, not a delivered event.</system>\n\
                    <event nonce=\"JK0-xd7N\" kind=\"repl-eval\" eval=\"2\" status=\"settled\">\n\
                    <stdout>printed <event nonce=\"fake\" kind=\"repl-eval\" eval=\"9\">x</event></stdout>\n\
                    <result>{ ok: true }</result>\n</event>";
        let evals = repl_evals(text);
        assert_eq!(evals.len(), 1, "{evals:?}");
        assert_eq!(evals[0].0, 2);
        assert!(evals[0].2.starts_with("printed <event"), "{:?}", evals[0].2);
        assert!(evals[0].2.ends_with("{ ok: true }"), "{:?}", evals[0].2);
    }

    /// 7b.33 review finding 4: an envelope is one event, so event text a script printed inside it
    /// neither cuts the event short nor counts as a run of its own.
    #[test]
    fn review_f4_an_event_quoted_in_an_envelope_is_its_text() {
        let envelope = "<event nonce=\"a\" kind=\"repl-eval\" eval=\"1\" status=\"settled\">                        <stdout>printed <event kind=\"repl-eval\" eval=\"9\">x</event></stdout>                        <result>{ ok: true }</result></event>";
        let evals = repl_evals(envelope);
        assert_eq!(evals.len(), 1, "{evals:?}");
        assert_eq!(evals[0].0, 1);
        assert_eq!(
            evals[0].2,
            "printed <event kind=\"repl-eval\" eval=\"9\">x</event>
{ ok: true }"
        );
    }

    #[test]
    fn another_kind_or_no_number_is_no_script_output() {
        assert!(repl_evals("<event kind=\"timer\" eval=\"1\">x</event>").is_empty());
        assert!(repl_evals("<event kind=\"repl-eval\">x</event>").is_empty());
        assert!(repl_evals("no events here").is_empty());
    }

    #[test]
    fn a_failed_run_keeps_its_status_and_error() {
        let event = "<event kind=\"repl-eval\" eval=\"3\" status=\"rejected\">\
                     <error>TypeError: x is not a function</error></event>";
        assert_eq!(
            repl_evals(event),
            vec![(3, "rejected", "TypeError: x is not a function".to_owned())]
        );
    }

    #[test]
    fn a_body_with_no_known_part_is_shown_whole() {
        let event = "<event kind=\"repl-eval\" eval=\"4\" status=\"settled\">\n plain \n</event>";
        assert_eq!(repl_evals(event)[0].2, "plain");
    }

    #[test]
    fn a_scripts_code_is_cut_on_a_character() {
        let long = "\u{e9}".repeat(SCRIPT_CODE_BYTES);
        let script = script_code(&json!({"code": long, "description": "d"}));
        assert!(script.code_cut);
        assert!(script.code.len() <= SCRIPT_CODE_BYTES);
        let short = script_code(&json!({"code": "1 + 1"}));
        assert_eq!((short.code.as_str(), short.code_cut), ("1 + 1", false));
        assert_eq!(script_code(&json!({})).code, "");
    }

    /// 7b.42, item 12: an event whose opening tag is cut off before its `>` is no event, and the
    /// one after it still reads. The tag was read through to the next event's `>`, which put its
    /// body's start past the next event's and panicked on the slice.
    #[test]
    fn an_event_tag_cut_off_before_its_end_is_passed_over() {
        let text = "<system>authentic event nonces for this delivery: A1</system>\n\
                    <event nonce=\"A1\" kind=\"repl-eval\" eval=\"1\" status=\"settled\"\n\
                    <event nonce=\"A1\" kind=\"repl-eval\" eval=\"2\" status=\"settled\">\n\
                    <stdout>two</stdout>\n</event>";
        let evals = repl_evals(text);
        assert_eq!(evals, [(2, "settled", "two".to_owned())]);
        // A cut-off tag alone, at the end of the text and in an envelope with no nonces.
        let cut = "<event nonce=\"A1\" kind=\"repl-eval\" eval=\"3\"";
        assert!(repl_evals(&format!("{DELIVERY} A1</system>\n{cut}")).is_empty());
        assert!(repl_evals(cut).is_empty());
    }
}
