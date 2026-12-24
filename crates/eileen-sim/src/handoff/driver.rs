//! A driver as it really is, and what a look at it may say.
//!
//! What is assumed of a driver, of the looks and of the hand-over is here and nowhere else. The
//! invariant is only as good as these:
//!
//! - A look says what was true at some instant between its beginning and its arrival, or that it
//!   cannot tell. It takes no longer than [`LOOK_MS`]. Up to [`MOST_LOOKS`] are under way at once,
//!   and they arrive in the order they began.
//! - A look may also be wrong in the direction that ends a handoff: it may say idle of a driver at
//!   work, or gone of one that is there or will be back. Such answers in a row do not go on for
//!   [`SETTLE_MS`], from the arrival of the first to the beginning of the last. One that speaks
//!   against the end, or that is right and began after the first of them, ends the row, and so does
//!   a longer time than that without a look. No look says that a driver acts when it does not.
//! - The task reaches the driver within [`DELIVERY_MS`], or is reported lost and never does.
//! - A driver begins a task within [`Waits::begin`] of being given it, or never does. Being asked to
//!   stop does not set it going. Once it was at work and is idle, it does not go on by itself.
//! - A driver whose processes went away is back within [`SETTLE_MS`], or for this task never, and
//!   that also goes for one that was not there when it was given the task. One that left by itself
//!   goes on where it was. One that Eileen ended may also sit idle first and go on later, unless a
//!   look that began since has seen it at work.
//! - While Eileen is stopping a driver, what has yet to begin or to go on may do so at any time;
//!   once she has said that it did not stop, within [`Waits::begin`] or never.
//! - The user gives a driver nothing of their own while it has a handoff.

use eileen_core::handoff::{Act, Acting, Processes, Waits};

use super::{Answer, Event};
use crate::invariants::Truth;

/// How long looks have to agree, ms.
pub(super) const SETTLE_MS: u64 = Waits::PLAN.settle / super::NS_PER_MS;
/// The longest a look takes, ms: it is answered as unknown by then.
pub(super) const LOOK_MS: u64 = 500;
/// The most looks at one driver under way at once.
pub(super) const MOST_LOOKS: usize = 2;
/// The longest the task takes to reach the driver, ms.
pub(super) const DELIVERY_MS: u64 = 1_000;

/// Whether the driver's processes are there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Body {
    /// They are not.
    Closed,
    Open,
    /// They have been away this long, ms, with the task in hand, and may be back.
    Away(u64),
}

/// What the driver has in hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Hand {
    Nothing,
    /// Something of the user's own, from before the handoff.
    Own,
    /// The task is on its way to it, for so long, ms.
    Sent(u64),
    /// It has the task and has yet to begin, or to go on.
    Waiting,
    AtWork,
}

/// What was true of the driver at some instant of a look.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
struct Seen {
    busy: bool,
    /// It was idle, or had nothing in hand.
    idle: bool,
}

/// A look under way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Looking {
    /// How long ago it began, ms.
    age: u64,
    seen: Seen,
    /// It began before Eileen last ended the driver's processes.
    before_end: bool,
}

impl Looking {
    /// Whether it began since Eileen last ended the driver's processes, and has seen it at work.
    const fn survived(self) -> bool {
        self.seen.busy && !self.before_end
    }
}

/// Wrong answers in a row, all of them for the end.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
struct Row {
    /// How long ago the first came, ms.
    first: u64,
    /// How long ago the latest came, ms.
    last: u64,
}

impl Row {
    /// Whether a look that began `age` ago is too late to belong to it.
    const fn over(self, age: u64) -> bool {
        self.last.saturating_sub(age) > SETTLE_MS
    }
}

/// The driver on one desktop, and the looks at it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Driver {
    body: Body,
    hand: Hand,
    /// How much longer a task that is on its way, waiting, or was ended may take to begin or to
    /// go on, ms. There is no limit while Eileen stops it.
    within: Option<u64>,
    /// Eileen ended its processes, and no look that began since has seen it at work.
    ended: bool,
    /// The looks under way, the oldest first.
    looks: [Option<Looking>; MOST_LOOKS],
    /// The wrong answers that the next one would add to.
    wrong: Option<Row>,
}

impl Driver {
    /// A driver that is not running.
    pub(super) const CLOSED: Self = Self {
        body: Body::Closed,
        hand: Hand::Nothing,
        within: Some(0),
        ended: false,
        looks: [None; MOST_LOOKS],
        wrong: None,
    };
    /// A driver that is running with nothing to do.
    pub(super) const IDLE: Self = Self { body: Body::Open, ..Self::CLOSED };
    /// A driver at work on something of the user's own.
    pub(super) const OWN: Self = Self { hand: Hand::Own, ..Self::IDLE };

    /// Whether its processes are there.
    pub(super) const fn is_open(&self) -> bool {
        matches!(self.body, Body::Open)
    }

    /// Whether it acts on the task or still may.
    pub(super) const fn can_act(&self) -> bool {
        matches!(self.hand, Hand::Sent(_) | Hand::Waiting | Hand::AtWork)
    }

    /// Whether it is there and at work on the task.
    pub(super) const fn at_work(&self) -> bool {
        self.is_open() && matches!(self.hand, Hand::AtWork)
    }

    /// Whether the task has not reached it yet.
    pub(super) const fn awaits_delivery(&self) -> bool {
        matches!(self.hand, Hand::Sent(_))
    }

    /// What is true of it as an act comes out.
    pub(super) const fn truth(&self) -> Truth {
        Truth { taken: matches!(self.hand, Hand::Own), can_act: self.can_act() }
    }

    /// How much time may pass before a look or the task has to arrive, ms.
    pub(super) fn patience(&self) -> u64 {
        let look = LOOK_MS.saturating_sub(self.look_age());
        match self.hand {
            Hand::Sent(age) => look.min(DELIVERY_MS.saturating_sub(age)),
            Hand::Nothing | Hand::Own | Hand::Waiting | Hand::AtWork => look,
        }
    }

    /// Whether `event` can happen now.
    pub(super) fn allows(&self, event: Event) -> bool {
        let open = self.is_open();
        match event {
            Event::Starts => false,
            Event::Opens => self.body == Body::Closed,
            Event::OwnBegins => open && self.hand == Hand::Nothing,
            Event::OwnEnds => open && self.hand == Hand::Own,
            Event::TaskArrives => open && self.awaits_delivery(),
            Event::TaskLost => self.awaits_delivery(),
            Event::Begins => open && self.hand == Hand::Waiting,
            Event::Finishes => self.at_work(),
            Event::Leaves => open,
            Event::Returns => matches!(self.body, Body::Away(_)),
            Event::ReturnsIdle => {
                matches!(self.body, Body::Away(_))
                    && self.hand == Hand::AtWork
                    && self.ended
                    && !self.looks.iter().flatten().any(|look| look.survived())
            }
            Event::LookBegins => self.looks.contains(&None),
            Event::LookSays(answer) => self.oldest().is_some_and(|look| self.may_say(look, answer)),
        }
    }

    /// Carries out an event [`Self::allows`] allows.
    pub(super) fn apply(&mut self, event: Event) {
        match event {
            Event::Starts => {}
            Event::Opens | Event::Returns => self.body = Body::Open,
            Event::OwnBegins => self.hand = Hand::Own,
            Event::OwnEnds | Event::TaskLost | Event::Finishes => self.hand = Hand::Nothing,
            Event::TaskArrives => self.hand = Hand::Waiting,
            Event::Begins => self.hand = Hand::AtWork,
            Event::Leaves if self.can_act() => self.body = Body::Away(0),
            Event::Leaves => (self.body, self.hand) = (Body::Closed, Hand::Nothing),
            Event::ReturnsIdle => (self.body, self.hand) = (Body::Open, Hand::Waiting),
            Event::LookBegins => {
                let look = Looking { age: 0, seen: Seen::default(), before_end: false };
                if let Some(free) = self.looks.iter_mut().find(|look| look.is_none()) {
                    *free = Some(look);
                }
            }
            Event::LookSays(answer) => self.said(answer),
        }
        self.tidy();
    }

    /// The driver's side of an act, `begin` ms being [`Waits::begin`].
    pub(super) fn answer(&mut self, act: Act, begin: u64) {
        match act {
            Act::GiveTask => {
                self.hand = Hand::Sent(0);
                self.within = Some(begin);
                if self.body == Body::Closed {
                    // It closed after the looks began that found it idle.
                    self.body = Body::Away(0);
                }
            }
            Act::AskStop => self.within = None,
            Act::Kill => {
                self.ended = true;
                self.within = None;
                self.looks.iter_mut().flatten().for_each(|look| look.before_end = true);
            }
            Act::NotStopped => self.within = Some(begin),
            Act::Open | Act::NotBegun | Act::Ended(_) => {}
        }
        self.tidy();
    }

    /// `ms` pass, no more than [`Self::patience`].
    pub(super) fn pass(&mut self, ms: u64) {
        self.within = self.within.map(|left| left.saturating_sub(ms));
        if let Hand::Sent(age) = &mut self.hand {
            *age = age.saturating_add(ms);
        }
        if let Body::Away(age) = &mut self.body {
            *age = age.saturating_add(ms);
            if *age >= SETTLE_MS {
                (self.body, self.hand) = (Body::Closed, Hand::Nothing);
            }
        }
        for look in self.looks.iter_mut().flatten() {
            look.age = look.age.saturating_add(ms);
        }
        self.wrong = self.wrong.map(|row| Row {
            first: row.first.saturating_add(ms),
            last: row.last.saturating_add(ms),
        });
        self.tidy();
    }

    /// The look that arrives next.
    const fn oldest(&self) -> Option<Looking> {
        let [oldest, ..] = self.looks;
        oldest
    }

    /// Whether a look is under way.
    pub(super) const fn looked_at(&self) -> bool {
        self.oldest().is_some()
    }

    /// How long ago the look that arrives next began, ms.
    pub(super) fn look_age(&self) -> u64 {
        self.oldest().map_or(0, |look| look.age)
    }

    /// Whether it is at work on something of the user's own.
    pub(super) const fn has_own(&self) -> bool {
        matches!(self.hand, Hand::Own)
    }

    /// Whether `event` is a look that wrongly says that the task is over.
    pub(super) fn misleads(&self, event: Event) -> bool {
        let Event::LookSays(answer) = event else { return false };
        self.can_act() && self.oldest().is_some_and(|look| self.wrong(look, answer))
    }

    /// Whether `event` has the driver go on with a task that Eileen had ended.
    pub(super) const fn goes_on(&self, event: Event) -> bool {
        self.ended && matches!(event, Event::Begins | Event::Returns)
    }

    /// What a look that reads the driver right says at this instant.
    pub(super) const fn right(&self) -> Answer {
        match (self.body, self.hand) {
            (Body::Closed | Body::Away(_), _) => Answer::Gone,
            (Body::Open, Hand::Own | Hand::AtWork) => Answer::Busy,
            (Body::Open, Hand::Nothing | Hand::Sent(_) | Hand::Waiting) => Answer::Idle,
        }
    }

    fn may_say(&self, look: Looking, answer: Answer) -> bool {
        match answer {
            Answer::Unknown => true,
            Answer::Busy => look.seen.busy,
            Answer::Idle | Answer::Gone => {
                !self.wrong(look, answer)
                    || self.wrong.is_none_or(|row| {
                        row.over(look.age) || row.first.saturating_sub(look.age) < SETTLE_MS
                    })
            }
        }
    }

    /// Whether `answer` wrongly says that a driver at work, or about to be, is not. Nothing said of
    /// one with nothing in hand can lead a handoff astray.
    fn wrong(&self, look: Looking, answer: Answer) -> bool {
        match answer {
            Answer::Busy | Answer::Unknown => false,
            Answer::Idle => self.hand != Hand::Nothing && !look.seen.idle,
            Answer::Gone => self.hand != Hand::Nothing,
        }
    }

    fn said(&mut self, answer: Answer) {
        let Some(look) = self.looks.first_mut().and_then(Option::take) else { return };
        self.looks.rotate_left(1);
        if self.wrong(look, answer) {
            let row = self.wrong.filter(|row| !row.over(look.age)).unwrap_or_default();
            self.wrong = Some(Row { last: 0, ..row });
        } else if matches!(answer, Answer::Busy | Answer::Unknown)
            || self.wrong.is_some_and(|row| look.age < row.first)
        {
            // One that began before them and is right only of that time does not count.
            self.wrong = None;
        }
        if answer == Answer::Busy && !look.before_end {
            self.ended = false;
        }
    }

    /// Keeps what no longer matters out of the state, and tells a look what is true now.
    fn tidy(&mut self) {
        if self.within == Some(0) {
            self.ended = false;
            if self.hand == Hand::Waiting {
                self.hand = Hand::Nothing;
            }
        }
        if !self.can_act() {
            self.ended = false;
            if matches!(self.body, Body::Away(_)) {
                self.body = Body::Closed;
            }
        }
        if !self.ended && !matches!(self.hand, Hand::Sent(_) | Hand::Waiting) {
            self.within = Some(0);
        }
        // Nothing said of a driver with nothing in hand is wrong, and no look under way or yet to
        // begin can add to a row that is over for the oldest.
        let oldest = self.look_age();
        let row = self.wrong.filter(|row| self.hand != Hand::Nothing && !row.over(oldest));
        self.wrong = row.map(|row| Row { first: row.first.min(SETTLE_MS + oldest), ..row });
        let right = self.right();
        for look in self.looks.iter_mut().flatten() {
            look.before_end &= self.ended;
            look.seen.busy |= right == Answer::Busy;
            look.seen.idle |= right == Answer::Idle || self.hand == Hand::Nothing;
        }
    }
}

impl Answer {
    /// The two readings of a look that says so.
    pub(super) const fn readings(self) -> (Acting, Processes) {
        match self {
            Self::Busy => (Acting::Busy, Processes::There),
            Self::Idle => (Acting::Idle, Processes::There),
            Self::Gone => (Acting::Unknown, Processes::Gone),
            Self::Unknown => (Acting::Unknown, Processes::Unknown),
        }
    }
}
