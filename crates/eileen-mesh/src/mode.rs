//! The bypass mode between two computers (BUILD.md sections 2.20 and 3.3.18, rule 5): one time that
//! the user turned it on, as either of them counts it. The computer that started agents (home) says
//! for which of them on another one (node) everything is allowed for a while. What a node keeps of
//! that is in [`crate::agents`], and what home knows of the node in [`crate::remote`].
//!
//! - **Home allows and the node shows.** Each yes still comes from home, so a cut link means no.
//!   Home gives one by the mode only after the node's answer over the connection that is there now,
//!   and the node takes it only while it shows the mode for that agent.
//! - **It counts once it can be read.** The node answers when whoever sits there can read what is
//!   on, and not before. A screen may take its time, or take nothing.
//! - **Each time has an id, which is on once.** Either end remembers those that it had on and takes
//!   none of them for a new one, also when the two are paired anew. So nothing that comes late or
//!   twice turns the mode on again, and nothing ends a newer one. Which agents an id is for never
//!   changes, nor whether it has an end, since nobody would be shown that. Named again it has no
//!   more time than before.
//! - **Each side counts the time by itself**, on a clock that counts sleep and that nobody can set
//!   ([`crate::elapsed`]). They tell each other how many seconds are left. A part of one counts as a
//!   whole, so it is home that stops first.
//! - **What says something unknown is over from the start.** A later release may narrow the mode in
//!   a way that this one could not keep to.
//!
//! # Prior art
//!
//! Read on 2026-12-24: `RustDesk` `src/server/connection.rs` and `src/ui_cm_interface.rs` (c73b624),
//! Teleport `lib/srv/sess.go` and `lib/srv/sessiontracker.go` (1283425), and etcd
//! `server/lease/lessor.go` and `client/v3/lease.go` (f85a0b3).
//!
//! - Taken: whoever sits at the controlled computer takes a permission away there, and that computer
//!   looks at it itself before each act (`RustDesk`). What needs somebody there stops when nobody
//!   can say that somebody is (Teleport). A grant is a number of seconds, which each side counts
//!   from when it heard of it, and a client without an answer gives it up (etcd).
//! - Better here: nothing counts where nothing shows it. On macOS and Linux `RustDesk` goes on when
//!   its window cannot open, and what was switched off in it is on again once the other computer
//!   has reconnected. Teleport compares the times of day of two computers, and etcd counts on a
//!   clock that stands still while a Linux computer sleeps.

use std::collections::VecDeque;
use std::time::Duration;

use eileen_contracts::ids::{AgentId, BypassId};
use eileen_contracts::mesh::{Bypass, BypassCovers, BypassEnds};

/// How many ids are remembered: at home of all that were on anywhere, at a node of all its homes'.
const REMEMBERED: usize = 1024;

/// Whether the bypass mode covers an agent, and for how long yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Covered {
    /// It does not.
    No,
    /// For this long.
    For(Duration),
    /// Until somebody turns it off.
    UntilOff,
}

/// One time that the mode is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Mode {
    pub(crate) id: BypassId,
    /// The agents that it is for.
    pub(crate) covers: BypassCovers,
    /// When it is over, by the clock of whoever holds this.
    until: Option<Duration>,
}

impl Mode {
    /// Counts what is left from `now` on. Nothing is, if it says something this release cannot read.
    pub(crate) fn begin(Bypass { id, covers, ends }: Bypass, now: Duration) -> Self {
        let until = match (covers, ends) {
            (BypassCovers::Other, _) | (_, BypassEnds::Other) => Some(Duration::ZERO),
            (_, BypassEnds::TurnedOff) => None,
            (_, BypassEnds::After { seconds }) => {
                Some(now.saturating_add(Duration::from_secs(seconds.into())))
            }
        };
        Self { id, covers, until }
    }

    /// This one as it goes on once it is named again as `said`. `None` when that is something else
    /// than whoever sits there read: it is for other agents, or only one of the two has an end.
    pub(crate) fn again(&self, said: Self) -> Option<Self> {
        let same = self.covers == said.covers && self.until.is_some() == said.until.is_some();
        // A word that was long on its way says too much, and one that lasts longer needs a new id.
        same.then(|| Self { until: self.until.min(said.until), ..said })
    }

    pub(crate) fn is_over(&self, now: Duration) -> bool {
        self.until.is_some_and(|until| until <= now)
    }

    /// How long it lasts yet; `None` until somebody turns it off.
    pub(crate) fn left(&self, now: Duration) -> Option<Duration> {
        self.until.map(|until| until.saturating_sub(now))
    }

    /// Whether `agent` is among those it is for.
    pub(crate) fn is_for(&self, agent: AgentId) -> bool {
        match self.covers {
            BypassCovers::All => true,
            BypassCovers::One { agent: one } => one == agent,
            BypassCovers::Other => false,
        }
    }

    /// As it is told to the other computer.
    pub(crate) fn say(&self, now: Duration) -> Bypass {
        let whole = |left: Duration| left.as_secs() + u64::from(left.subsec_nanos() > 0);
        let after =
            |left| BypassEnds::After { seconds: u32::try_from(whole(left)).unwrap_or(u32::MAX) };
        let ends = self.left(now).map_or(BypassEnds::TurnedOff, after);
        Bypass { id: self.id, covers: self.covers, ends }
    }
}

/// The latest ids that were on, each once.
#[derive(Debug, Default)]
pub(crate) struct Taken(VecDeque<BypassId>);

impl Taken {
    /// Takes an id for something that is on now. `false` if it was on before.
    pub(crate) fn take(&mut self, id: BypassId) -> bool {
        if self.0.contains(&id) {
            return false;
        }
        if self.0.len() >= REMEMBERED {
            self.0.pop_front();
        }
        self.0.push_back(id);
        true
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    pub(crate) fn mode(number: u128) -> BypassId {
        BypassId::from_parts(1, number)
    }

    /// The mode for all agents of whoever says it, for so many seconds or until it is turned off.
    pub(crate) fn all(number: u128, seconds: impl Into<Option<u32>>) -> Bypass {
        let ends = seconds.into().map_or(BypassEnds::TurnedOff, after);
        Bypass { id: mode(number), covers: BypassCovers::All, ends }
    }

    /// The mode for one agent, until it is turned off.
    pub(crate) fn one(number: u128, agent: u128) -> Bypass {
        let agent = AgentId::from_parts(1, agent);
        Bypass { covers: BypassCovers::One { agent }, ..all(number, None) }
    }

    pub(crate) const fn after(seconds: u32) -> BypassEnds {
        BypassEnds::After { seconds }
    }

    #[test]
    fn the_time_runs_down_and_a_part_of_a_second_counts_as_a_whole_one() {
        let mode = Mode::begin(all(1, 10), 100 * SECOND);
        let at = |now| (mode.is_over(now), mode.left(now), mode.say(now).ends);
        assert_eq!(at(100 * SECOND), (false, Some(10 * SECOND), after(10)));
        let millis = Duration::from_millis;
        assert_eq!(at(millis(100_999)), (false, Some(millis(9001)), after(10)));
        assert_eq!(at(millis(109_999)), (false, Some(millis(1)), after(1)));
        assert_eq!(at(110 * SECOND), (true, Some(Duration::ZERO), after(0)));
        assert_eq!(at(Duration::MAX), (true, Some(Duration::ZERO), after(0)));
    }

    #[test]
    fn one_without_an_end_lasts_and_the_longest_time_fits() {
        let mode = Mode::begin(all(1, None), SECOND);
        assert!(!mode.is_over(Duration::MAX));
        assert_eq!((mode.left(SECOND), mode.say(SECOND).ends), (None, BypassEnds::TurnedOff));
        let mode = Mode::begin(all(1, u32::MAX), SECOND);
        assert_eq!(mode.say(SECOND).ends, after(u32::MAX));
        // Whoever holds it may have asked a clock that is behind.
        assert_eq!(mode.say(Duration::ZERO).ends, after(u32::MAX));
    }

    #[test]
    fn one_that_is_named_again_is_the_same_one_with_no_more_time_or_none() {
        let begin = |said| Mode::begin(said, SECOND);
        let again = |was, said| begin(was).again(begin(said)).map(|mode| mode.say(SECOND));
        for (was, said, left) in [
            (all(1, 60), all(1, 50), all(1, 50)),
            (all(1, 60), all(1, 60), all(1, 60)),
            (all(1, 60), all(1, 61), all(1, 60)),
            (all(1, None), all(1, None), all(1, None)),
            (one(1, 1), one(1, 1), one(1, 1)),
        ] {
            assert_eq!(again(was, said), Some(left), "{was:?} {said:?}");
        }
        for (was, said) in [
            (all(1, 60), all(1, None)),
            (all(1, None), all(1, 60)),
            (all(1, None), one(1, 1)),
            (one(1, 1), all(1, None)),
            (one(1, 1), one(1, 2)),
        ] {
            assert_eq!(again(was, said), None, "{was:?} {said:?}");
        }
    }

    /// Taken without that word, each of these would be a wider mode than the one that is on.
    #[test]
    fn one_that_says_something_unknown_is_over_from_the_start() {
        let first = AgentId::from_parts(1, 1);
        for said in [
            Bypass { covers: BypassCovers::Other, ..all(1, None) },
            Bypass { covers: BypassCovers::Other, ..all(1, 9) },
            Bypass { ends: BypassEnds::Other, ..all(1, None) },
            Bypass { ends: BypassEnds::Other, ..one(1, 1) },
        ] {
            let mode = Mode::begin(said, Duration::ZERO);
            assert!(mode.is_over(Duration::ZERO), "{said:?}");
            assert_eq!(mode.is_for(first), said.covers != BypassCovers::Other, "{said:?}");
        }
        let mode = Mode::begin(one(1, 1), Duration::ZERO);
        assert!(!mode.is_over(Duration::ZERO) && mode.is_for(first));
        assert!(!mode.is_for(AgentId::from_parts(1, 2)));
    }

    #[test]
    fn an_id_is_taken_once_and_the_latest_are_remembered() {
        let mut taken = Taken::default();
        let many = REMEMBERED as u128;
        assert!((0..many).all(|number| taken.take(mode(number))));
        assert!(!(0..many).any(|number| taken.take(mode(number))), "none takes a place twice");
        assert!(taken.take(mode(many)));
        assert!(!(1..=many).any(|number| taken.take(mode(number))));
        assert!(taken.take(mode(0)), "the oldest is forgotten");
    }

    #[test]
    fn the_longest_of_several_counts() {
        let mut all =
            [Covered::For(SECOND), Covered::UntilOff, Covered::No, Covered::For(9 * SECOND)];
        all.sort_unstable();
        let (short, long) = (Covered::For(SECOND), Covered::For(9 * SECOND));
        assert_eq!(all, [Covered::No, short, long, Covered::UntilOff]);
    }
}
