//! The few bytes two machines exchange before any encryption, so that the encryption itself can
//! change.
//!
//! The dialer says what the connection is for and every link version it speaks; the listener
//! answers with one. Each is [`MAGIC`], a length and that many bytes. This is the only part of
//! the link that every version must share, so it is kept small and open: bytes after the known
//! ones are ignored, and a version nobody knows is passed over. Both messages go whole into the
//! handshake's prologue, whatever the version, so an attacker who edits one to force an older
//! version fails the handshake instead.
//!
//! So that no listener comes to depend on seeing only known versions, every dialer also offers
//! one drawn from a reserved range (RFC 8701's idea for TLS).

use super::{LinkError, Split};

/// What opens both messages.
pub const MAGIC: [u8; 6] = *b"EILEEN";
/// The link versions this build speaks, the preferred one first.
pub const VERSIONS: [u8; 1] = [1];
/// The most bytes after a message's length.
pub const MAX_BODY_BYTES: usize = 64;
/// Versions from here up are never assigned.
const RESERVED: u8 = 0xf0;
/// The answer that names no version in common.
const NONE_IN_COMMON: u8 = 0;

/// What a connection is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// Two machines meet for the first time, with a code.
    Pair,
    /// Two paired machines talk.
    Link,
}

/// A dialer's opening message, read by the listener.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hello {
    purpose: Purpose,
    version: Option<u8>,
    raw: Vec<u8>,
}

impl Hello {
    /// Reads the opening message from the bytes received so far. `Ok(None)` asks for more;
    /// `Ok(Some((hello, n)))` means the first `n` bytes were the message.
    pub fn read(received: &[u8]) -> Result<Option<(Self, usize)>, LinkError> {
        let Some((body, raw)) = message(received)? else {
            return Ok(None);
        };
        let (purpose, rest) = body.split_first().ok_or(LinkError::Hello)?;
        let purpose = match purpose {
            1 => Purpose::Pair,
            2 => Purpose::Link,
            _ => return Err(LinkError::Hello),
        };
        let (count, rest) = rest.split_first().ok_or(LinkError::Hello)?;
        let offered = rest.get(..usize::from(*count)).ok_or(LinkError::Hello)?;
        let version = VERSIONS.into_iter().find(|version| offered.contains(version));
        Ok(Some((Self { purpose, version, raw: raw.to_vec() }, raw.len())))
    }

    /// What the dialer wants.
    #[must_use]
    pub const fn purpose(&self) -> Purpose {
        self.purpose
    }

    /// The best version both ends speak. With `None`, write [`Hello::answer`] and hang up: it
    /// tells the dialer that one of the two needs an update.
    #[must_use]
    pub const fn version(&self) -> Option<u8> {
        self.version
    }

    /// The listener's answer.
    #[must_use]
    pub fn answer(&self) -> Vec<u8> {
        framed(&[self.version.unwrap_or(NONE_IN_COMMON)])
    }

    /// Both messages, for the prologue.
    pub(super) fn prologue(&self) -> Vec<u8> {
        [self.raw.as_slice(), &self.answer()].concat()
    }
}

/// The dialer's opening message, offering every version here and one reserved version.
pub(super) fn open(purpose: Purpose, random: u8) -> Vec<u8> {
    let purpose = match purpose {
        Purpose::Pair => 1,
        Purpose::Link => 2,
    };
    let mut offered = vec![RESERVED | random];
    offered.extend(VERSIONS);
    let count = u8::try_from(offered.len()).unwrap_or(u8::MAX);
    framed(&[&[purpose, count], offered.as_slice()].concat())
}

/// Reads the listener's answer: the version it chose and the answer's whole length.
pub(super) fn read_answer(received: &[u8]) -> Result<Option<(u8, usize)>, LinkError> {
    let Some((body, raw)) = message(received)? else {
        return Ok(None);
    };
    match body.first() {
        Some(&NONE_IN_COMMON) => Err(LinkError::NoCommonVersion),
        Some(version) if VERSIONS.contains(version) => Ok(Some((*version, raw.len()))),
        _ => Err(LinkError::Hello),
    }
}

/// The body and the whole of the message `received` starts with, once all of it is there.
fn message(received: &[u8]) -> Result<Split<'_>, LinkError> {
    if received.iter().zip(&MAGIC).any(|(got, wanted)| got != wanted) {
        return Err(LinkError::Hello);
    }
    let Some(length) = received.get(MAGIC.len()).map(|length| usize::from(*length)) else {
        return Ok(None);
    };
    if length > MAX_BODY_BYTES {
        return Err(LinkError::Hello);
    }
    let start = MAGIC.len() + 1;
    let body = received.get(start..start + length);
    Ok(body.zip(received.get(..start + length)))
}

fn framed(body: &[u8]) -> Vec<u8> {
    let length = u8::try_from(body.len()).unwrap_or(u8::MAX);
    [MAGIC.as_slice(), &[length], body].concat()
}
