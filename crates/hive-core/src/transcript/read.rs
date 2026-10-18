//! Reading a transcript file in line-aligned chunks: backwards from the end for a cold open and
//! the history behind it, forwards for what the CLI appends afterwards.
//!
//! A chunk holds whole lines only. A last line with no newline yet is still being written: the
//! backward reader stops short of it and the forward reader returns it once it is complete
//! (Phase 0 never caught one, but nothing guarantees whole-line writes). A line longer than the
//! cap is skipped and reported with its offset and length, never read into memory whole.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::claude_paths;

/// How much one read takes. One MiB covered the last 50 messages in at least 90% of sessions
/// in the Phase 0 survey; larger reads beat smaller ones uncached.
pub const CHUNK: usize = 1 << 20;
/// The longest line kept. The largest seen in the Phase 0 survey was 1.98 MB.
pub const MAX_LINE: usize = 16 << 20;

/// Complete lines read from one stretch of the file.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Chunk {
    /// File offset of `data[0]`.
    pub start: u64,
    pub data: Vec<u8>,
    /// Lines as ranges into `data`, in file order, without the newline (or a `\r` before it).
    /// Blank lines are left out.
    pub lines: Vec<Range<usize>>,
    /// Lines longer than [`MAX_LINE`], skipped: (offset, length).
    pub too_long: Vec<(u64, u64)>,
}

impl Chunk {
    pub fn line(&self, i: usize) -> &[u8] {
        &self.data[self.lines[i].clone()]
    }

    /// File offset of line `i`.
    pub fn offset(&self, i: usize) -> u64 {
        self.start + self.lines[i].start as u64
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.too_long.is_empty()
    }

    /// Splits `data` (which starts at `start` and ends just after a newline) into lines.
    pub(crate) fn split(start: u64, data: Vec<u8>, max_line: usize) -> Self {
        let mut chunk = Self {
            start,
            ..Self::default()
        };
        let mut from = 0;
        for nl in memchr::memchr_iter(b'\n', &data) {
            let mut to = nl;
            if to > from && data[to - 1] == b'\r' {
                to -= 1;
            }
            if to - from > max_line {
                chunk
                    .too_long
                    .push((start + from as u64, (to - from) as u64));
            } else if !data[from..to].iter().all(u8::is_ascii_whitespace) {
                chunk.lines.push(from..to);
            }
            from = nl + 1;
        }
        chunk.data = data;
        chunk
    }
}

/// Reads complete lines backwards from the end of the file, one chunk per call. The file is
/// opened for each read and closed after it, so a history read left paused holds no handle.
pub struct Backward {
    path: PathBuf,
    /// Bytes `[0, next)` are unread.
    next: u64,
    /// Bytes `[next, next + carry.len())`: the front of the file's unreturned part, ending with
    /// a newline. Its first line may start before `next`.
    carry: Vec<u8>,
    /// While skipping a line longer than the cap: the offset where that line ends.
    skipping: Option<u64>,
    end: u64,
    chunk: usize,
    max_line: usize,
}

impl Backward {
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::open_with(path, CHUNK, MAX_LINE)
    }

    /// [`Backward::open`] with a chosen chunk size and line cap (tests use small ones).
    pub fn open_with(path: &Path, chunk: usize, max_line: usize) -> io::Result<Self> {
        let mut file = claude_paths::open(path)?;
        let len = file.metadata()?.len();
        let mut reader = Self {
            path: path.to_owned(),
            next: len,
            carry: Vec::new(),
            skipping: None,
            end: 0,
            chunk,
            max_line,
        };
        // Everything after the last newline is a line still being written: find that newline.
        while reader.next > 0 {
            let start = reader.next.saturating_sub(chunk as u64);
            let mut data = read_range(&mut file, start, reader.next)?;
            reader.next = start;
            if let Some(nl) = memchr::memrchr(b'\n', &data) {
                data.truncate(nl + 1);
                reader.end = start + data.len() as u64;
                reader.carry = data;
                break;
            }
        }
        Ok(reader)
    }

    /// The offset just past the last complete line when the file was opened: where reading
    /// forwards picks up.
    pub fn end(&self) -> u64 {
        self.end
    }

    /// The next chunk back, or `None` once the start of the file has been returned. A chunk is
    /// never empty: stretches holding only blank lines are passed over.
    pub fn next_chunk(&mut self) -> io::Result<Option<Chunk>> {
        loop {
            match self.step()? {
                Some(chunk) if chunk.is_empty() => continue,
                other => return Ok(other),
            }
        }
    }

    fn step(&mut self) -> io::Result<Option<Chunk>> {
        loop {
            if let Some(line_end) = self.skipping {
                if let Some(chunk) = self.skip_step(line_end)? {
                    return Ok(Some(chunk));
                }
                continue;
            }
            if self.carry.is_empty() && self.next == 0 {
                return Ok(None);
            }
            if self.next == 0 {
                let data = std::mem::take(&mut self.carry);
                return Ok(Some(Chunk::split(0, data, self.max_line)));
            }
            // The first line of `carry` may start before `next`; the lines after it are whole.
            if let Some(nl) = memchr::memchr(b'\n', &self.carry)
                && nl + 1 < self.carry.len()
            {
                let whole = self.carry.split_off(nl + 1);
                let start = self.next + (nl + 1) as u64;
                return Ok(Some(Chunk::split(start, whole, self.max_line)));
            }
            // Only one line, perhaps partial: read further back for its start.
            let start = self.next.saturating_sub(self.chunk as u64);
            let mut data = read_range(&mut claude_paths::open(&self.path)?, start, self.next)?;
            data.extend_from_slice(&self.carry);
            self.next = start;
            self.carry = data;
            // Still one line, and already over the cap: skip it instead of growing `carry`.
            let first_newline = memchr::memchr(b'\n', &self.carry).unwrap_or(0);
            if first_newline + 1 == self.carry.len() && first_newline > self.max_line {
                self.skipping = Some(self.next + first_newline as u64);
                self.carry.clear();
            }
        }
    }

    /// One read while skipping a long line that ends at `line_end`: the chunk reporting it once
    /// its start is found, else `None`.
    fn skip_step(&mut self, line_end: u64) -> io::Result<Option<Chunk>> {
        let start = self.next.saturating_sub(self.chunk as u64);
        let data = if self.next > 0 {
            read_range(&mut claude_paths::open(&self.path)?, start, self.next)?
        } else {
            Vec::new()
        };
        self.next = start;
        let line_start = match memchr::memrchr(b'\n', &data) {
            Some(nl) => {
                self.carry = data[..=nl].to_vec();
                start + nl as u64 + 1
            }
            None if start == 0 => 0,
            None => return Ok(None),
        };
        self.skipping = None;
        Ok(Some(Chunk {
            start: line_start,
            too_long: vec![(line_start, line_end - line_start)],
            ..Chunk::default()
        }))
    }
}

/// What reading forwards found since the last call.
#[derive(Debug, PartialEq, Eq)]
pub enum Growth {
    /// No new complete line.
    Nothing,
    Lines(Chunk),
    /// The file is shorter than what was read, or its first bytes changed: it was rewritten,
    /// and what was read no longer describes it.
    Replaced,
}

/// Reads complete lines appended after an offset.
pub struct Forward {
    offset: u64,
    /// The file's first bytes when reading began, to notice a rewrite.
    head: Vec<u8>,
    chunk: usize,
    max_line: usize,
}

/// How many leading bytes identify the file across reads.
const HEAD: usize = 512;

impl Forward {
    /// Starts reading `path` at `offset`, normally [`Backward::end`].
    pub fn new(path: &Path, offset: u64) -> io::Result<Self> {
        Self::new_with(path, offset, CHUNK, MAX_LINE)
    }

    pub fn new_with(path: &Path, offset: u64, chunk: usize, max_line: usize) -> io::Result<Self> {
        let mut file = claude_paths::open(path)?;
        let head = read_range(&mut file, 0, offset.min(HEAD as u64))?;
        Ok(Self {
            offset,
            head,
            chunk,
            max_line,
        })
    }

    pub fn offset(&self) -> u64 {
        self.offset
    }

    /// Reads at most one chunk of complete lines past the offset (a line longer than a chunk
    /// is read whole up to the cap); call again until [`Growth::Nothing`].
    pub fn read(&mut self, path: &Path) -> io::Result<Growth> {
        let mut file = claude_paths::open(path)?;
        let len = file.metadata()?.len();
        if len < self.offset || read_range(&mut file, 0, self.head.len() as u64)? != self.head {
            return Ok(Growth::Replaced);
        }
        let mut end = self.offset;
        let mut data = Vec::new();
        while end < len {
            let to = (end + self.chunk as u64).min(len);
            data.extend_from_slice(&read_range(&mut file, end, to)?);
            end = to;
            if let Some(nl) = memchr::memrchr(b'\n', &data) {
                data.truncate(nl + 1);
                let chunk = Chunk::split(self.offset, data, self.max_line);
                self.offset += chunk.data.len() as u64;
                return Ok(Growth::Lines(chunk));
            }
            if data.len() > self.max_line {
                return self.skip_long(&mut file, end, len);
            }
        }
        Ok(Growth::Nothing)
    }

    /// Skips a line longer than the cap that starts at the offset, once its newline is there.
    fn skip_long(&mut self, file: &mut File, mut end: u64, len: u64) -> io::Result<Growth> {
        while end < len {
            let to = (end + self.chunk as u64).min(len);
            let data = read_range(file, end, to)?;
            if let Some(nl) = memchr::memchr(b'\n', &data) {
                let line_end = end + nl as u64;
                let chunk = Chunk {
                    start: self.offset,
                    too_long: vec![(self.offset, line_end - self.offset)],
                    ..Chunk::default()
                };
                self.offset = line_end + 1;
                return Ok(Growth::Lines(chunk));
            }
            end = to;
        }
        Ok(Growth::Nothing)
    }
}

fn read_range(file: &mut File, from: u64, to: u64) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(from))?;
    let mut data = Vec::with_capacity((to - from) as usize);
    file.take(to - from).read_to_end(&mut data)?;
    if (data.len() as u64) < to - from {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            format!(
                "the file ended at {} while reading to {to}",
                from + data.len() as u64
            ),
        ));
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;

    fn file(content: &[u8]) -> (tempfile::TempDir, std::path::PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("s.jsonl");
        fs::write(&path, content).unwrap();
        (tmp, path)
    }

    /// Lines with their offsets, in file order.
    type Lines = Vec<(u64, String)>;

    /// Every line the backward reader returns, and every line it skipped as too long.
    fn backward_all(path: &Path, chunk: usize, max_line: usize) -> (Lines, Vec<(u64, u64)>) {
        let mut reader = Backward::open_with(path, chunk, max_line).unwrap();
        let mut chunks = Vec::new();
        while let Some(c) = reader.next_chunk().unwrap() {
            assert!(!c.is_empty(), "an empty chunk");
            chunks.push(c);
        }
        chunks.reverse();
        let mut lines = Vec::new();
        let mut long = Vec::new();
        for c in &chunks {
            for i in 0..c.lines.len() {
                lines.push((c.offset(i), String::from_utf8(c.line(i).to_vec()).unwrap()));
            }
            long.extend(&c.too_long);
        }
        (lines, long)
    }

    fn expected(content: &str) -> Lines {
        let mut out = Vec::new();
        let mut offset = 0;
        for piece in content.split_inclusive('\n') {
            if piece.ends_with('\n') && !piece.trim().is_empty() {
                out.push((
                    offset,
                    piece
                        .trim_end_matches('\n')
                        .trim_end_matches('\r')
                        .to_owned(),
                ));
            }
            offset += piece.len() as u64;
        }
        out
    }

    #[test]
    fn backward_returns_every_line_at_any_chunk_size() {
        let content = "{\"a\":1}\n{\"bb\":22}\n\n{\"ccc\":333}\r\n   \n{\"d\":4}\n";
        let (_tmp, path) = file(content.as_bytes());
        for chunk in 1..=content.len() + 2 {
            let (lines, long) = backward_all(&path, chunk, MAX_LINE);
            assert_eq!(lines, expected(content), "chunk {chunk}");
            assert!(long.is_empty());
        }
    }

    #[test]
    fn the_newest_chunk_comes_first() {
        let (_tmp, path) = file(b"one\ntwo\nthree\n");
        let mut reader = Backward::open_with(&path, 6, MAX_LINE).unwrap();
        let first = reader.next_chunk().unwrap().unwrap();
        assert_eq!(first.line(first.lines.len() - 1), b"three");
        assert_eq!(reader.end(), 14);
    }

    #[test]
    fn an_unterminated_last_line_is_held_back() {
        let (_tmp, path) = file(b"one\ntwo\n{\"half");
        let mut reader = Backward::open_with(&path, 4, MAX_LINE).unwrap();
        assert_eq!(reader.end(), 8);
        let (lines, _) = backward_all(&path, 4, MAX_LINE);
        assert_eq!(lines, [(0, "one".into()), (4, "two".into())]);
        while reader.next_chunk().unwrap().is_some() {}
    }

    #[test]
    fn a_file_with_no_newline_has_no_lines() {
        for content in [&b""[..], b"{\"half"] {
            let (_tmp, path) = file(content);
            let mut reader = Backward::open_with(&path, 2, MAX_LINE).unwrap();
            assert_eq!(reader.end(), 0);
            assert_eq!(reader.next_chunk().unwrap(), None);
        }
    }

    #[test]
    fn lines_over_the_cap_are_skipped_and_reported() {
        let long = "x".repeat(40);
        let content = format!("{long}\nshort\n{long}\nend\n");
        let (_tmp, path) = file(content.as_bytes());
        for chunk in [3, 7, 16, 64, 1000] {
            let (lines, too_long) = backward_all(&path, chunk, 20);
            assert_eq!(
                lines,
                [(41, "short".into()), (88, "end".into())],
                "chunk {chunk}"
            );
            assert_eq!(too_long, [(0, 40), (47, 40)], "chunk {chunk}");
        }
    }

    #[test]
    fn forward_returns_appended_lines_once_complete() {
        let (_tmp, path) = file(b"one\n");
        let mut forward = Forward::new_with(&path, 4, 3, MAX_LINE).unwrap();
        assert_eq!(forward.read(&path).unwrap(), Growth::Nothing);
        let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(b"two\nthr").unwrap();
        let Growth::Lines(c) = forward.read(&path).unwrap() else {
            panic!()
        };
        assert_eq!((c.offset(0), c.line(0)), (4, &b"two"[..]));
        assert_eq!(
            forward.read(&path).unwrap(),
            Growth::Nothing,
            "a partial line waits"
        );
        f.write_all(b"ee\nfour\n").unwrap();
        let mut got = Vec::new();
        while let Growth::Lines(c) = forward.read(&path).unwrap() {
            for i in 0..c.lines.len() {
                got.push((c.offset(i), String::from_utf8(c.line(i).to_vec()).unwrap()));
            }
        }
        assert_eq!(got, [(8, "three".into()), (14, "four".into())]);
        assert_eq!(forward.offset(), 19);
    }

    #[test]
    fn forward_skips_a_line_over_the_cap() {
        let (_tmp, path) = file(b"a\n");
        let mut forward = Forward::new_with(&path, 2, 4, 10).unwrap();
        let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(&[b'x'; 25]).unwrap();
        assert_eq!(forward.read(&path).unwrap(), Growth::Nothing);
        f.write_all(b"\nok\n").unwrap();
        let Growth::Lines(c) = forward.read(&path).unwrap() else {
            panic!()
        };
        assert_eq!(c.too_long, [(2, 25)]);
        let Growth::Lines(c) = forward.read(&path).unwrap() else {
            panic!()
        };
        assert_eq!((c.offset(0), c.line(0)), (28, &b"ok"[..]));
    }

    #[test]
    fn forward_notices_a_rewritten_file() {
        let (_tmp, path) = file(b"one\ntwo\n");
        let mut forward = Forward::new(&path, 8).unwrap();
        fs::write(&path, b"one\n").unwrap();
        assert_eq!(forward.read(&path).unwrap(), Growth::Replaced, "shorter");
        fs::write(&path, b"ONE\ntwo\nthree\n").unwrap();
        assert_eq!(
            forward.read(&path).unwrap(),
            Growth::Replaced,
            "head changed"
        );
    }
}
