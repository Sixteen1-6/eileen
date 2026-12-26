//! The speech pipe (BUILD.md section 3.3.7) and what flows through it.
//!
//! Named pipe `\\.\pipe\eileen-speech-<session>` (a Unix socket under `$XDG_RUNTIME_DIR` in
//! Linux tests), user-only ACL, created by the core and opened by `eileen-speech`, which sends
//! the token from its environment in a [`FrameKind::Hello`] frame, the first frame on every
//! connection. VAD, ASR and barge-in state are keyed by `source`. PCM goes straight to the audio
//! driver; the core only sees `ClauseReady`, `Played` and `Paused`.
//!
//! # Framing
//!
//! Every frame is a [`FrameHeader`] and `len` bytes of body. [`FrameHeader::decode`] checks the
//! kind, the flags and `len` against the kind's maximum ([`FrameKind::max_len`]) before anything
//! is allocated. The header's fields carry the meanings of decision D81, written on each field.
//! Samples are `i16`, little-endian like the header.
//!
//! The two details section 3.3.7 left open are settled here. Both are code, not schema:
//!
//! - A PCM frame's body is its [`PcmHeader`] as compact JSON, one newline byte (`0x0A`), then
//!   the samples. Compact JSON holds no raw newline (one inside a string is escaped), so the
//!   first newline ends the header, and it must come within [`PCM_HEADER_MAX`] bytes.
//! - Command and event bodies are at most [`JSON_BODY_MAX`] bytes (256 KiB). The largest real
//!   body is a `Speak` of a long reply, its clauses and whole line together, a few tens of
//!   kilobytes; the cap leaves room for that and keeps a corrupt length from reserving more.
//!
//! A `Hello` body is read only as the JSON object `{ token }` that section 3.3.7 gives. Serde
//! would also read it from a one-element array, which is eight bytes shorter than the object the
//! writer writes, so an array within [`HELLO_BODY_MAX`] could hold a token too long to write
//! back. Refusing it keeps every `Hello` the reader accepts writable within the limit.
//!
//! A command, event or PCM body is read only if the form the writer would write for it fits its
//! kind's limit, a PCM body's header, newline and samples together. Checking the first byte is
//! not enough there: serde reads a struct from an array at any depth, not only at the top, and
//! an `f32` read from `0` or `1e12` is written as `0.0` or `1000000000000.0`, so an embedding's
//! vector grows. The reader counts the written bytes without keeping them and refuses the frame
//! with [`FrameError::BadLength`], so every frame the reader accepts is one the writer can write.
//!
//! [`Frame`] is a whole frame as a value and [`Frame::encode_into`] writes one;
//! [`Frame::encode_audio_into`] writes an audio frame straight from a borrowed window of samples.
//! [`FrameReader`] reads frames from bytes as they arrive and reserves a body only after its
//! header passed. A reader is made for one end ([`FrameKind::sender`]) and refuses a kind its
//! peer may not send. The core's readers also refuse a second `Hello`, and the one that starts a
//! connection refuses any frame before the first. Both ends of the pipe use this codec, so neither crate depends on the other. The
//! transport (WP2) checks the `Hello`'s token before it hands a connection on; the codec only
//! reads it.
//!
//! [`EngineManifest`] describes one voice engine (section 2.8, decision D94). An engine that runs
//! as a local command speaks these frames over its standard input and output.

use std::collections::BTreeMap;
use std::fmt;
use std::ops::BitOr;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::harness::SessionToken;
use crate::ids::{Personal, SpeakId, TraceCtx, TurnId};
use crate::schema::Registry;

mod codec;
mod engine;

pub use codec::{Frame, FrameBody, FrameReader};
pub use engine::EngineManifest;

/// The fixed header of every speech-pipe frame: 32 bytes, little-endian on the wire.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct FrameHeader {
    /// The frame kind (see [`FrameKind`]).
    pub kind: u8,
    /// On an audio frame, its flags (decision D81, [`AudioFlags`]), each one true of its frame:
    /// bit 0 replayed (written more than 250 ms after capture: from the ring after a new
    /// connection, or after the speech process stopped reading); bit 1 break (frames are
    /// missing before it, because capture stopped or the ring dropped some, so voice activity
    /// and recognition start fresh); bit 2 playback (Eileen's own playback was sounding at
    /// capture); bit 3 other audio (other audio was playing at capture). The other bits are
    /// zero, and every other kind carries zero.
    pub flags: u8,
    /// The audio source: 0 is the PC microphone; later audio connectors (earbuds, a phone) get
    /// their own number.
    pub source: u16,
    /// The body's length in bytes.
    pub len: u32,
    /// On an audio frame, its number among the frames captured since the core started, from 1
    /// (decision D81). It never restarts with a connection, so a replayed frame keeps the number
    /// it was captured with, and a gap in the numbers is frames the ring dropped. On a frame the
    /// speech process sends, the number of the newest audio frame it has read, or 0 before the
    /// first; but an event that waited for an engine, as an `EndOfTurn` waits for its last words,
    /// carries the number of the audio frame that caused it, since the frames read after that one
    /// can be the next turn's (decision D98). Zero on the core's other frames.
    pub seq: u64,
    /// On a `Pong` from the speech process, the ULID bytes of the turn open at the audio frame
    /// its `seq` names, or zeros when none is open (decision D81). A turn is open from its first
    /// speech window until its `EndOfTurn` is sent, or until it is dropped because its speech was
    /// too short or capture broke. With more than one open this names the oldest (decision D98).
    /// Zeros on every other frame.
    pub turn: [u8; 16],
}

/// The kinds of speech-pipe frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FrameKind {
    /// 1, core to speech: 512 samples of `i16`, 16 kHz mono (one 32 ms window), `len` 1024.
    Audio,
    /// 2, core to speech: JSON [`SpeechCommandFrame`], at most 256 KiB.
    Command,
    /// 3, speech to core: JSON [`SpeechEventFrame`], at most 256 KiB.
    Event,
    /// 4, speech to core: JSON [`PcmHeader`], a newline, then `i16` samples; at most 1 MiB.
    Pcm,
    /// 5, a heartbeat every second, sent by each end; no body.
    Ping,
    /// 6, the heartbeat's answer; no body. The speech process's carries the open turn.
    Pong,
    /// 7, speech to core: JSON [`SpeechHelloFrame`], at most 256 bytes, the first frame on every
    /// connection (decision D81).
    Hello,
}

impl FrameKind {
    /// Every kind, in wire order.
    pub const ALL: [Self; 7] =
        [Self::Audio, Self::Command, Self::Event, Self::Pcm, Self::Ping, Self::Pong, Self::Hello];

    /// The kind's byte on the wire.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Audio => 1,
            Self::Command => 2,
            Self::Event => 3,
            Self::Pcm => 4,
            Self::Ping => 5,
            Self::Pong => 6,
            Self::Hello => 7,
        }
    }

    /// The kind for a wire byte.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Audio),
            2 => Some(Self::Command),
            3 => Some(Self::Event),
            4 => Some(Self::Pcm),
            5 => Some(Self::Ping),
            6 => Some(Self::Pong),
            7 => Some(Self::Hello),
            _ => None,
        }
    }

    /// The largest body this kind may carry, in bytes (an audio body is exactly this long).
    #[must_use]
    pub const fn max_len(self) -> u32 {
        match self {
            Self::Audio => AUDIO_FRAME_BYTES,
            Self::Command | Self::Event => JSON_BODY_MAX,
            Self::Pcm => PCM_BODY_MAX,
            Self::Ping | Self::Pong => 0,
            Self::Hello => HELLO_BODY_MAX,
        }
    }

    /// The end of the pipe that may send this kind.
    #[must_use]
    pub const fn sender(self) -> FrameSender {
        match self {
            Self::Audio | Self::Command => FrameSender::Core,
            Self::Event | Self::Pcm | Self::Hello => FrameSender::Speech,
            Self::Ping | Self::Pong => FrameSender::Either,
        }
    }
}

/// Which end of the speech pipe may send a kind of frame ([`FrameKind::sender`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FrameSender {
    /// Only the core.
    Core,
    /// Only the speech process.
    Speech,
    /// Both ends: the heartbeat and its answer.
    Either,
}

/// The samples in an audio frame: one 32 ms window at 16 kHz.
pub const AUDIO_FRAME_SAMPLES: usize = 512;

/// The body of an audio frame: 512 samples of 2 bytes.
pub const AUDIO_FRAME_BYTES: u32 = 1024;

/// The largest command or event body (see the module doc).
pub const JSON_BODY_MAX: u32 = 256 * 1024;

/// The largest PCM body, its header included.
pub const PCM_BODY_MAX: u32 = 1024 * 1024;

/// The largest JSON header of a PCM frame, its newline included (see the module doc).
pub const PCM_HEADER_MAX: usize = 256;

/// The largest hello body.
pub const HELLO_BODY_MAX: u32 = 256;

/// The speech process's exit code when a listening model is not in the data folder, which
/// `eileen-speech setup` fetches. This code and the next are the process's word on why it could
/// not start, for the core that reads it; its other ends have the codes `eileen-speech`'s command
/// line gives them (1, 2 and 3). A process that a signal ended has no code, and a kill on Windows
/// gives 1.
pub const EXIT_MODELS_MISSING: u8 = 4;

/// The speech process's exit code when the ONNX Runtime library, which runs the models, is not
/// beside its program.
pub const EXIT_LIBRARY_MISSING: u8 = 5;

/// The flags of an audio frame (decision D81), each one true of its frame. Only audio frames
/// carry flags; [`FrameHeader::flags`] gives their bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct AudioFlags(u8);

impl AudioFlags {
    /// No flag.
    pub const NONE: Self = Self(0);
    /// Written more than 250 ms after capture: from the ring after a new connection, or after
    /// the speech process stopped reading. The speech process raises no barge-in window for it
    /// and marks a turn whose speech began in it `SpeechStarted.replayed`.
    pub const REPLAYED: Self = Self(1);
    /// Frames are missing before this one, because capture stopped or the ring dropped some, so
    /// voice activity and recognition start fresh.
    pub const BREAK: Self = Self(1 << 1);
    /// Eileen's own playback was sounding at capture.
    pub const PLAYBACK: Self = Self(1 << 2);
    /// Other audio was playing at capture.
    pub const OTHER_AUDIO: Self = Self(1 << 3);

    /// Every bit a flag uses.
    const USED: u8 = 0b1111;

    /// The flags' byte on the wire.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// The flags for a wire byte, or `None` when it sets a bit no flag uses.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Option<Self> {
        if bits & !Self::USED == 0 { Some(Self(bits)) } else { None }
    }

    /// Whether every flag of `other` is set here.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether no flag is set.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The flags of both.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl BitOr for AudioFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        self.union(rhs)
    }
}

/// Why a frame was refused, read or written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    /// An unknown kind byte.
    UnknownKind(u8),
    /// A body longer than the kind allows (or an audio frame of the wrong size).
    BadLength {
        /// The kind.
        kind: FrameKind,
        /// The length the header claims; the body's length when writing; or, for a command,
        /// event or PCM body that was read, the length the writer would give it (see the module
        /// doc).
        len: u32,
    },
    /// Flags on a kind other than audio, or a bit no flag uses.
    BadFlags {
        /// The kind.
        kind: FrameKind,
        /// The flags byte.
        flags: u8,
    },
    /// A JSON body that does not parse as its kind's type, or did not serialize.
    BadJson {
        /// The kind.
        kind: FrameKind,
    },
    /// A PCM body with no newline after its JSON header within [`PCM_HEADER_MAX`] bytes.
    MissingPcmTerminator,
    /// Samples whose byte count is odd.
    OddSamples,
    /// A kind the other end may not send ([`FrameKind::sender`]): the core sending an event, or
    /// the speech process sending audio.
    WrongDirection {
        /// The kind.
        kind: FrameKind,
    },
    /// A frame from the speech process before its `Hello`.
    BeforeHello {
        /// The kind.
        kind: FrameKind,
    },
    /// A second `Hello` on one connection.
    SecondHello,
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownKind(code) => write!(f, "unknown speech frame kind {code}"),
            Self::BadLength { kind, len } => {
                write!(f, "a {kind:?} frame may not be {len} bytes (at most {})", kind.max_len())
            }
            Self::BadFlags { kind, flags } => {
                write!(f, "a {kind:?} frame may not carry flags {flags:#04x}")
            }
            Self::BadJson { kind } => write!(f, "a {kind:?} frame's JSON body is not valid"),
            Self::MissingPcmTerminator => {
                write!(f, "a PCM frame's JSON header has no newline within {PCM_HEADER_MAX} bytes")
            }
            Self::OddSamples => write!(f, "a frame's samples are an odd number of bytes"),
            Self::WrongDirection { kind } => {
                write!(f, "a {kind:?} frame came from an end that may not send it")
            }
            Self::BeforeHello { kind } => {
                write!(f, "a {kind:?} frame came before the speech process's Hello")
            }
            Self::SecondHello => write!(f, "a second Hello came on one connection"),
        }
    }
}

impl std::error::Error for FrameError {}

impl FrameHeader {
    /// The header's size on the wire.
    pub const SIZE: usize = 32;

    /// The header as wire bytes.
    #[must_use]
    pub fn encode(&self) -> [u8; Self::SIZE] {
        let mut out = [0_u8; Self::SIZE];
        let parts: [&[u8]; 6] = [
            &[self.kind],
            &[self.flags],
            &self.source.to_le_bytes(),
            &self.len.to_le_bytes(),
            &self.seq.to_le_bytes(),
            &self.turn,
        ];
        let mut slots = out.iter_mut();
        for byte in parts.into_iter().flatten() {
            if let Some(slot) = slots.next() {
                *slot = *byte;
            }
        }
        out
    }

    /// Reads a header and checks its kind, length and flags before the caller allocates the
    /// body.
    pub fn decode(bytes: &[u8; Self::SIZE]) -> Result<(FrameKind, Self), FrameError> {
        let [kind, flags, s0, s1, l0, l1, l2, l3, q0, q1, q2, q3, q4, q5, q6, q7, turn @ ..] =
            *bytes;
        let header = Self {
            kind,
            flags,
            source: u16::from_le_bytes([s0, s1]),
            len: u32::from_le_bytes([l0, l1, l2, l3]),
            seq: u64::from_le_bytes([q0, q1, q2, q3, q4, q5, q6, q7]),
            turn,
        };
        Ok((header.check()?, header))
    }

    /// The header's kind, once its kind, length and flags are allowed.
    fn check(&self) -> Result<FrameKind, FrameError> {
        let kind = FrameKind::from_code(self.kind).ok_or(FrameError::UnknownKind(self.kind))?;
        let (len_ok, flags_ok) = match kind {
            FrameKind::Audio => {
                (self.len == AUDIO_FRAME_BYTES, AudioFlags::from_bits(self.flags).is_some())
            }
            FrameKind::Command
            | FrameKind::Event
            | FrameKind::Pcm
            | FrameKind::Ping
            | FrameKind::Pong
            | FrameKind::Hello => (self.len <= kind.max_len(), self.flags == 0),
        };
        if !len_ok {
            Err(FrameError::BadLength { kind, len: self.len })
        } else if !flags_ok {
            Err(FrameError::BadFlags { kind, flags: self.flags })
        } else {
            Ok(kind)
        }
    }
}

/// The body of a command frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SpeechCommandFrame {
    /// Correlation.
    pub ctx: TraceCtx,
    /// The core's span the command belongs to.
    pub span: u64,
    /// The command.
    pub cmd: SpeechCmd,
}

/// The body of an event frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SpeechEventFrame {
    /// Correlation.
    pub ctx: TraceCtx,
    /// The speech process's span the event belongs to.
    pub span: u64,
    /// The event.
    pub event: VoiceEvent,
}

/// The JSON part of a PCM frame; the samples follow it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PcmHeader {
    /// The utterance.
    pub speak: SpeakId,
    /// Its clause.
    pub clause: u16,
    /// The samples' rate, Hz.
    pub sample_rate: u32,
}

/// The body of a hello frame: the per-session token the core put in the speech process's
/// environment. The speech process sends it only after checking that the pipe's server is the
/// core's process, and the transport compares it (section 3.3.7). The token is a
/// [`SessionToken`], like the dispatcher pipe's, so `Debug` hides it, `==` compares every byte,
/// and recordings replace it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpeechHelloFrame {
    /// The token.
    pub token: SessionToken,
}

/// The languages a component handles, as BCP 47 tags, reported by the component itself: a
/// speech stage from its model's entry in `models.toml`, a brain backend or worker driver for
/// its resolved model (the Claude backend and driver report `Any`). Eileen's code holds no list
/// of supported languages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LanguageSupport {
    /// Any language.
    Any,
    /// These languages.
    Listed(Vec<String>),
}

/// From the speech process.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VoiceEvent {
    /// Speech began; the speech process minted the turn.
    SpeechStarted {
        /// The turn.
        turn: TurnId,
        /// The audio source.
        source: u16,
        /// The speech began in a replayed audio frame ([`AudioFlags::REPLAYED`]): heard late,
        /// so the turn is addressed only by the name and never answers an approval, a question
        /// or a confirm step (BUILD.md section 2.8).
        replayed: bool,
        /// The number of the Audio frame the turn's ID was minted at (its `seq`, decision D81),
        /// however late the start is sent. The core judges a call by it (BUILD.md section 2.8,
        /// decision D107).
        frame: u64,
    },
    /// A partial transcript; it reaches only the HUD state while it is current.
    Partial {
        /// The turn.
        turn: TurnId,
        /// The text so far.
        text: Personal<String>,
        /// Whether the recognizer will not change it.
        stable: bool,
    },
    /// Speech stopped (the turn may continue).
    SpeechEnded {
        /// The turn.
        turn: TurnId,
    },
    /// The turn ended, with its final transcript.
    EndOfTurn {
        /// The turn.
        turn: TurnId,
        /// The final transcript.
        text: Personal<String>,
        /// The end-of-turn model's confidence, percent.
        smart_turn_pct: u8,
        /// Silence before the end, ms.
        silence_ms: u32,
        /// The recognizer's confidence, percent.
        asr_confidence_pct: u8,
        /// Why the turn ended.
        reason: TurnEndReason,
        /// The audio source.
        source: u16,
        /// The active speech level: the median RMS of the turn's VAD-speech frames,
        /// echo-cancelled, before Eileen's input gain, in dBFS.
        level_db: i16,
        /// The number of the last Audio frame the turn heard, however late the end is sent. With
        /// the start's frame it bounds the frames the turn was heard in (BUILD.md section 2.8,
        /// decision D107).
        frame: u64,
    },
    /// After the first-run clip is measured; `None` after "forget my voice".
    Calibration(Option<VoiceCalibration>),
    /// A barge-in window while Eileen speaks.
    BargeInWindow {
        /// The utterance being spoken.
        speak: SpeakId,
        /// The window's number since playback began.
        window: u8,
        /// The probability the user is speaking to interrupt, percent.
        prob_pct: u8,
    },
    /// A clause is synthesized and its PCM sent.
    ClauseReady {
        /// The utterance.
        speak: SpeakId,
        /// The clause.
        clause: u16,
        /// Its characters.
        chars: u32,
        /// Its samples.
        samples: u32,
    },
    /// Every clause of the utterance is synthesized.
    SpeakDone {
        /// The utterance.
        speak: SpeakId,
    },
    /// An embedding the core asked for.
    Embedding {
        /// The request.
        request: u64,
        /// The vector.
        vector: Vec<f32>,
    },
    /// A check the core asked for: name recognisability, speaker match, clone timing.
    CheckResult {
        /// The request.
        request: u64,
        /// The result.
        result: SpeechCheck,
    },
    /// The speaker check's score for a turn, only if the check is adopted and enrolled.
    SpeakerMatch {
        /// The turn.
        turn: TurnId,
        /// The score, percent.
        score_pct: u8,
    },
    /// Real-time factor per engine, per mille.
    Health {
        /// Engine name to real-time factor.
        rtf_by_engine: BTreeMap<String, u16>,
    },
    /// Sent by the audio component, not the speech process: the answer to
    /// `AudioCmd::MicElsewhere`. From frame `frame` on, another app holds the microphone
    /// (`held`) or no longer does. Every event caused by a frame at or after `frame` reaches the
    /// core after this one (BUILD.md section 2.8, decision D107).
    MicElsewhereAt {
        /// Whether another app now holds the microphone.
        held: bool,
        /// The first frame captured after the change was stamped.
        frame: u64,
    },
    /// Eileen has no voice for as long as this speech process lives, so replies are only shown:
    /// sent once, at the start of the connection or when the voice stops working. Listening goes on.
    VoiceLost {
        /// Why.
        why: VoiceLoss,
    },
    /// Whether what is said without the name can be judged (BUILD.md section 2.8, decision D113):
    /// sent once the judge was to be loaded, and when that changes. Until it comes, nothing can.
    Judge(JudgeState),
    /// The answer to `SpeechCmd::Judge`.
    Judged {
        /// The turn that was asked about.
        turn: TurnId,
        /// Whether its words were meant for Eileen.
        verdict: Judgement,
    },
}

/// Whether the judge of unnamed speech can be asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JudgeState {
    /// It is loaded.
    Ready,
    /// Files of its model are missing.
    FilesMissing,
    /// Its files are here, and it did not load.
    NotLoaded,
}

/// Whether words said without the name were meant for Eileen, by the thresholds that the judge's
/// model was adopted with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Judgement {
    /// They were not.
    No,
    /// Nobody could tell from the words.
    Unsure,
    /// They were.
    Yes,
}

/// Why the speech process has no voice, as far as it matters to what the person can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VoiceLoss {
    /// Files of its model are not in the data folder; `eileen-speech setup` fetches them.
    FilesMissing,
    /// Its files are there, and it did not load, or not in time.
    NotLoaded,
    /// It loaded and then failed too often. The process ends for it once nothing is said, and the
    /// next one loads the voice again.
    Stopped,
}

/// Why a turn ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TurnEndReason {
    /// The end-of-turn model said the user finished.
    SmartTurn,
    /// The silence limit passed.
    Silence,
    /// The turn reached its maximum length.
    MaxLength,
    /// The dictation key was released.
    KeyReleased,
    /// The microphone was muted.
    Muted,
}

/// The listening half of the first run's calibration (section 2.8), as stored in
/// `calibration.toml`: the addressee score's level reference and the name matcher's extra
/// aliases reach the core only through this type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VoiceCalibration {
    /// The user's active speech level, dBFS.
    pub level_ref_db: i16,
    /// The room's noise floor, dBFS.
    pub noise_floor_db: i16,
    /// How the recognizer hears the assistant's name in this voice.
    pub name_aliases: Vec<Personal<String>>,
}

/// A check the core asks the speech process to run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpeechCheckRequest {
    /// Can the recognizer pick this name out of speech?
    NameRecognisable {
        /// The name.
        name: String,
    },
    /// Does the speaker of a turn match the enrolled voice?
    SpeakerMatch {
        /// The turn.
        turn: TurnId,
    },
    /// How fast does a cloned voice start speaking?
    CloneTiming {
        /// The voice.
        voice: String,
    },
    /// Does a voice render faster than real time?
    VoiceRealtime {
        /// The voice.
        voice: String,
        /// The engine.
        engine: Option<String>,
    },
}

/// A check's result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpeechCheck {
    /// Whether the name was recognised in synthesized test sentences.
    NameRecognisable {
        /// Whether it passed.
        passed: bool,
        /// How many test sentences recognised it.
        hits: u8,
        /// Of how many.
        tries: u8,
    },
    /// The speaker check's score.
    SpeakerMatch {
        /// The score, percent.
        score_pct: u8,
    },
    /// Time to the first audio of a cloned voice.
    CloneTiming {
        /// Time to first audio, ms.
        ttfa_ms: u32,
    },
    /// A voice's real-time factor.
    VoiceRealtime {
        /// Per mille.
        rtf_per_mille: u16,
    },
    /// The check could not run.
    Unavailable {
        /// Why.
        reason: String,
    },
}

/// To the speech process.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpeechCmd {
    /// Speak an utterance, clause by clause.
    Speak {
        /// The utterance.
        speak: SpeakId,
        /// The voice.
        voice: String,
        /// The clauses, in order.
        clauses: Vec<String>,
        /// The whole line, for engines that read ahead.
        whole_line: String,
    },
    /// Stop synthesizing an utterance.
    Cancel {
        /// The utterance.
        speak: SpeakId,
    },
    /// Continue an utterance after a pause.
    Resume {
        /// The utterance.
        speak: SpeakId,
    },
    /// Change how the speech process listens.
    SetMode(ListenMode),
    /// Words the recognizer should favour (the assistant's name, app names).
    SetHotwords {
        /// The words.
        words: Vec<String>,
    },
    /// Embed an utterance for the semantic matcher.
    Embed {
        /// The request.
        request: u64,
        /// The utterance.
        text: Personal<String>,
    },
    /// Run a check.
    Check {
        /// The request.
        request: u64,
        /// The check.
        check: SpeechCheckRequest,
    },
    /// Judge whether a turn's words, said without the name, were meant for Eileen (BUILD.md
    /// section 2.8, decision D113). `VoiceEvent::Judged` answers; no answer counts as not sure.
    Judge {
        /// The turn, which the answer names.
        turn: TurnId,
        /// Its last words, at most [`JUDGE_CHARS`] characters.
        said: Personal<String>,
        /// What was said in the minute before it, the oldest first, at most [`JUDGE_LINES`].
        before: Vec<SaidBefore>,
    },
    /// Load a model.
    LoadModel {
        /// The model's name in `models.toml`.
        model: String,
    },
    /// Unload a model.
    UnloadModel {
        /// The model's name in `models.toml`.
        model: String,
    },
    /// Start an enrollment.
    Enroll {
        /// What to enroll.
        kind: EnrollKind,
    },
    /// Clone a voice from the recording just made.
    CloneFromRecording {
        /// The new voice's name.
        voice: String,
    },
    /// Delete a voice and its files.
    DeleteVoice {
        /// The voice.
        name: String,
    },
}

/// The most characters of a turn, or of a line before it, that the judge of unnamed speech reads.
pub const JUDGE_CHARS: usize = 500;

/// The most lines before a turn that the judge of unnamed speech reads.
pub const JUDGE_LINES: usize = 4;

/// A line said shortly before the words to judge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SaidBefore {
    /// Who said it, and to whom.
    pub by: SaidBy,
    /// The words, at most the last [`JUDGE_CHARS`] characters of them.
    pub text: Personal<String>,
    /// How long before the words to judge it ended, milliseconds.
    pub ms_ago: u32,
}

/// Who said a line, as far as the core knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SaidBy {
    /// Eileen.
    Eileen,
    /// Somebody, to Eileen.
    ToEileen,
    /// Somebody, and not to Eileen as far as she knows.
    Someone,
}

/// How the speech process listens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ListenMode {
    /// Turns for the conversation.
    Conversation,
    /// Dictation into a field: no addressee gate, the key ends the turn.
    Dictation,
    /// An enrollment or the first-run clip.
    Enrollment,
}

/// What an enrollment records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EnrollKind {
    /// The speaker check's voice print.
    SpeakerCheck,
    /// A voice to clone.
    Clone,
}

pub(crate) fn register(r: &mut Registry) {
    r.add::<FrameHeader>();
    r.add::<FrameKind>();
    r.add::<SpeechCommandFrame>();
    r.add::<SpeechEventFrame>();
    r.add::<PcmHeader>();
    r.add::<SpeechHelloFrame>();
    r.add::<LanguageSupport>();
    r.add::<VoiceEvent>();
    r.add::<VoiceLoss>();
    r.add::<JudgeState>();
    r.add::<Judgement>();
    r.add::<SaidBefore>();
    r.add::<SaidBy>();
    r.add::<TurnEndReason>();
    r.add::<VoiceCalibration>();
    r.add::<SpeechCheckRequest>();
    r.add::<SpeechCheck>();
    r.add::<SpeechCmd>();
    r.add::<ListenMode>();
    r.add::<EnrollKind>();
    r.add::<EngineManifest>();
}

#[cfg(test)]
mod tests {
    use super::{AUDIO_FRAME_BYTES, FrameError, FrameHeader, FrameKind};

    fn header(kind: u8, len: u32) -> FrameHeader {
        FrameHeader { kind, flags: 0, source: 2, len, seq: 0x0102_0304_0506_0708, turn: [9; 16] }
    }

    #[test]
    fn the_header_is_32_bytes_in_memory_and_on_the_wire() {
        assert_eq!(size_of::<FrameHeader>(), FrameHeader::SIZE, "repr(C) size");
        let bytes = header(2, 10).encode();
        assert_eq!(bytes[..8], [2, 0, 2, 0, 10, 0, 0, 0], "kind, flags, source, len");
        assert_eq!(bytes[8..16], [8, 7, 6, 5, 4, 3, 2, 1], "seq, little-endian");
        assert_eq!(bytes[16..], [9; 16], "turn");
    }

    #[test]
    fn decode_round_trips_every_kind() {
        for kind in FrameKind::ALL {
            let len = if kind == FrameKind::Audio { AUDIO_FRAME_BYTES } else { 0 };
            let sent = header(kind.code(), len);
            assert_eq!(FrameHeader::decode(&sent.encode()), Ok((kind, sent)), "{kind:?}");
        }
    }

    #[test]
    fn decode_checks_the_length_before_any_allocation() {
        let too_long = header(FrameKind::Pcm.code(), 1024 * 1024 + 1);
        assert_eq!(
            FrameHeader::decode(&too_long.encode()),
            Err(FrameError::BadLength { kind: FrameKind::Pcm, len: 1024 * 1024 + 1 }),
            "pcm over 1 MiB"
        );
        let short_audio = header(FrameKind::Audio.code(), 1022);
        assert!(FrameHeader::decode(&short_audio.encode()).is_err(), "audio is exactly 1024");
        let ping_body = header(FrameKind::Ping.code(), 1);
        assert!(FrameHeader::decode(&ping_body.encode()).is_err(), "ping has no body");
        assert_eq!(
            FrameHeader::decode(&header(0, 0).encode()),
            Err(FrameError::UnknownKind(0)),
            "kind 0"
        );
    }
}
