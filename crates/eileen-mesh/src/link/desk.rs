//! The one pairing offer a machine has open.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::keys::{Fingerprint, PairingCode};

/// How long a code stays good (decision D96).
pub const CODE_LIFETIME: Duration = Duration::from_secs(60);

/// A code that waits for the other machine. Every connection that asks to pair tries it, and the
/// first that proves it holds the code uses it up ([`Offer::claim`]).
///
/// A try that fails costs nothing: with 100 bits, a stranger who tries for the whole minute has
/// no chance. If it did cost something, any stranger who can reach this machine could keep its
/// person from ever pairing.
#[derive(Debug, Clone)]
pub struct Offer(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    code: PairingCode,
    expected: Option<Fingerprint>,
    used: AtomicBool,
}

impl Offer {
    /// Uses the code up for a connection that proved it holds it. `false` when another did
    /// before, or when the offer was withdrawn meanwhile.
    #[must_use]
    pub fn claim(&self) -> bool {
        !self.0.used.swap(true, Ordering::AcqRel)
    }

    pub(super) fn code(&self) -> &PairingCode {
        &self.0.code
    }

    pub(super) fn expected(&self) -> Option<Fingerprint> {
        self.0.expected
    }
}

/// Where a listener keeps its pairing offer. The times it is given count sleep too
/// ([`crate::elapsed::Elapsed`]): a code's minute does not wait for a computer that sleeps.
#[derive(Debug, Default)]
pub struct Desk {
    offer: Option<(Offer, Duration)>,
}

impl Desk {
    /// Opens an offer at `now`, in place of any other. `expected` is the fingerprint the QR code
    /// carried, when the code came from one. Gives the offer too, which can be taken back alone:
    /// claim it.
    ///
    /// While it is open, whoever can connect learns this machine's public key, which is what the
    /// other machine is to pin.
    pub fn open(
        &mut self,
        code: PairingCode,
        expected: Option<Fingerprint>,
        now: Duration,
    ) -> Offer {
        self.withdraw();
        let offer = Offer(Arc::new(Inner { code, expected, used: AtomicBool::new(false) }));
        self.offer = Some((offer.clone(), now.saturating_add(CODE_LIFETIME)));
        offer
    }

    /// Withdraws the offer, if one is open, also from the connections that try it now.
    pub fn withdraw(&mut self) {
        if let Some((offer, _)) = self.offer.take() {
            _ = offer.claim();
        }
    }

    /// The offer for a connection that asks to pair at `now`, if one is open. A connection that
    /// asked in time may finish a little later.
    #[must_use]
    pub fn offer(&self, now: Duration) -> Option<Offer> {
        let (offer, until) = self.offer.as_ref()?;
        (now < *until && !offer.0.used.load(Ordering::Acquire)).then(|| offer.clone())
    }
}
