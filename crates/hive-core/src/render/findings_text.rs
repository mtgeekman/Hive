//! A review's findings written as text (item 196): of 34 forked `code-review` runs in the user's
//! transcripts (2026-11-04), 28 ended their fork with the findings as a ```` ```json ```` block in
//! the final message and never called ReportFindings; the other 6 called it. A block counts only
//! when it is a list whose every entry is an object with at least a `file` and a `summary`, so
//! JSON of another kind in a reply is never taken for findings.

use serde_json::Value;

use super::{Finding, ToolDetail};

/// The last report of `text`: `Some(None)` when it is an empty list, a review's word for none
/// (7b.20 re-review finding 1), `Some(findings)` for a list of findings, `None` when `text` holds
/// neither.
pub(crate) fn report_in_text(text: &str) -> Option<Option<ToolDetail>> {
    let mut last = None;
    let mut open: Option<Vec<&str>> = None;
    for line in text.lines() {
        let trimmed = line.trim();
        match &mut open {
            None => {
                if trimmed
                    .strip_prefix("```")
                    .is_some_and(|label| label.trim().eq_ignore_ascii_case("json"))
                {
                    open = Some(Vec::new());
                }
            }
            Some(body) => {
                if trimmed.starts_with("```") {
                    if let Some(found) = report_of(&body.join("\n")) {
                        last = Some(found);
                    }
                    open = None;
                } else {
                    body.push(line);
                }
            }
        }
    }
    last
}

fn report_of(json: &str) -> Option<Option<ToolDetail>> {
    let Value::Array(entries) = serde_json::from_str(json).ok()? else {
        return None;
    };
    if entries.is_empty() {
        return Some(None);
    }
    let text = |entry: &Value, key: &str| entry.get(key).and_then(Value::as_str).map(str::to_owned);
    let findings = entries
        .iter()
        .map(|entry| {
            let found = Finding {
                file: text(entry, "file"),
                line: entry
                    .get("line")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok()),
                short_summary: text(entry, "short_summary"),
                summary: text(entry, "summary"),
                failure_scenario: text(entry, "failure_scenario"),
                category: text(entry, "category"),
                verdict: text(entry, "verdict"),
                outcome: text(entry, "outcome"),
            };
            (found.file.is_some() && found.summary.is_some()).then_some(found)
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Some(ToolDetail::Findings {
        level: None,
        findings,
        left_out: 0,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The findings of the last report in `text`, none for an empty list or no report.
    fn findings_in_text(text: &str) -> Option<ToolDetail> {
        report_in_text(text).flatten()
    }

    #[test]
    fn an_empty_list_is_a_report_of_none_not_no_report() {
        assert_eq!(
            report_in_text("All refuted.\n\n```json\n[]\n```"),
            Some(None)
        );
        assert_eq!(report_in_text("no block"), None);
        assert_eq!(report_in_text("```json\n{\"a\": 1}\n```"), None);
    }

    fn files(detail: Option<ToolDetail>) -> Option<Vec<String>> {
        match detail? {
            ToolDetail::Findings { findings, .. } => {
                Some(findings.into_iter().map(|f| f.file.unwrap()).collect())
            }
            _ => None,
        }
    }

    #[test]
    fn a_json_block_of_findings_reads_as_a_report() {
        let text = "One commit, no crash-level bug.\n\n```json\n[\n  {\"file\": \"a.py\", \"line\": 54, \"summary\": \"S\", \"failure_scenario\": \"F\"},\n  {\"file\": \"b.py\", \"summary\": \"T\"}\n]\n```\n";
        let Some(ToolDetail::Findings {
            level,
            findings,
            left_out,
        }) = findings_in_text(text)
        else {
            panic!("findings")
        };
        assert_eq!((level, left_out), (None, 0));
        assert_eq!(findings[0].line, Some(54));
        assert_eq!(findings[0].failure_scenario.as_deref(), Some("F"));
        assert_eq!(findings[1].line, None);
    }

    #[test]
    fn json_of_another_kind_is_not_taken_for_findings() {
        for text in [
            "```json\n{\"file\": \"a\", \"summary\": \"s\"}\n```",
            "```json\n[]\n```",
            "```json\n[{\"file\": \"a\", \"summary\": \"s\"}, {\"name\": \"x\"}]\n```",
            "```json\n[{\"file\": \"a\"}]\n```",
            "```json\nnot json\n```",
            "```js\n[{\"file\": \"a\", \"summary\": \"s\"}]\n```",
            "no block at all",
        ] {
            assert_eq!(findings_in_text(text), None, "{text}");
        }
    }

    #[test]
    fn the_last_block_of_findings_wins_and_an_unclosed_one_counts_for_nothing() {
        let block =
            |file: &str| format!("```json\n[{{\"file\": \"{file}\", \"summary\": \"s\"}}]\n```\n");
        let text = format!("{}then\n{}", block("first"), block("second"));
        assert_eq!(files(findings_in_text(&text)), Some(vec!["second".into()]));
        let unclosed = format!(
            "{}```json\n[{{\"file\": \"x\", \"summary\": \"s\"}}]\n",
            block("kept")
        );
        assert_eq!(
            files(findings_in_text(&unclosed)),
            Some(vec!["kept".into()])
        );
        // A label in another case, and a fence indented in a list, still count.
        assert_eq!(
            files(findings_in_text(
                "  ```JSON\n[{\"file\": \"u\", \"summary\": \"s\"}]\n  ```"
            )),
            Some(vec!["u".into()])
        );
    }
}
