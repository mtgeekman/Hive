//! Reading a child's stdout one line at a time, with a cap on line length.

use std::io;

use tokio::io::{AsyncBufRead, AsyncBufReadExt};

/// What [`next_line`] found.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Line {
    /// A line is in the buffer, without its newline. A last line with no newline before the end
    /// of the stream counts too.
    Complete,
    /// A line longer than the cap; it was skipped to its newline. Holds its length in bytes.
    TooLong(usize),
    /// The stream ended.
    End,
}

/// Reads the next line into `buf` (cleared first). A line over `max` bytes is not kept: it is
/// skipped to its newline and reported as [`Line::TooLong`], so one runaway line cannot hold
/// the process's memory.
pub(crate) async fn next_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    max: usize,
    buf: &mut Vec<u8>,
) -> io::Result<Line> {
    buf.clear();
    let mut len = 0usize;
    let mut too_long = false;
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            return Ok(match (len, too_long) {
                (0, _) => Line::End,
                (_, true) => Line::TooLong(len),
                _ => Line::Complete,
            });
        }
        let newline = available.iter().position(|&b| b == b'\n');
        let take = newline.unwrap_or(available.len());
        len += take;
        if !too_long {
            if buf.len() + take > max {
                too_long = true;
                buf.clear();
            } else {
                buf.extend_from_slice(&available[..take]);
            }
        }
        reader.consume(take + usize::from(newline.is_some()));
        if newline.is_some() {
            return Ok(if too_long {
                Line::TooLong(len)
            } else {
                Line::Complete
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::BufReader;

    /// Every line of `input`, read through a 4-byte buffer so lines span reads.
    async fn all(input: &[u8], max: usize) -> Vec<Result<String, usize>> {
        let mut reader = BufReader::with_capacity(4, input);
        let mut buf = Vec::new();
        let mut out = Vec::new();
        loop {
            match next_line(&mut reader, max, &mut buf).await.unwrap() {
                Line::Complete => out.push(Ok(String::from_utf8(buf.clone()).unwrap())),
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
}
