//! A session's stdout, read line by line. The lines are untrusted: one that never ends costs no
//! more memory than the parser's cap, and one that was long leaves no big buffer behind.

use tokio::io::{AsyncBufRead, AsyncBufReadExt as _};

use crate::stream::MAX_LINE_BYTES;

/// The most buffer a session keeps between stdout lines. A line can run to megabytes (a
/// screenshot's tool result), and its buffer is given back once the line is read.
const KEPT_LINE_CAPACITY: usize = 64 * 1024;

/// The session's stdout, line by line.
#[derive(Debug)]
pub(super) struct Lines<R> {
    reader: R,
    /// The line being read. It keeps what was read across calls until the line is whole, so a
    /// dropped `next` loses nothing.
    line: Vec<u8>,
    /// How many bytes of the line being read were passed over at the cap.
    cut: usize,
    /// Whether `line` holds a whole line already given out, to be cleared by the next call.
    done: bool,
}

impl<R: AsyncBufRead + Unpin> Lines<R> {
    pub(super) const fn new(reader: R) -> Self {
        Self { reader, line: Vec::new(), cut: 0, done: false }
    }

    /// The next line that is not blank, without its line ending, or `None` once stdout closed
    /// or failed. A line longer than [`MAX_LINE_BYTES`] is read to its end and kept only to one
    /// byte past the cap, line ending included, so a runaway line costs no more memory than the
    /// cap; it is given as it was kept, one byte past the cap, which the parser takes as
    /// malformed. The next call gives back what a long line grew the buffer to, down to
    /// [`KEPT_LINE_CAPACITY`]. Cancel-safe: bytes are consumed from the reader only once they
    /// are in `line` or counted in `cut`, and both are kept until the line is whole.
    pub(super) async fn next(&mut self) -> Option<&[u8]> {
        let end = loop {
            if self.done {
                self.line.clear();
                self.line.shrink_to(KEPT_LINE_CAPACITY);
                self.cut = 0;
                self.done = false;
            }
            let newline = loop {
                let Ok(buf) = self.reader.fill_buf().await else { return None };
                if buf.is_empty() {
                    break false;
                }
                let at = buf.iter().position(|&byte| byte == b'\n');
                let take = at.map_or(buf.len(), |at| at + 1);
                let room = (MAX_LINE_BYTES + 1).saturating_sub(self.line.len());
                let kept = take.min(room);
                let wanted = self.line.len() + kept;
                if wanted > self.line.capacity() {
                    // Doubling, as a `Vec` grows, but never past one byte over the cap.
                    let grown = self.line.capacity().saturating_mul(2).max(wanted);
                    self.line.reserve_exact(grown.min(MAX_LINE_BYTES + 1) - self.line.len());
                }
                self.line.extend_from_slice(buf.get(..kept).unwrap_or_default());
                self.cut = self.cut.saturating_add(take - kept);
                self.reader.consume(take);
                if at.is_some() {
                    break true;
                }
            };
            self.done = true;
            if !newline && self.line.is_empty() {
                return None;
            }
            let end = self.body_len(newline);
            if !self.line.get(..end).unwrap_or_default().trim_ascii().is_empty() {
                break end;
            }
            if !newline {
                return None;
            }
        };
        self.line.get(..end)
    }

    /// The length of the body of the line in `line`, which ended at a `\n` when `newline` is
    /// set and at the end of stdout otherwise: without its line ending, or all that was kept
    /// when it ran past the cap. A line cut at the cap fits under it only when all that was cut
    /// is the `\n` after a `\r`, the ending of a line exactly at the cap.
    fn body_len(&self, newline: bool) -> usize {
        let line = self.line.as_slice();
        let whole = self.cut == 0 || (self.cut == 1 && newline && line.ends_with(b"\r"));
        if !whole {
            return line.len();
        }
        let body = line.strip_suffix(b"\n").unwrap_or(line);
        body.strip_suffix(b"\r").unwrap_or(body).len()
    }
}

#[cfg(test)]
mod tests {
    use std::task::{Context, Waker};

    use eileen_trace::Redactor;
    use tokio::io::{AsyncWriteExt as _, BufReader, duplex};

    use super::{KEPT_LINE_CAPACITY, Lines};
    use crate::stream::{Line, MAX_LINE_BYTES, parse};
    use crate::worker::claude::tests::{at_once, runtime};

    #[test]
    fn a_read_dropped_partway_keeps_the_part_of_the_line_it_had_read() {
        let (mut writer, reader) = duplex(1024);
        let mut lines = Lines::new(BufReader::new(reader));
        let whole =
            br#"{"type":"control_response","response":{"subtype":"success","request_id":"eileen_1"}}"#;
        let (head, tail) = whole.split_at(30);
        at_once(writer.write_all(head)).unwrap();
        // Dropped after one poll, as a `select!` drops it when another branch wins.
        let mut read = Box::pin(lines.next());
        let polled = read.as_mut().poll(&mut Context::from_waker(Waker::noop()));
        assert!(polled.is_pending(), "half a line is not a line");
        drop(read);
        at_once(writer.write_all(tail)).unwrap();
        at_once(writer.write_all(b"\r\n\n")).unwrap();
        let line = at_once(lines.next()).map(<[u8]>::to_vec);
        assert_eq!(line.as_deref(), Some(&whole[..]), "the whole line, once, without its ending");
        drop(writer);
        assert_eq!(at_once(lines.next()), None, "the blank line is passed over, then stdout ends");
    }

    #[test]
    fn a_line_past_the_cap_is_given_one_byte_past_it_and_leaves_no_big_buffer() {
        let (mut writer, reader) = duplex(64 * 1024);
        let mut lines = Lines::new(BufReader::new(reader));
        let write = async move {
            // Past the cap; exactly at the cap with `\r\n`; past the cap with a `\r` just after it.
            let long: [(u8, usize, &[u8]); 3] = [
                (b'a', MAX_LINE_BYTES + 10, b"\n"),
                (b'b', MAX_LINE_BYTES, b"\r\n"),
                (b'c', MAX_LINE_BYTES, b"\rcc\n"),
            ];
            for (byte, len, ending) in long {
                writer.write_all(&vec![byte; len]).await.unwrap();
                writer.write_all(ending).await.unwrap();
            }
            writer.write_all(b"{\"type\":\"keep_alive\"}\n").await.unwrap();
        };
        let read = async {
            let redactor = Redactor::new();
            let over_cap = |line: &[u8]| {
                matches!(
                    parse(line, &redactor),
                    Line::Malformed { reason: "the line is longer than MAX_LINE_BYTES", .. }
                )
            };
            let line = lines.next().await.unwrap();
            assert_eq!(line.len(), MAX_LINE_BYTES + 1, "cut one byte past the cap");
            assert!(over_cap(line), "so the parser takes it as malformed");
            assert!(lines.line.capacity() <= MAX_LINE_BYTES + 1, "it cost no more than the cap");
            let line = lines.next().await.unwrap();
            assert_eq!(line.len(), MAX_LINE_BYTES, "a line exactly at the cap stays whole");
            assert!(!over_cap(line), "and is parsed");
            let line = lines.next().await.unwrap();
            assert_eq!(line.len(), MAX_LINE_BYTES + 1, "the `\\r` after the cap is no line ending");
            assert!(over_cap(line), "malformed too");
            let line = lines.next().await.map(<[u8]>::to_vec);
            assert_eq!(line.as_deref(), Some(&br#"{"type":"keep_alive"}"#[..]), "the next, whole");
            assert!(lines.line.capacity() <= KEPT_LINE_CAPACITY, "the big buffer was given back");
        };
        runtime().block_on(async { tokio::join!(write, read) });
    }
}
