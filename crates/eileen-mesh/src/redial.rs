//! When to dial a paired computer again after a connection ended (decision D96, stage S1). It
//! reads no clock and no randomness: the caller gives a random byte and waits as told.
//!
//! - A cut, a silence or a computer that is not there: soon, and then every few seconds for as
//!   long as it takes. The longest wait and [`crate::conn::OPEN_DEADLINE`] together stay under
//!   the 10 seconds a link may take to return once the network does (BUILD.md section 6.13).
//! - Anything else, a goodbye or a refusal: as soon at first, since an Eileen that says goodbye
//!   often starts again at once, and then ever more slowly. It never stops: the other Eileen may
//!   be updated or be paired again. Show the person why the link is down meanwhile.
//!
//! Only the latest end counts. Whoever sits on the network can forge a refusal by changing one
//! byte, and that must not slow down the dials after it.

use std::time::Duration;

use crate::conn::End;
use crate::link::LinkError;
use crate::node::TalkError;

/// The wait after the first failure, doubled by each one after it.
pub const FIRST_WAIT: Duration = Duration::from_millis(250);
/// The longest wait for a computer that is gone.
pub const LONGEST_WAIT: Duration = Duration::from_secs(4);
/// The longest wait after a goodbye or a refusal.
pub const REFUSED_WAIT: Duration = Duration::from_secs(30);

/// The dials to one computer that failed since it last answered.
#[derive(Debug, Default)]
pub struct Redial {
    failed: u32,
}

impl Redial {
    /// The computer greeted.
    pub fn up(&mut self) {
        *self = Self::default();
    }

    /// How long to wait after `end` before the next dial. Up to a quarter of the wait is taken off
    /// by `random`, so that computers cut off together do not all return together.
    pub fn after(&mut self, end: End, random: u8) -> Duration {
        let longest = if gone(end) { LONGEST_WAIT } else { REFUSED_WAIT };
        let wait = FIRST_WAIT.saturating_mul(1 << self.failed.min(8)).min(longest);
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
            | End::Held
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
    fn a_goodbye_or_a_refusal_is_dialled_again_ever_more_slowly() {
        for end in [
            End::Closed,
            End::TurnedAway,
            End::Link(LinkError::NoCommonVersion),
            End::Link(LinkError::Crypto),
            End::Talk(TalkError::WrongMachine),
        ] {
            let mut redial = Redial::default();
            let waits: Vec<_> = (0..9).map(|_| redial.after(end, 0).as_millis()).collect();
            assert_eq!(waits, [250, 500, 1000, 2000, 4000, 8000, 16000, 30000, 30000], "{end:?}");
        }
    }

    #[test]
    fn a_forged_refusal_does_not_slow_down_the_dials_after_it() {
        for end in [
            End::Unreachable,
            End::Cut,
            End::Silent,
            End::Held,
            End::Link(LinkError::Late),
            End::Talk(TalkError::Late),
        ] {
            let mut redial = Redial::default();
            for _ in 0..20 {
                redial.after(End::TurnedAway, 0);
            }
            assert_eq!(redial.after(end, 0), LONGEST_WAIT, "{end:?}");
        }
    }
}
