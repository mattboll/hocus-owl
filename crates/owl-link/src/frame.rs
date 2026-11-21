//! JSON lines, at most [`MAX_LINE`] bytes each: the volume is small (lists
//! are read from SQLite) and `socat` can watch it.

use std::io;

use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::message::MAX_LINE;

/// What a read found.
#[derive(Debug, PartialEq, Eq)]
pub enum Read {
    Line(String),
    /// More than [`MAX_LINE`] bytes without a newline: the rest is not read.
    TooLong,
    /// The other side closed (a half line before it is dropped).
    Closed,
}

/// The next line, without its newline. Reads at most one byte past the
/// limit, so an endless line costs no memory.
pub async fn read_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    buf: &mut Vec<u8>,
) -> io::Result<Read> {
    buf.clear();
    let n = (&mut *reader)
        .take(MAX_LINE as u64 + 1)
        .read_until(b'\n', buf)
        .await?;
    if n == 0 {
        return Ok(Read::Closed);
    }
    if buf.last() != Some(&b'\n') {
        return Ok(if buf.len() > MAX_LINE {
            Read::TooLong
        } else {
            Read::Closed
        });
    }
    buf.pop();
    String::from_utf8(std::mem::take(buf))
        .map(Read::Line)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "a line that is not UTF-8"))
}

/// Writes `line` and its newline; never a line the other side would
/// refuse.
pub async fn write_line<W: AsyncWrite + Unpin>(writer: &mut W, line: &str) -> io::Result<()> {
    if line.len() > MAX_LINE {
        return Err(io::Error::other("a line over 1 MiB is never sent"));
    }
    let mut bytes = Vec::with_capacity(line.len() + 1);
    bytes.extend_from_slice(line.as_bytes());
    bytes.push(b'\n');
    writer.write_all(&bytes).await
}
