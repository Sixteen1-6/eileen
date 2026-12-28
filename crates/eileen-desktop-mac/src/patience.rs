//! How long apps have to answer, and which of them is not asked for a while.
//!
//! An app answers from its main thread. One that hangs there answers nothing, and an answer that
//! needs every app would wait for it each time.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use eileen_contracts::ids::MonoTime;
use eileen_stdx::clock::Clock;
use eileen_stdx::thread::sleep;

/// How long an app has for each question. It says nothing for up to 570 ms while one of its windows
/// minimizes or comes back, measured on macOS 15 and 26.
const EACH: Duration = Duration::from_millis(700);

/// How long the last question may end after the first one began.
const ALL: Duration = Duration::from_millis(1_500);

/// The least time that anybody is asked something in. An app that is not busy answers within a few
/// milliseconds.
const LEAST: Duration = Duration::from_millis(100);

/// The same for a question that has to be asked, because the app does what it says also when nobody hears
/// that any more. The system takes no time at all for its own limit.
const PART: Duration = Duration::from_millis(10);

/// How long it takes from one look at a window that is on its way to the next.
const LOOK: Duration = Duration::from_millis(20);

/// How long an app that did not answer is left alone.
const PAUSE: Duration = Duration::from_secs(3);

/// The time that is left for the questions of one answer.
#[derive(Clone, Copy)]
pub(crate) struct Patience<'a> {
    clock: &'a dyn Clock,
    from: MonoTime,
    /// The most that one question may take.
    each: Duration,
    /// With less than this left nobody is asked.
    least: Duration,
    all: Duration,
}

impl<'a> Patience<'a> {
    /// For what does not wait long for any one app. Each has its whole time, or is not asked.
    pub(crate) fn new(clock: &'a dyn Clock) -> Self {
        Self { clock, from: clock.mono(), each: EACH, least: EACH, all: ALL }
    }

    /// For a change of one window, which waits for its app as long as the caller does.
    pub(crate) fn until(clock: &'a dyn Clock, all: Duration) -> Self {
        Self { clock, from: clock.mono(), each: all, least: LEAST, all }
    }

    /// The same for a question that keeps the caller from the rest only for a while: one to another app,
    /// or one that may have no answer.
    pub(crate) const fn briefly(self) -> Self {
        Self { each: EACH, ..self }
    }

    /// The same without the last part of its time, which is for something else.
    pub(crate) const fn but(self, last: Duration) -> Self {
        Self { all: self.all.saturating_sub(last), ..self }
    }

    /// For what has to leave time for what comes after it: half of what is left.
    pub(crate) fn half(&self) -> Self {
        self.up_to(self.left(self.now()) / 2)
    }

    /// For what has this long from now on, and no longer than the caller does.
    pub(crate) fn up_to(&self, most: Duration) -> Self {
        let from = self.now();
        Self { from, all: self.left(from).min(most), ..*self }
    }

    /// For as many questions as this, each of which is to be asked, whatever comes of those before it.
    pub(crate) fn in_parts(&self, questions: u32) -> Self {
        let each = (self.left(self.now()) / questions).clamp(PART, self.each);
        Self { each, least: each.min(self.least), ..*self }
    }

    /// For what has this long from another moment on.
    pub(crate) const fn since(&self, from: MonoTime, all: Duration) -> Self {
        Self { from, all, ..*self }
    }

    pub(crate) fn now(&self) -> MonoTime {
        self.clock.mono()
    }

    /// Asks a question that may take as long as it is told. Gives its answer and whether it took all
    /// that time, or nothing when too little is left to ask in.
    pub(crate) fn ask<T>(&self, question: impl FnOnce(Duration) -> T) -> Option<(T, bool)> {
        let asked = self.clock.mono();
        let left = self.left(asked);
        if left < self.least {
            return None;
        }
        let wait = left.min(self.each);
        let answer = question(wait);
        // The system's timer need not be exact.
        let is_late = between(asked, self.clock.mono()) * 4 >= wait * 3;
        Some((answer, is_late))
    }

    /// Waits a moment before another look, or answers `false` when there is no time for one.
    pub(crate) fn rest(&self) -> bool {
        let is_time = self.left(self.clock.mono()) > LOOK;
        if is_time {
            sleep(LOOK);
        }
        is_time
    }

    /// Whether no time is left.
    pub(crate) fn is_over(&self) -> bool {
        self.left(self.clock.mono()).is_zero()
    }

    const fn left(&self, now: MonoTime) -> Duration {
        self.all.saturating_sub(between(self.from, now))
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

pub(crate) const fn between(from: MonoTime, to: MonoTime) -> Duration {
    Duration::from_nanos(to.0.saturating_sub(from.0))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use eileen_contracts::ids::WallTime;
    use eileen_stdx::clock::{Clock as _, ManualClock};

    use super::{ALL, EACH, Hung, LEAST, PART, PAUSE, Patience};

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

    /// An app that is busy with a change has as long as there is, and the system would take no time at
    /// all for its own limit.
    #[test]
    fn a_change_waits_as_long_as_its_caller_does() {
        let clock = ManualClock::new(WallTime(0));
        let all = Duration::from_secs(2);
        let patience = Patience::until(&clock, all);
        let busy = |wait| {
            clock.advance(Duration::from_millis(550));
            wait
        };
        assert_eq!(patience.ask(busy), Some((all, false)));
        let hangs = |wait| {
            clock.advance(Duration::from_millis(1_300));
            wait
        };
        assert_eq!(patience.ask(hangs), Some((Duration::from_millis(1_450), true)));
        assert_eq!(patience.ask(|wait| wait), Some((Duration::from_millis(150), false)));
        clock.advance(Duration::from_millis(60));
        assert_eq!(patience.ask(|wait| wait), None);
        clock.advance(Duration::from_millis(80));
        assert!(!patience.rest() && !patience.is_over(), "10 ms are no time for another look");
        clock.advance(Duration::from_millis(10));
        assert!(patience.is_over());
    }

    #[test]
    fn a_question_beside_a_change_takes_no_more_than_is_left() {
        let clock = ManualClock::new(WallTime(0));
        let change = Patience::until(&clock, Duration::from_secs(2));
        let (beside, most) = (change.briefly(), change.but(Duration::from_millis(300)));
        let slow = |wait| {
            clock.advance(wait);
            wait
        };
        assert_eq!(beside.ask(slow), Some((EACH, true)));
        assert_eq!(beside.ask(slow), Some((EACH, true)));
        assert_eq!(most.ask(slow), Some((Duration::from_millis(300), true)));
        assert!(most.is_over() && !change.is_over());
        assert_eq!(beside.ask(slow), Some((Duration::from_millis(300), true)));
        assert!(change.is_over() && beside.ask(slow).is_none());
    }

    #[test]
    fn half_of_the_time_leaves_as_much_for_the_rest() {
        let clock = ManualClock::new(WallTime(0));
        let whole = Patience::until(&clock, Duration::from_secs(2)).briefly();
        let early = whole.now();
        clock.advance(Duration::from_secs(1));
        let half = whole.half();
        assert_eq!(half.ask(|wait| wait), Some((Duration::from_millis(500), false)));
        clock.advance(Duration::from_millis(500));
        assert!(half.is_over());
        assert_eq!(whole.ask(|wait| wait), Some((Duration::from_millis(500), false)));
        let since = [1_500, 1_501].map(|all| whole.since(early, Duration::from_millis(all)));
        assert_eq!(since.map(|time| time.is_over()), [true, false]);
    }

    #[test]
    fn a_part_of_the_time_ends_with_the_whole_of_it() {
        let clock = ManualClock::new(WallTime(0));
        let whole = Patience::until(&clock, Duration::from_secs(1));
        let long = Duration::from_millis(600);
        for left in [long, Duration::from_millis(400)] {
            let part = whole.up_to(long);
            assert_eq!(part.ask(|wait| wait), Some((left, false)));
            clock.advance(left);
            assert!(part.is_over());
        }
        assert!(whole.is_over() && whole.up_to(long).is_over());
    }

    /// An app that has taken a question does what it says, whether anybody still waits for that or not.
    #[test]
    fn each_of_some_questions_is_asked_whatever_comes_of_the_others() {
        let clock = ManualClock::new(WallTime(0));
        let whole = Patience::until(&clock, Duration::from_millis(400)).briefly();
        let silent = |wait| {
            clock.advance(wait);
            wait
        };
        let parts = whole.in_parts(8);
        for _ in 0..8 {
            assert_eq!(parts.ask(silent), Some((Duration::from_millis(50), true)));
        }
        assert!(parts.ask(silent).is_none());
        // With little time left each is still sent, and with much none waits longer than any other does.
        let late = Patience::until(&clock, Duration::from_millis(24)).in_parts(8);
        assert_eq!([(); 2].map(|()| late.ask(silent)), [Some((PART, true)); 2]);
        assert!(late.ask(silent).is_none());
        let early = Patience::until(&clock, Duration::from_secs(20)).briefly().in_parts(8);
        assert_eq!(early.ask(silent), Some((EACH, true)));
        clock.advance(Duration::from_secs(20).saturating_sub(EACH + LEAST));
        assert!(early.ask(silent).is_some() && early.ask(silent).is_none());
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
