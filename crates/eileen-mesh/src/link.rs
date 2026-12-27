//! The encrypted link between two of a person's computers, without IO (decision D96, BUILD.md
//! section 6.13, stage S1).
//!
//! - [`MachineKeys`], [`Fingerprint`], the one-use [`PairingCode`], and the [`Comparison`] that
//!   tells two people whether somebody sits between their machines.
//! - [`Hello`]: the few open bytes that choose the link's version, so it can be replaced.
//! - [`Desk`]: the one pairing offer a machine has open, for a minute and one machine.
//! - [`Line`]: one connection, from its first byte to its last: the Noise handshake, the proof
//!   that both ends finished it, and the records that carry messages.
//!
//! The caller owns the socket, the clock and the randomness. A [`Line`] takes the bytes that
//! arrived and appends the bytes to write; time is a [`Duration`](std::time::Duration) since any
//! fixed start.
//!
//! # Pairing, then linking
//!
//! Two machines meet once, over `Noise_XXpsk3` with the code as the pre-shared key. The code
//! enters only with the third message, so neither end believes the other's key until an encrypted
//! record from it arrives. Only then does the line name the machine ([`Event::Found`]), and only
//! after each side's person approves does either learn a key to pin ([`Event::Paired`]). Whoever
//! saw the code can prove it too, so each person first compares one value of both keys
//! ([`Comparison`]) with what the other machine shows. The machine that shows the code sends its
//! record second, once no other line can use the code. A pairing line carries nothing else.
//!
//! Every later connection is `Noise_KK` between pinned keys. The dialer does not say who it is:
//! the listener tries its few pinned keys against the first message, so an onlooker learns no
//! fingerprint. That first message can be replayed, so a line is up only once a record proves the
//! dialer is there now. Whoever replays it learns whether this is still the same machine, and no
//! more.
//!
//! # Prior art
//!
//! Read in their code on 2026-12-23: Tailscale `control/controlbase` (71dd0c8), rust-libp2p
//! `transports/noise` (d1d9a59), rust-lightning `ln/peer_channel_encryptor.rs` (e1f7f04), Paseo
//! `packages/relay` (bc15df2) and `snow` 0.10.3.
//!
//! - Taken: a decryption failure ends the connection for good and the version is bound into the
//!   handshake (Tailscale); fresh keys every so many records (Lightning); refusing an all-zero
//!   key agreement (Paseo).
//! - Better here: a version is chosen from a list instead of one being announced; an oversized
//!   record is refused from its header; a stream cut short is told apart from one closed; the
//!   ephemeral key comes from the caller and serves once, so the whole link replays in tests;
//!   a sign of life says what came of the other end's ([`Line::sign`]), so a line that is held
//!   back shows.

mod desk;
mod hello;
mod keys;
mod line;
mod noise;
#[cfg(test)]
mod tests;

use thiserror::Error;

pub use desk::{CODE_LIFETIME, Desk, Offer};
pub use hello::{Hello, MAGIC, MAX_BODY_BYTES, Purpose, VERSIONS};
pub use keys::{
    CODE_CHARS, Comparison, FINGERPRINT_CHARS, Fingerprint, KEY_BYTES, MachineKeys, PairingCode,
    PublicKey, TextError,
};
pub use line::{
    APPROVAL_DEADLINE, Event, Fresh, HANDSHAKE_DEADLINE, Line, MAX_MESSAGE_BYTES, MAX_PEERS,
    MAX_RECORD_BYTES, SendError,
};

/// The first whole piece of what was received, and the other slice its reader needs.
type Split<'a> = Option<(&'a [u8], &'a [u8])>;

/// Why a line ended. The other machine is told nothing: the caller closes the socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum LinkError {
    /// The other end does not open as Eileen does.
    #[error("the other end is not an Eileen this version can read")]
    Hello,
    /// The two share no link version.
    #[error("the two computers share no link version; update Eileen on the older one")]
    NoCommonVersion,
    /// The code differs, or someone else answered.
    #[error("the pairing code did not match")]
    WrongCode,
    /// No pinned machine made this connection.
    #[error("the other computer is not paired with this one")]
    NotPaired,
    /// The code matched, but the key is not the one the QR code named.
    #[error("the other computer's fingerprint is not the expected one")]
    WrongMachine,
    /// Bytes were changed, replayed, dropped or sent out of order.
    #[error("the connection's encrypted data does not check out")]
    Tampered,
    /// A message or record past its limit.
    #[error("the other computer sent more than the link allows")]
    TooLarge,
    /// A record that has no place at this point.
    #[error("the other computer broke the link's protocol: {0}")]
    Protocol(&'static str),
    /// The other end did not finish the handshake, or nobody approved, in time.
    #[error("the other computer took too long")]
    Late,
    /// The line had already ended.
    #[error("the line has ended")]
    Ended,
    /// The Noise library refused a step that cannot fail with the values given here.
    #[error("the link's encryption could not be set up")]
    Crypto,
}
