//! The `mesh_websocket` fuzz target: the bytes the Mesh daemon writes on its local socket, read
//! as the answer to the upgrade through [`ws::Handshake::read`] and as frames through
//! [`ws::Reader`]; then frames built from the same bytes, read back. The seed corpus under
//! `fuzz/corpus/mesh_websocket/` replays through [`super::mesh_websocket`] in `it::fuzz_corpus`.
//!
//! The oracle finds the answer's end and builds frames with its own code, and asks that the
//! reader give the same messages however the bytes arrive.

use crate::ws::{
    self, CloseFrame, Handshake, HandshakeError, MAX_CONTROL_BYTES, MAX_HEAD_BYTES,
    MAX_MESSAGE_BYTES, Message, Reader, WsError,
};

/// RFC 6455 section 1.3's nonce, whose accept value is [`ACCEPT`].
const NONCE: [u8; 16] = *b"the sample nonce";
const ACCEPT: &str = "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=";

/// The longest input whose bytes are also built into frames and read back.
const MAX_ECHO_BYTES: usize = 64 * 1024;

/// The oracle of [`super::mesh_websocket`].
pub(super) fn holds(data: &[u8]) -> Result<(), &'static str> {
    let handshake = Handshake::new(NONCE);
    let read = handshake.read(data);
    handshake_holds(&handshake, data, read)?;
    let frames = match read {
        Ok(Some(head)) => data.get(head..).unwrap_or_default(),
        Ok(None) | Err(_) => data,
    };
    reader_holds(frames)?;
    if data.len() <= MAX_ECHO_BYTES {
        echo_holds(data)?;
        client_frames_hold(data)?;
    }
    Ok(())
}

/// Every message the bytes read to, pushed `piece` bytes at a time, and the error that ended
/// the reader.
fn read_all(bytes: &[u8], piece: usize) -> (Vec<Message>, Option<WsError>) {
    let mut reader = Reader::new();
    let mut messages = Vec::new();
    for chunk in bytes.chunks(piece.max(1)) {
        if let Err(error) = reader.push(chunk) {
            return (messages, Some(error));
        }
        loop {
            match reader.next_message() {
                Ok(Some(message)) => messages.push(message),
                Ok(None) => break,
                Err(error) => return (messages, Some(error)),
            }
        }
    }
    (messages, None)
}

/// The answer is taken exactly to its first blank line, only as a 101 with its accept value;
/// left unread only without an end; and a built answer is taken whatever follows it.
fn handshake_holds(
    handshake: &Handshake,
    data: &[u8],
    read: Result<Option<usize>, HandshakeError>,
) -> Result<(), &'static str> {
    let end = data.windows(4).position(|four| four == b"\r\n\r\n").map(|at| at + 4);
    let within = end.filter(|end| *end <= MAX_HEAD_BYTES);
    let head = within.and_then(|end| data.get(..end)).unwrap_or_default();
    match read {
        Ok(Some(taken)) => {
            let accepted = head.windows(ACCEPT.len()).any(|window| window == ACCEPT.as_bytes());
            if Some(taken) != within || !head.starts_with(b"HTTP/1.1 101") || !accepted {
                return Err("an answer was taken that is not a 101 with its accept value");
            }
            let short = data.get(..taken - 1).unwrap_or_default();
            if handshake.read(short) != Ok(None) {
                return Err("an answer without its last byte was not left unread");
            }
        }
        Ok(None) if within.is_some() || data.len() >= MAX_HEAD_BYTES => {
            return Err("an answer that ends was left unread");
        }
        Err(HandshakeError::TooLarge) if within.is_some() || data.len() < MAX_HEAD_BYTES => {
            return Err("an answer was refused for a size it does not have");
        }
        Err(HandshakeError::Refused(code)) => {
            let status = format!("HTTP/1.1 {code}");
            if code == 101 || !head.starts_with(status.as_bytes()) {
                return Err("a refusal named a status the answer does not give");
            }
        }
        Err(HandshakeError::Malformed(_) | HandshakeError::Header(_)) if within.is_none() => {
            return Err("an answer was judged before its end");
        }
        Ok(None) | Err(_) => {}
    }
    let built = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Accept: {ACCEPT}\r\n\r\n"
    );
    let spliced = [built.as_bytes(), data].concat();
    if handshake.read(&spliced) != Ok(Some(built.len())) {
        return Err("a valid answer was refused for the bytes after it");
    }
    Ok(())
}

/// The frames read to the same messages and error however they are cut, and every message is
/// within its limits; a close comes last.
fn reader_holds(frames: &[u8]) -> Result<(), &'static str> {
    let whole = read_all(frames, ws::MAX_READ_BYTES);
    for piece in [1, 3, 64] {
        if read_all(frames, piece) != whole {
            return Err("the frames read differently in pieces");
        }
    }
    let (messages, error) = whole;
    let last = messages.len().saturating_sub(1);
    for (at, message) in messages.iter().enumerate() {
        let holds = match message {
            Message::Text(text) => text.len() <= MAX_MESSAGE_BYTES,
            Message::Binary(bytes) => bytes.len() <= MAX_MESSAGE_BYTES,
            Message::Ping(payload) => payload.len() <= MAX_CONTROL_BYTES,
            Message::Pong | Message::Close(None) => true,
            Message::Close(Some(CloseFrame { code, reason })) => {
                ws::close_code_is_valid(*code) && reason.len() <= MAX_CONTROL_BYTES - 2
            }
        };
        let closes = matches!(message, Message::Close(_));
        if !holds || (closes && (at != last || error.is_some())) {
            return Err("a message passed its limits or followed a close");
        }
    }
    Ok(())
}

/// A frame as the daemon writes it: unmasked, with the shortest length form.
fn server_frame(fin: bool, opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut frame = vec![u8::from(fin) << 7 | opcode];
    match (u8::try_from(payload.len()), u16::try_from(payload.len())) {
        (Ok(short), _) if usize::from(short) <= MAX_CONTROL_BYTES => frame.push(short),
        (_, Ok(medium)) => {
            frame.push(0x7e);
            frame.extend_from_slice(&medium.to_be_bytes());
        }
        (Ok(_) | Err(_), Err(_)) => {
            frame.push(0x7f);
            frame.extend_from_slice(&(payload.len() as u64).to_be_bytes());
        }
    }
    frame.extend_from_slice(payload);
    frame
}

/// The bytes, as a text message in two fragments with a ping between them, a binary message
/// and a close, read back as they were built.
fn echo_holds(data: &[u8]) -> Result<(), &'static str> {
    let text = String::from_utf8_lossy(data).into_owned();
    let at = usize::from(data.first().copied().unwrap_or_default()) % (text.len() + 1);
    let (first, second) =
        text.split_at_checked(text.floor_char_boundary(at)).ok_or("the oracle split text badly")?;
    let ping = data.get(..data.len().min(MAX_CONTROL_BYTES)).unwrap_or_default();
    let close = data.get(..data.len().min(MAX_CONTROL_BYTES)).unwrap_or_default();
    let stream = [
        server_frame(false, 0x1, first.as_bytes()),
        server_frame(true, 0x9, ping),
        server_frame(true, 0x0, second.as_bytes()),
        server_frame(true, 0x2, data),
        server_frame(true, 0x8, close),
    ]
    .concat();
    let closing = match close {
        [] => Ok(Message::Close(None)),
        [_] => Err(WsError::Protocol("a close frame holds one byte")),
        [high, low, reason @ ..] => {
            let code = u16::from_be_bytes([*high, *low]);
            match (ws::close_code_is_valid(code), std::str::from_utf8(reason)) {
                (false, _) => Err(WsError::Protocol("a close frame has a code no one may send")),
                (true, Err(_)) => Err(WsError::NotUtf8),
                (true, Ok(reason)) => {
                    Ok(Message::Close(Some(CloseFrame { code, reason: reason.to_owned() })))
                }
            }
        }
    };
    let mut expected = vec![
        Message::Ping(ping.to_vec()),
        Message::Text(text.clone()),
        Message::Binary(data.to_vec()),
    ];
    let error = match closing {
        Ok(message) => {
            expected.push(message);
            None
        }
        Err(error) => Some(error),
    };
    if read_all(&stream, 7) != (expected, error) {
        return Err("frames built from the bytes did not read back as built");
    }
    Ok(())
}

/// The bytes as text in a client frame: final, masked by the key given, the shortest length
/// form, and the text back once unmasked.
fn client_frames_hold(data: &[u8]) -> Result<(), &'static str> {
    let text = String::from_utf8_lossy(data).into_owned();
    let mask = match data {
        [a, b, c, d, ..] => [*a, *b, *c, *d],
        _ => [0x5a; 4],
    };
    let frame = ws::text(&text, mask).map_err(|_| "a text within the limit was refused")?;
    let (header, length) = match text.len() {
        short @ 0..=125 => (2, short),
        medium @ 126..=0xffff => (4, medium),
        long => (10, long),
    };
    let named = match frame.get(1).map(|byte| byte & 0x7f) {
        Some(126) => frame
            .get(2..4)
            .and_then(|two| Some(usize::from(u16::from_be_bytes(two.try_into().ok()?)))),
        Some(127) => frame
            .get(2..10)
            .and_then(|eight| usize::try_from(u64::from_be_bytes(eight.try_into().ok()?)).ok()),
        other => other.map(usize::from),
    };
    let key = frame.get(header..header + 4).unwrap_or_default();
    let payload = frame.get(header + 4..).unwrap_or_default();
    let unmasked: Vec<u8> = payload.iter().zip(key.iter().cycle()).map(|(b, k)| b ^ k).collect();
    let holds = frame.first() == Some(&0x81)
        && frame.get(1).is_some_and(|byte| byte & 0x80 != 0)
        && named == Some(length)
        && key == mask
        && unmasked == text.as_bytes();
    if holds { Ok(()) } else { Err("a client frame did not carry its text as RFC 6455 asks") }
}
