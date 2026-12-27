//! When to dial a paired computer again after a connection ended (decision D96, stage S1). It
//! reads no clock and no randomness: the caller gives a random byte and waits as told.
//!
//! - A cut, a silence or a computer that is not there: soon, and then every few seconds for as
//!   long as it takes. When the network returns, a dial may be stuck in one of its steps, each of
//!   which has [`crate::conn::OPEN_DEADLINE`]. That and the longest wait after it stay under the 10
//!   seconds a link may take to return (BUILD.md section 6.13).
//! - Anything else, a goodbye or a refusal: as soon at first, since an Eileen that says goodbye
//!   often starts again at once, and then ever more slowly. It never stops: the other Eileen may
//!   be updated or be paired again. Show the person why the link is down meanwhile.
//!
//! The two are counted apart, and only refusals in a row slow the dials down so much: whoever sits
//! on the network can forge one by changing one byte, and a computer that was off for an hour may
//! refuse once while it starts. A connection clears both counts only once it has lasted for
//! [`STEADY_AFTER`], or one that greets and then ends would be dialled without a pause.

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

/// How long a connection lasts before the failures before it count no more.
pub const STEADY_AFTER: Duration = Duration::from_secs(10);

/// What came of the dials to one computer since a connection to it last held.
#[derive(Debug, Default)]
pub struct Redial {
    /// How often it was not there, or went away.
    gone: u32,
    /// How often in a row it refused, or said goodbye.
    refused: u32,
}

impl Redial {
    /// How long to wait before the next dial, after `end`. The connection had been up for `lasted`,
    /// which is nothing when it never greeted. Up to a quarter of the wait is taken off by
    /// `random`, so that computers cut off together do not all return together.
    pub fn after(&mut self, end: End, lasted: Duration, random: u8) -> Duration {
        if lasted >= STEADY_AFTER {
            *self = Self::default();
        }
        let (count, longest) = if gone(end) {
            self.refused = 0;
            (&mut self.gone, LONGEST_WAIT)
        } else {
            (&mut self.refused, REFUSED_WAIT)
        };
        let wait = FIRST_WAIT.saturating_mul(1 << (*count).min(8)).min(longest);
        *count = count.saturating_add(1);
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

    const GONE: [End; 6] = [
        End::Unreachable,
        End::Cut,
        End::Silent,
        End::Held,
        End::Link(LinkError::Late),
        End::Talk(TalkError::Late),
    ];
    const REFUSED: [End; 5] = [
        End::Closed,
        End::TurnedAway,
        End::Link(LinkError::NoCommonVersion),
        End::Link(LinkError::Crypto),
        End::Talk(TalkError::WrongMachine),
    ];

    /// The waits after `ends`, of connections that never came up, in milliseconds.
    fn waits(redial: &mut Redial, ends: impl IntoIterator<Item = End>) -> Vec<u128> {
        let wait = |end| redial.after(end, Duration::ZERO, 0).as_millis();
        ends.into_iter().map(wait).collect()
    }

    #[test]
    fn waits_grow_to_a_limit_that_keeps_the_ten_seconds() {
        for end in GONE {
            let waits = waits(&mut Redial::default(), [end; 40]);
            assert_eq!(waits[..6], [250, 500, 1000, 2000, 4000, 4000], "{end:?}");
            assert_eq!(waits[39], 4000, "it never gives up: {end:?}");
        }
        assert!(LONGEST_WAIT + OPEN_DEADLINE < Duration::from_secs(10));
    }

    #[test]
    fn a_random_byte_takes_off_up_to_a_quarter() {
        let least = Redial::default().after(End::Silent, Duration::ZERO, 255);
        assert!(least < FIRST_WAIT && least > FIRST_WAIT * 3 / 4, "{least:?}");
    }

    #[test]
    fn a_goodbye_or_a_refusal_is_dialled_again_ever_more_slowly() {
        for end in REFUSED {
            let waits = waits(&mut Redial::default(), [end; 9]);
            assert_eq!(waits, [250, 500, 1000, 2000, 4000, 8000, 16000, 30000, 30000], "{end:?}");
        }
    }

    #[test]
    fn a_forged_refusal_does_not_slow_down_the_dials_after_it() {
        for end in GONE {
            let mut redial = Redial::default();
            waits(&mut redial, [End::TurnedAway; 20]);
            assert_eq!(waits(&mut redial, [end, End::TurnedAway]), [250, 250], "{end:?}");
        }
    }

    #[test]
    fn a_computer_that_refuses_once_while_it_starts_is_dialled_again_soon() {
        let mut redial = Redial::default();
        waits(&mut redial, [End::Unreachable; 20]);
        let starts = [End::TurnedAway, End::Unreachable, End::TurnedAway, End::Unreachable];
        assert_eq!(waits(&mut redial, starts), [250, 4000, 250, 4000]);
    }

    #[test]
    fn only_a_connection_that_lasted_clears_the_failures_before_it() {
        for end in GONE.into_iter().chain(REFUSED) {
            let mut redial = Redial::default();
            waits(&mut redial, [end; 20]);
            let longest = if gone(end) { LONGEST_WAIT } else { REFUSED_WAIT };
            let short = STEADY_AFTER.saturating_sub(Duration::from_millis(1));
            assert_eq!(redial.after(end, short, 0), longest, "it greets and ends: {end:?}");
            assert_eq!(redial.after(end, STEADY_AFTER, 0), FIRST_WAIT, "{end:?}");
            assert_eq!(redial.after(end, Duration::ZERO, 0), FIRST_WAIT * 2, "{end:?}");
        }
    }
}
