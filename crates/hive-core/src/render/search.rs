//! Searching a session (Phase 7b.4, decided 2026-10-25): the text the chat shows of each item, as
//! far as the transcript has been read, without regard to case. That is a prompt's text, a reply's
//! text (not its thinking), a tool call's name, subject, the previews of its input and its result
//! and its subagent's reports (a review's report, the words of its row instead: item 227), a
//! command, a compaction's summary, a notice, and a report handed back with no call to file it
//! under. A payload past its preview stays on disk.

use std::borrow::Cow;

use serde::Serialize;
use ts_rs::TS;

use super::{Item, ItemBody, PayloadRef, ReplyBlock, ToolDetail, Transcript};

/// The most matches a search returns; the count goes on past it.
pub const SEARCH_HITS_MAX: usize = 1000;
/// Characters of text kept before and after a match in its snippet.
const BEFORE_CHARS: usize = 40;
const AFTER_CHARS: usize = 80;

/// One match: the item it is in, and its line of text with the match apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub item: String,
    /// The item's file offset, for loading the page that holds it.
    pub pos: u64,
    /// The text before the match, cut to a few words (starting with an ellipsis when cut).
    pub before: String,
    /// The match as written.
    pub found: String,
    pub after: String,
    /// The whole command output the match is in, when it is past what the row shows of it: the UI
    /// opens that output (its Show all) to show the match (item 214).
    pub whole: Option<PayloadRef>,
}

/// A search's matches in file order, up to [`SEARCH_HITS_MAX`], and how many there are in all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Search {
    pub hits: Vec<SearchHit>,
    pub total: u64,
    /// Whether the whole file had been read: while it is being read, earlier matches may come.
    pub complete: bool,
}

impl Transcript {
    /// Every match of `query` in the items read so far, in file order; none for an empty query.
    pub fn search(&self, query: &str, complete: bool) -> Search {
        self.search_with(query, complete, &mut |_| None)
    }

    /// [`Transcript::search`], with a command's output that was cut to its preview searched whole
    /// as `whole` reads it from disk (item 214): the row's Show all shows the rest, so it is text
    /// the chat shows. A read that fails leaves the preview.
    pub fn search_with(
        &self,
        query: &str,
        complete: bool,
        whole: &mut dyn FnMut(&PayloadRef) -> Option<String>,
    ) -> Search {
        let needle: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
        let mut search = Search {
            hits: Vec::new(),
            total: 0,
            complete,
        };
        if needle.is_empty() {
            return search;
        }
        for item in self.each_item() {
            let mut texts = texts(&item);
            let mut cut: Vec<Option<(PayloadRef, usize)>> = vec![None; texts.len()];
            if let ItemBody::Command(command) = &item.body {
                // `texts` holds a command's name, its args, then its output and errors as it has them.
                for (at, preview) in [command.output.as_ref(), command.errors.as_deref()]
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .map(|(i, p)| (i + 2, p))
                {
                    if preview.full_len > preview.text.len() as u64
                        && let Some(text) = whole(&preview.source)
                    {
                        cut[at] = Some((preview.source, preview.text.chars().count()));
                        texts[at] = Cow::Owned(text);
                    }
                }
            }
            for (text, cut) in texts.iter().zip(cut) {
                for (start, end) in matches(text, &needle) {
                    search.total += 1;
                    if search.hits.len() < SEARCH_HITS_MAX {
                        let mut found = hit(&item, text, start, end);
                        found.whole =
                            cut.and_then(|(source, shown)| (end > shown).then_some(source));
                        search.hits.push(found);
                    }
                }
            }
        }
        search
    }
}

/// The text the chat shows of an item, in the order it shows it. Borrowed, but for the words a
/// review's row composes ([`report_texts`]).
fn texts(item: &Item) -> Vec<Cow<'_, str>> {
    let mut out: Vec<Cow<'_, str>> = Vec::new();
    match &item.body {
        ItemBody::Prompt(prompt) => out.push(Cow::Borrowed(&prompt.text)),
        ItemBody::Reply(reply) => {
            for block in &reply.blocks {
                match block {
                    ReplyBlock::Text { text } => out.push(Cow::Borrowed(text)),
                    ReplyBlock::Tool(call) => {
                        if let Some(ToolDetail::Findings {
                            level,
                            findings,
                            left_out,
                        }) = call.result.as_ref().and_then(|r| r.detail.as_ref())
                        {
                            report_texts(&mut out, level.as_deref(), findings, *left_out);
                            continue;
                        }
                        if let Some(ToolDetail::Sent { caption, files, .. }) =
                            call.result.as_ref().and_then(|r| r.detail.as_ref())
                        {
                            out.extend(caption.as_deref().map(Cow::Borrowed));
                            out.extend(files.iter().map(|f| Cow::Borrowed(f.path.as_str())));
                            continue;
                        }
                        out.push(Cow::Borrowed(&call.name));
                        out.extend(call.subject.as_deref().map(Cow::Borrowed));
                        out.push(Cow::Borrowed(&call.input.text));
                        out.extend(
                            call.result
                                .as_ref()
                                .map(|r| Cow::Borrowed(r.text.text.as_str())),
                        );
                        out.extend(call.reports.iter().map(|r| Cow::Borrowed(r.text.as_str())));
                    }
                    ReplyBlock::Thinking { .. }
                    | ReplyBlock::Fallback { .. }
                    | ReplyBlock::Unknown { .. } => {}
                }
            }
        }
        ItemBody::Command(command) => {
            out.push(Cow::Borrowed(&command.name));
            out.push(Cow::Borrowed(&command.args));
            out.extend(
                command
                    .output
                    .as_ref()
                    .map(|o| Cow::Borrowed(o.text.as_str())),
            );
            out.extend(
                command
                    .errors
                    .as_ref()
                    .map(|o| Cow::Borrowed(o.text.as_str())),
            );
        }
        ItemBody::Compaction(compaction) => {
            out.extend(compaction.summary.as_deref().map(Cow::Borrowed));
        }
        ItemBody::Notice(notice) => out.push(Cow::Borrowed(&notice.text)),
        ItemBody::Background(background) => out.push(Cow::Borrowed(&background.text)),
        // Filed under its call, the report shows in the call's row and is found there.
        ItemBody::Handback(handback) if handback.call.is_none() => {
            out.push(Cow::Borrowed(&handback.report));
        }
        ItemBody::Handback(_) | ItemBody::Unreadable(_) => {}
    }
    out
}

/// A review's row (item 163) as `ToolRow.tsx`'s `FindingsRow` and `FindingRow` write it, and
/// nothing it hides, the call's name, input and result text (item 227): the head ("Review", the
/// count, the level), then each finding's summary, how it went, its file and line, and what opens
/// under it. The file is matched as the core holds it, which may be a whole path where the row
/// shows one inside the project. The findings counted as left out were never read, so there is
/// nothing of theirs to find; their note is the row's.
fn report_texts<'a>(
    out: &mut Vec<Cow<'a, str>>,
    level: Option<&str>,
    findings: &'a [super::Finding],
    left_out: u32,
) {
    let count = findings.len() + left_out as usize;
    let noun = if count == 1 { "finding" } else { "findings" };
    let head = match level {
        Some(level) => format!("Review {count} {noun} \u{b7} {level}"),
        None => format!("Review {count} {noun}"),
    };
    out.push(Cow::Owned(head));
    for found in findings {
        out.extend(
            found
                .short_summary
                .as_deref()
                .or(found.summary.as_deref())
                .map(Cow::Borrowed),
        );
        out.extend(found.outcome.as_deref().map(|o| {
            Cow::Borrowed(match o {
                "fixed" => "Fixed",
                "skipped" => "Skipped",
                "no_change_needed" => "Not needed",
                other => other,
            })
        }));
        if let Some(file) = found.file.as_deref() {
            out.push(match found.line {
                Some(line) => Cow::Owned(format!("{file}:{line}")),
                None => Cow::Borrowed(file),
            });
        }
        if found.short_summary.is_some() {
            out.extend(found.summary.as_deref().map(Cow::Borrowed));
        }
        out.extend(found.failure_scenario.as_deref().map(Cow::Borrowed));
        let meta: Vec<&str> = [found.category.as_deref(), found.verdict.as_deref()]
            .into_iter()
            .flatten()
            .collect();
        if !meta.is_empty() {
            out.push(Cow::Owned(meta.join(" \u{b7} ")));
        }
    }
    if left_out > 0 {
        out.push(Cow::Owned(format!(
            "{left_out} more could not be read. Open shows the call whole."
        )));
    }
}

/// Where `needle` (lowercased) is in `text` without regard to case, as character ranges of
/// `text`, each after the last.
fn matches(text: &str, needle: &[char]) -> Vec<(usize, usize)> {
    // Most of a transcript is ASCII: compared byte by byte, where a byte is a character, with
    // nothing built (review RV9).
    if text.is_ascii() && needle.iter().all(char::is_ascii) {
        return ascii_matches(text.as_bytes(), needle);
    }
    // Each lowercased character with the index of the character of `text` it came from: a
    // character can lowercase to more than one.
    let lower: Vec<(char, usize)> = text
        .chars()
        .enumerate()
        .flat_map(|(i, c)| c.to_lowercase().map(move |l| (l, i)))
        .collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at + needle.len() <= lower.len() {
        if lower[at..at + needle.len()]
            .iter()
            .map(|&(c, _)| c)
            .eq(needle.iter().copied())
        {
            let start = lower[at].1;
            let end = lower[at + needle.len() - 1].1 + 1;
            found.push((start, end));
            at += needle.len();
        } else {
            at += 1;
        }
    }
    found
}

/// [`matches`] for ASCII text and an ASCII needle.
fn ascii_matches(text: &[u8], needle: &[char]) -> Vec<(usize, usize)> {
    let needle: Vec<u8> = needle.iter().map(|&c| c as u8).collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at + needle.len() <= text.len() {
        if text[at..at + needle.len()].eq_ignore_ascii_case(&needle) {
            found.push((at, at + needle.len()));
            at += needle.len();
        } else {
            at += 1;
        }
    }
    found
}

fn hit(item: &Item, text: &str, start: usize, end: usize) -> SearchHit {
    let chars: Vec<char> = text.chars().collect();
    let one_line = |range: &[char]| -> String {
        range
            .iter()
            .map(|&c| if c.is_whitespace() { ' ' } else { c })
            .collect()
    };
    let from = start.saturating_sub(BEFORE_CHARS);
    let to = (end + AFTER_CHARS).min(chars.len());
    let mut before = one_line(&chars[from..start]);
    if from > 0 {
        before.insert(0, '\u{2026}');
    }
    let mut after = one_line(&chars[end..to]);
    if to < chars.len() {
        after.push('\u{2026}');
    }
    SearchHit {
        item: item.id.clone(),
        pos: item.pos,
        before,
        found: chars[start..end].iter().collect(),
        after,
        whole: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranges(text: &str, query: &str) -> Vec<(usize, usize)> {
        let needle: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
        matches(text, &needle)
    }

    #[test]
    fn a_match_is_found_without_regard_to_case_each_after_the_last() {
        assert_eq!(
            ranges("Stash the stash, STASH", "stash"),
            [(0, 5), (10, 15), (17, 22)]
        );
        assert_eq!(ranges("aaaa", "aa"), [(0, 2), (2, 4)]);
        assert_eq!(ranges("nothing here", "stash"), []);
        assert_eq!(ranges("ab", "abc"), []);
    }

    #[test]
    fn ascii_text_is_matched_as_any_text_is() {
        for (text, query) in [
            ("Stash the stash, STASH", "sTaSh"),
            ("aaaa", "aa"),
            ("ab", "abc"),
            ("", "x"),
            ("tail stash", "stash"),
        ] {
            let needle: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
            let lower: Vec<(char, usize)> = text
                .chars()
                .enumerate()
                .flat_map(|(i, c)| c.to_lowercase().map(move |l| (l, i)))
                .collect();
            let mut slow = Vec::new();
            let mut at = 0;
            while at + needle.len() <= lower.len() {
                if lower[at..at + needle.len()]
                    .iter()
                    .map(|&(c, _)| c)
                    .eq(needle.iter().copied())
                {
                    slow.push((lower[at].1, lower[at + needle.len() - 1].1 + 1));
                    at += needle.len();
                } else {
                    at += 1;
                }
            }
            assert_eq!(ranges(text, query), slow, "{text:?} {query:?}");
        }
        // A needle that is not ASCII never matches ASCII text by bytes.
        // U+0161 cut to a byte would be an "a".
        assert_eq!(ranges("stash", "st\u{161}sh"), []);
    }

    #[test]
    fn a_character_that_lowercases_to_two_maps_back_to_itself() {
        // U+0130 (capital I with a dot) lowercases to two characters.
        let text = "x\u{130}stanbul y";
        assert_eq!(ranges(text, "i\u{307}stanbul"), [(1, 9)]);
        assert_eq!(ranges("Gr\u{fc}\u{df}e", "GR\u{dc}"), [(0, 3)]);
    }
}
