//! The entry point of the `speech_frame` fuzz target (BUILD.md section 4.7): bytes from the
//! speech pipe, read by all three of `eileen_contracts::speech`'s frame readers. The parser is
//! the contracts crate's; the entry sits here because section 4.7's table gives the target to
//! WP4. It returns `Ok` for every input that keeps the readers' invariants and `Err` naming the
//! broken one; it never panics, because the `eileen-speech` binary links it. The seed corpus
//! under `fuzz/corpus/speech_frame/` replays through it as an ordinary test (`it::fuzz_corpus`).

use eileen_contracts::speech::{Frame, FrameError, FrameHeader, FrameReader, PCM_BODY_MAX};

/// What the entry needs of a reader, so its checks can be shown to fail on one that misbehaves.
trait Reads {
    /// [`FrameReader::feed`].
    fn feed(&mut self, input: &[u8]) -> Result<(usize, Option<Frame>), FrameError>;
    /// [`FrameReader::needed`].
    fn needed(&self) -> usize;
}

impl Reads for FrameReader {
    fn feed(&mut self, input: &[u8]) -> Result<(usize, Option<Frame>), FrameError> {
        Self::feed(self, input)
    }

    fn needed(&self) -> usize {
        Self::needed(self)
    }
}

/// What a reader made of a stream: its frames, and the error that stopped it.
type Outcome = (Vec<Frame>, Option<FrameError>);

/// Gives `reader` the stream in pieces of `piece` bytes and checks each call.
fn read(mut reader: impl Reads, stream: &[u8], piece: usize) -> Result<Outcome, &'static str> {
    // The largest frame part a reader may wait for is a PCM body. A reader that asks for more
    // let a length past every kind's maximum, the allocation the header check prevents. A length
    // over a smaller kind's maximum but under this one is not seen here, since the reader does
    // not say which kind it holds; the codec's own tests and the `bad-` seeds cover those.
    let most = usize::try_from(PCM_BODY_MAX).unwrap_or(usize::MAX).max(FrameHeader::SIZE);
    let mut frames = Vec::new();
    for chunk in stream.chunks(piece.max(1)) {
        let mut rest = chunk;
        while !rest.is_empty() {
            match reader.feed(rest) {
                Ok((taken, frame)) => {
                    if taken > rest.len() {
                        return Err("a reader took more bytes than it was given");
                    }
                    if taken == 0 {
                        return Err("a reader took no byte of a non-empty input");
                    }
                    frames.extend(frame);
                    rest = rest.get(taken..).unwrap_or_default();
                }
                Err(first) => {
                    return match reader.feed(rest) {
                        Err(again) if again == first => Ok((frames, Some(first))),
                        Err(_) => Err("a reader returned a different error after its first"),
                        Ok(_) => Err("a reader read on after an error"),
                    };
                }
            }
            if reader.needed() > most {
                return Err("a reader needs more than a PCM body");
            }
        }
    }
    Ok((frames, None))
}

/// Reads the stream whole and in pieces of `piece` bytes with readers from `make`, and checks
/// that the cuts changed nothing.
fn whole_and_cut<R: Reads>(
    make: impl Fn() -> R,
    stream: &[u8],
    piece: usize,
) -> Result<(), &'static str> {
    let whole = read(make(), stream, stream.len())?;
    let cut = read(make(), stream, piece)?;
    if whole == cut { Ok(()) } else { Err("a reader read a stream differently in pieces") }
}

/// Bytes from the speech pipe, as either end might receive them. Each reader takes them whole
/// and again in pieces whose size the last byte picks (1 to 64 bytes), so the fuzzer chooses the
/// cuts while the input stays a plain stream.
pub fn speech_frame(data: &[u8]) -> Result<(), &'static str> {
    let piece = 1 + usize::from(data.last().copied().unwrap_or(0) & 63);
    let readers: [fn() -> FrameReader; 3] =
        [FrameReader::for_core, FrameReader::for_core_after_hello, FrameReader::for_speech];
    readers.into_iter().try_for_each(|make| whole_and_cut(make, data, piece))
}

#[cfg(test)]
mod tests {
    use eileen_contracts::speech::{
        AUDIO_FRAME_BYTES, Frame, FrameBody, FrameError, FrameHeader, FrameKind, PCM_BODY_MAX,
    };

    use super::{Reads, read, speech_frame, whole_and_cut};

    /// A reader that answers its first calls from a script, then takes a byte at a time.
    struct Scripted {
        answers: Vec<Result<(usize, Option<Frame>), FrameError>>,
        needed: usize,
    }

    impl Scripted {
        fn new(answers: &[Result<(usize, Option<Frame>), FrameError>]) -> Self {
            Self { answers: answers.iter().rev().cloned().collect(), needed: FrameHeader::SIZE }
        }
    }

    impl Reads for Scripted {
        fn feed(&mut self, _input: &[u8]) -> Result<(usize, Option<Frame>), FrameError> {
            self.answers.pop().unwrap_or(Ok((1, None)))
        }

        fn needed(&self) -> usize {
            self.needed
        }
    }

    /// Takes all it is given and reports a frame per call, so cuts make more frames.
    struct FramePerCall;

    impl Reads for FramePerCall {
        fn feed(&mut self, input: &[u8]) -> Result<(usize, Option<Frame>), FrameError> {
            Ok((input.len(), Some(Frame::new(FrameBody::Ping))))
        }

        fn needed(&self) -> usize {
            FrameHeader::SIZE
        }
    }

    fn header(kind: u8, flags: u8, len: u32) -> Vec<u8> {
        FrameHeader { kind, flags, source: 0, len, seq: 0, turn: [0; 16] }.encode().to_vec()
    }

    #[test]
    fn frames_and_refused_bytes_keep_every_invariant() {
        let ping = Frame::new(FrameBody::Ping).encode().unwrap();
        let mut over = header(FrameKind::Pcm.code(), 0, PCM_BODY_MAX + 1);
        over.extend_from_slice(&[0; 40]);
        let mut audio = header(FrameKind::Audio.code(), 0b1010, AUDIO_FRAME_BYTES);
        audio.extend_from_slice(&[7; 1024]);
        let cases: [&[u8]; 6] = [&[], &ping, &over, &audio, &header(9, 0, 0), &[0xFF; 100]];
        for bytes in cases {
            assert_eq!(speech_frame(bytes), Ok(()), "{} bytes", bytes.len());
        }
    }

    #[test]
    fn a_reader_that_takes_more_than_it_was_given_is_reported() {
        let greedy = Scripted::new(&[Ok((5, None))]);
        assert_eq!(read(greedy, &[0; 4], 4), Err("a reader took more bytes than it was given"));
    }

    #[test]
    fn a_reader_that_takes_nothing_is_reported_so_the_entry_always_returns() {
        let stuck = Scripted::new(&[Ok((0, None))]);
        assert_eq!(read(stuck, &[0; 4], 4), Err("a reader took no byte of a non-empty input"));
    }

    #[test]
    fn a_reader_that_needs_more_than_a_pcm_body_is_reported() {
        let most = usize::try_from(PCM_BODY_MAX).unwrap();
        let at_most = Scripted { needed: most, ..Scripted::new(&[]) };
        assert_eq!(read(at_most, &[0; 2], 2), Ok((Vec::new(), None)));
        let hungry = Scripted { needed: most + 1, ..Scripted::new(&[]) };
        assert_eq!(read(hungry, &[0; 2], 2), Err("a reader needs more than a PCM body"));
    }

    #[test]
    fn an_error_must_repeat() {
        let first = FrameError::UnknownKind(9);
        let steady = Scripted::new(&[Ok((1, None)), Err(first), Err(first)]);
        assert_eq!(read(steady, &[0; 4], 4), Ok((Vec::new(), Some(first))));
        let fickle = Scripted::new(&[Err(first), Err(FrameError::SecondHello)]);
        assert_eq!(
            read(fickle, &[0; 4], 4),
            Err("a reader returned a different error after its first")
        );
        let forgetful = Scripted::new(&[Err(first), Ok((1, None))]);
        assert_eq!(read(forgetful, &[0; 4], 4), Err("a reader read on after an error"));
    }

    #[test]
    fn a_reader_whose_frames_depend_on_the_cuts_is_reported() {
        assert_eq!(whole_and_cut(|| FramePerCall, &[0; 4], 4), Ok(()));
        assert_eq!(
            whole_and_cut(|| FramePerCall, &[0; 4], 1),
            Err("a reader read a stream differently in pieces")
        );
    }
}
