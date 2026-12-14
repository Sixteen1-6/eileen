//! The WebSocket under the daemon's local socket (RFC 6455), as its client end, without IO.
//!
//! The daemon serves its local protocol ([`crate::wire`]) as a WebSocket at [`PATH`]. On macOS
//! and Linux it listens on a Unix socket that only its user can open, so an upgrade there carries
//! no credential, and it refuses any upgrade that carries an `Origin`, because no browser is one
//! of its clients. [`Handshake`] writes the upgrade and checks the daemon's answer, [`Reader`]
//! reads the daemon's frames back into whole messages, and [`text`], [`pong`] and [`close`]
//! write the client's frames. Every client frame is masked with a key the caller draws from the
//! OS's generator for that frame (RFC 6455 section 5.3), and the handshake's nonce comes the same
//! way, because this crate never reads randomness.
//!
//! The upgrade asks for no extension and no subprotocol, and the daemon's server offers none
//! unasked, so an answer that names one, a frame with a reserved bit set and a masked frame are
//! all refused.

use sha1::{Digest, Sha1};
use thiserror::Error;

use crate::wire;

/// The path of the daemon's local WebSocket.
pub const PATH: &str = "/api/local-ws";

/// The longest answer to the upgrade, up to and including its blank line.
pub const MAX_HEAD_BYTES: usize = 8 * 1024;

/// The most header lines that answer may hold.
pub const MAX_HEADERS: usize = 32;

/// The largest message read: the largest frame Eileen reads from the daemon. A message written
/// is bounded by [`wire::MAX_FRAME_BYTES`], the daemon's own limit.
pub const MAX_MESSAGE_BYTES: usize = wire::MAX_DAEMON_FRAME_BYTES;

/// The largest payload of a control frame: a ping, a pong or a close (RFC 6455 section 5.5).
pub const MAX_CONTROL_BYTES: usize = 125;

/// The most bytes one read from the socket should pass to [`Reader::push`].
pub const MAX_READ_BYTES: usize = 64 * 1024;

/// The longest header of a frame from the daemon: two bytes and an eight-byte length.
const MAX_FRAME_HEADER_BYTES: usize = 10;

/// The most bytes a [`Reader`] holds unread: one frame at the limit and one read.
pub const MAX_UNREAD_BYTES: usize = MAX_FRAME_HEADER_BYTES + MAX_MESSAGE_BYTES + MAX_READ_BYTES;

/// The text RFC 6455 appends to the key before hashing it for `Sec-WebSocket-Accept`.
const ACCEPT_GUID: &[u8] = b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// Why the daemon's answer to the upgrade was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum HandshakeError {
    /// No blank line ends the answer within [`MAX_HEAD_BYTES`].
    #[error("the answer to the upgrade has no end within {MAX_HEAD_BYTES} bytes")]
    TooLarge,
    /// The answer is not an HTTP/1.1 response head.
    #[error("the answer to the upgrade is not an HTTP/1.1 response: {0}")]
    Malformed(&'static str),
    /// The daemon answered with another status: 403 for a refused peer, 503 to retry.
    #[error("the daemon refused the upgrade with status {0}")]
    Refused(u16),
    /// A header the upgrade needs is missing or wrong, or one it did not ask for is there.
    #[error("the answer to the upgrade has a missing, wrong or unasked {0}")]
    Header(&'static str),
}

/// Why a frame was refused. From [`Reader`], the daemon's frames stopped being read and the
/// connection ends: answer with [`close`] and [`WsError::close_code`]. From [`text`] and
/// [`pong`], the frame Eileen would send was refused and nothing was sent.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum WsError {
    /// A frame breaks RFC 6455 or asks for something the upgrade did not agree.
    #[error("the daemon broke the WebSocket protocol: {0}")]
    Protocol(&'static str),
    /// A message would pass [`MAX_MESSAGE_BYTES`].
    #[error("a message of at least {bytes} bytes is past the limit")]
    TooLarge {
        /// How long the message would be, as far as was read.
        bytes: u64,
    },
    /// A text message or a close's reason is not UTF-8.
    #[error("a text message or a close's reason is not UTF-8")]
    NotUtf8,
    /// The caller passed more than [`MAX_UNREAD_BYTES`] without reading the messages out.
    #[error("{0} unread bytes would pass the reader's limit")]
    Full(usize),
}

impl WsError {
    /// The close code that tells the daemon why (RFC 6455 section 7.4.1).
    #[must_use]
    pub const fn close_code(&self) -> u16 {
        match self {
            Self::Protocol(_) => 1002,
            Self::TooLarge { .. } => 1009,
            Self::NotUtf8 => 1007,
            Self::Full(_) => 1008,
        }
    }
}

/// One whole message from the daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// A text message: one of the daemon's JSON frames, for [`wire::parse`].
    Text(String),
    /// A binary message. The tool protocol sends none; a caller drops it.
    Binary(Vec<u8>),
    /// A ping, answered with a [`pong`] of the same payload.
    Ping(Vec<u8>),
    /// A pong.
    Pong,
    /// The daemon closed the connection, with its code and reason when it gave them. Nothing is
    /// read after it.
    Close(Option<CloseFrame>),
}

/// A close's code and reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloseFrame {
    /// The code: one RFC 6455 or IANA defines, or the daemon's own from 3000 to 4999.
    pub code: u16,
    /// The reason, at most 123 bytes of UTF-8.
    pub reason: String,
}

/// The client's upgrade to the daemon's WebSocket, and the check of the daemon's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handshake {
    key: String,
    accept: String,
}

impl Handshake {
    /// An upgrade keyed by `nonce`, sixteen bytes the caller draws from the OS's generator for
    /// this connection alone.
    #[must_use]
    pub fn new(nonce: [u8; 16]) -> Self {
        let key = base64(&nonce);
        let mut digest = Sha1::new();
        digest.update(key.as_bytes());
        digest.update(ACCEPT_GUID);
        let accept = base64(&digest.finalize());
        Self { key, accept }
    }

    /// The upgrade request to write first. It carries no `Origin`, no credential, no extension
    /// and no subprotocol.
    #[must_use]
    pub fn request(&self) -> String {
        format!(
            "GET {PATH} HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\n\
             Connection: Upgrade\r\nSec-WebSocket-Key: {}\r\nSec-WebSocket-Version: 13\r\n\r\n",
            self.key
        )
    }

    /// Read the daemon's answer from the bytes received so far. `Ok(None)` asks for more;
    /// `Ok(Some(n))` means the first `n` bytes were the answer and any after them are frames,
    /// for [`Reader::push`].
    pub fn read(&self, received: &[u8]) -> Result<Option<usize>, HandshakeError> {
        let window = received.get(..MAX_HEAD_BYTES).unwrap_or(received);
        let Some(end) = window.windows(4).position(|four| four == b"\r\n\r\n") else {
            return if received.len() >= MAX_HEAD_BYTES {
                Err(HandshakeError::TooLarge)
            } else {
                Ok(None)
            };
        };
        let head = window.get(..end).unwrap_or_default();
        let head = std::str::from_utf8(head)
            .ok()
            .filter(|head| head.is_ascii())
            .ok_or(HandshakeError::Malformed("the head is not ASCII"))?;
        if head.bytes().any(|byte| (byte < 0x20 && !b"\t\r\n".contains(&byte)) || byte == 0x7f) {
            return Err(HandshakeError::Malformed("the head holds a control character"));
        }
        let mut lines = head.split("\r\n");
        if lines.clone().any(|line| line.contains(['\r', '\n'])) {
            return Err(HandshakeError::Malformed("a line ends without CRLF"));
        }
        let status = status_code(lines.next().unwrap_or_default())?;
        if status != 101 {
            return Err(HandshakeError::Refused(status));
        }
        let mut upgrade = false;
        let mut connection = false;
        let mut accept = None;
        for (count, line) in lines.enumerate() {
            if count == MAX_HEADERS {
                return Err(HandshakeError::Malformed("too many header lines"));
            }
            let (name, value) = line
                .split_once(':')
                .filter(|(name, _)| !name.is_empty() && name.bytes().all(is_token))
                .ok_or(HandshakeError::Malformed("a header line has no name"))?;
            let value = value.trim_matches([' ', '\t']);
            if name.eq_ignore_ascii_case("upgrade") {
                if !value.eq_ignore_ascii_case("websocket") {
                    return Err(HandshakeError::Header("Upgrade"));
                }
                upgrade = true;
            } else if name.eq_ignore_ascii_case("connection") {
                connection |= value
                    .split(',')
                    .any(|token| token.trim_matches([' ', '\t']).eq_ignore_ascii_case("upgrade"));
            } else if name.eq_ignore_ascii_case("sec-websocket-accept") {
                if accept.replace(value).is_some() {
                    return Err(HandshakeError::Header("Sec-WebSocket-Accept"));
                }
            } else if name.eq_ignore_ascii_case("sec-websocket-extensions") {
                return Err(HandshakeError::Header("Sec-WebSocket-Extensions"));
            } else if name.eq_ignore_ascii_case("sec-websocket-protocol") {
                return Err(HandshakeError::Header("Sec-WebSocket-Protocol"));
            }
        }
        if !upgrade {
            return Err(HandshakeError::Header("Upgrade"));
        }
        if !connection {
            return Err(HandshakeError::Header("Connection"));
        }
        if accept != Some(self.accept.as_str()) {
            return Err(HandshakeError::Header("Sec-WebSocket-Accept"));
        }
        Ok(Some(end + 4))
    }
}

/// The status code of an HTTP/1.1 status line.
fn status_code(line: &str) -> Result<u16, HandshakeError> {
    let malformed = HandshakeError::Malformed("the status line");
    let rest = line.strip_prefix("HTTP/1.1 ").ok_or(malformed)?;
    let (digits, reason) = rest.split_at_checked(3).ok_or(malformed)?;
    if !digits.bytes().all(|byte| byte.is_ascii_digit())
        || !(reason.is_empty() || reason.starts_with(' '))
    {
        return Err(malformed);
    }
    let code = digits.parse::<u16>().map_err(|_| malformed)?;
    if code < 100 {
        return Err(malformed);
    }
    Ok(code)
}

/// A byte allowed in a header name (RFC 9110 section 5.6.2, `tchar`).
const fn is_token(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}

/// Standard base64 with padding (RFC 4648 section 4), for the key and the accept value.
fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = chunk.first().copied().unwrap_or_default();
        let second = chunk.get(1).copied().unwrap_or_default();
        let third = chunk.get(2).copied().unwrap_or_default();
        let sextets = [
            first >> 2,
            (first & 0x03) << 4 | second >> 4,
            (second & 0x0f) << 2 | third >> 6,
            third & 0x3f,
        ];
        for (index, sextet) in sextets.into_iter().enumerate() {
            out.push(if index <= chunk.len() { base64_char(sextet) } else { '=' });
        }
    }
    out
}

/// The base64 character of a value below 64.
fn base64_char(sextet: u8) -> char {
    char::from(match sextet {
        0..=25 => b'A' + sextet,
        26..=51 => b'a' + (sextet - 26),
        52..=61 => b'0' + (sextet - 52),
        62 => b'+',
        _ => b'/',
    })
}

/// What a frame carries, from its opcode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Opcode {
    Continuation,
    Text,
    Binary,
    Close,
    Ping,
    Pong,
}

impl Opcode {
    const fn of(bits: u8) -> Option<Self> {
        match bits {
            0x0 => Some(Self::Continuation),
            0x1 => Some(Self::Text),
            0x2 => Some(Self::Binary),
            0x8 => Some(Self::Close),
            0x9 => Some(Self::Ping),
            0xa => Some(Self::Pong),
            _ => None,
        }
    }

    const fn bits(self) -> u8 {
        match self {
            Self::Continuation => 0x0,
            Self::Text => 0x1,
            Self::Binary => 0x2,
            Self::Close => 0x8,
            Self::Ping => 0x9,
            Self::Pong => 0xa,
        }
    }

    const fn is_control(self) -> bool {
        matches!(self, Self::Close | Self::Ping | Self::Pong)
    }
}

/// One frame's header, read and checked.
#[derive(Debug, Clone, Copy)]
struct FrameHead {
    fin: bool,
    opcode: Opcode,
    header: usize,
    payload: usize,
}

/// The daemon's frames, read back into whole messages.
///
/// Pass each read from the socket, of at most [`MAX_READ_BYTES`], to [`Reader::push`], then
/// call [`Reader::next_message`] until it gives `Ok(None)`. Any error ends the reader, as a
/// close does.
#[derive(Debug, Default)]
pub struct Reader {
    unread: Vec<u8>,
    start: usize,
    message: Vec<u8>,
    open: Option<Opcode>,
    ended: bool,
}

impl Reader {
    /// A reader at the first frame after the upgrade.
    #[must_use]
    pub const fn new() -> Self {
        Self { unread: Vec::new(), start: 0, message: Vec::new(), open: None, ended: false }
    }

    /// Whether a close or an error ended the reader.
    #[must_use]
    pub const fn is_ended(&self) -> bool {
        self.ended
    }

    /// Take bytes read from the socket. Bytes after a close are dropped.
    pub fn push(&mut self, bytes: &[u8]) -> Result<(), WsError> {
        if self.ended {
            return Ok(());
        }
        self.unread.drain(..self.start);
        self.start = 0;
        // After a large message, give its memory back once what is left is small.
        if self.unread.capacity() > 4 * MAX_READ_BYTES && self.unread.len() <= MAX_READ_BYTES {
            self.unread.shrink_to(MAX_READ_BYTES);
        }
        let unread = self.unread.len().saturating_add(bytes.len());
        if unread > MAX_UNREAD_BYTES {
            self.ended = true;
            return Err(WsError::Full(unread));
        }
        self.unread.extend_from_slice(bytes);
        Ok(())
    }

    /// The next whole message, or `Ok(None)` until more bytes arrive.
    pub fn next_message(&mut self) -> Result<Option<Message>, WsError> {
        while !self.ended {
            let read = self.frame().and_then(|frame| match frame {
                Some(frame) => self.take(frame).map(Some),
                None => Ok(None),
            });
            match read {
                Ok(Some(Some(message))) => return Ok(Some(message)),
                Ok(Some(None)) => {}
                Ok(None) => return Ok(None),
                Err(error) => {
                    self.ended = true;
                    return Err(error);
                }
            }
        }
        Ok(None)
    }

    /// The next frame's header, once all of the frame has arrived.
    fn frame(&self) -> Result<Option<FrameHead>, WsError> {
        let unread = self.unread.get(self.start..).unwrap_or_default();
        let Some(&[first, second]) = unread.get(..2) else {
            return Ok(None);
        };
        if first & 0x70 != 0 {
            return Err(WsError::Protocol("a reserved bit is set"));
        }
        if second & 0x80 != 0 {
            return Err(WsError::Protocol("the daemon masked a frame"));
        }
        let opcode =
            Opcode::of(first & 0x0f).ok_or(WsError::Protocol("a frame has an unknown opcode"))?;
        let fin = first & 0x80 != 0;
        let (length, header) = match second & 0x7f {
            126 => match unread.get(2..4) {
                Some(&[high, low]) => (u64::from(u16::from_be_bytes([high, low])), 4),
                _ => return Ok(None),
            },
            127 => match unread.get(2..10).map(<[u8; 8]>::try_from) {
                Some(Ok(eight)) if eight[0] & 0x80 != 0 => {
                    return Err(WsError::Protocol("a frame's length sets its top bit"));
                }
                Some(Ok(eight)) => (u64::from_be_bytes(eight), 10),
                _ => return Ok(None),
            },
            short => (u64::from(short), 2),
        };
        if opcode.is_control() {
            if !fin {
                return Err(WsError::Protocol("a control frame is fragmented"));
            }
            if length > MAX_CONTROL_BYTES as u64 {
                return Err(WsError::Protocol("a control frame is past 125 bytes"));
            }
        } else {
            match (opcode, self.open) {
                (Opcode::Continuation, None) => {
                    return Err(WsError::Protocol("a continuation follows no message"));
                }
                (Opcode::Text | Opcode::Binary, Some(_)) => {
                    return Err(WsError::Protocol("a message starts inside another"));
                }
                _ => {}
            }
            let bytes = (self.message.len() as u64).saturating_add(length);
            if bytes > MAX_MESSAGE_BYTES as u64 {
                return Err(WsError::TooLarge { bytes });
            }
        }
        let payload = usize::try_from(length).map_err(|_| WsError::TooLarge { bytes: length })?;
        if unread.len() < header + payload {
            return Ok(None);
        }
        Ok(Some(FrameHead { fin, opcode, header, payload }))
    }

    /// Consume a whole frame, giving its message once one is complete.
    fn take(&mut self, frame: FrameHead) -> Result<Option<Message>, WsError> {
        let from = self.start + frame.header;
        let to = from + frame.payload;
        let payload = self.unread.get(from..to).unwrap_or_default().to_vec();
        self.start = to;
        match frame.opcode {
            Opcode::Ping => Ok(Some(Message::Ping(payload))),
            Opcode::Pong => Ok(Some(Message::Pong)),
            Opcode::Close => {
                self.ended = true;
                closing(&payload).map(|close| Some(Message::Close(close)))
            }
            Opcode::Text | Opcode::Binary if frame.fin => whole(frame.opcode, payload).map(Some),
            Opcode::Text | Opcode::Binary => {
                self.open = Some(frame.opcode);
                self.message = payload;
                Ok(None)
            }
            Opcode::Continuation => {
                self.message.extend_from_slice(&payload);
                match self.open {
                    Some(opcode) if frame.fin => {
                        self.open = None;
                        whole(opcode, std::mem::take(&mut self.message)).map(Some)
                    }
                    _ => Ok(None),
                }
            }
        }
    }
}

/// A finished text or binary message.
fn whole(opcode: Opcode, bytes: Vec<u8>) -> Result<Message, WsError> {
    if opcode == Opcode::Text {
        String::from_utf8(bytes).map(Message::Text).map_err(|_| WsError::NotUtf8)
    } else {
        Ok(Message::Binary(bytes))
    }
}

/// A close frame's code and reason.
fn closing(payload: &[u8]) -> Result<Option<CloseFrame>, WsError> {
    let (code, reason) = match payload {
        [] => return Ok(None),
        [high, low, reason @ ..] => (u16::from_be_bytes([*high, *low]), reason),
        [_] => return Err(WsError::Protocol("a close frame holds one byte")),
    };
    if !close_code_is_valid(code) {
        return Err(WsError::Protocol("a close frame has a code no one may send"));
    }
    let reason = std::str::from_utf8(reason).map_err(|_| WsError::NotUtf8)?;
    Ok(Some(CloseFrame { code, reason: reason.to_owned() }))
}

/// Whether a close may carry `code`: RFC 6455's codes and IANA's after them, less those no
/// endpoint may send (1004 to 1006 and 1015), or an application's from 3000 to 4999.
#[must_use]
pub const fn close_code_is_valid(code: u16) -> bool {
    matches!(code, 1000..=1003 | 1007..=1014 | 3000..=4999)
}

/// A text frame carrying `text`, masked with `mask`, within the daemon's limit.
pub fn text(text: &str, mask: [u8; 4]) -> Result<Vec<u8>, WsError> {
    if text.len() > wire::MAX_FRAME_BYTES {
        return Err(WsError::TooLarge { bytes: text.len() as u64 });
    }
    Ok(masked(Opcode::Text, text.as_bytes(), mask))
}

/// The pong that answers a [`Message::Ping`] carrying `payload`, masked with `mask`.
pub fn pong(payload: &[u8], mask: [u8; 4]) -> Result<Vec<u8>, WsError> {
    if payload.len() > MAX_CONTROL_BYTES {
        return Err(WsError::Protocol("a control frame is past 125 bytes"));
    }
    Ok(masked(Opcode::Pong, payload, mask))
}

/// A close carrying `code` and no reason, masked with `mask`. A code no endpoint may send
/// ([`close_code_is_valid`]) goes out as 1000.
#[must_use]
pub fn close(code: u16, mask: [u8; 4]) -> Vec<u8> {
    let code = if close_code_is_valid(code) { code } else { 1000 };
    masked(Opcode::Close, &code.to_be_bytes(), mask)
}

/// One final client frame: its header with the shortest length form, the mask, the payload.
fn masked(opcode: Opcode, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(payload.len() + 14);
    frame.push(0x80 | opcode.bits());
    match (u8::try_from(payload.len()), u16::try_from(payload.len())) {
        (Ok(short), _) if usize::from(short) <= MAX_CONTROL_BYTES => frame.push(0x80 | short),
        (_, Ok(medium)) => {
            frame.push(0x80 | 0x7e);
            frame.extend_from_slice(&medium.to_be_bytes());
        }
        _ => {
            frame.push(0x80 | 0x7f);
            frame.extend_from_slice(&(payload.len() as u64).to_be_bytes());
        }
    }
    frame.extend_from_slice(&mask);
    frame.extend(payload.iter().zip(mask.iter().cycle()).map(|(byte, key)| byte ^ key));
    frame
}

#[cfg(test)]
mod tests;
