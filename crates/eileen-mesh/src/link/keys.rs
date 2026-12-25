//! What a machine is to another: its key pair and its fingerprint, the one-use code that pairs two
//! machines, and the value that both people compare then.
//!
//! # What two people compare
//!
//! Somebody who saw the code can sit between two machines and pair with each. If each of the two
//! showed the fingerprint of the machine it met, both would show the same one, that stranger's. So
//! both show one value of the two keys at the ends of their link ([`Comparison`]). It is the same
//! on both only if nobody sits between them, and that is all a person has to look for.
//!
//! It is as long as a fingerprint because a stranger can search beforehand. A machine keeps its
//! key for good and tells it to whoever connects while a code is on show, so it is no secret. The
//! stranger needs one key of their own towards each of the two, and can try many until the two
//! values agree. With 125 bits that takes about 2^62 keys for each side. With 32 bits it would take
//! 2^16, and a computer makes those in seconds.

use std::fmt;

use snow::params::DHChoice;
use snow::resolvers::{CryptoResolver as _, DefaultResolver};
use thiserror::Error;

use super::LinkError;

/// The length of an X25519 key.
pub const KEY_BYTES: usize = 32;
/// The characters of a pairing code, five bits each: 100 bits (decision D96).
pub const CODE_CHARS: usize = 20;
/// The characters of a fingerprint, five bits each: 125 bits.
pub const FINGERPRINT_CHARS: usize = 25;
/// The characters of a comparison, five bits each: 125 bits. The module says why no fewer.
const COMPARISON_CHARS: usize = 25;

/// Crockford's base32: no I, L, O or U, so a code read aloud or typed has one spelling.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE_CONTEXT: &str = "eileen mesh 2026-12-23 pairing code to pre-shared key";
const FINGERPRINT_CONTEXT: &str = "eileen mesh 2026-12-23 machine key fingerprint";
const COMPARISON_CONTEXT: &str = "eileen mesh 2026-12-24 comparison of two machine keys";

/// A machine's public key: what the other machines pin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PublicKey([u8; KEY_BYTES]);

impl PublicKey {
    /// The key with these bytes, as a pin was stored.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; KEY_BYTES]) -> Self {
        Self(bytes)
    }

    /// The key's bytes, to store a pin.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; KEY_BYTES] {
        &self.0
    }

    /// The fingerprint a QR code carries and a list of machines shows. Two people who pair their
    /// machines compare a [`Comparison`] instead.
    #[must_use]
    pub fn fingerprint(&self) -> Fingerprint {
        Fingerprint(symbols(blake3::derive_key(FINGERPRINT_CONTEXT, &self.0)))
    }
}

/// A short form of a machine's public key.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Fingerprint([u8; FINGERPRINT_CHARS]);

impl Fingerprint {
    /// Reads a fingerprint as [`fmt::Display`] writes it, in any case and grouping.
    pub fn parse(text: &str) -> Result<Self, TextError> {
        read_symbols(text).map(Self)
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&grouped(&self.0))
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fingerprint({self})")
    }
}

/// What both people compare when two machines pair: one value of both keys. Each says yes only if
/// the other machine shows the same.
///
/// It is hashed under a label of its own, so it is nobody's fingerprint.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Comparison([u8; COMPARISON_CHARS]);

impl Comparison {
    /// What the machines with these two keys show, whichever of the two it is.
    #[must_use]
    pub fn of(one: PublicKey, other: PublicKey) -> Self {
        let keys = [one.min(other).0, one.max(other).0];
        Self(symbols(blake3::derive_key(COMPARISON_CONTEXT, keys.as_flattened())))
    }
}

impl fmt::Display for Comparison {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&grouped(&self.0))
    }
}

impl fmt::Debug for Comparison {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Comparison({self})")
    }
}

/// This machine's own key pair. It has no [`Clone`] and its [`fmt::Debug`] shows no secret.
pub struct MachineKeys {
    secret: [u8; KEY_BYTES],
    public: PublicKey,
}

impl MachineKeys {
    /// The key pair of a secret: drawn once from the OS's generator, then read back from
    /// Eileen's data folder.
    pub fn from_secret(secret: [u8; KEY_BYTES]) -> Result<Self, LinkError> {
        let mut dh = DefaultResolver.resolve_dh(&DHChoice::Curve25519).ok_or(LinkError::Crypto)?;
        dh.set(&secret);
        let public = dh.pubkey().try_into().map_err(|_| LinkError::Crypto)?;
        Ok(Self { secret, public: PublicKey(public) })
    }

    /// The half other machines pin.
    #[must_use]
    pub const fn public(&self) -> PublicKey {
        self.public
    }

    /// A copy for a dialer to hold until the listener answers.
    pub(super) const fn copy(&self) -> Self {
        Self { secret: self.secret, public: self.public }
    }

    pub(super) const fn secret(&self) -> &[u8; KEY_BYTES] {
        &self.secret
    }
}

impl fmt::Debug for MachineKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MachineKeys").field("public", &self.public).finish_non_exhaustive()
    }
}

/// The one-use code that pairs two machines. Its [`fmt::Debug`] shows no secret; only
/// [`PairingCode::text`] does, for the screen or the QR code.
#[derive(Clone, PartialEq, Eq)]
pub struct PairingCode([u8; CODE_CHARS]);

impl PairingCode {
    /// The code of twenty bytes from the OS's generator, drawn for this pairing alone. Each byte
    /// gives five even bits.
    #[must_use]
    pub fn from_random(bytes: [u8; CODE_CHARS]) -> Self {
        Self(bytes.map(|byte| byte & 0x1f))
    }

    /// Reads a code as a person types it: any case, any spaces or hyphens, O for 0, I or L for 1.
    pub fn parse(text: &str) -> Result<Self, TextError> {
        read_symbols(text).map(Self)
    }

    /// The code to show, in groups of five.
    #[must_use]
    pub fn text(&self) -> String {
        grouped(&self.0)
    }

    /// The pre-shared key both ends derive. A plain hash is enough, because the code itself has
    /// 100 bits.
    pub(super) fn key(&self) -> [u8; KEY_BYTES] {
        blake3::derive_key(CODE_CONTEXT, &self.0)
    }
}

impl fmt::Debug for PairingCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PairingCode(..)")
    }
}

/// Why a typed code or fingerprint was not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum TextError {
    /// It has too few or too many characters.
    #[error("it needs {wanted} letters and digits")]
    Length {
        /// How many it needs.
        wanted: usize,
    },
    /// A character no code or fingerprint uses.
    #[error("{0:?} is not used in codes")]
    Character(char),
}

/// The first `N` bytes of a hash, five bits of each.
fn symbols<const N: usize>(hash: [u8; KEY_BYTES]) -> [u8; N] {
    let mut out = [0; N];
    for (slot, byte) in out.iter_mut().zip(hash) {
        *slot = byte & 0x1f;
    }
    out
}

fn grouped(symbols: &[u8]) -> String {
    let mut out = String::with_capacity(symbols.len() + symbols.len() / 5);
    for (index, symbol) in symbols.iter().enumerate() {
        if index > 0 && index % 5 == 0 {
            out.push('-');
        }
        let letter = ALPHABET.get(usize::from(*symbol)).copied().unwrap_or(b'?');
        out.push(char::from(letter));
    }
    out
}

fn read_symbols<const N: usize>(text: &str) -> Result<[u8; N], TextError> {
    let mut out = [0; N];
    let mut slots = out.iter_mut();
    for character in text.chars().filter(|c| !matches!(c, ' ' | '-')) {
        let upper = match character.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        };
        let symbol = (0_u8..)
            .zip(ALPHABET)
            .find_map(|(value, letter)| (char::from(*letter) == upper).then_some(value))
            .ok_or(TextError::Character(character))?;
        *slots.next().ok_or(TextError::Length { wanted: N })? = symbol;
    }
    if slots.next().is_some() {
        return Err(TextError::Length { wanted: N });
    }
    Ok(out)
}
