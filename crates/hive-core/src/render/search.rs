//! Searching a session (Phase 7b.4, decided 2026-10-25): the text the chat shows of each item, as
//! far as the transcript has been read, without regard to case. That is a prompt's text, a reply's
//! text (not its thinking), a tool call's name, subject, the previews of its input and its result
//! and its subagent's reports, a command, a compaction's summary, a notice, and a report handed
//! back with no call to file it under. A payload past its preview stays on disk.

use serde::Serialize;
use ts_rs::TS;

use super::{Item, ItemBody, ReplyBlock, ToolDetail, Transcript};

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
            for text in texts(&item) {
                for (start, end) in matches(text, &needle) {
                    search.total += 1;
                    if search.hits.len() < SEARCH_HITS_MAX {
                        search.hits.push(hit(&item, text, start, end));
                    }
                }
            }
        }
        search
    }
}

/// The text the chat shows of an item, in the order it shows it.
fn texts(item: &Item) -> Vec<&str> {
    let mut out = Vec::new();
    match &item.body {
        ItemBody::Prompt(prompt) => out.push(prompt.text.as_str()),
        ItemBody::Reply(reply) => {
            for block in &reply.blocks {
                match block {
                    ReplyBlock::Text { text } => out.push(text),
                    ReplyBlock::Tool(call) => {
                        out.push(&call.name);
                        out.extend(call.subject.as_deref());
                        let findings = match call.result.as_ref().and_then(|r| r.detail.as_ref()) {
                            Some(ToolDetail::Findings { findings, .. }) => Some(findings),
                            _ => None,
                        };
                        // A report's row shows its findings, not its input.
                        if findings.is_none() {
                            out.push(&call.input.text);
                        }
                        for found in findings.into_iter().flatten() {
                            out.extend(found.short_summary.as_deref());
                            out.extend(found.file.as_deref());
                            out.extend(found.summary.as_deref());
                            out.extend(found.failure_scenario.as_deref());
                        }
                        out.extend(call.result.as_ref().map(|r| r.text.text.as_str()));
                        out.extend(call.reports.iter().map(|r| r.text.as_str()));
                    }
                    ReplyBlock::Thinking { .. }
                    | ReplyBlock::Fallback { .. }
                    | ReplyBlock::Unknown { .. } => {}
                }
            }
        }
        ItemBody::Command(command) => {
            out.push(&command.name);
            out.push(&command.args);
            out.extend(command.output.as_ref().map(|o| o.text.as_str()));
            out.extend(command.errors.as_ref().map(|o| o.text.as_str()));
        }
        ItemBody::Compaction(compaction) => out.extend(compaction.summary.as_deref()),
        ItemBody::Notice(notice) => out.push(&notice.text),
        // Filed under its call, the report shows in the call's row and is found there.
        ItemBody::Handback(handback) if handback.call.is_none() => out.push(&handback.report),
        ItemBody::Handback(_) | ItemBody::Unreadable(_) => {}
    }
    out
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
