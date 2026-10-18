//! Reading a child's stdout one line at a time, with a cap on line length.

use std::io;

use tokio::io::{AsyncBufRead, AsyncBufReadExt};

/// What [`LineReader::next`] found.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Line {
    /// A line is ready in [`LineReader::line`], without its newline. A last line with no
    /// newline before the end of the stream counts too.
    Complete,
    /// A line longer than the cap; it was skipped to its newline. Holds its length in bytes.
    TooLong(usize),
    /// The stream ended.
    End,
}

/// Splits a stream into lines. A line over `max` bytes is not kept: it is skipped to its
/// newline and reported as [`Line::TooLong`], so one runaway line cannot hold the process's
/// memory.
///
/// [`next`](Self::next) is cancel-safe: the partial line lives here, not in the future, so a
/// call dropped while waiting for input loses nothing and the next call carries on.
pub(crate) struct LineReader<R> {
    reader: R,
    max: usize,
    buf: Vec<u8>,
    /// Bytes of the current line seen so far, kept or not.
    len: usize,
    too_long: bool,
    /// The last call returned a line, so the next one starts a new line.
    returned: bool,
}

impl<R: AsyncBufRead + Unpin> LineReader<R> {
    pub(crate) fn new(reader: R, max: usize) -> Self {
        Self {
            reader,
            max,
            buf: Vec::new(),
            len: 0,
            too_long: false,
            returned: false,
        }
    }

    /// The line the last [`Line::Complete`] returned.
    pub(crate) fn line(&self) -> &[u8] {
        &self.buf
    }

    pub(crate) async fn next(&mut self) -> io::Result<Line> {
        if self.returned {
            self.buf.clear();
            self.len = 0;
            self.too_long = false;
            self.returned = false;
        }
        loop {
            // The only await, and fill_buf consumes nothing, so a call cancelled here loses
            // nothing.
            let available = self.reader.fill_buf().await?;
            if available.is_empty() {
                if self.len == 0 {
                    return Ok(Line::End);
                }
                return Ok(self.finish());
            }
            let newline = available.iter().position(|&b| b == b'\n');
            let take = newline.unwrap_or(available.len());
            self.len += take;
            if !self.too_long {
                if self.buf.len() + take > self.max {
                    self.too_long = true;
                    self.buf.clear();
                } else {
                    self.buf.extend_from_slice(&available[..take]);
                }
            }
            self.reader.consume(take + usize::from(newline.is_some()));
            if newline.is_some() {
                return Ok(self.finish());
            }
        }
    }

    fn finish(&mut self) -> Line {
        self.returned = true;
        if self.too_long {
            Line::TooLong(self.len)
        } else {
            Line::Complete
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::io::{AsyncWriteExt, BufReader};

    /// Every line of `input`, read through a 4-byte buffer so lines span reads.
    async fn all(input: &[u8], max: usize) -> Vec<Result<String, usize>> {
        let mut lines = LineReader::new(BufReader::with_capacity(4, input), max);
        let mut out = Vec::new();
        loop {
            match lines.next().await.unwrap() {
                Line::Complete => out.push(Ok(String::from_utf8(lines.line().to_vec()).unwrap())),
                Line::TooLong(len) => out.push(Err(len)),
                Line::End => return out,
            }
        }
    }

    #[tokio::test]
    async fn lines_split_on_newlines_across_reads() {
        assert_eq!(
            all(b"{\"a\":1}\n\n{\"b\":22}\nlast", 100).await,
            [
                Ok("{\"a\":1}".into()),
                Ok("".into()),
                Ok("{\"b\":22}".into()),
                Ok("last".into())
            ]
        );
        assert_eq!(all(b"", 100).await, []);
        assert_eq!(all(b"one\n", 100).await, [Ok("one".into())]);
    }

    #[tokio::test]
    async fn long_lines_are_skipped_whole() {
        assert_eq!(
            all(b"short\n0123456789abc\nafter\n", 10).await,
            [Ok("short".into()), Err(13), Ok("after".into())]
        );
        // Exactly at the cap is kept; a long last line with no newline is still reported.
        assert_eq!(
            all(b"0123456789\n0123456789x", 10).await,
            [Ok("0123456789".into()), Err(11)]
        );
    }

    /// Review finding F1 needs reads that can be abandoned while waiting for input.
    #[tokio::test]
    async fn f1_a_cancelled_read_keeps_the_partial_line() {
        let (mut write, read) = tokio::io::duplex(64);
        let mut lines = LineReader::new(BufReader::new(read), 100);
        write.write_all(b"{\"par").await.unwrap();
        let waited = tokio::time::timeout(Duration::from_millis(50), lines.next()).await;
        assert!(waited.is_err(), "no newline yet, so the read waits");
        write.write_all(b"tial\":1}\nnext\n").await.unwrap();
        assert_eq!(lines.next().await.unwrap(), Line::Complete);
        assert_eq!(lines.line(), b"{\"partial\":1}");
        assert_eq!(lines.next().await.unwrap(), Line::Complete);
        assert_eq!(lines.line(), b"next");
    }
}
