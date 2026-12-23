//! The one pairing offer a machine has open.

use std::time::Duration;

use super::keys::{Fingerprint, PairingCode};

/// How long a code stays good (decision D96).
pub const CODE_LIFETIME: Duration = Duration::from_secs(60);
/// The wait after a first failed attempt; each further failure doubles it.
pub const BACKOFF_FIRST: Duration = Duration::from_secs(5);
/// The longest wait between two offers.
pub const BACKOFF_MOST: Duration = Duration::from_secs(300);

/// A code that waits for the other machine, for one attempt.
#[derive(Debug)]
pub struct Offer {
    pub(super) code: PairingCode,
    pub(super) expected: Option<Fingerprint>,
}

/// Where a listener keeps its pairing offer. It hands the offer to one connection and counts
/// that attempt as failed until [`Desk::paired`] says otherwise, so an attempt that crashes or
/// hangs up is a failure too.
#[derive(Debug, Default)]
pub struct Desk {
    offer: Option<(Offer, Duration)>,
    failures: u32,
    open_from: Duration,
}

impl Desk {
    /// Opens an offer at `now`, in place of any other. `expected` is the fingerprint the QR code
    /// carried, when the code came from one. After failed attempts it returns how long to wait.
    pub const fn open(
        &mut self,
        code: PairingCode,
        expected: Option<Fingerprint>,
        now: Duration,
    ) -> Result<(), Duration> {
        let wait = self.open_from.saturating_sub(now);
        if !wait.is_zero() {
            return Err(wait);
        }
        self.offer = Some((Offer { code, expected }, now.saturating_add(CODE_LIFETIME)));
        Ok(())
    }

    /// Withdraws the offer, if one is open.
    pub const fn withdraw(&mut self) {
        self.offer = None;
    }

    /// Hands the open offer to the connection that asked to pair at `now`. The next one finds
    /// none.
    pub fn take(&mut self, now: Duration) -> Option<Offer> {
        let (offer, until) = self.offer.take()?;
        if now >= until {
            return None;
        }
        let doubled = BACKOFF_FIRST.saturating_mul(2_u32.saturating_pow(self.failures));
        self.open_from = now.saturating_add(doubled.min(BACKOFF_MOST));
        self.failures = self.failures.saturating_add(1);
        Some(offer)
    }

    /// The attempt the last offer went to has paired.
    pub const fn paired(&mut self) {
        self.failures = 0;
        self.open_from = Duration::ZERO;
    }
}
