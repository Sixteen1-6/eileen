//! How long apps have to answer, and which of them is not asked for a while.
//!
//! An app answers from its main thread. One that hangs there answers nothing, and an answer that
//! needs every app would wait for it each time.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use eileen_contracts::ids::MonoTime;
use eileen_stdx::clock::Clock;

/// How long an app has for each question. It says nothing for up to 570 ms while one of its windows
/// minimizes or comes back, measured on macOS 15 and 26.
const EACH: Duration = Duration::from_millis(700);

/// How long the last question may end after the first one began.
const ALL: Duration = Duration::from_millis(1_500);

/// How long an app that did not answer is left alone.
const PAUSE: Duration = Duration::from_secs(3);

/// The time that is left for the questions of one answer.
pub(crate) struct Patience<'a> {
    clock: &'a dyn Clock,
    from: MonoTime,
}

impl<'a> Patience<'a> {
    pub(crate) fn new(clock: &'a dyn Clock) -> Self {
        Self { clock, from: clock.mono() }
    }

    /// Asks a question that may take as long as it is told. Gives its answer and whether it took all
    /// that time, or nothing when too little is left to ask in.
    pub(crate) fn ask<T>(&self, question: impl FnOnce(Duration) -> T) -> Option<(T, bool)> {
        let asked = self.clock.mono();
        if between(self.from, asked) + EACH > ALL {
            return None;
        }
        let answer = question(EACH);
        // The system's timer need not be exact.
        let is_late = between(asked, self.clock.mono()) * 4 >= EACH * 3;
        Some((answer, is_late))
    }
}

/// The apps that did not answer, with when that was.
#[derive(Debug, Default)]
pub(crate) struct Hung(Mutex<BTreeMap<u32, MonoTime>>);

impl Hung {
    pub(crate) const fn new() -> Self {
        Self(Mutex::new(BTreeMap::new()))
    }

    /// Whether an app is left alone now.
    pub(crate) fn has(&self, pid: u32, now: MonoTime) -> bool {
        let mut hung = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        hung.retain(|_, from| between(*from, now) < PAUSE);
        hung.contains_key(&pid)
    }

    pub(crate) fn note(&self, pid: u32, now: MonoTime) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).insert(pid, now);
    }
}

const fn between(from: MonoTime, to: MonoTime) -> Duration {
    Duration::from_nanos(to.0.saturating_sub(from.0))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use eileen_contracts::ids::WallTime;
    use eileen_stdx::clock::{Clock as _, ManualClock};

    use super::{ALL, EACH, Hung, PAUSE, Patience};

    #[test]
    fn each_question_has_a_short_time_and_all_have_a_limit() {
        let clock = ManualClock::new(WallTime(0));
        let patience = Patience::new(&clock);
        let slow = |wait| {
            clock.advance(wait);
            wait
        };
        let mut waited = Duration::ZERO;
        while let Some((wait, is_late)) = patience.ask(slow) {
            assert!(wait == EACH && is_late);
            waited += wait;
        }
        assert!(waited <= ALL && waited + EACH > ALL, "{waited:?}");
        // An answer of the next moment is none of these.
        let quick = Patience::new(&clock);
        assert_eq!(quick.ask(|_| clock.advance(Duration::from_millis(5))), Some(((), false)));
    }

    #[test]
    fn an_app_that_hung_is_asked_again_after_a_while() {
        let clock = ManualClock::new(WallTime(0));
        let hung = Hung::new();
        assert!(!hung.has(1, clock.mono()));
        hung.note(1, clock.mono());
        assert!(hung.has(1, clock.mono()) && !hung.has(2, clock.mono()));
        clock.advance(PAUSE / 2);
        assert!(hung.has(1, clock.mono()));
        clock.advance(PAUSE / 2);
        assert!(!hung.has(1, clock.mono()));
    }
}
