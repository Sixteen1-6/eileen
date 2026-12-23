//! When to dial a paired computer again after a connection ended (decision D96, stage S1). It
//! reads no clock and no randomness: the caller gives a random byte and waits as told.
//!
//! - A cut, a silence or a computer that is not there: soon, and then every few seconds for as
//!   long as it takes. The longest wait and [`crate::conn::OPEN_DEADLINE`] together stay under
//!   the 10 seconds a link may take to return once the network does (BUILD.md section 6.13).
//! - Anything else, a goodbye or a refusal: now and then. The other Eileen may start again, be
//!   updated or be paired again. It never stops, since whoever sits on the network can forge a
//!   refusal by changing one byte; show the person why the link is down meanwhile.

use std::time::Duration;

use crate::conn::End;
use crate::link::LinkError;
use crate::node::TalkError;

/// The wait after the first failure, doubled by each one after it.
pub const FIRST_WAIT: Duration = Duration::from_millis(250);
/// The longest wait for a computer that is gone.
pub const LONGEST_WAIT: Duration = Duration::from_secs(4);
/// The wait after a goodbye or a refusal.
pub const REFUSED_WAIT: Duration = Duration::from_secs(30);

/// The dials to one computer that failed since it last answered.
#[derive(Debug, Default)]
pub struct Redial {
    failed: u32,
    refused: bool,
}

impl Redial {
    /// The computer greeted.
    pub fn up(&mut self) {
        *self = Self::default();
    }

    /// How long to wait after `end` before the next dial. Up to a quarter of the wait is taken off
    /// by `random`, so that computers cut off together do not all return together.
    pub fn after(&mut self, end: End, random: u8) -> Duration {
        self.refused |= !gone(end);
        let wait = if self.refused {
            REFUSED_WAIT
        } else {
            FIRST_WAIT.saturating_mul(1 << self.failed.min(8)).min(LONGEST_WAIT)
        };
        self.failed = self.failed.saturating_add(1);
        wait.saturating_sub((wait / 1024).saturating_mul(random.into()))
    }
}

/// Whether the network or the other computer went away, rather than answering no.
const fn gone(end: End) -> bool {
    matches!(
        end,
        End::Cut
            | End::Silent
            | End::Unreachable
            | End::Link(LinkError::Late)
            | End::Talk(TalkError::Late)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conn::OPEN_DEADLINE;

    #[test]
    fn waits_grow_to_a_limit_that_keeps_the_ten_seconds() {
        let mut redial = Redial::default();
        let waits: Vec<_> =
            (0..40).map(|_| redial.after(End::Unreachable, 0).as_millis()).collect();
        assert_eq!(waits[..6], [250, 500, 1000, 2000, 4000, 4000]);
        assert_eq!(waits[39], 4000, "it never gives up");
        assert!(LONGEST_WAIT + OPEN_DEADLINE < Duration::from_secs(10));
        redial.up();
        assert_eq!(redial.after(End::Cut, 0), FIRST_WAIT, "it starts over");
    }

    #[test]
    fn a_random_byte_takes_off_up_to_a_quarter() {
        let least = Redial::default().after(End::Silent, 255);
        assert!(least < FIRST_WAIT && least > FIRST_WAIT * 3 / 4, "{least:?}");
    }

    #[test]
    fn a_goodbye_waits_long_until_the_computer_greets() {
        let mut redial = Redial::default();
        assert_eq!(redial.after(End::Closed, 0), REFUSED_WAIT);
        assert_eq!(redial.after(End::Unreachable, 0), REFUSED_WAIT, "it is still closed");
        redial.up();
        assert_eq!(redial.after(End::Unreachable, 0), FIRST_WAIT);
    }

    #[test]
    fn a_refusal_is_dialled_again_slowly_and_silence_soon() {
        for (end, wait) in [
            (End::TurnedAway, REFUSED_WAIT),
            (End::Link(LinkError::NoCommonVersion), REFUSED_WAIT),
            (End::Link(LinkError::Crypto), REFUSED_WAIT),
            (End::Talk(TalkError::WrongMachine), REFUSED_WAIT),
            (End::Link(LinkError::Late), FIRST_WAIT),
            (End::Talk(TalkError::Late), FIRST_WAIT),
        ] {
            assert_eq!(Redial::default().after(end, 0), wait, "{end:?}");
        }
    }
}
