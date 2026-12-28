//! What something stands at after a number was put there.

use std::cell::{Cell, RefCell};
use std::sync::Mutex;
use std::time::Duration;

use eileen_contracts::ids::WallTime;
use eileen_platform::PlatformError;
use eileen_stdx::clock::ManualClock;

use super::{App, Held, Order, Room, Search, Written, fill};
use crate::cursor::{Cursor, Place};
use crate::ffi::Silence;
use crate::patience::Patience;
use crate::within::{Deed, MISSING};

/// How long the caller waits.
const WAITS: Duration = Duration::from_secs(2);

/// What was looked at after a number was put there, and what it stood at then.
type Told = (String, Option<f64>);
type Came = Result<Told, PlatformError>;

/// What becomes of a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    Takes,
    /// The old one stays.
    Refuses,
    /// It is there after 450 ms, as in one of Chromium's pages.
    ByAndBy,
    /// Its page puts the old one back after 100 ms.
    PutsBack,
    /// It goes away with that.
    Goes,
    /// Nobody hears what it stands at.
    Untold,
}

/// What its app does at some moment.
#[derive(Debug, Clone, Copy)]
enum Due {
    /// What it was asked, whether anybody still waits for that or not.
    Takes(f64),
    Moves(f64),
}

/// A slider that stands at 30 and ends at 100.
struct Slider {
    clock: ManualClock,
    way: Way,
    /// At which question its app begins to say nothing, and for how many milliseconds.
    silent: Option<(usize, u64)>,
    asked: Cell<usize>,
    now: Cell<u64>,
    /// When it goes on after that.
    goes_on: Cell<u64>,
    stands_at: Cell<Option<f64>>,
    due: RefCell<Vec<(u64, Due)>>,
    was_put: RefCell<Vec<f64>>,
}

impl Slider {
    fn new(way: Way) -> Self {
        Self {
            clock: ManualClock::new(WallTime(0)),
            way,
            silent: None,
            asked: Cell::new(0),
            now: Cell::new(0),
            goes_on: Cell::new(0),
            stands_at: Cell::new(Some(30.0)),
            due: RefCell::default(),
            was_put: RefCell::default(),
        }
    }

    fn run(&self, due: Due) {
        let number = match due {
            Due::Moves(number) => return self.stands_at.set(Some(number)),
            Due::Takes(number) => number.min(100.0),
        };
        let moves = |after, number| {
            self.due.borrow_mut().push((self.now.get() + after, Due::Moves(number)));
        };
        match self.way {
            Way::Takes | Way::Untold => self.stands_at.set(Some(number)),
            Way::Refuses => {}
            Way::ByAndBy => moves(450, number),
            Way::PutsBack => {
                self.stands_at.set(Some(number));
                moves(100, 30.0);
            }
            Way::Goes => self.stands_at.set(None),
        }
    }

    /// Lets a millisecond go by.
    fn tick(&self) {
        self.clock.advance(Duration::from_millis(1));
        self.now.set(self.now.get() + 1);
        let is_due = |(at, _): &(u64, Due)| *at <= self.now.get();
        let due: Vec<_> = self.due.borrow_mut().extract_if(.., |due| is_due(due)).collect();
        for (_, due) in due {
            self.run(due);
        }
    }

    /// Puts a question to its app, which takes a millisecond for the answer when it says anything.
    fn ask<T>(
        &self,
        patience: &Patience<'_>,
        order: Option<f64>,
        answer: impl FnOnce() -> T,
    ) -> Result<T, Silence> {
        let asked = patience.ask(|wait| {
            let (nth, now) = (self.asked.replace(self.asked.get() + 1), self.now.get());
            if let Some((_, silent)) = self.silent.filter(|(at, _)| *at == nth) {
                self.goes_on.set(now + silent);
            }
            let answers = self.goes_on.get().max(now) + 1;
            self.was_put.borrow_mut().extend(order);
            self.due.borrow_mut().extend(order.map(|number| (answers, Due::Takes(number))));
            let ends = now + u64::try_from(wait.as_millis()).unwrap();
            while self.now.get() < answers.min(ends) {
                self.tick();
            }
            (answers <= ends).then(answer)
        });
        asked.map_or(Err(Silence::Unasked), |(answer, _)| answer.ok_or(Silence::Late))
    }

    fn put(&self, text: &str) -> Came {
        self.put_within(WAITS, text)
    }

    fn put_within(&self, all: Duration, text: &str) -> Came {
        let late = Patience::until(&self.clock, all + Duration::from_millis(1));
        let (windows, pages, fields) = (vec![()], Vec::new(), vec![()]);
        let place = Place { field: (), windows, pages, fields, replaces: false };
        let (what, written) = ((Room::Scale, text), Mutex::new(Written::new()));
        let patience = Patience::until(&self.clock, all).briefly();
        let told = fill(self, &place, what, &written, &patience);
        assert!(!late.is_over());
        told.map(|told| (told.kind, told.observed.get().as_f64()))
    }
}

fn nobody_asks() -> ! {
    panic!("a number needs no cursor")
}

impl App for Slider {
    type One = ();

    fn cursor(&self, (): &(), _: &Patience<'_>) -> Result<Option<Cursor>, Silence> {
        nobody_asks()
    }

    fn is_edited(&self, (): &(), _: &Patience<'_>) -> Result<bool, Silence> {
        nobody_asks()
    }

    fn typed_in(&self, _: &Patience<'_>) -> Result<[Option<()>; 2], Silence> {
        nobody_asks()
    }

    fn found(&self, (): &(), _: Search, _: &Patience<'_>) -> Result<Vec<()>, Silence> {
        nobody_asks()
    }

    fn is_used(&self) -> bool {
        nobody_asks()
    }

    fn held(&self, (): &(), patience: &Patience<'_>) -> Result<Option<Held>, Silence> {
        self.ask(patience, None, || {
            let number = self.stands_at.get()?;
            Some(if self.way == Way::Untold { Held::Untold } else { Held::Number(number) })
        })
    }

    fn does(&self, (): &(), order: Order<'_>, patience: &Patience<'_>) -> Result<i32, Silence> {
        let Order::Hold(Held::Number(number)) = order else { panic!("{order:?} is no number") };
        self.ask(patience, Some(*number), || 0)
    }

    fn rest(&self, patience: &Patience<'_>) -> bool {
        let is_time = !patience.is_over();
        for _ in 0..20 {
            if is_time {
                self.tick();
            }
        }
        is_time
    }
}

fn told(kind: &str, now: Option<f64>) -> Told {
    (kind.to_owned(), now)
}

#[test]
fn a_slider_goes_where_it_is_put() {
    let after = |text: &str| {
        let slider = Slider::new(Way::Takes);
        (slider.put(text), slider.was_put.into_inner())
    };
    assert_eq!(after(" 45 "), (Ok(told("holds", Some(45.0))), vec![45.0]));
    assert_eq!(after("120"), (Ok(told("holds", Some(100.0))), vec![120.0]));
    assert_eq!(after("30"), (Ok(told("holds", Some(30.0))), vec![]), "it stands there already");
    for none in ["loud", "", "inf", "NaN", "45 %"] {
        let (came, was_put) = after(none);
        assert!(matches!(came, Err(PlatformError::Invalid { what: "value", .. })), "{came:?}");
        assert_eq!(was_put, [0.0; 0], "{none}");
    }
}

#[test]
fn the_answer_is_what_it_stands_at_in_the_end() {
    let after = |way| Slider::new(way).put("45");
    assert_eq!(after(Way::Refuses), Ok(told("kept", Some(30.0))));
    assert_eq!(after(Way::ByAndBy), Ok(told("holds", Some(45.0))));
    assert_eq!(after(Way::PutsBack), Ok(told("kept", Some(30.0))));
    assert_eq!(after(Way::Goes), Ok(told("gone", None)));
    assert_eq!(after(Way::Untold), Ok(told("answered", None)));
    // Nobody waits for longer than that for one that does not move.
    let stays = Slider::new(Way::Refuses);
    assert!(stays.put("45").is_ok() && stays.now.get() < 800, "{}", stays.now.get());
}

/// Nobody hears that nothing was done when it can have been.
#[test]
fn an_app_that_says_nothing_is_told_as_it_is() {
    let after = |all, nth, wait| {
        let slider = Slider { silent: Some((nth, wait)), ..Slider::new(Way::Takes) };
        let came = slider.put_within(Duration::from_millis(all), "45");
        (came, slider.was_put.into_inner().len())
    };
    let undone = Deed::Fill.refused("its app did not answer in time, so nothing was done");
    // It says nothing at all, or answers too late for the order.
    for (all, wait) in [(2_000, 10_000), (600, 550)] {
        assert_eq!(after(all, 0, wait), (Err(undone.clone()), 0));
    }
    // One that is busy for a while is asked again.
    for nth in 0..=3 {
        assert_eq!(after(2_000, nth, 1_000), (Ok(told("holds", Some(45.0))), 1), "{nth}");
    }
    for nth in 1..=3 {
        assert_eq!(after(2_000, nth, 10_000), (Ok(told("begun", None)), 1), "{nth}");
    }
    let gone = Slider::new(Way::Takes);
    gone.stands_at.set(None);
    assert_eq!((gone.put("45"), gone.was_put.into_inner().len()), (Err(MISSING), 0));
}

/// The last look has time of its own.
#[test]
fn what_it_stands_at_is_told_when_little_time_is_left() {
    for all in [350, 500, 800] {
        let after = |way| Slider::new(way).put_within(Duration::from_millis(all), "45");
        assert_eq!(after(Way::Refuses), Ok(told("kept", Some(30.0))), "{all}");
        assert_eq!(after(Way::Takes), Ok(told("holds", Some(45.0))), "{all}");
    }
}
