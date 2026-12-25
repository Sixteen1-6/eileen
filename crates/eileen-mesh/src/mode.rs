//! The bypass mode between two computers (BUILD.md sections 2.20 and 3.3.18, rule 5): one time that
//! the user turned it on, as either of them counts it. The computer that started agents (home) says
//! for which of them on another one (node) everything is allowed for a while. What a node keeps of
//! that is in [`crate::agents`], and what home knows of the node in [`crate::remote`].
//!
//! - **Home allows and the node shows.** Each yes still comes from home, so a cut link means no.
//!   Home gives one by the mode only after the node's answer over the connection that is there now,
//!   and the node takes it only while it shows the mode for that agent.
//! - **Each time has an id, which is used up once it has ended**, at either end. So nothing that
//!   comes late or twice turns the mode on again, and nothing ends a newer one.
//! - **Each side counts the time by itself**, on a clock that counts sleep and that nobody can set
//!   ([`crate::elapsed`]). They tell each other how many seconds are left. A part of one counts as a
//!   whole, so it is home that stops first.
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

use std::time::Duration;

use eileen_contracts::ids::{AgentId, BypassId};
use eileen_contracts::mesh::Bypass;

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
    /// The only agent it covers; `None` for all that home started there, later ones too.
    pub(crate) agent: Option<AgentId>,
    /// When it is over, by the clock of whoever holds this.
    until: Option<Duration>,
}

impl Mode {
    /// Counts what is left from `now` on.
    pub(crate) fn begin(Bypass { id, agent, left_s }: Bypass, now: Duration) -> Self {
        let until = left_s.map(|left| now.saturating_add(Duration::from_secs(left.into())));
        Self { id, agent, until }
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
        self.agent.is_none_or(|one| one == agent)
    }

    /// As it is told to the other computer.
    pub(crate) fn say(&self, now: Duration) -> Bypass {
        let whole = |left: Duration| left.as_secs() + u64::from(left.subsec_nanos() > 0);
        let left_s = self.left(now).map(|left| u32::try_from(whole(left)).unwrap_or(u32::MAX));
        Bypass { id: self.id, agent: self.agent, left_s }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn begin(left_s: Option<u32>, now: Duration) -> Mode {
        Mode::begin(Bypass { id: BypassId::from_parts(1, 1), agent: None, left_s }, now)
    }

    #[test]
    fn the_time_runs_down_and_a_part_of_a_second_counts_as_a_whole_one() {
        let mode = begin(Some(10), 100 * SECOND);
        let at = |now| (mode.is_over(now), mode.left(now), mode.say(now).left_s);
        assert_eq!(at(100 * SECOND), (false, Some(10 * SECOND), Some(10)));
        let millis = Duration::from_millis;
        assert_eq!(at(millis(100_999)), (false, Some(millis(9001)), Some(10)));
        assert_eq!(at(millis(109_999)), (false, Some(millis(1)), Some(1)));
        assert_eq!(at(110 * SECOND), (true, Some(Duration::ZERO), Some(0)));
        assert_eq!(at(Duration::MAX), (true, Some(Duration::ZERO), Some(0)));
    }

    #[test]
    fn one_without_an_end_lasts_and_the_longest_time_fits() {
        let mode = begin(None, SECOND);
        assert!(!mode.is_over(Duration::MAX));
        assert_eq!((mode.left(SECOND), mode.say(SECOND).left_s), (None, None));
        let mode = begin(Some(u32::MAX), SECOND);
        assert_eq!(mode.say(SECOND).left_s, Some(u32::MAX));
        // Whoever holds it may have asked a clock that is behind.
        assert_eq!(mode.say(Duration::ZERO).left_s, Some(u32::MAX));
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
