//! The `speech_frame` fuzz target and its corpus replay (`it::fuzz_corpus`) share this entry.
//! A partial or refused frame is ordinary input. Only a broken invariant returns `Err`.

use eileen_contracts::speech::{Frame, FrameHeader, FrameReader, PCM_BODY_MAX};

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

fn check_stream(mut reader: FrameReader, data: &[u8]) -> Result<(), &'static str> {
    let max = usize::try_from(PCM_BODY_MAX).map_err(|_| "a PCM body cannot fit in memory")?;
    if reader.feed(&[]) != Ok((0, None)) {
        return Err("the speech reader made progress on empty input");
    }

    // Cut through headers as well as bodies, leaving the wire bytes intact for mutation.
    for mut piece in data.chunks(FrameHeader::SIZE - 1) {
        while !piece.is_empty() {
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
            piece = piece.get(taken..).ok_or("the speech reader took more bytes than supplied")?;
            if let Some(frame) = frame {
                let bytes = frame.encode().map_err(|_| "a decoded speech frame did not encode")?;
                check_encoding(&frame, &bytes)?;
            }
        }
    }
    Ok(())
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
    use eileen_contracts::speech::{Frame, FrameBody};

    use super::check_encoding;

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
