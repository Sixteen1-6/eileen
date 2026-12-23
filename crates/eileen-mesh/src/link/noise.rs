//! `snow`, as the link uses it: one suite, ephemeral keys handed in by the caller, and no
//! all-zero key agreement.

use snow::params::{CipherChoice, DHChoice, HashChoice};
use snow::resolvers::{CryptoResolver, DefaultResolver};
use snow::types::{Cipher, Dh, Hash, Random};
use snow::{Builder, Error, HandshakeState};

use super::LinkError;
use super::keys::{KEY_BYTES, MachineKeys, PublicKey};

const PAIR: &str = "Noise_XXpsk3_25519_ChaChaPoly_BLAKE2s";
const LINK: &str = "Noise_KK_25519_ChaChaPoly_BLAKE2s";

/// Which handshake to run, with what it needs beyond this machine's own keys.
pub(super) enum Pattern<'a> {
    /// First meeting, authenticated by the code's key.
    Pair(&'a [u8; KEY_BYTES]),
    /// Every later connection, between pinned keys.
    Link(&'a PublicKey),
}

/// One side of a handshake. `prologue` is everything both ends said before it, so a changed
/// byte there fails the handshake.
pub(super) fn handshake(
    pattern: &Pattern<'_>,
    dials: bool,
    keys: &MachineKeys,
    ephemeral: [u8; KEY_BYTES],
    prologue: &[u8],
) -> Result<HandshakeState, LinkError> {
    let build = || {
        let name = match pattern {
            Pattern::Pair(_) => PAIR,
            Pattern::Link(_) => LINK,
        };
        let builder = Builder::with_resolver(name.parse()?, Box::new(Suite { ephemeral }))
            .local_private_key(keys.secret())?
            .prologue(prologue)?;
        let builder = match pattern {
            Pattern::Pair(key) => builder.psk(3, key)?,
            Pattern::Link(peer) => builder.remote_public_key(peer.as_bytes())?,
        };
        if dials { builder.build_initiator() } else { builder.build_responder() }
    };
    build().map_err(|_: Error| LinkError::Crypto)
}

/// The default primitives, with the caller's ephemeral key and [`Contributory`] agreement.
pub(super) struct Suite {
    pub(super) ephemeral: [u8; KEY_BYTES],
}

impl CryptoResolver for Suite {
    fn resolve_rng(&self) -> Option<Box<dyn Random>> {
        Some(Box::new(Once(Some(self.ephemeral))))
    }

    fn resolve_dh(&self, choice: &DHChoice) -> Option<Box<dyn Dh>> {
        let dh: Box<dyn Dh> = Box::new(Contributory(DefaultResolver.resolve_dh(choice)?));
        Some(dh)
    }

    fn resolve_hash(&self, choice: &HashChoice) -> Option<Box<dyn Hash>> {
        DefaultResolver.resolve_hash(choice)
    }

    fn resolve_cipher(&self, choice: &CipherChoice) -> Option<Box<dyn Cipher>> {
        DefaultResolver.resolve_cipher(choice)
    }
}

/// Randomness that serves one ephemeral key and then fails, so no key is ever used twice.
struct Once(Option<[u8; KEY_BYTES]>);

impl Random for Once {
    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), Error> {
        let bytes = self.0.take().filter(|key| key.len() == dest.len()).ok_or(Error::Rng)?;
        dest.copy_from_slice(&bytes);
        Ok(())
    }
}

/// X25519 that refuses an all-zero result (RFC 7748 section 6.1), which `snow` leaves to its
/// caller: a low-order key pinned once would let anyone connect as its machine.
struct Contributory(Box<dyn Dh>);

impl Dh for Contributory {
    fn name(&self) -> &'static str {
        self.0.name()
    }

    fn pub_len(&self) -> usize {
        self.0.pub_len()
    }

    fn priv_len(&self) -> usize {
        self.0.priv_len()
    }

    fn set(&mut self, privkey: &[u8]) {
        self.0.set(privkey);
    }

    fn generate(&mut self, rng: &mut dyn Random) -> Result<(), Error> {
        self.0.generate(rng)
    }

    fn pubkey(&self) -> &[u8] {
        self.0.pubkey()
    }

    fn privkey(&self) -> &[u8] {
        self.0.privkey()
    }

    fn dh(&self, pubkey: &[u8], out: &mut [u8]) -> Result<(), Error> {
        self.0.dh(pubkey, out)?;
        let shared = out.get(..self.0.dh_len()).ok_or(Error::Dh)?;
        if shared.iter().fold(0, |all, byte| all | byte) == 0 { Err(Error::Dh) } else { Ok(()) }
    }
}
