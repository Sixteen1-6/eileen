//! The lines on the dispatcher's pipe (BUILD.md section 3.3.9), for both ends: the shim writes
//! [`ShimLine`]s and the runtime's dispatcher [`DispatcherLine`]s, as JSON, one per line. No
//! I/O: [`Lines`] cuts bytes into lines under a bound, [`parse`] reads one and [`encode`] writes
//! one.
//!
//! A connection starts at [`HELLO_MAX_LINE_BYTES`], since any process of the user can open the
//! pipe and nothing is known of it before its hello; [`Lines::admit`] raises the bound to
//! [`DISPATCH_MAX_LINE_BYTES`] once the caller is checked. No error here quotes the line, which
//! can hold a token or a tool's arguments.
//!
//! [`ShimLine`]: eileen_contracts::tools::ShimLine
//! [`DispatcherLine`]: eileen_contracts::tools::DispatcherLine

use std::{fmt, io};

use eileen_contracts::tools::DISPATCH_MAX_LINE_BYTES;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// The longest line read from a caller that is not checked yet, in bytes. A hello is about 150.
pub const HELLO_MAX_LINE_BYTES: usize = 1024;

/// Why a line was not read or written. After one, the end that met it closes the pipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LineError {
    /// The line is longer than the bound, its newline not counted.
    #[error("a line of more than {max} bytes")]
    TooLong {
        /// The bound it passed.
        max: usize,
    },
    /// The line is not JSON of the expected shape.
    #[error("a line that is not one the protocol has")]
    Malformed,
}

/// Cuts a stream of bytes into lines, holding at most one line past the bytes of the last
/// [`Lines::push`].
pub struct Lines {
    buffer: Vec<u8>,
    /// Where the next line starts: the bytes before it are lines already taken.
    start: usize,
    /// Up to where `buffer` is known to hold no newline after `start`.
    searched: usize,
    max: usize,
    /// Set by the first line past the bound, for good.
    ended: Option<LineError>,
}

impl Default for Lines {
    fn default() -> Self {
        Self { buffer: Vec::new(), start: 0, searched: 0, max: HELLO_MAX_LINE_BYTES, ended: None }
    }
}

/// Shows how much is buffered and never the bytes, which can hold a token.
impl fmt::Debug for Lines {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Lines")
            .field("buffered", &self.buffer.len().saturating_sub(self.start))
            .field("max", &self.max)
            .field("ended", &self.ended)
            .finish_non_exhaustive()
    }
}

impl Lines {
    /// Raises the bound to [`DISPATCH_MAX_LINE_BYTES`], once the other end is checked.
    pub const fn admit(&mut self) {
        self.max = DISPATCH_MAX_LINE_BYTES;
    }

    /// Adds bytes read from the pipe. Take every line with [`Lines::next_line`] before the
    /// next push, which is what keeps the buffer bounded.
    pub fn push(&mut self, bytes: &[u8]) {
        // Once a push, not once a line, so many short lines in one push stay cheap.
        self.buffer.drain(..self.start);
        self.searched = self.searched.saturating_sub(self.start);
        self.start = 0;
        self.buffer.extend_from_slice(bytes);
    }

    /// The next whole line, without its newline, or `None` until more bytes come.
    ///
    /// # Errors
    ///
    /// [`LineError::TooLong`] for a line past the bound, as soon as that many bytes came
    /// without a newline. The same error comes back from then on, even after
    /// [`Lines::admit`].
    pub fn next_line(&mut self) -> Result<Option<Vec<u8>>, LineError> {
        if let Some(error) = self.ended {
            return Err(error);
        }
        let fresh = self.buffer.get(self.searched..).unwrap_or_default();
        let end = fresh.iter().position(|&byte| byte == b'\n').map(|at| self.searched + at);
        if end.unwrap_or(self.buffer.len()).saturating_sub(self.start) > self.max {
            let error = LineError::TooLong { max: self.max };
            self.ended = Some(error);
            return Err(error);
        }
        let Some(end) = end else {
            self.searched = self.buffer.len();
            return Ok(None);
        };
        let line = self.buffer.get(self.start..end).unwrap_or_default().to_vec();
        self.start = end + 1;
        self.searched = self.start;
        Ok(Some(line))
    }
}

/// Reads one line as a `ShimLine` or a `DispatcherLine`.
///
/// # Errors
///
/// [`LineError::Malformed`] for anything else, without the line's text.
pub fn parse<T: DeserializeOwned>(line: &[u8]) -> Result<T, LineError> {
    serde_json::from_slice(line).map_err(|_| LineError::Malformed)
}

/// `message` as one line with its newline, ready to write.
///
/// # Errors
///
/// [`LineError::TooLong`] when it passes [`DISPATCH_MAX_LINE_BYTES`], which the other end would
/// close the pipe for; [`LineError::Malformed`] when it has no JSON form, which no line type
/// allows.
pub fn encode<T: Serialize>(message: &T) -> Result<Vec<u8>, LineError> {
    let mut out = Bounded(Vec::new());
    if let Err(error) = serde_json::to_writer(&mut out, message) {
        return Err(if error.is_io() {
            LineError::TooLong { max: DISPATCH_MAX_LINE_BYTES }
        } else {
            LineError::Malformed
        });
    }
    // JSON escapes a newline inside a string, so this is the line's only one.
    out.0.push(b'\n');
    Ok(out.0)
}

/// A buffer that refuses to grow past the longest line, so a result too large to send is never
/// built whole.
struct Bounded(Vec<u8>);

impl io::Write for Bounded {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.0.len().saturating_add(buf.len()) > DISPATCH_MAX_LINE_BYTES {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.0.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use eileen_contracts::core_io::ShimRole;
    use eileen_contracts::harness::SessionToken;
    use eileen_contracts::tools::{
        DISPATCH_MAX_LINE_BYTES, DISPATCH_VERSION, DispatcherLine, ShimHello, ShimLine,
    };

    use super::{HELLO_MAX_LINE_BYTES, LineError, Lines, encode, parse};

    fn hello() -> ShimLine {
        ShimLine::Hello(ShimHello {
            v: DISPATCH_VERSION,
            token: SessionToken::new("a".repeat(64)),
            role: ShimRole::Brain,
        })
    }

    #[test]
    fn a_hello_is_the_plan_s_line_and_fits_the_first_bound() {
        let line = encode(&hello()).unwrap();
        let expected =
            format!(r#"{{"hello":{{"v":1,"token":"{}","role":"brain"}}}}"#, "a".repeat(64));
        assert_eq!(String::from_utf8(line.clone()).unwrap(), format!("{expected}\n"));
        assert!(line.len() <= HELLO_MAX_LINE_BYTES / 4, "room for a longer role and token");
        assert_eq!(parse::<ShimLine>(expected.as_bytes()), Ok(hello()));
    }

    #[test]
    fn lines_come_out_whole_however_the_bytes_arrive() {
        let bytes = b"one\n\ntwo\nthree";
        for size in 1..=bytes.len() {
            let (mut lines, mut got) = (Lines::default(), Vec::new());
            for chunk in bytes.chunks(size) {
                lines.push(chunk);
                while let Some(line) = lines.next_line().unwrap() {
                    got.push(line);
                }
            }
            assert_eq!(got, [&b"one"[..], b"", b"two"], "chunks of {size}");
        }
    }

    #[test]
    fn an_unchecked_caller_gets_a_small_bound_and_an_admitted_one_the_full() {
        for (admitted, max) in [(false, HELLO_MAX_LINE_BYTES), (true, DISPATCH_MAX_LINE_BYTES)] {
            let fresh = || {
                let mut lines = Lines::default();
                if admitted {
                    lines.admit();
                }
                lines
            };
            let mut lines = fresh();
            lines.push(&vec![b'x'; max]);
            assert_eq!(lines.next_line(), Ok(None), "{max} bytes may still end");
            lines.push(b"\n");
            assert_eq!(lines.next_line().unwrap().map(|line| line.len()), Some(max));

            let mut lines = fresh();
            lines.push(&vec![b'x'; max + 1]);
            let refused = Err(LineError::TooLong { max });
            assert_eq!(lines.next_line(), refused, "refused before its newline");
            lines.push(b"\nok\n");
            lines.admit();
            assert_eq!(lines.next_line(), refused, "and for good");
        }
    }

    #[test]
    fn no_error_quotes_the_line() {
        let secret = "5ec2e7";
        for line in [
            format!(r#"{{"hello":{{"v":"{secret}","token":"t","role":"brain"}}}}"#),
            format!(r#"{{"{secret}":1}}"#),
            secret.to_owned(),
        ] {
            let error = parse::<ShimLine>(line.as_bytes()).unwrap_err();
            assert_eq!(error, LineError::Malformed);
            assert!(!format!("{error} {error:?}").contains(secret), "{error}");
        }
        assert_eq!(parse::<DispatcherLine>(b"\xff"), Err(LineError::Malformed), "not UTF-8");
    }

    #[test]
    fn debug_shows_no_byte_of_a_line() {
        let mut lines = Lines::default();
        lines.push(b"abc");
        let shown = format!("{lines:?}");
        assert!(shown.contains("buffered: 3"), "{shown}");
        assert!(!shown.contains("abc") && !shown.contains("97"), "{shown}");
    }

    #[test]
    fn a_message_too_long_to_send_is_refused() {
        let text = "x".repeat(DISPATCH_MAX_LINE_BYTES - 2);
        let line = encode(&text).unwrap();
        assert_eq!(line.len(), DISPATCH_MAX_LINE_BYTES + 1, "the bound, then the newline");
        let refused = Err(LineError::TooLong { max: DISPATCH_MAX_LINE_BYTES });
        assert_eq!(encode(&format!("{text}x")), refused, "one more byte");
    }
}
