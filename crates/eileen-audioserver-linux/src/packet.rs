//! The frames on the audio server's socket, as `PulseAudio` 17.0's `pulsecore/pstream.c` sends and
//! reads them: a 20-byte descriptor of five big-endian words (the length, the channel, two words
//! of offset and the flags), then that many bytes. A frame on channel `u32::MAX` is a packet: a
//! command or a reply, whose payload starts with the command and its tag as two tagged `u32`s
//! ([`crate::tagstruct`]). A frame on another channel is a stream's audio.
//!
//! [`descriptor`] refuses what this client never asks for: a frame over [`MAX_FRAME`], an empty
//! one, a shared-memory frame (the client offers no shared memory, so the server sends none, and
//! `pstream.c` refuses one on such a socket too) and a packet with flags.
//!
//! The commands' numbers are `PulseAudio` 17.0's (`pulsecore/native-common.h`), which
//! `pipewire-pulse` 1.4.0 keeps (`module-protocol-pulse/commands.h`).

use crate::tagstruct::{Reader, TagError, Value, Writer};

/// The descriptor's length.
pub const DESCRIPTOR: usize = 20;

/// The largest frame the client reads: 4 MiB, the most audio a stream's buffer holds in
/// `PulseAudio` (`MAX_MEMBLOCKQ_LENGTH`) and `pipewire-pulse` (`MAXLENGTH`). `PulseAudio`'s own
/// cap, 16 MiB, is there for a sample uploaded in one frame, which this client never asks for.
pub const MAX_FRAME: u32 = 4 * 1024 * 1024;

/// A reply's command.
pub const REPLY: u32 = 2;
/// An error reply's command; its payload is the error's code.
pub const ERROR: u32 = 0;
/// The handshake's first command: the protocol version and the cookie.
pub const AUTH: u32 = 8;
/// The handshake's second command: the client's properties.
pub const SET_CLIENT_NAME: u32 = 9;
/// The server's information: its defaults among them.
pub const GET_SERVER_INFO: u32 = 20;
/// One sink's information, by index or name.
pub const GET_SINK_INFO: u32 = 21;
/// One source's information, by index or name.
pub const GET_SOURCE_INFO: u32 = 23;
/// A record stream's creation: its sample spec, source, buffer and flags.
pub const CREATE_RECORD_STREAM: u32 = 5;
/// A record stream's end, by its channel.
pub const DELETE_RECORD_STREAM: u32 = 6;
/// A record stream corked (paused) or uncorked, by its channel.
pub const CORK_RECORD_STREAM: u32 = 58;
/// The server ended a record stream, whose channel it names: its source went away.
pub const RECORD_STREAM_KILLED: u32 = 65;
/// A record stream's source was suspended or resumed.
pub const RECORD_STREAM_SUSPENDED: u32 = 77;
/// A record stream was moved to another source.
pub const RECORD_STREAM_MOVED: u32 = 79;
/// A playback stream's creation: its sample spec, sink, buffer, volume and flags.
pub const CREATE_PLAYBACK_STREAM: u32 = 3;
/// A playback stream's end, by its channel.
pub const DELETE_PLAYBACK_STREAM: u32 = 4;
/// A playback stream corked (paused) or uncorked, by its channel.
pub const CORK_PLAYBACK_STREAM: u32 = 41;
/// The server asks a playback stream, whose channel it names, for more bytes, and how many.
pub const REQUEST: u32 = 61;
/// A playback stream's sink played all the stream had given it.
pub const UNDERFLOW: u32 = 63;
/// The server ended a playback stream, whose channel it names: its sink went away.
pub const PLAYBACK_STREAM_KILLED: u32 = 64;
/// A playback stream's sink was suspended or resumed.
pub const PLAYBACK_STREAM_SUSPENDED: u32 = 76;
/// A playback stream was moved to another sink.
pub const PLAYBACK_STREAM_MOVED: u32 = 78;
/// A playback stream's audio began to play, its prebuffer full.
pub const STARTED: u32 = 86;
/// The subscription to the server's events, by a mask of the facilities they are for. A
/// connection has one, which the next `SUBSCRIBE` replaces.
pub const SUBSCRIBE: u32 = 35;
/// One of the events subscribed to: its facility and type in one word, then an index.
pub const SUBSCRIBE_EVENT: u32 = 66;
/// The tag of a command the server sends unasked, such as an event: no request has it.
pub const NO_TAG: u32 = u32::MAX;

/// The channel of a packet frame.
const PACKET: u32 = u32::MAX;
/// The flags of `PulseAudio`'s shared-memory frames, `PA_FLAG_SHMMASK`.
const SHARED_MEMORY: u32 = 0xFF00_0000;

/// What a descriptor announces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame {
    /// A packet of `length` bytes.
    Packet {
        /// Its length.
        length: u32,
    },
    /// `length` bytes of audio for the stream on `channel`.
    Audio {
        /// The stream's channel.
        channel: u32,
        /// Its length.
        length: u32,
    },
}

impl Frame {
    /// How many bytes follow the descriptor.
    #[must_use]
    pub const fn length(self) -> u32 {
        match self {
            Self::Packet { length } | Self::Audio { length, .. } => length,
        }
    }
}

/// Why a descriptor is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FrameError {
    /// A frame over [`MAX_FRAME`].
    #[error("a frame of {0} bytes, over the cap of 4 MiB")]
    TooLarge(u32),
    /// A frame with nothing in it.
    #[error("an empty frame")]
    Empty,
    /// A shared-memory frame, which the client never offered.
    #[error("a shared-memory frame, which this client never offered")]
    SharedMemory,
    /// A packet frame whose flags are not zero.
    #[error("a packet frame with the flags {0:#x}")]
    PacketFlags(u32),
}

/// What the descriptor `bytes` announces, or why it is refused.
pub const fn descriptor(bytes: [u8; DESCRIPTOR]) -> Result<Frame, FrameError> {
    let [l0, l1, l2, l3, c0, c1, c2, c3, _, _, _, _, _, _, _, _, f0, f1, f2, f3] = bytes;
    let (length, channel) =
        (u32::from_be_bytes([l0, l1, l2, l3]), u32::from_be_bytes([c0, c1, c2, c3]));
    let flags = u32::from_be_bytes([f0, f1, f2, f3]);
    if flags & SHARED_MEMORY != 0 {
        Err(FrameError::SharedMemory)
    } else if length > MAX_FRAME {
        Err(FrameError::TooLarge(length))
    } else if length == 0 {
        Err(FrameError::Empty)
    } else if channel != PACKET {
        Ok(Frame::Audio { channel, length })
    } else if flags != 0 {
        Err(FrameError::PacketFlags(flags))
    } else {
        Ok(Frame::Packet { length })
    }
}

/// The frame of a packet whose payload is `payload`: its descriptor, then the payload.
pub fn frame(payload: &[u8]) -> Result<Vec<u8>, FrameError> {
    let length = u32::try_from(payload.len()).unwrap_or(u32::MAX);
    if length > MAX_FRAME {
        return Err(FrameError::TooLarge(length));
    }
    if length == 0 {
        return Err(FrameError::Empty);
    }
    let mut bytes = Vec::with_capacity(DESCRIPTOR + payload.len());
    for word in [length, PACKET, 0, 0, 0] {
        bytes.extend(word.to_be_bytes());
    }
    bytes.extend(payload);
    Ok(bytes)
}

/// The descriptor of `length` bytes of audio for the stream on `channel`, with no offset and no
/// flags, which `pstream.c` reads as a write at the stream's own place (`PA_SEEK_RELATIVE`), as
/// libpulse's `pa_stream_write` sends one by default.
#[must_use]
pub fn audio_descriptor(channel: u32, length: u32) -> [u8; DESCRIPTOR] {
    let mut bytes = [0; DESCRIPTOR];
    for (place, word) in bytes.as_chunks_mut::<4>().0.iter_mut().zip([length, channel]) {
        *place = word.to_be_bytes();
    }
    bytes
}

/// The frame of the command `command`, tagged `tag`, with `values`.
pub fn command(command: u32, tag: u32, values: &[Value]) -> Result<Vec<u8>, FrameError> {
    let mut payload = Writer::new();
    payload.put(&Value::U32(command)).put(&Value::U32(tag));
    for value in values {
        payload.put(value);
    }
    frame(&payload.into_bytes())
}

/// A packet's payload, read as far as its command and tag.
#[derive(Debug, Clone)]
pub struct Message<'a> {
    /// The command: [`REPLY`], [`ERROR`] or one the server sends unasked.
    pub command: u32,
    /// The tag of the request a reply answers, or [`NO_TAG`].
    pub tag: u32,
    /// The rest of the payload.
    pub body: Reader<'a>,
}

/// Reads a packet's `payload` as far as its command and tag.
pub fn message(payload: &[u8]) -> Result<Message<'_>, TagError> {
    let mut body = Reader::new(payload);
    let command = body.u32()?;
    let tag = body.u32()?;
    Ok(Message { command, tag, body })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(words: [u32; 5]) -> [u8; DESCRIPTOR] {
        let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_be_bytes()).collect();
        bytes.try_into().unwrap()
    }

    #[test]
    fn a_packet_frame_reads_back_as_its_descriptor_says() {
        let bytes = frame(b"abc").unwrap();
        assert_eq!(bytes.len(), DESCRIPTOR + 3, "the descriptor, then the payload");
        let head: [u8; DESCRIPTOR] = bytes[..DESCRIPTOR].try_into().unwrap();
        assert_eq!(descriptor(head), Ok(Frame::Packet { length: 3 }), "a packet of three bytes");
        assert_eq!(&bytes[DESCRIPTOR..], b"abc", "the payload as it was");
    }

    #[test]
    fn the_cap_holds_both_ways() {
        let at_cap = head([MAX_FRAME, u32::MAX, 0, 0, 0]);
        assert_eq!(descriptor(at_cap), Ok(Frame::Packet { length: MAX_FRAME }), "at the cap");
        let over = head([MAX_FRAME + 1, u32::MAX, 0, 0, 0]);
        assert_eq!(descriptor(over), Err(FrameError::TooLarge(MAX_FRAME + 1)), "one byte over");
        let audio_over = head([u32::MAX, 0, 0, 0, 0]);
        assert_eq!(descriptor(audio_over), Err(FrameError::TooLarge(u32::MAX)), "audio too");
        let too_big = vec![1; usize::try_from(MAX_FRAME).unwrap() + 1];
        assert_eq!(frame(&too_big), Err(FrameError::TooLarge(MAX_FRAME + 1)), "nor sent");
    }

    #[test]
    fn empty_shared_memory_and_flagged_packets_are_refused() {
        assert_eq!(descriptor(head([0, u32::MAX, 0, 0, 0])), Err(FrameError::Empty), "empty");
        assert_eq!(frame(b""), Err(FrameError::Empty), "nor sent empty");
        for flags in [0x8000_0000, 0x4000_0000, 0xC000_0000, 0x2000_0000, 0x0100_0000] {
            let shared = head([8, 0, 0, 0, flags]);
            assert_eq!(descriptor(shared), Err(FrameError::SharedMemory), "flags {flags:#x}");
        }
        let flagged = head([8, u32::MAX, 0, 0, 1]);
        assert_eq!(descriptor(flagged), Err(FrameError::PacketFlags(1)), "a packet with a seek");
        let audio = head([8, 3, 0, 0, 1]);
        assert_eq!(descriptor(audio), Ok(Frame::Audio { channel: 3, length: 8 }), "audio may seek");
    }

    #[test]
    fn an_audio_descriptor_reads_back_as_its_channel_and_length() {
        let bytes = audio_descriptor(3, 7680);
        assert_eq!(bytes, head([7680, 3, 0, 0, 0]), "no offset and no flags");
        assert_eq!(descriptor(bytes), Ok(Frame::Audio { channel: 3, length: 7680 }), "as sent");
    }

    #[test]
    fn a_command_reads_back_as_its_command_tag_and_values() {
        let bytes = command(AUTH, 7, &[Value::U32(35), Value::Bool(true)]).unwrap();
        let mut message = message(&bytes[DESCRIPTOR..]).unwrap();
        assert_eq!((message.command, message.tag), (AUTH, 7), "the command and its tag");
        assert_eq!(message.body.value(), Ok(Value::U32(35)), "the first value");
        assert_eq!(message.body.value(), Ok(Value::Bool(true)), "the second");
        assert_eq!(message.body.end(), Ok(()), "and nothing after");
    }
}
