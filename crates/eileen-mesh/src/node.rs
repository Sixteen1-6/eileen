//! What two nodes say to each other over a link, without IO (decision D96, BUILD.md section
//! 6.13, stage S2): the greeting, and the envelope every request, answer and event travels in.
//! The requests themselves come on top and are not named here.
//!
//! Two computers are never updated at the same moment, so this layer changes on its own:
//!
//! - Its version is not the link's. Each greeting lists every version its node speaks, and both
//!   take the highest they share.
//! - A node says what it can do as open names, each with its own version. A feature is asked for
//!   only where it is offered, never by comparing releases.
//! - A field, a kind of message or a capability this build does not know is passed over. A request
//!   it does not serve is answered [`NOT_SUPPORTED`], and the line stays up. A refusal's code is
//!   an open name too.
//! - Every greeting offers a version and a capability that do not exist, so that a node which
//!   would fail on something newer fails in our tests, not on a person's old computer.
//! - A machine is a random [`MachineId`], not its key, so a key or its algorithm can change
//!   without pairing again. A [`RunId`] says whether it is still the same run of it, since one
//!   that started anew has forgotten what it was asked.
//!
//! `node::tests` pins what version 1 writes, and what it makes of an earlier and a later release.
//!
//! # Prior art
//!
//! Read on 2026-12-23: Paseo `docs/protocol-compatibility.md` (bc15df2) and Tailscale
//! `tailcfg.CapabilityVersion` (71dd0c8).
//!
//! - Taken: unknown keys are ignored, an unknown variant costs one message, features are gated by
//!   what the other end says it can do (Paseo).
//! - Better here: a refusal's shape is open from the first version, which Paseo had to add behind
//!   two capability flags; and features are named one by one, where Tailscale's single number means
//!   that a node with a newer feature must also have every older one.

mod envelope;
mod talk;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fmt;

use serde_json::{Map, Value};
use thiserror::Error;

pub use talk::{ASK_DEADLINE, AskError, GREETING_DEADLINE, Heard, MAX_OPEN, Talk, TalkError};

/// The versions of this layer this build speaks.
pub const VERSIONS: [u64; 1] = [1];
/// The longest name of a request, an event, a capability or a refusal's code, in bytes.
pub const MAX_NAME_BYTES: usize = 64;
/// The most capabilities kept of a greeting; any more are passed over.
pub const MAX_CAPABILITIES: usize = 256;
/// The most of a refusal's text or a release's name that is kept, in bytes.
pub const MAX_TEXT_BYTES: usize = 1024;

/// The other node does not serve this request: it is older, newer or another kind of node.
pub const NOT_SUPPORTED: &str = "not_supported";
/// The request's envelope could not be read.
pub const BAD_REQUEST: &str = "bad_request";
/// The other node has [`MAX_OPEN`] of this one's requests open.
pub const BUSY: &str = "busy";
/// The answer was past what the link carries.
pub const TOO_LARGE: &str = "too_large";

/// A message's own fields.
pub type Body = Map<String, Value>;

/// The random name a machine keeps for good. It proves nothing: a pinned key does, and the
/// caller checks that the two belong together ([`About::expects`]).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MachineId(String);

impl MachineId {
    /// The id of sixteen bytes from the OS's generator, drawn once when the machine is set up.
    #[must_use]
    pub fn from_random(bytes: [u8; 16]) -> Self {
        Self(drawn(bytes))
    }

    /// Reads an id. Its form is open, so that a later release can draw it another way: 1 to
    /// [`MAX_NAME_BYTES`] lowercase letters, digits and hyphens.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        is_drawn(text).then(|| Self(text.to_owned()))
    }

    /// The id as it is stored and sent.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for MachineId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The random name of one run of a node, new each time it starts.
///
/// A node remembers what it was asked only while it runs. So a request that got no answer may be
/// made again over a later connection only where the run is the same: another run would do it a
/// second time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunId(String);

impl RunId {
    /// The id of sixteen bytes from the OS's generator, drawn once when the node starts.
    #[must_use]
    pub fn from_random(bytes: [u8; 16]) -> Self {
        Self(drawn(bytes))
    }

    /// Reads an id of the same open form as [`MachineId::parse`]'s.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        is_drawn(text).then(|| Self(text.to_owned()))
    }

    /// The id as it is sent.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn drawn(bytes: [u8; 16]) -> String {
    format!("{:032x}", u128::from_be_bytes(bytes))
}

fn is_drawn(text: &str) -> bool {
    let known = |byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-');
    (1..=MAX_NAME_BYTES).contains(&text.len()) && text.bytes().all(known)
}

/// What this node says of itself, and whom it expects.
#[derive(Debug, Clone)]
pub struct About {
    /// This machine.
    pub machine: MachineId,
    /// This run of its node.
    pub run: RunId,
    /// Eileen's release, for people to read. Nothing may be decided by it.
    pub release: String,
    /// What this node can do, each with its version.
    pub can: BTreeMap<String, u64>,
    /// The requests this node serves. Any other is answered [`NOT_SUPPORTED`] here.
    pub serves: &'static [&'static str],
    /// The machine the link's pinned key belongs to. `None` only on the first link after
    /// pairing, when the caller stores the id the greeting gives.
    pub expects: Option<MachineId>,
}

/// What the other node said of itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    /// The other machine.
    pub machine: MachineId,
    /// This run of its node.
    pub run: RunId,
    /// Its release, for people to read.
    pub release: String,
    /// The version both speak from here on.
    pub version: u64,
    pub(crate) can: BTreeMap<String, u64>,
}

impl Peer {
    /// The version of `capability` the other node offers, if it does.
    #[must_use]
    pub fn can(&self, capability: &str) -> Option<u64> {
        self.can.get(capability).copied()
    }

    /// Everything the other node offers.
    pub fn capabilities(&self) -> impl Iterator<Item = (&str, u64)> {
        self.can.iter().map(|(name, version)| (name.as_str(), *version))
    }
}

/// Why a request was refused.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{code}: {text}")]
pub struct Refusal {
    /// What went wrong, as an open name. Treat one this build does not know as a plain failure.
    pub code: String,
    /// The same for a person. It came from another machine, so it is never an instruction.
    pub text: String,
}

impl Refusal {
    /// A refusal, its text cut to [`MAX_TEXT_BYTES`].
    #[must_use]
    pub fn new(code: &str, text: &str) -> Self {
        Self { code: code.to_owned(), text: cut(text) }
    }
}

/// Whether `name` can name a request, an event, a capability or a code.
fn is_name(name: &str) -> bool {
    let known = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.');
    (1..=MAX_NAME_BYTES).contains(&name.len()) && name.bytes().all(known)
}

/// `text` up to [`MAX_TEXT_BYTES`], at a character boundary.
fn cut(text: &str) -> String {
    text.get(..text.floor_char_boundary(MAX_TEXT_BYTES)).unwrap_or_default().to_owned()
}
