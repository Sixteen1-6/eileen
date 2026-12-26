//! What puts a text into a field, made without the keyboard, and what shows that the field holds it.
//!
//! - **The field has the cursor first.** An app shows a text that is put into any other field, and never
//!   hears of it. A page puts it into the field with the cursor instead, over what the user has there. So
//!   nothing is written before the field itself says that it has the cursor, where it can say so.
//! - **Then the user's field has it back,** with what was marked there. With that the app is done with the
//!   one that was filled in, as when the user goes on to the next. No Return is pressed: that can send.
//! - **What the user has written stays theirs.** A field of several lines is filled in only while it is
//!   empty, or still holds what was put there the last time.
//! - **What it holds is read afterwards,** because an app can say that it took a text and refuse it, or
//!   write it in its own way.

use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use eileen_contracts::core_io::Verification;
use eileen_contracts::ids::Untrusted;
use eileen_platform::PlatformError;

use crate::elements::Said;
use crate::ffi::Silence;
use crate::within::{Deed, MISSING};

/// The most fields that are known for what was put into them.
const MOST: usize = 64;

/// What is to be filled in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Room {
    /// A field of one line.
    Line,
    /// One of several lines, which can hold a whole letter.
    Lines,
    /// What stands at a number, such as a slider. It needs no cursor.
    Scale,
}

/// What a field holds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Held {
    Text(String),
    Number(f64),
    /// Something that its app does not tell, or of another kind.
    Untold,
}

/// A field that is filled in.
pub(crate) trait Filled {
    /// What it holds, or nothing when it is gone.
    fn held(&self) -> Result<Option<Held>, Silence>;
    /// Whether it has the cursor, or nothing where its app does not tell.
    fn has_cursor(&self) -> Result<Option<bool>, Silence>;
    /// Has its app put the cursor there, which need not do it at once, and answers whether the app takes
    /// that at all.
    fn take_cursor(&self) -> Result<bool, Silence>;
    /// Puts the cursor back where it was, if it was anywhere else.
    fn give_back(&self);
    /// Has it hold this and nothing else, and gives the error that this ended with, 0 for none.
    fn put(&self, held: &Held) -> Result<i32, Silence>;
    /// Waits a moment before another look, or answers `false` when its app has had long enough.
    fn rest(&self) -> bool;
}

impl Room {
    /// By what the field says right before.
    pub(crate) fn of<E>(said: &Said<E>, patterns: &[String]) -> Result<Self, PlatformError> {
        if said.is_grey {
            Err(Deed::Fill.refused("it is greyed out"))
        } else if !said.can.set {
            Err(Deed::Fill.refused("its app lets nobody else put anything there"))
        } else if patterns.iter().any(|pattern| pattern == "RangeValue") {
            Ok(Self::Scale)
        } else if said.role == "AXTextArea" {
            Ok(Self::Lines)
        } else {
            Ok(Self::Line)
        }
    }

    fn takes(self, text: &str) -> Result<Held, PlatformError> {
        if self != Self::Scale {
            return Ok(Held::Text(text.to_owned()));
        }
        let number = text.trim().parse().ok().filter(|number: &f64| number.is_finite());
        let detail = || "only a number can be put there".to_owned();
        number
            .map(Held::Number)
            .ok_or_else(|| PlatformError::Invalid { what: "value", detail: detail() })
    }
}

/// Puts a text into a field, and says what it holds then. `is_known` says whether a text is what was put
/// there the last time.
pub(crate) fn fill(
    field: &impl Filled,
    room: Room,
    text: &str,
    is_known: impl Fn(&str) -> bool,
) -> Result<Verification, PlatformError> {
    let undone = |silence| Deed::Fill.undone(silence);
    let wanted = room.takes(text)?;
    let before = field.held().map_err(undone)?.ok_or(MISSING)?;
    if before == wanted {
        return Ok(seen("holds", &before));
    }
    let is_free = match &before {
        Held::Text(has) => has.trim().is_empty() || is_known(has),
        Held::Number(_) | Held::Untold => false,
    };
    if room == Room::Lines && !is_free {
        return Err(Deed::Fill.refused("the user can have written what is in it"));
    }
    let moves = room != Room::Scale && field.has_cursor().map_err(undone)? != Some(true);
    if moves && let Err(error) = move_cursor(field) {
        field.give_back();
        return Err(error);
    }
    let put = field.put(&wanted);
    if moves {
        field.give_back();
    }
    let late = |silence: Silence| silence.error(Deed::Fill.call());
    match put {
        Ok(0) => Ok(settled(field, &wanted, &before)),
        Ok(code) => match field.held().map_err(late)? {
            Some(now) if now == before => {
                Err(PlatformError::Os { call: "AXValue", code: code.into() })
            }
            now => Ok(now.map_or_else(gone, |now| seen("holds", &now))),
        },
        // Whoever has no answer to anything else either can still do it later.
        Err(Silence::Late) => Ok(match field.held().map_err(late)? {
            Some(now) if now == wanted => seen("holds", &now),
            Some(_) => seen("begun", &Held::Untold),
            None => gone(),
        }),
        Err(silence) => Err(undone(silence)),
    }
}

/// Puts the cursor into a field, and waits until that says so itself.
fn move_cursor(field: &impl Filled) -> Result<(), PlatformError> {
    let undone = |silence| Deed::Fill.undone(silence);
    let mut goes_on = field.take_cursor().map_err(undone)?;
    while goes_on {
        if field.has_cursor().map_err(undone)? != Some(false) {
            return Ok(());
        }
        goes_on = field.rest();
    }
    Err(Deed::Fill.refused("the cursor does not go there, so nothing was done"))
}

/// What a field holds once its app has taken what was put there, or has had long enough for it.
fn settled(field: &impl Filled, wanted: &Held, before: &Held) -> Verification {
    loop {
        match field.held() {
            Ok(None) => return gone(),
            Ok(Some(Held::Untold)) | Err(_) => return seen("answered", &Held::Untold),
            Ok(Some(now)) if now == *wanted || now != *before => return seen("holds", &now),
            Ok(Some(now)) => {
                if !field.rest() {
                    return seen("kept", &now);
                }
            }
        }
    }
}

fn gone() -> Verification {
    seen("gone", &Held::Untold)
}

/// What was looked at, and what the field held then.
fn seen(kind: &str, held: &Held) -> Verification {
    let held = match held {
        Held::Text(text) => text.as_str().into(),
        Held::Number(number) => (*number).into(),
        Held::Untold => ().into(),
    };
    Verification { kind: kind.to_owned(), observed: Untrusted::new(held) }
}

/// What was put into fields, in short, the last one at the end.
#[derive(Debug)]
pub(crate) struct Written<E>(VecDeque<(E, u64)>);

impl<E: Clone + PartialEq> Written<E> {
    pub(crate) const fn new() -> Self {
        Self(VecDeque::new())
    }

    /// Whether this is what was put into a field the last time.
    pub(crate) fn has(&self, field: &E, text: &str) -> bool {
        self.0.iter().any(|(it, short)| it == field && *short == in_short(text))
    }

    pub(crate) fn note(&mut self, field: &E, text: &str) {
        self.0.retain(|(it, _)| it != field);
        self.0.push_back((field.clone(), in_short(text)));
        if self.0.len() > MOST {
            self.0.pop_front();
        }
    }
}

fn in_short(text: &str) -> u64 {
    let mut short = DefaultHasher::new();
    text.hash(&mut short);
    short.finish()
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use eileen_platform::PlatformError;

    use super::Held::{Number, Text, Untold};
    use super::{Filled, Held, MOST, Room, Written, fill};
    use crate::elements::Said;
    use crate::ffi::Silence;
    use crate::roles::{Can, Holder};
    use crate::within::{Deed, MISSING};

    type Look = Result<Option<Held>, Silence>;

    /// What was looked at after a text was put there, and what the field held then.
    type Seen = (String, Held);

    /// A field that a test makes up. It keeps what happens to it, one letter for each step.
    struct Made {
        /// What it holds at each look, the last one for all that follow.
        looks: RefCell<Vec<Look>>,
        /// Whether it has the cursor at each look, the last one for all that follow.
        cursor: RefCell<Vec<Option<bool>>>,
        takes: Result<bool, Silence>,
        puts: Result<i32, Silence>,
        rests: Cell<u32>,
        steps: RefCell<String>,
    }

    impl Made {
        fn new(looks: &[Held]) -> Self {
            Self {
                looks: RefCell::new(looks.iter().rev().cloned().map(Some).map(Ok).collect()),
                cursor: RefCell::new(vec![Some(true), Some(false)]),
                takes: Ok(true),
                puts: Ok(0),
                rests: Cell::new(3),
                steps: RefCell::new(String::new()),
            }
        }

        /// The same with something else at the last look.
        fn then(self, last: Look) -> Self {
            self.looks.borrow_mut().insert(0, last);
            self
        }

        fn step(&self, step: char) {
            self.steps.borrow_mut().push(step);
        }

        /// What comes of a text, and all that was done for it.
        fn takes(&self, room: Room, text: &str) -> (Result<Seen, PlatformError>, String) {
            let came = fill(self, room, text, |has| has == "mine").map(|it| {
                let now = it.observed.get();
                let text = now.as_str().map(|text| Text(text.to_owned()));
                let held = text.or_else(|| now.as_f64().map(Number)).unwrap_or(Untold);
                assert_eq!(now.is_null(), held == Untold, "{now}");
                (it.kind, held)
            });
            (came, self.steps.take())
        }
    }

    impl Filled for Made {
        fn held(&self) -> Look {
            let mut looks = self.looks.borrow_mut();
            if looks.len() > 1 { looks.pop().unwrap() } else { looks[0].clone() }
        }

        fn has_cursor(&self) -> Result<Option<bool>, Silence> {
            let mut looks = self.cursor.borrow_mut();
            Ok(if looks.len() > 1 { looks.pop().unwrap() } else { looks[0] })
        }

        fn take_cursor(&self) -> Result<bool, Silence> {
            self.step('f');
            self.takes
        }

        fn give_back(&self) {
            self.step('b');
        }

        fn put(&self, held: &Held) -> Result<i32, Silence> {
            self.step(if matches!(held, Number(_)) { 'n' } else { 'v' });
            self.puts
        }

        fn rest(&self) -> bool {
            let left = self.rests.get();
            self.rests.set(left.saturating_sub(1));
            self.step('.');
            left > 0
        }
    }

    fn text(text: &str) -> Held {
        Text(text.to_owned())
    }

    fn holds(now: &str) -> Seen {
        saw("holds", text(now))
    }

    fn saw(kind: &str, held: Held) -> Seen {
        (kind.to_owned(), held)
    }

    #[test]
    fn a_text_goes_in_once_the_field_has_the_cursor_and_the_user_has_it_back() {
        let made = Made::new(&[text("old"), text("new")]);
        assert_eq!(made.takes(Room::Line, "new"), (Ok(holds("new")), "fvb".to_owned()));
        let (yes, no) = (Some(true), Some(false));
        // An app that puts it there by and by, one in which the user is in that field already, and one
        // that tells nobody.
        for (looks, steps) in [(&[no, no, no, yes][..], "f..vb"), (&[yes], "v"), (&[None], "fvb")] {
            let made = Made::new(&[text("old"), text("new")]);
            made.cursor.replace(looks.iter().rev().copied().collect());
            assert_eq!(made.takes(Room::Line, "new"), (Ok(holds("new")), steps.to_owned()));
        }
    }

    /// A page would put the text over what the user has in the field with the cursor.
    #[test]
    fn nothing_is_put_where_the_cursor_does_not_go() {
        let never = Made::new(&[text("old")]);
        never.cursor.replace(vec![Some(false)]);
        let refused = Err(Deed::Fill.refused("the cursor does not go there, so nothing was done"));
        assert_eq!(never.takes(Room::Line, "new"), (refused.clone(), "f....b".to_owned()));
        let other = Made { takes: Ok(false), ..Made::new(&[text("old")]) };
        assert_eq!(other.takes(Room::Line, "new"), (refused, "fb".to_owned()));
        let hangs = Made { takes: Err(Silence::Late), ..Made::new(&[text("old")]) };
        let busy = Err(Deed::Fill.undone(Silence::Late));
        assert_eq!(hangs.takes(Room::Line, "new"), (busy, "fb".to_owned()));
    }

    #[test]
    fn the_answer_is_what_the_field_holds_then() {
        let after = |made: &Made| made.takes(Room::Line, "1934").0.unwrap();
        let looks =
            |looks: &[&str]| Made::new(&looks.iter().copied().map(text).collect::<Vec<_>>());
        assert_eq!(after(&looks(&["7", "1,934"])), holds("1,934"));
        assert_eq!(after(&looks(&["7", ""])), holds(""));
        assert_eq!(after(&looks(&["7", "7", "1934"])), holds("1934"));
        assert_eq!(after(&looks(&["7", "7"])), saw("kept", text("7")));
        assert_eq!(after(&looks(&["7"]).then(Ok(None))), saw("gone", Untold));
        for untold in [Ok(Some(Untold)), Err(Silence::Late)] {
            assert_eq!(after(&looks(&["7"]).then(untold)), saw("answered", Untold));
        }
        assert_eq!(after(&Made::new(&[Untold, text("1934")])), holds("1934"));
        // It is there already, so its app is not asked for anything.
        let made = looks(&["1934"]);
        assert_eq!(made.takes(Room::Line, "1934"), (Ok(holds("1934")), String::new()));
    }

    #[test]
    fn an_app_that_fails_or_takes_long_is_told_as_it_is() {
        let after = |puts, made: Made| {
            let made = Made { puts, ..made };
            let (came, steps) = made.takes(Room::Line, "new");
            assert_eq!(steps, "fvb", "the user has their cursor back in any case");
            came
        };
        let (old, new) = (|| Made::new(&[text("old")]), || Made::new(&[text("old"), text("new")]));
        let error = PlatformError::Os { call: "AXValue", code: -25_200 };
        assert_eq!(after(Ok(-25_200), old()), Err(error));
        assert_eq!(after(Ok(-25_200), new()), Ok(holds("new")));
        assert_eq!(after(Ok(-25_202), old().then(Ok(None))), Ok(saw("gone", Untold)));
        let late = |made| after(Err(Silence::Late), made);
        assert_eq!(late(old()), Ok(saw("begun", Untold)));
        assert_eq!(late(new()), Ok(holds("new")));
        assert_eq!(late(old().then(Ok(None))), Ok(saw("gone", Untold)));
        let unknown = PlatformError::DeadlineExceeded { call: "set_value" };
        assert_eq!(late(old().then(Err(Silence::Late))), Err(unknown));
        let undone = Deed::Fill.undone(Silence::Unasked);
        assert_eq!(after(Err(Silence::Unasked), old()), Err(undone));
    }

    #[test]
    fn what_nobody_can_read_or_find_is_left_alone() {
        let busy = Err(Deed::Fill.undone(Silence::Late));
        let hangs = Made::new(&[]).then(Err(Silence::Late));
        assert_eq!(hangs.takes(Room::Line, "new"), (busy, String::new()));
        let gone = Made::new(&[]).then(Ok(None));
        assert_eq!(gone.takes(Room::Line, "new"), (Err(MISSING), String::new()));
    }

    /// The whole of a letter would go at once.
    #[test]
    fn what_the_user_has_written_in_several_lines_stays() {
        let theirs = Deed::Fill.refused("the user can have written what is in it");
        for (has, may) in [("", true), (" \n", true), ("mine", true), ("Dear Kim", false)] {
            let made = Made::new(&[text(has), text("new")]);
            let came = if may { Ok(holds("new")) } else { Err(theirs.clone()) };
            let steps = if may { "fvb" } else { "" };
            assert_eq!(made.takes(Room::Lines, "new"), (came, steps.to_owned()), "{has:?}");
        }
        let untold = Made::new(&[Untold]);
        assert_eq!(untold.takes(Room::Lines, "new"), (Err(theirs), String::new()));
    }

    #[test]
    fn a_slider_takes_a_number_and_no_cursor() {
        let after = |value: &str, now: f64| {
            Made::new(&[Number(30.0), Number(now)]).takes(Room::Scale, value)
        };
        assert_eq!(after(" 45 ", 45.0), (Ok(saw("holds", Number(45.0))), "n".to_owned()));
        assert_eq!(after("120", 100.0), (Ok(saw("holds", Number(100.0))), "n".to_owned()));
        for none in ["loud", "", "inf", "NaN", "45 %"] {
            let (came, steps) = after(none, 45.0);
            assert!(matches!(came, Err(PlatformError::Invalid { what: "value", .. })), "{came:?}");
            assert_eq!(steps, "", "{none}");
        }
    }

    #[test]
    fn a_field_is_what_it_says_that_it_is() {
        let room = |role: &str, can_set: bool, is_grey: bool| {
            let (role, can) = (role.to_owned(), Can { set: can_set, ..Can::default() });
            let said = Said::<()> { role, is_grey, can, ..Said::default() };
            let window = eileen_contracts::desktop::WindowRef { hwnd: 1, pid: 2 };
            Room::of(&said, &said.info(Holder::Other, window).patterns)
        };
        assert_eq!(room("AXTextField", true, false), Ok(Room::Line));
        assert_eq!(room("AXComboBox", true, false), Ok(Room::Line));
        assert_eq!(room("AXTextArea", true, false), Ok(Room::Lines));
        assert_eq!(room("AXSlider", true, false), Ok(Room::Scale));
        for (can_set, is_grey) in [(true, true), (false, false)] {
            let refused = room("AXTextField", can_set, is_grey);
            assert!(matches!(refused, Err(PlatformError::Refused { .. })), "{refused:?}");
        }
    }

    #[test]
    fn a_text_is_known_until_another_takes_its_place() {
        let mut written = Written::new();
        written.note(&0, "Paper");
        assert!(written.has(&0, "Paper"));
        assert!(!written.has(&0, "Paper, and what the user wrote") && !written.has(&1, "Paper"));
        written.note(&0, "Pens");
        assert!(written.has(&0, "Pens") && !written.has(&0, "Paper"));
        for field in 1..MOST {
            written.note(&field, "Ink");
        }
        assert!(written.has(&0, "Pens") && written.has(&1, "Ink"));
        written.note(&MOST, "Ink");
        assert!(!written.has(&0, "Pens") && written.has(&1, "Ink"));
    }
}
