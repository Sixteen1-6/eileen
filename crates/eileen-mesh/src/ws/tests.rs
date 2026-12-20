use super::{
    CloseFrame, Handshake, HandshakeError, MAX_HEAD_BYTES, MAX_HEADERS, MAX_MESSAGE_BYTES,
    MAX_UNREAD_BYTES, Message, Reader, WsError, base64, close, close_code_is_valid, pong, text,
};
use crate::wire::MAX_FRAME_BYTES;

/// RFC 6455 section 1.3's example: this nonce's key, and the accept value that answers it.
const NONCE: [u8; 16] = *b"the sample nonce";
const KEY: &str = "dGhlIHNhbXBsZSBub25jZQ==";
const ACCEPT: &str = "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=";

/// The daemon's answer as Node's `ws` server writes it.
fn answer() -> String {
    format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Accept: {ACCEPT}\r\n\r\n"
    )
}

/// A frame as the daemon writes it: unmasked, with the shortest length form.
fn server_frame(fin: bool, opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut frame = vec![u8::from(fin) << 7 | opcode];
    match payload.len() {
        short @ 0..=125 => frame.push(u8::try_from(short).unwrap()),
        medium @ 126..=0xffff => {
            frame.push(126);
            frame.extend_from_slice(&u16::try_from(medium).unwrap().to_be_bytes());
        }
        long => {
            frame.push(127);
            frame.extend_from_slice(&(long as u64).to_be_bytes());
        }
    }
    frame.extend_from_slice(payload);
    frame
}

/// Every message `bytes` reads to, pushed in pieces of `piece` bytes, and the error that ended
/// the reader, if one did.
fn read_all(bytes: &[u8], piece: usize) -> (Vec<Message>, Option<WsError>) {
    let mut reader = Reader::new();
    let mut messages = Vec::new();
    for chunk in bytes.chunks(piece) {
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

/// The payload of a client frame, unmasked, after checking its header is final and masked.
fn unmasked(frame: &[u8]) -> (u8, Vec<u8>) {
    assert_eq!(frame[0] & 0xf0, 0x80, "a client frame is final with no reserved bit");
    assert_eq!(frame[1] & 0x80, 0x80, "a client frame is masked");
    let (length, at) = match frame[1] & 0x7f {
        126 => (usize::from(u16::from_be_bytes([frame[2], frame[3]])), 4),
        127 => (usize::try_from(u64::from_be_bytes(frame[2..10].try_into().unwrap())).unwrap(), 10),
        short => (usize::from(short), 2),
    };
    let mask = &frame[at..at + 4];
    let payload = &frame[at + 4..];
    assert_eq!(payload.len(), length, "the length names the payload");
    (frame[0] & 0x0f, payload.iter().zip(mask.iter().cycle()).map(|(b, k)| b ^ k).collect())
}

#[test]
fn the_upgrade_is_keyed_as_rfc_6455_shows_and_carries_no_origin() {
    let request = Handshake::new(NONCE).request();
    assert!(request.starts_with("GET /api/local-ws HTTP/1.1\r\n"), "the daemon's path: {request}");
    assert!(request.contains(&format!("\r\nSec-WebSocket-Key: {KEY}\r\n")), "the key: {request}");
    assert!(request.contains("\r\nSec-WebSocket-Version: 13\r\n"), "the version: {request}");
    assert!(request.ends_with("\r\n\r\n"), "a blank line ends it");
    for unasked in ["Origin", "Sec-WebSocket-Extensions", "Sec-WebSocket-Protocol", "Authorization"]
    {
        assert!(!request.contains(unasked), "the upgrade asks nothing of {unasked}");
    }
}

#[test]
fn the_daemons_answer_is_taken_and_the_bytes_after_it_are_left_for_frames() {
    let handshake = Handshake::new(NONCE);
    let head = answer();
    let mut received = head.clone().into_bytes();
    received.extend_from_slice(&server_frame(true, 0x1, b"{}"));
    assert_eq!(handshake.read(&received), Ok(Some(head.len())), "the head alone is the answer");

    let other_case = format!(
        "HTTP/1.1 101\r\nupgrade: WebSocket\r\nconnection: keep-alive, upgrade\r\n\
         SEC-WEBSOCKET-ACCEPT:{ACCEPT}\t\r\nDate: Sun, 13 Dec 2026 03:00:00 GMT\r\n\r\n"
    );
    assert_eq!(
        handshake.read(other_case.as_bytes()),
        Ok(Some(other_case.len())),
        "names and tokens in any case, values trimmed, a status with no reason"
    );
}

#[test]
fn a_partial_answer_asks_for_more_and_an_endless_one_is_refused() {
    let handshake = Handshake::new(NONCE);
    let head = answer();
    for end in 0..head.len() {
        assert_eq!(handshake.read(&head.as_bytes()[..end]), Ok(None), "{end} bytes ask for more");
    }
    let endless = vec![b'a'; MAX_HEAD_BYTES];
    assert_eq!(handshake.read(&endless), Err(HandshakeError::TooLarge), "no end in the window");

    let mut late =
        format!("HTTP/1.1 101 Switching Protocols\r\nX-Pad: {}", "a".repeat(MAX_HEAD_BYTES));
    late.push_str("\r\n\r\n");
    assert_eq!(handshake.read(late.as_bytes()), Err(HandshakeError::TooLarge), "an end too late");
}

#[test]
fn a_refusal_or_an_answer_the_upgrade_did_not_ask_for_is_not_taken() {
    let handshake = Handshake::new(NONCE);
    let upgrade = "Upgrade: websocket\r\n";
    let connection = "Connection: Upgrade\r\n";
    let accept = format!("Sec-WebSocket-Accept: {ACCEPT}\r\n");
    let refused = |status: &str| format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n");
    let headers =
        |lines: &[&str]| format!("HTTP/1.1 101 Switching Protocols\r\n{}\r\n", lines.concat());
    let many: Vec<String> = (0..=MAX_HEADERS).map(|n| format!("X-{n}: a\r\n")).collect();
    let many = headers(&many.iter().map(String::as_str).collect::<Vec<_>>());
    let cases = [
        (refused("403 Forbidden"), HandshakeError::Refused(403)),
        (refused("503 Service Unavailable"), HandshakeError::Refused(503)),
        (headers(&[upgrade, connection]), HandshakeError::Header("Sec-WebSocket-Accept")),
        (
            headers(&[
                upgrade,
                connection,
                "Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOx=\r\n",
            ]),
            HandshakeError::Header("Sec-WebSocket-Accept"),
        ),
        (
            headers(&[upgrade, connection, &accept, &accept]),
            HandshakeError::Header("Sec-WebSocket-Accept"),
        ),
        (headers(&[connection, &accept]), HandshakeError::Header("Upgrade")),
        (headers(&["Upgrade: h2c\r\n", connection, &accept]), HandshakeError::Header("Upgrade")),
        (
            headers(&[upgrade, "Connection: close\r\n", &accept]),
            HandshakeError::Header("Connection"),
        ),
        (
            headers(&[
                upgrade,
                connection,
                &accept,
                "Sec-WebSocket-Extensions: permessage-deflate\r\n",
            ]),
            HandshakeError::Header("Sec-WebSocket-Extensions"),
        ),
        (
            headers(&[upgrade, connection, &accept, "Sec-WebSocket-Protocol: chat\r\n"]),
            HandshakeError::Header("Sec-WebSocket-Protocol"),
        ),
        (
            "HTTP/1.0 101 Switching Protocols\r\n\r\n".to_owned(),
            HandshakeError::Malformed("the status line"),
        ),
        ("HTTP/1.1 10\r\n\r\n".to_owned(), HandshakeError::Malformed("the status line")),
        ("HTTP/1.1 1011\r\n\r\n".to_owned(), HandshakeError::Malformed("the status line")),
        ("HTTP/1.1 099 Odd\r\n\r\n".to_owned(), HandshakeError::Malformed("the status line")),
        (headers(&["no colon\r\n"]), HandshakeError::Malformed("a header line has no name")),
        (
            headers(&[upgrade, " folded: on\r\n"]),
            HandshakeError::Malformed("a header line has no name"),
        ),
        (headers(&["X-Name: caf\u{e9}\r\n"]), HandshakeError::Malformed("the head is not ASCII")),
        (
            headers(&[upgrade, connection, &accept, "X-A: b\nSec-WebSocket-Extensions: x\r\n"]),
            HandshakeError::Malformed("a line ends without CRLF"),
        ),
        (
            headers(&[upgrade, connection, &accept, "X-A: b\u{1}\r\n"]),
            HandshakeError::Malformed("the head holds a control character"),
        ),
        (many, HandshakeError::Malformed("too many header lines")),
    ];
    for (answer, refusal) in cases {
        assert_eq!(handshake.read(answer.as_bytes()), Err(refusal), "{answer:?}");
    }
}

#[test]
fn frames_from_the_daemon_read_as_messages_however_the_bytes_arrive() {
    let long = "a".repeat(300);
    let longer = "b".repeat(70_000);
    let mut close_payload = 4404_u16.to_be_bytes().to_vec();
    close_payload.extend_from_slice(b"no peer link");
    let stream = [
        server_frame(true, 0x1, br#"{"type":"connected"}"#),
        server_frame(true, 0x9, b"hi"),
        server_frame(false, 0x1, "caf".as_bytes()),
        server_frame(true, 0xa, b""),
        server_frame(false, 0x0, &"\u{e9} ".as_bytes()[..1]),
        server_frame(true, 0x0, &"\u{e9} ".as_bytes()[1..]),
        server_frame(true, 0x2, &[0, 1, 2]),
        server_frame(true, 0x1, long.as_bytes()),
        server_frame(true, 0x1, longer.as_bytes()),
        server_frame(true, 0x8, &close_payload),
        server_frame(true, 0x1, b"after the close"),
    ]
    .concat();
    let expected = vec![
        Message::Text(r#"{"type":"connected"}"#.to_owned()),
        Message::Ping(b"hi".to_vec()),
        Message::Pong,
        Message::Text("caf\u{e9} ".to_owned()),
        Message::Binary(vec![0, 1, 2]),
        Message::Text(long),
        Message::Text(longer),
        Message::Close(Some(CloseFrame { code: 4404, reason: "no peer link".to_owned() })),
    ];
    for piece in [stream.len(), 1, 2, 7, 4096] {
        assert_eq!(read_all(&stream, piece), (expected.clone(), None), "in pieces of {piece}");
    }

    let mut reader = Reader::new();
    reader.push(&server_frame(true, 0x8, b"")).unwrap();
    assert_eq!(reader.next_message(), Ok(Some(Message::Close(None))), "a close with no code");
    reader.push(&server_frame(true, 0x1, b"late")).unwrap();
    assert_eq!(reader.next_message(), Ok(None), "nothing is read after a close");
    assert!(reader.is_ended(), "a close ends the reader");
}

#[test]
fn a_frame_against_the_protocol_ends_the_reader_with_its_close_code() {
    let protocol = |why| WsError::Protocol(why);
    let close_with = |code: u16, reason: &[u8]| {
        let mut payload = code.to_be_bytes().to_vec();
        payload.extend_from_slice(reason);
        server_frame(true, 0x8, &payload)
    };
    let mut masked = server_frame(true, 0x1, b"");
    masked[1] |= 0x80;
    masked.extend_from_slice(&[0; 4]);
    let cases = [
        (vec![0xc1, 0x00], protocol("a reserved bit is set"), 1002),
        (masked, protocol("the daemon masked a frame"), 1002),
        (server_frame(true, 0x3, b""), protocol("a frame has an unknown opcode"), 1002),
        (server_frame(false, 0x9, b""), protocol("a control frame is fragmented"), 1002),
        (server_frame(true, 0x9, &[0; 126]), protocol("a control frame is past 125 bytes"), 1002),
        (server_frame(true, 0x0, b"x"), protocol("a continuation follows no message"), 1002),
        (
            [server_frame(false, 0x1, b"a"), server_frame(true, 0x1, b"b")].concat(),
            protocol("a message starts inside another"),
            1002,
        ),
        (server_frame(true, 0x8, &[3]), protocol("a close frame holds one byte"), 1002),
        (close_with(1005, b""), protocol("a close frame has a code no one may send"), 1002),
        (close_with(5000, b""), protocol("a close frame has a code no one may send"), 1002),
        (close_with(1000, &[0xff]), WsError::NotUtf8, 1007),
        (server_frame(true, 0x1, &[0xc3]), WsError::NotUtf8, 1007),
        (
            [server_frame(false, 0x1, &[0xc3]), server_frame(true, 0x0, &[0x28])].concat(),
            WsError::NotUtf8,
            1007,
        ),
        (
            [vec![0x81, 0x7f], (1_u64 << 63).to_be_bytes().to_vec()].concat(),
            protocol("a frame's length sets its top bit"),
            1002,
        ),
        (
            [vec![0x81, 0x7f], (1_u64 << 62).to_be_bytes().to_vec()].concat(),
            WsError::TooLarge { bytes: 1 << 62 },
            1009,
        ),
    ];
    for (bytes, error, code) in cases {
        let mut reader = Reader::new();
        reader.push(&bytes).unwrap();
        let mut result = reader.next_message();
        while let Ok(Some(_)) = result {
            result = reader.next_message();
        }
        assert_eq!(result, Err(error.clone()), "{bytes:02x?}");
        assert_eq!(error.close_code(), code, "{error}");
        assert!(reader.is_ended(), "an error ends the reader: {error}");
        assert_eq!(reader.next_message(), Ok(None), "nothing is read after an error: {error}");
    }
}

#[test]
fn a_message_past_the_limit_is_refused_before_its_payload_arrives() {
    let mut header = vec![0x81, 0x7f];
    header.extend_from_slice(&(MAX_MESSAGE_BYTES as u64 + 1).to_be_bytes());
    let mut reader = Reader::new();
    reader.push(&header).unwrap();
    let bytes = MAX_MESSAGE_BYTES as u64 + 1;
    assert_eq!(reader.next_message(), Err(WsError::TooLarge { bytes }), "refused from its header");

    let half = vec![b'a'; MAX_MESSAGE_BYTES / 2];
    let fragments = [
        server_frame(false, 0x1, &half),
        server_frame(false, 0x0, &half),
        server_frame(true, 0x0, b"a"),
    ]
    .concat();
    let (messages, error) = read_all(&fragments, super::MAX_READ_BYTES);
    assert_eq!(messages, [], "no part of a message past the limit is given");
    assert_eq!(error, Some(WsError::TooLarge { bytes }), "refused at the fragment that passes it");

    let at_limit = "a".repeat(MAX_MESSAGE_BYTES);
    let (messages, error) = read_all(&server_frame(true, 0x1, at_limit.as_bytes()), 65_536);
    assert_eq!((messages, error), (vec![Message::Text(at_limit)], None), "the limit is read");
}

#[test]
fn the_reader_holds_at_most_its_limit_unread() {
    let mut reader = Reader::new();
    reader.push(&vec![0x82; MAX_UNREAD_BYTES]).unwrap();
    assert_eq!(reader.push(b"x"), Err(WsError::Full(MAX_UNREAD_BYTES + 1)), "one byte past it");
    assert!(reader.is_ended(), "a full reader ends");
}

#[test]
fn client_frames_are_final_masked_and_in_the_shortest_length_form() {
    let mask = [0x37, 0xfa, 0x21, 0x3d];
    let hello = [0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58];
    assert_eq!(text("Hello", mask).unwrap(), hello, "RFC 6455 section 5.7's masked text");

    for length in [0, 125, 126, 65_535, 65_536, MAX_FRAME_BYTES] {
        let body = "x".repeat(length);
        let frame = text(&body, [1, 2, 3, 4]).unwrap();
        let form = match length {
            0..=125 => 2,
            126..=65_535 => 4,
            _ => 10,
        };
        assert_eq!(frame.len(), form + 4 + length, "{length} bytes take the shortest form");
        assert_eq!(unmasked(&frame), (0x1, body.into_bytes()), "{length} bytes unmask");
    }
    let past = "x".repeat(MAX_FRAME_BYTES + 1);
    let bytes = past.len() as u64;
    assert_eq!(text(&past, mask), Err(WsError::TooLarge { bytes }), "past the daemon's limit");

    assert_eq!(unmasked(&pong(b"hi", mask).unwrap()), (0xa, b"hi".to_vec()), "a pong echoes");
    assert_eq!(
        pong(&[0; 126], mask),
        Err(WsError::Protocol("a control frame is past 125 bytes")),
        "a pong is a control frame"
    );
    assert_eq!(unmasked(&close(1000, mask)), (0x8, vec![0x03, 0xe8]), "a close names its code");
    assert_eq!(unmasked(&close(1005, mask)), (0x8, vec![0x03, 0xe8]), "never one none may send");
}

#[test]
fn close_codes_follow_rfc_6455_and_iana() {
    for code in [1000, 1001, 1002, 1003, 1007, 1009, 1011, 1013, 1014, 3000, 4400, 4404, 4999] {
        assert!(close_code_is_valid(code), "{code} may be sent");
    }
    for code in [0, 999, 1004, 1005, 1006, 1015, 1016, 2999, 5000, u16::MAX] {
        assert!(!close_code_is_valid(code), "{code} may not be sent");
    }
}

#[test]
fn base64_matches_rfc_4648() {
    let vectors = [
        ("", ""),
        ("f", "Zg=="),
        ("fo", "Zm8="),
        ("foo", "Zm9v"),
        ("foob", "Zm9vYg=="),
        ("fooba", "Zm9vYmE="),
        ("foobar", "Zm9vYmFy"),
    ];
    for (plain, encoded) in vectors {
        assert_eq!(base64(plain.as_bytes()), encoded, "{plain:?}");
    }
    assert_eq!(base64(&[0xfb, 0xff, 0xbf]), "+/+/", "the last two characters");
}
