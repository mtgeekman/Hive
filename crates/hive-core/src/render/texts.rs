//! The start of each tool call's input and result, which the model keeps for its rows, packed
//! (7b.55). A long session has tens of thousands of them, tens of megabytes as plain strings and
//! the largest part of what an open session takes; a page of rows needs a few dozen. They go
//! into blocks of [`BLOCK`] bytes in the order read, each compressed once full, so the rows of a
//! page, which were read together, unpack together.

use lz4_flex::block::{compress_prepend_size, decompress_size_prepended};

use super::{PayloadRef, Preview};

/// Bytes of text a block holds before it is compressed.
const BLOCK: usize = 64 * 1024;

/// Blocks kept unpacked. More than one, since a call's input and its result are often in two, and
/// calls made side by side go back and forth between them.
const UNPACKED: usize = 4;

/// Shown for a text whose block does not unpack, which only damaged memory could cause: the
/// row's "Show all" still reads the payload from the transcript.
const LOST: &str = "(Hive could not unpack this text; the transcript still has it)";

/// A text's place in [`Texts`].
#[derive(Debug, Clone, Copy)]
pub(super) struct Kept {
    block: u32,
    start: u32,
    end: u32,
}

/// A [`Preview`] as the model keeps it: its text's place in [`Texts`], and where its payload is
/// but for the line's offset, which the line's record has.
#[derive(Debug, Clone, Copy)]
pub(super) struct Packed {
    text: Kept,
    pub(super) full_len: u64,
    line_len: u32,
    content_block: u32,
}

#[derive(Default)]
pub(super) struct Texts {
    /// Each full block, compressed.
    full: Vec<Box<[u8]>>,
    /// The block being filled.
    open: String,
    /// The blocks unpacked last, the newest last, at most [`UNPACKED`]: a page's texts, and a
    /// search's, are read in about the order they were packed.
    last: parking_lot::Mutex<Vec<(u32, String)>>,
}

impl Texts {
    /// Keeps `preview`, whose source is a whole content block (it names no `part`).
    pub(super) fn pack(&mut self, preview: &Preview) -> Packed {
        debug_assert!(preview.source.part.is_none());
        Packed {
            text: self.keep(&preview.text),
            full_len: preview.full_len,
            // A line is at most `MAX_LINE`, 16 MiB.
            line_len: preview.source.len as u32,
            content_block: preview.source.block,
        }
    }

    /// The preview `packed` was made from, its line being at `offset`.
    pub(super) fn unpack(&self, packed: &Packed, offset: u64) -> Preview {
        Preview {
            text: self.text(packed.text),
            full_len: packed.full_len,
            source: PayloadRef {
                offset,
                len: u64::from(packed.line_len),
                block: packed.content_block,
                part: None,
            },
        }
    }

    /// Keeps `text`.
    pub(super) fn keep(&mut self, text: &str) -> Kept {
        if !self.open.is_empty() && self.open.len() + text.len() > BLOCK {
            self.seal();
        }
        let start = self.open.len() as u32;
        self.open.push_str(text);
        Kept {
            block: self.full.len() as u32,
            start,
            end: self.open.len() as u32,
        }
    }

    /// The text at `kept`.
    pub(super) fn text(&self, kept: Kept) -> String {
        let range = kept.start as usize..kept.end as usize;
        let Some(full) = self.full.get(kept.block as usize) else {
            return self.open[range].to_owned();
        };
        let mut last = self.last.lock();
        let at = match last.iter().position(|(block, _)| *block == kept.block) {
            Some(at) => at,
            None => {
                let Some(text) = unpacked(full) else {
                    return LOST.to_owned();
                };
                if last.len() == UNPACKED {
                    last.remove(0);
                }
                last.push((kept.block, text));
                last.len() - 1
            }
        };
        last[at].1.get(range).unwrap_or(LOST).to_owned()
    }

    fn seal(&mut self) {
        let full = compress_prepend_size(self.open.as_bytes());
        self.full.push(full.into_boxed_slice());
        self.open.clear();
    }

    /// Drops the slack once the history is read: what was unpacked while reading it, and the
    /// room kept for more.
    pub(super) fn shrink(&mut self) {
        self.full.shrink_to_fit();
        self.open.shrink_to_fit();
        *self.last.get_mut() = Vec::new();
    }
}

fn unpacked(full: &[u8]) -> Option<String> {
    String::from_utf8(decompress_size_prepended(full).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(text: &str, block: u32) -> Preview {
        Preview {
            text: text.to_owned(),
            full_len: text.len() as u64 + 7,
            source: PayloadRef {
                offset: 900,
                len: 1234,
                block,
                part: None,
            },
        }
    }

    /// Every text comes back as it went in, from full blocks and the one being filled, in any
    /// order, an empty one and one of many-byte characters among them.
    #[test]
    fn every_text_comes_back_as_it_went_in() {
        let mut texts = Texts::default();
        let given: Vec<Preview> = (0..400)
            .map(|i| match i % 4 {
                0 => preview("", i),
                1 => preview(&format!("{i} \u{e9}\u{1f41d}").repeat(150), i),
                _ => preview(&format!("line {i}\n").repeat(90), i),
            })
            .collect();
        let kept: Vec<Packed> = given.iter().map(|p| texts.pack(p)).collect();
        assert!(texts.full.len() > 2 && !texts.open.is_empty());
        for shrunk in [false, true] {
            if shrunk {
                texts.shrink();
            }
            for step in [1, 37] {
                for i in (0..given.len()).map(|i| i * step % given.len()) {
                    assert_eq!(texts.unpack(&kept[i], 900), given[i], "text {i}");
                }
            }
        }
    }

    /// Kept packed: a full block of text like a tool's output takes well under half its size.
    #[test]
    fn a_full_block_is_compressed() {
        let mut texts = Texts::default();
        for i in 0..200 {
            texts.pack(&preview(
                &format!("crates/core/src/file_{i}.rs: ok\n").repeat(40),
                0,
            ));
        }
        assert!(texts.full.len() > 1);
        assert!(texts.full.iter().all(|b| b.len() < BLOCK / 3));
    }

    /// A text longer than a block has one to itself.
    #[test]
    fn a_text_longer_than_a_block_is_kept_whole() {
        let mut texts = Texts::default();
        let long = preview(&"abcdefg ".repeat(BLOCK / 4), 1);
        let first = texts.pack(&preview("before", 0));
        let kept = texts.pack(&long);
        let after = texts.pack(&preview("after", 2));
        assert_eq!(texts.unpack(&kept, 900), long);
        assert_eq!(texts.unpack(&first, 900).text, "before");
        assert_eq!(texts.unpack(&after, 900).text, "after");
    }

    /// What is kept unpacked is bounded, however the blocks are read.
    #[test]
    fn at_most_a_few_blocks_stay_unpacked() {
        let mut texts = Texts::default();
        let kept: Vec<Packed> = (0..400)
            .map(|i| texts.pack(&preview(&format!("line {i}\n").repeat(200), 0)))
            .collect();
        assert!(texts.full.len() > UNPACKED + 2);
        for packed in kept.iter().chain(kept.iter().rev()) {
            texts.unpack(packed, 900);
            assert!(texts.last.lock().len() <= UNPACKED);
        }
    }

    /// A call's input in one block and its result in the next: both stay unpacked, so calls made
    /// side by side do not unpack the two again and again.
    #[test]
    fn two_blocks_read_in_turn_both_stay_unpacked() {
        let mut texts = Texts::default();
        let long = "x".repeat(BLOCK);
        let (input, result) = (texts.keep(&long), texts.keep(&long));
        texts.seal();
        for kept in [input, result, input, result] {
            texts.text(kept);
        }
        let blocks: Vec<u32> = texts.last.lock().iter().map(|(block, _)| *block).collect();
        assert_eq!(blocks, [input.block, result.block]);
    }

    #[test]
    fn a_block_that_does_not_unpack_says_so() {
        let mut texts = Texts::default();
        let kept = texts.pack(&preview("gone", 0));
        texts.seal();
        texts.full[0] = Box::from(&b"\x08\0\0\0 not lz4"[..]);
        assert_eq!(texts.unpack(&kept, 900).text, LOST);
    }
}
