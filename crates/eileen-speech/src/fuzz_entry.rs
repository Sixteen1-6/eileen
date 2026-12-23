//! The fuzz targets `speech_frame` and `download_head` and their corpus replays
//! (`it::fuzz_corpus`) share these entries. A partial or refused input is ordinary. Only a broken
//! invariant returns `Err`.

use eileen_contracts::speech::{
    AUDIO_FRAME_BYTES, Frame, FrameHeader, FrameKind, FrameReader, HELLO_BODY_MAX, JSON_BODY_MAX,
    PCM_BODY_MAX,
};

use crate::setup::Head;

/// Read the bytes as the head of a server's answer to setup's download. One that is taken has a
/// status HTTP knows and reads the same once it is written out again.
pub fn download_head(data: &[u8]) -> Result<(), &'static str> {
    let Some(head) = Head::parse(data) else { return Ok(()) };
    if !(100..=599).contains(&head.status) {
        return Err("a head was taken with a status that is none");
    }
    let length = head.length.map(|length| format!("Content-Length: {length}\r\n"));
    let range = head.range.map(|(from, size)| format!("Content-Range: bytes {from}-/{size}\r\n"));
    let location = head.location.as_ref().map(|to| format!("Location: {to}\r\n"));
    let fields: String = [length, range, location].into_iter().flatten().collect();
    let again = format!("HTTP/1.1 {}\r\n{fields}\r\n", head.status);
    if Head::parse(again.as_bytes()) == Some(head) {
        Ok(())
    } else {
        Err("a head changed when it was written out and read again")
    }
}

/// Read the stream at both ends of the pipe, including the core after the transport has
/// taken the opening `Hello`. Each reader must stay bounded and every complete frame must
/// round-trip through the shared codec.
pub fn speech_frame(data: &[u8]) -> Result<(), &'static str> {
    for reader in
        [FrameReader::for_core(), FrameReader::for_core_after_hello(), FrameReader::for_speech()]
    {
        check_stream(reader, data)?;
    }
    Ok(())
}

fn check_stream(mut reader: FrameReader, mut data: &[u8]) -> Result<(), &'static str> {
    let max = usize::try_from(PCM_BODY_MAX).map_err(|_| "a PCM body cannot fit in memory")?;
    if reader.feed(&[]) != Ok((0, None)) {
        return Err("the speech reader made progress on empty input");
    }

    let mut frame_start = data;
    while !data.is_empty() {
        // Split every header and stop at its last byte. A body error in the same feed
        // could otherwise hide the fact that the reader accepted a bad length.
        let consumed = frame_start.len() - data.len();
        let mut size = data.len().min(FrameHeader::SIZE - 1);
        if consumed < FrameHeader::SIZE {
            size = size.min(FrameHeader::SIZE - consumed);
        }
        let (piece, _) = data.split_at(size);
        let read = reader.feed(piece);
        if reader.needed() > max {
            return Err("the speech reader needs more than a maximum PCM body");
        }
        let (taken, frame) = match read {
            Ok(progress) => progress,
            // An error ends the connection. Even an empty read must repeat it.
            Err(error) if reader.feed(&[]) == Err(error) => return Ok(()),
            Err(_) => return Err("the speech reader did not keep its first error"),
        };
        if taken == 0 {
            return Err("the speech reader made no progress on non-empty input");
        }
        if taken > size {
            return Err("the speech reader took more bytes than supplied");
        }
        data = data.split_at(taken).1;
        if consumed + taken == FrameHeader::SIZE {
            let header =
                frame_start.first_chunk().ok_or("the speech reader accepted a short header")?;
            check_accepted_header(header)?;
        }
        if let Some(frame) = frame {
            let bytes = frame.encode().map_err(|_| "a decoded speech frame did not encode")?;
            check_encoding(&frame, &bytes)?;
            frame_start = data;
        }
    }
    Ok(())
}

/// Read the kind and length directly from the wire, independently of the decoder under test.
fn check_accepted_header(bytes: &[u8; FrameHeader::SIZE]) -> Result<(), &'static str> {
    let [code, _, _, _, l0, l1, l2, l3, ..] = *bytes;
    let kind = FrameKind::from_code(code).ok_or("the speech reader accepted an unknown kind")?;
    let len = u32::from_le_bytes([l0, l1, l2, l3]);
    let valid = match kind {
        FrameKind::Audio => len == AUDIO_FRAME_BYTES,
        FrameKind::Command | FrameKind::Event => len <= JSON_BODY_MAX,
        FrameKind::Pcm => len <= PCM_BODY_MAX,
        FrameKind::Ping | FrameKind::Pong => len == 0,
        FrameKind::Hello => len <= HELLO_BODY_MAX,
    };
    if valid { Ok(()) } else { Err("the speech reader accepted an invalid body length") }
}

/// JSON spacing and field order can change. Compare the whole frame value, including the
/// header fields, and let `Frame::decode` check that the length covers exactly the body.
fn check_encoding(frame: &Frame, bytes: &[u8]) -> Result<(), &'static str> {
    let (header, body) = bytes.split_first_chunk().ok_or("a written speech header was short")?;
    let (_, header) = FrameHeader::decode(header).map_err(|_| "a written speech header failed")?;
    let again =
        Frame::decode(&header, body).map_err(|_| "a written speech frame did not decode")?;
    if &again == frame { Ok(()) } else { Err("a speech frame changed through a round trip") }
}

#[cfg(test)]
mod tests {
    use eileen_contracts::speech::{
        AUDIO_FRAME_BYTES, Frame, FrameBody, FrameHeader, FrameKind, FrameReader, PCM_BODY_MAX,
    };

    use super::{check_accepted_header, check_encoding, check_stream, speech_frame};

    fn header(kind: FrameKind, len: u32) -> [u8; FrameHeader::SIZE] {
        FrameHeader { kind: kind.code(), flags: 0, source: 0, len, seq: 0, turn: [0; 16] }.encode()
    }

    #[test]
    fn accepted_headers_obey_each_kinds_limit() {
        for kind in FrameKind::ALL {
            let max = kind.max_len();
            assert_eq!(check_accepted_header(&header(kind, max)), Ok(()), "{kind:?} at the limit");
            assert!(
                check_accepted_header(&header(kind, max + 1)).is_err(),
                "{kind:?} over the limit"
            );
        }
        assert!(
            check_accepted_header(&header(FrameKind::Audio, AUDIO_FRAME_BYTES - 1)).is_err(),
            "audio must fill the entire window"
        );
    }

    #[test]
    fn a_body_byte_cannot_hide_an_oversized_header() {
        for (kind, len) in [(FrameKind::Hello, 512), (FrameKind::Pcm, PCM_BODY_MAX + 1)] {
            let bytes = [header(kind, len).as_slice(), &[0]].concat();
            assert_eq!(speech_frame(&bytes), Ok(()), "a refused {kind:?} is ordinary input");

            // Simulate acceptance without changing the codec. A reader waiting for a PCM
            // body takes any header bytes, then fails on the very next byte (no newline).
            let mut reader = FrameReader::for_core_after_hello();
            let body_len = u32::try_from(bytes.len()).unwrap();
            reader.feed(&header(FrameKind::Pcm, body_len)).unwrap();
            assert_eq!(
                check_stream(reader, &bytes),
                Err("the speech reader accepted an invalid body length"),
                "{kind:?} {len}"
            );
        }
    }

    #[test]
    fn a_round_trip_rejects_a_changed_sequence_number() {
        let pong = Frame::new(FrameBody::Pong);
        let changed = Frame { seq: 1, ..Frame::new(FrameBody::Pong) };
        assert_eq!(
            check_encoding(&pong, &changed.encode().unwrap()),
            Err("a speech frame changed through a round trip"),
            "the body is identical but the acknowledgement moved"
        );
    }
}
