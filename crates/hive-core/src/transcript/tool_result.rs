//! The parts of a tool result's `toolUseResult` that the chat's tool rows show, and the token
//! counts on an assistant message's `usage`.
//!
//! `toolUseResult` is the CLI's structured copy of a tool's outcome, written beside the
//! `tool_result` block on the same transcript line. Its shape differs per tool and is
//! undocumented, so reading it never fails the line: a field of an unexpected type reads as
//! absent, a value that is not an object (an error string, say) reads as nothing, and every
//! field Hive does not show, including the whole original file an Edit carries, is skipped
//! without being kept. Shapes seen in the user's transcripts on 2026-10-19 (CLI 2.1.296):
//!
//! - Edit, MultiEdit, and Write over an existing file: `structuredPatch`, a list of hunks
//!   `{oldStart, oldLines, newStart, newLines, lines}`, each line starting with `+`, `-` or a
//!   space.
//! - Write creating a file: `type: "create"`, `content`, an empty `structuredPatch`.
//! - Read: `type: "text"`, `file: {numLines, startLine, totalLines, ...}`.
//! - Grep: `mode`, `numFiles`, and in content mode `numLines`. Glob: `numFiles`.
//! - A job that only began, in the background: an Agent launched asynchronously
//!   (`isAsync: true`, `status: "async_launched"`; 2.1.296 does so without `run_in_background`)
//!   or a shell run in the background (`backgroundTaskId`).
//! - ReportFindings: `level`, and `findings`, each with `file`, `line`, `short_summary`, `summary`,
//!   `failure_scenario`, `category`, and on some `verdict` or a later call's `outcome` (the user's
//!   transcripts, 2.1.316, 2026-11-02).
//! - AskUserQuestion: `questions`, and `answers`, an object from each question's text to the
//!   answer (probe p29, 2.1.305).
//! - SendUserFile: `caption`, `display`, and `attachments`, each with `path` (whole), `size`,
//!   `isImage`, and on newer versions `media_type`, `file_uuid` and more (the user's transcripts,
//!   2.1.160 to 2.1.357, 2026-12-27).
//! - A background task's id: a shell's `backgroundTaskId`, a Monitor's `taskId` (p18, p19b).

use std::fmt;
use std::marker::PhantomData;

use serde::de::{self, Deserialize, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};

/// What Hive reads from one `toolUseResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolUseResult {
    /// `type`: `create` or `update` on a Write, `text` or `image` on a Read.
    pub kind: Option<String>,
    /// The patch an edit made, hunk by hunk; empty when the result carries none.
    pub patch: Vec<Hunk>,
    /// A created file's content (Write with `type: "create"`).
    pub content: Option<String>,
    /// Read: how many lines were read, and the file's length.
    pub read_lines: Option<u32>,
    pub total_lines: Option<u32>,
    /// Grep and Glob: files that matched.
    pub files: Option<u32>,
    /// Grep in content mode: matching lines.
    pub lines: Option<u32>,
    /// Grep: `content`, `files_with_matches` or `count`.
    pub mode: Option<String>,
    /// The result only says a job began in the background; its end comes later, in a task
    /// notification.
    pub launched: bool,
    /// AskUserQuestion: each question's text and its answer, in the order written.
    pub answers: Vec<(String, String)>,
    /// ReportFindings: the review's level.
    pub level: Option<String>,
    /// ReportFindings: its `findings` list was there, empty or not.
    pub findings_listed: bool,
    /// ReportFindings: its findings as ranked, and how many could not be read.
    pub findings: Vec<Finding>,
    pub findings_left_out: u32,
    /// The background task the result names (`backgroundTaskId`, else `taskId`): a shell's or a
    /// Monitor's that the call started, or one a call such as TaskStop acted on.
    pub task: Option<String>,
    /// The subagent the result names (`agentId`): an Agent call's (1,749 in the user's
    /// transcripts, 2026-10-23) or a Skill's run as a subagent (7).
    pub agent: Option<String>,
    /// The subagent a SendMessage resumed (`resumedAgentId`; probe p48, 2.1.318): it runs
    /// again under its own id, and the notice naming this call ends that run.
    pub resumed: Option<String>,
    /// A Code Mode script's run (`evalId` on a REPL result, 2.1.323 on): its output comes later,
    /// in a `repl-eval` event naming the same number (7b.33).
    pub eval: Option<u32>,
    /// SendUserFile: the files sent, how many of them could not be read, and what was said of them.
    pub sent: Vec<SentFile>,
    pub sent_left_out: u32,
    pub caption: Option<String>,
    /// The result carries a `message` of its own, so files beside it are not the whole of it.
    pub message: bool,
}

/// One file a SendUserFile call sent: its whole path, and its size then.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SentFile {
    pub path: String,
    pub size: Option<u64>,
}

/// One finding of a ReportFindings call. Each is the CLI's own text, `None` when it does not say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Finding {
    pub file: Option<String>,
    pub line: Option<u32>,
    pub short_summary: Option<String>,
    pub summary: Option<String>,
    pub failure_scenario: Option<String>,
    pub category: Option<String>,
    pub verdict: Option<String>,
    pub outcome: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hunk {
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
    pub lines: Vec<String>,
}

/// An assistant message's input token counts; together they are the context the model saw.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub input: u64,
    pub cache_creation: u64,
    pub cache_read: u64,
}

impl Usage {
    /// Tokens in the context the model was given for this message.
    pub fn context(&self) -> u64 {
        self.input + self.cache_creation + self.cache_read
    }
}

/// A value read as `T` when it has `T`'s shape, and skipped as nothing when it does not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lenient<T>(pub Option<T>);

impl<T> Default for Lenient<T> {
    fn default() -> Self {
        Self(None)
    }
}

/// What each JSON type reads as for a [`Lenient`] value; a type not overridden is skipped.
pub trait Shape: Sized {
    fn number(_: u64) -> Option<Self> {
        None
    }

    fn text(_: &str) -> Option<Self> {
        None
    }

    fn flag(_: bool) -> Option<Self> {
        None
    }

    fn list<'de, A: SeqAccess<'de>>(mut seq: A) -> Result<Option<Self>, A::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(None)
    }

    fn object<'de, A: MapAccess<'de>>(mut map: A) -> Result<Option<Self>, A::Error> {
        while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(None)
    }
}

impl<'de, T: Shape> Deserialize<'de> for Lenient<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Any<T>(PhantomData<T>);

        impl<'de, T: Shape> Visitor<'de> for Any<T> {
            type Value = Lenient<T>;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("any JSON value")
            }

            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(Lenient(T::number(v)))
            }

            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(Lenient(u64::try_from(v).ok().and_then(T::number)))
            }

            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(Lenient(None))
            }

            fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
                Ok(Lenient(T::flag(v)))
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(Lenient(T::text(v)))
            }

            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(Lenient(None))
            }

            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(Lenient(None))
            }

            fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
                Lenient::<T>::deserialize(d)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
                T::list(seq).map(Lenient)
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                T::object(map).map(Lenient)
            }
        }

        d.deserialize_any(Any(PhantomData))
    }
}

impl Shape for u32 {
    fn number(v: u64) -> Option<Self> {
        u32::try_from(v).ok()
    }
}

impl Shape for u64 {
    fn number(v: u64) -> Option<Self> {
        Some(v)
    }
}

impl Shape for String {
    fn text(v: &str) -> Option<Self> {
        Some(v.to_owned())
    }
}

impl Shape for bool {
    fn flag(v: bool) -> Option<Self> {
        Some(v)
    }
}

/// A list keeps the elements that have the element's shape.
impl<T: Shape> Shape for Vec<T> {
    fn list<'de, A: SeqAccess<'de>>(mut seq: A) -> Result<Option<Self>, A::Error> {
        let mut out = Vec::new();
        while let Some(Lenient(item)) = seq.next_element::<Lenient<T>>()? {
            out.extend(item);
        }
        Ok(Some(out))
    }
}

impl Shape for Hunk {
    fn object<'de, A: MapAccess<'de>>(mut map: A) -> Result<Option<Self>, A::Error> {
        let mut hunk = Hunk::default();
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "oldStart" => hunk.old_start = number(&mut map)?,
                "oldLines" => hunk.old_lines = number(&mut map)?,
                "newStart" => hunk.new_start = number(&mut map)?,
                "newLines" => hunk.new_lines = number(&mut map)?,
                "lines" => {
                    hunk.lines = map
                        .next_value::<Lenient<Vec<String>>>()?
                        .0
                        .unwrap_or_default()
                }
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(Some(hunk))
    }
}

impl Shape for Usage {
    fn object<'de, A: MapAccess<'de>>(mut map: A) -> Result<Option<Self>, A::Error> {
        let mut usage = Usage::default();
        while let Some(key) = map.next_key::<String>()? {
            let slot = match key.as_str() {
                "input_tokens" => &mut usage.input,
                "cache_creation_input_tokens" => &mut usage.cache_creation,
                "cache_read_input_tokens" => &mut usage.cache_read,
                _ => {
                    map.next_value::<IgnoredAny>()?;
                    continue;
                }
            };
            *slot = map.next_value::<Lenient<u64>>()?.0.unwrap_or_default();
        }
        Ok(Some(usage))
    }
}

impl Shape for Finding {
    /// A finding that says nothing to show is no finding: [`Findings`] counts it.
    fn object<'de, A: MapAccess<'de>>(mut map: A) -> Result<Option<Self>, A::Error> {
        let mut found = Finding::default();
        while let Some(key) = map.next_key::<String>()? {
            let slot = match key.as_str() {
                "line" => {
                    found.line = map.next_value::<Lenient<u32>>()?.0;
                    continue;
                }
                "file" => &mut found.file,
                "short_summary" => &mut found.short_summary,
                "summary" => &mut found.summary,
                "failure_scenario" => &mut found.failure_scenario,
                "category" => &mut found.category,
                "verdict" => &mut found.verdict,
                "outcome" => &mut found.outcome,
                _ => {
                    map.next_value::<IgnoredAny>()?;
                    continue;
                }
            };
            *slot = map.next_value::<Lenient<String>>()?.0;
        }
        let says = found.short_summary.is_some() || found.summary.is_some();
        Ok(says.then_some(found))
    }
}

/// ReportFindings' list: the findings that read, and a count of those that did not, so a report
/// never looks shorter than it is.
struct Findings {
    read: Vec<Finding>,
    left_out: u32,
}

impl Shape for Findings {
    fn list<'de, A: SeqAccess<'de>>(mut seq: A) -> Result<Option<Self>, A::Error> {
        let mut findings = Findings {
            read: Vec::new(),
            left_out: 0,
        };
        while let Some(Lenient(item)) = seq.next_element::<Lenient<Finding>>()? {
            match item {
                Some(found) => findings.read.push(found),
                None => findings.left_out += 1,
            }
        }
        Ok(Some(findings))
    }
}

impl Shape for SentFile {
    /// A file with no path is nothing to open: [`SentFiles`] counts it.
    fn object<'de, A: MapAccess<'de>>(mut map: A) -> Result<Option<Self>, A::Error> {
        let (mut path, mut size) = (None, None);
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "path" => path = map.next_value::<Lenient<String>>()?.0,
                "size" => size = map.next_value::<Lenient<u64>>()?.0,
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(path
            .filter(|p| !p.trim().is_empty())
            .map(|path| SentFile { path, size }))
    }
}

/// SendUserFile's list: the files that read, and a count of those that did not.
struct SentFiles {
    read: Vec<SentFile>,
    left_out: u32,
}

impl Shape for SentFiles {
    fn list<'de, A: SeqAccess<'de>>(mut seq: A) -> Result<Option<Self>, A::Error> {
        let mut files = SentFiles {
            read: Vec::new(),
            left_out: 0,
        };
        while let Some(Lenient(item)) = seq.next_element::<Lenient<SentFile>>()? {
            match item {
                Some(file) => files.read.push(file),
                None => files.left_out += 1,
            }
        }
        Ok(Some(files))
    }
}

/// An object of texts, such as AskUserQuestion's answers: an entry whose value is not text is
/// skipped.
struct Texts(Vec<(String, String)>);

impl Shape for Texts {
    fn object<'de, A: MapAccess<'de>>(mut map: A) -> Result<Option<Self>, A::Error> {
        let mut out = Vec::new();
        while let Some(key) = map.next_key::<String>()? {
            if let Some(value) = map.next_value::<Lenient<String>>()?.0 {
                out.push((key, value));
            }
        }
        Ok(Some(Texts(out)))
    }
}

/// Read's `file` object: only its line counts.
struct FileLines {
    read: Option<u32>,
    total: Option<u32>,
}

impl Shape for FileLines {
    fn object<'de, A: MapAccess<'de>>(mut map: A) -> Result<Option<Self>, A::Error> {
        let mut file = FileLines {
            read: None,
            total: None,
        };
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "numLines" => file.read = map.next_value::<Lenient<u32>>()?.0,
                "totalLines" => file.total = map.next_value::<Lenient<u32>>()?.0,
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(Some(file))
    }
}

impl Shape for ToolUseResult {
    fn object<'de, A: MapAccess<'de>>(mut map: A) -> Result<Option<Self>, A::Error> {
        let mut r = ToolUseResult::default();
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "type" => r.kind = map.next_value::<Lenient<String>>()?.0,
                "structuredPatch" => {
                    r.patch = map
                        .next_value::<Lenient<Vec<Hunk>>>()?
                        .0
                        .unwrap_or_default();
                }
                "content" => r.content = map.next_value::<Lenient<String>>()?.0,
                "file" => {
                    if let Some(file) = map.next_value::<Lenient<FileLines>>()?.0 {
                        r.read_lines = file.read;
                        r.total_lines = file.total;
                    }
                }
                "numFiles" => r.files = map.next_value::<Lenient<u32>>()?.0,
                "numLines" => r.lines = map.next_value::<Lenient<u32>>()?.0,
                "mode" => r.mode = map.next_value::<Lenient<String>>()?.0,
                "isAsync" => {
                    r.launched |= map.next_value::<Lenient<bool>>()?.0 == Some(true);
                }
                "status" => {
                    let status = map.next_value::<Lenient<String>>()?.0;
                    r.launched |= status.as_deref() == Some("async_launched");
                }
                "backgroundTaskId" => {
                    let task = map.next_value::<Lenient<String>>()?.0;
                    r.launched |= task.is_some();
                    // The shell's own task wins over a taskId read before it (re-review RR7).
                    if task.is_some() {
                        r.task = task;
                    }
                }
                "taskId" => {
                    let task = map.next_value::<Lenient<String>>()?.0;
                    r.task = r.task.take().or(task);
                }
                "agentId" => r.agent = map.next_value::<Lenient<String>>()?.0,
                "resumedAgentId" => r.resumed = map.next_value::<Lenient<String>>()?.0,
                "level" => r.level = map.next_value::<Lenient<String>>()?.0,
                "evalId" => r.eval = map.next_value::<Lenient<u32>>()?.0,
                "findings" => {
                    if let Some(findings) = map.next_value::<Lenient<Findings>>()?.0 {
                        r.findings_listed = true;
                        r.findings = findings.read;
                        r.findings_left_out = findings.left_out;
                    }
                }
                "attachments" => {
                    if let Some(files) = map.next_value::<Lenient<SentFiles>>()?.0 {
                        r.sent = files.read;
                        r.sent_left_out = files.left_out;
                    }
                }
                "caption" => r.caption = map.next_value::<Lenient<String>>()?.0,
                "message" => r.message = map.next_value::<Lenient<String>>()?.0.is_some(),
                "answers" => {
                    r.answers = map
                        .next_value::<Lenient<Texts>>()?
                        .0
                        .map(|t| t.0)
                        .unwrap_or_default();
                }
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(Some(r))
    }
}

/// A number field, 0 when it is missing or not a count.
fn number<'de, A: MapAccess<'de>>(map: &mut A) -> Result<u32, A::Error> {
    Ok(map.next_value::<Lenient<u32>>()?.0.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(value: serde_json::Value) -> Option<ToolUseResult> {
        serde_json::from_value::<Lenient<ToolUseResult>>(value)
            .unwrap()
            .0
    }

    #[test]
    fn an_edit_keeps_its_hunks_and_skips_the_original_file() {
        let r = read(json!({
            "filePath": "E:\\p\\a.rs", "oldString": "a", "newString": "b",
            "originalFile": "a whole file", "replaceAll": false, "userModified": false,
            "structuredPatch": [
                {"oldStart": 3, "oldLines": 2, "newStart": 3, "newLines": 3,
                 "lines": [" keep", "-a", "+b", "+c"]}
            ]
        }))
        .unwrap();
        assert_eq!(
            r.patch,
            [Hunk {
                old_start: 3,
                old_lines: 2,
                new_start: 3,
                new_lines: 3,
                lines: vec![" keep".into(), "-a".into(), "+b".into(), "+c".into()],
            }]
        );
        assert_eq!(r.content, None);
    }

    #[test]
    fn a_created_file_keeps_its_content() {
        let r = read(json!({
            "type": "create", "filePath": "a.md", "content": "one\ntwo",
            "structuredPatch": [], "originalFile": null
        }))
        .unwrap();
        assert_eq!(r.kind.as_deref(), Some("create"));
        assert_eq!(r.content.as_deref(), Some("one\ntwo"));
        assert!(r.patch.is_empty());
    }

    #[test]
    fn a_read_and_a_grep_and_a_glob_keep_their_counts() {
        let read_file = read(json!({
            "type": "text",
            "file": {"filePath": "a.rs", "content": "x", "numLines": 186, "startLine": 1, "totalLines": 400}
        }))
        .unwrap();
        assert_eq!(
            (read_file.read_lines, read_file.total_lines),
            (Some(186), Some(400))
        );
        let grep = read(json!({
            "mode": "content", "numFiles": 6, "filenames": ["a", "b"], "content": "m", "numLines": 23
        }))
        .unwrap();
        assert_eq!(
            (grep.mode.as_deref(), grep.files, grep.lines),
            (Some("content"), Some(6), Some(23))
        );
        let glob = read(json!({"filenames": [], "numFiles": 9, "truncated": false})).unwrap();
        assert_eq!((glob.files, glob.lines), (Some(9), None));
    }

    #[test]
    fn a_report_keeps_its_findings_as_ranked_and_counts_what_did_not_read() {
        let r = read(json!({
            "count": 4,
            "level": "high",
            "findings": [
                {"file": "a.rs", "line": 56, "short_summary": "first", "summary": "the first",
                 "failure_scenario": "it breaks", "category": "correctness", "outcome": "fixed"},
                {"summary": "no file or short summary", "line": "not a number", "verdict": "CONFIRMED"},
                {"file": "no summary at all.rs"},
                "not an object",
            ],
        }))
        .unwrap();
        assert_eq!(r.level.as_deref(), Some("high"));
        assert_eq!(r.findings_left_out, 2);
        assert_eq!(
            r.findings,
            [
                Finding {
                    file: Some("a.rs".into()),
                    line: Some(56),
                    short_summary: Some("first".into()),
                    summary: Some("the first".into()),
                    failure_scenario: Some("it breaks".into()),
                    category: Some("correctness".into()),
                    verdict: None,
                    outcome: Some("fixed".into()),
                },
                Finding {
                    summary: Some("no file or short summary".into()),
                    verdict: Some("CONFIRMED".into()),
                    ..Finding::default()
                },
            ]
        );
    }

    #[test]
    fn findings_of_another_shape_are_no_findings() {
        let r = read(json!({"findings": "not a list", "level": 3})).unwrap();
        assert_eq!(
            (r.findings.len(), r.findings_left_out, r.level),
            (0, 0, None)
        );
    }

    #[test]
    fn a_question_keeps_its_answers_in_order_and_skips_what_is_not_text() {
        // As p29 recorded it, with a value of the wrong type added.
        let r = read(json!({
            "questions": [{"question": "Pick a color", "header": "Color", "options": [],
                           "multiSelect": false}],
            "answers": {"Pick sizes": "Small, Large", "Pick a color": "Blue", "Odd": 3},
            "annotations": {"Pick a color": {"notes": "n"}}
        }))
        .unwrap();
        assert_eq!(
            r.answers,
            [
                ("Pick sizes".to_owned(), "Small, Large".to_owned()),
                ("Pick a color".to_owned(), "Blue".to_owned()),
            ]
        );
        assert!(
            read(json!({"answers": "not an object"}))
                .unwrap()
                .answers
                .is_empty()
        );
    }

    #[test]
    fn files_sent_keep_their_paths_and_sizes_and_count_what_did_not_read() {
        let r = read(json!({
            "caption": "The plan", "display": "render", "rendered_locally": true,
            "attachments": [
                {"path": "F:\\g\\plan.html", "size": 48959, "isImage": false,
                 "media_type": "text/html", "pathValidated": true, "file_uuid": "u"},
                {"path": "F:\\g\\a.png", "size": "big", "thumbnail": {"width": 400}},
                {"size": 3},
                {"path": " "},
                "not an object",
            ],
        }))
        .unwrap();
        assert_eq!(r.caption.as_deref(), Some("The plan"));
        assert_eq!(r.sent_left_out, 3);
        assert_eq!(
            r.sent,
            [
                SentFile {
                    path: "F:\\g\\plan.html".into(),
                    size: Some(48959),
                },
                SentFile {
                    path: "F:\\g\\a.png".into(),
                    size: None,
                },
            ]
        );
        let other = read(json!({"attachments": "none", "caption": 3})).unwrap();
        assert_eq!((other.sent.len(), other.caption), (0, None));
    }

    /// RR7: a shell's own task id wins over another the result names, whichever comes first.
    #[test]
    fn a_background_task_id_wins_over_a_task_id() {
        let first = read(json!({"taskId": "t1", "backgroundTaskId": "b1"})).unwrap();
        let last = read(json!({"backgroundTaskId": "b1", "taskId": "t1"})).unwrap();
        assert_eq!(
            (first.task.as_deref(), last.task.as_deref()),
            (Some("b1"), Some("b1"))
        );
        assert_eq!(
            read(json!({"taskId": "t1"})).unwrap().task.as_deref(),
            Some("t1")
        );
    }

    #[test]
    fn a_result_that_is_not_an_object_reads_as_nothing() {
        assert_eq!(read(json!("Error: file not found")), None);
        assert_eq!(read(json!(["a", 1])), None);
        assert_eq!(read(json!(7)), None);
        assert_eq!(read(json!(null)), None);
    }

    #[test]
    fn fields_of_unexpected_types_read_as_absent() {
        let r = read(json!({
            "type": 3, "numFiles": "six", "numLines": -1, "mode": {"x": [1, {"y": null}]},
            "file": "not an object", "content": ["a"],
            "structuredPatch": [
                "not a hunk",
                {"oldStart": "3", "oldLines": 1.5, "newStart": 1, "newLines": 1,
                 "lines": ["+kept", 7, null, {"z": 1}, "-kept too"]}
            ]
        }))
        .unwrap();
        assert_eq!(r.kind, None);
        assert_eq!((r.files, r.lines, r.mode.clone()), (None, None, None));
        assert_eq!((r.read_lines, r.content.clone()), (None, None));
        assert_eq!(
            r.patch,
            [Hunk {
                old_start: 0,
                old_lines: 0,
                new_start: 1,
                new_lines: 1,
                lines: vec!["+kept".into(), "-kept too".into()],
            }]
        );
    }

    /// RR1: each of the three ways a result says a job only began in the background is enough
    /// on its own; anything else is not a launch.
    #[test]
    fn a_launch_in_the_background_is_read_three_ways() {
        let launched = |v: serde_json::Value| read(v).unwrap().launched;
        assert!(launched(json!({"isAsync": true})));
        assert!(launched(json!({"status": "async_launched"})));
        assert!(launched(json!({"stdout": "", "backgroundTaskId": "b1"})));
        assert!(!launched(json!({"isAsync": false, "status": "completed"})));
        assert!(!launched(json!({"isAsync": "true", "backgroundTaskId": 7})));
        assert!(!launched(json!({"stdout": "done"})));
    }

    #[test]
    fn usage_sums_the_input_side() {
        let usage = serde_json::from_value::<Lenient<Usage>>(json!({
            "input_tokens": 3, "cache_creation_input_tokens": 1000, "cache_read_input_tokens": 40000,
            "output_tokens": 500, "server_tool_use": {"web_search_requests": 0}, "service_tier": "standard"
        }))
        .unwrap()
        .0
        .unwrap();
        assert_eq!(usage.context(), 41_003);
        let odd = serde_json::from_value::<Lenient<Usage>>(json!({"input_tokens": "3"}))
            .unwrap()
            .0
            .unwrap();
        assert_eq!(odd.context(), 0);
    }
}
