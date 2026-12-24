//! The time that has passed, awake or asleep.
//!
//! The clock behind [`Instant`] stands still on macOS and Linux while the computer sleeps, and
//! every timer with it. Nobody else's clock does: the other end of a connection has given up by
//! then, and a pairing code was read out long ago. So what must not outlive a sleep goes by
//! [`Elapsed`]. The time of day counts a sleep too, but it can be set back, also on waking.
//!
//! # Prior art
//!
//! `WireGuard` on Linux tells the age of its keys by the clock that counts sleep
//! (`drivers/net/wireguard/timers.h`, torvalds/linux at a79543c). Better here: timers still go by
//! [`Instant`], so a test can pause them and move them on.

use std::time::Duration;

use eileen_stdx::clock::{self, Clock as _};
use tokio::time::Instant;

/// How far apart the two clocks may be read while the computer is awake. It may do other things
/// between the two.
const APART: Duration = Duration::from_secs(1);
/// The latest a timer rings, whatever it is for.
const YEAR: Duration = Duration::from_secs(365 * 24 * 60 * 60);

/// The time since it was started, awake or asleep.
#[derive(Debug)]
pub struct Elapsed {
    start: Instant,
    read: Clocks,
    asleep: Duration,
}

impl Elapsed {
    /// Starts at zero.
    #[must_use]
    pub fn start() -> Self {
        Self { start: Instant::now(), read: Clocks::read(), asleep: Duration::ZERO }
    }

    /// The time since the start.
    pub fn now(&mut self) -> Duration {
        let read = Clocks::read();
        self.asleep = self.asleep.saturating_add(read.slept_since(self.read));
        self.read = read;
        self.start.elapsed().saturating_add(self.asleep)
    }

    /// When a timer has to ring to do so `at` that time. After a sleep it rings late, so look at
    /// [`Elapsed::now`] whenever something else happens first.
    #[must_use]
    pub fn instant(&self, at: Duration) -> Instant {
        self.start + at.saturating_sub(self.asleep).min(YEAR)
    }

    /// This computer sleeps for `time`.
    #[cfg(test)]
    pub(crate) fn sleep(&mut self, time: Duration) {
        self.read.awake += time;
    }
}

/// Two clocks of this computer, each counting from a moment of its own.
#[derive(Debug, Clone, Copy)]
struct Clocks {
    /// The one that stands still while the computer sleeps.
    awake: Duration,
    /// The one that goes on.
    always: Duration,
}

impl Clocks {
    fn read() -> Self {
        let awake = Duration::from_nanos(clock::system().mono().0);
        Self { awake, always: always(awake) }
    }

    /// How long the computer slept since it read `before`.
    fn slept_since(self, before: Self) -> Duration {
        let ahead = self.always.saturating_add(before.awake);
        let ahead = ahead.saturating_sub(before.always.saturating_add(self.awake));
        if ahead > APART { ahead } else { Duration::ZERO }
    }
}

#[cfg(unix)]
fn always(_awake: Duration) -> Duration {
    // Linux's monotonic clock stands still, and the one of macOS does not.
    #[cfg(target_os = "macos")]
    let id = rustix::time::ClockId::Monotonic;
    #[cfg(not(target_os = "macos"))]
    let id = rustix::time::ClockId::Boottime;
    let now = rustix::time::clock_gettime(id);
    let (seconds, nanos) = (u64::try_from(now.tv_sec), u32::try_from(now.tv_nsec));
    Duration::new(seconds.unwrap_or(0), nanos.unwrap_or(0))
}

/// Windows has one clock for both, which goes on during sleep: [`Instant`]'s.
#[cfg(windows)]
const fn always(awake: Duration) -> Duration {
    awake
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn only_what_one_clock_ran_ahead_was_sleep() {
        let before = Clocks { awake: 7 * SECOND, always: 1000 * SECOND };
        let slept = |awake, always| {
            let now = Clocks { awake: before.awake + awake, always: before.always + always };
            now.slept_since(before)
        };
        assert_eq!(slept(3600 * SECOND, 3600 * SECOND), Duration::ZERO, "awake all the time");
        assert_eq!(slept(5 * SECOND, 6 * SECOND), Duration::ZERO, "read one after the other");
        assert_eq!(slept(5 * SECOND, 6 * SECOND + Duration::from_nanos(1)).as_secs(), 1);
        assert_eq!(slept(5 * SECOND, 3605 * SECOND), 3600 * SECOND);
        assert_eq!(slept(5 * SECOND, SECOND), Duration::ZERO, "no clock takes time back");
    }

    #[test]
    fn this_computers_clocks_agree_while_it_is_awake() {
        let before = Clocks::read();
        let now = Clocks::read();
        assert!(now.always >= before.always && now.awake >= before.awake, "{before:?} {now:?}");
        assert!(now.always > Duration::ZERO, "it was read");
        assert_eq!(now.slept_since(before), Duration::ZERO);
    }

    #[tokio::test(start_paused = true)]
    async fn every_sleep_counts_once_and_a_timer_waits_for_what_is_left() {
        let mut elapsed = Elapsed::start();
        tokio::time::advance(2 * SECOND).await;
        assert_eq!(elapsed.now(), 2 * SECOND);
        // How long a sleep took is read from two clocks, one a moment after the other.
        let near = |time: Duration, expected| time.abs_diff(expected) < SECOND;
        for slept in 1..=2 {
            elapsed.sleep(100 * SECOND);
            let time = elapsed.now();
            assert!(near(time, (slept * 100 + 2) * SECOND), "{time:?}");
            assert_eq!(elapsed.now(), time, "once");
        }
        let (rings, now) = (elapsed.instant(210 * SECOND), Instant::now());
        assert!(near(rings - now, 8 * SECOND), "{:?}", rings - now);
        assert!(elapsed.instant(3 * SECOND) <= now, "it is over");
        assert!(elapsed.instant(Duration::MAX) > now, "and nothing overflows");
    }
}
