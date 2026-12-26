//! What a click on an element does, made without the pointer, and what shows that it was made.
//!
//! An app says that it has done it once it is done with it. One that asks the user something first says
//! nothing until they have answered, though it answers everything else. An app takes one question after
//! the other, so once it answers a later one, it has begun with the press.
//!
//! What it says can be wrong both ways. An app says that it did what a greyed-out button cannot do, so
//! an element is asked what it can do right before it is pressed. Where a press takes the element away,
//! as on the button that closes a sheet, the app can say that there is no such element.

use std::collections::HashSet;
use std::hash::Hash;

use eileen_contracts::core_io::Verification;
use eileen_contracts::ids::Untrusted;
use eileen_platform::PlatformError;

use crate::elements::Said;
use crate::ffi::Silence;

/// How many elements around another one are gone through at most.
const DEEPEST: usize = 100;

/// `kAXErrorInvalidUIElement`: there is no such element.
pub(crate) const NO_ELEMENT: i32 = -25_202;

/// The element is not in its window any more.
pub(crate) const MISSING: PlatformError = PlatformError::NotFound { what: "that element" };

/// Its app has not said whether the element is still there, so nobody has pressed anything.
pub(crate) const BUSY: PlatformError = PlatformError::Refused {
    what: "pressing it",
    reason: "its app did not answer in time, so nothing was pressed",
};

/// Its app has given the element to something else since its caller saw it.
pub(crate) const CHANGED: PlatformError = PlatformError::Refused {
    what: "pressing it",
    reason: "it is called something else by now, so nothing was pressed",
};

/// The user has to be done with what is in front of the element first. A click of theirs does nothing on
/// it until then. A press without the pointer would do it behind a sheet, and nothing behind an alert,
/// and the app says each time that it did.
pub(crate) const COVERED: PlatformError = PlatformError::Refused {
    what: "pressing it",
    reason: "its app has put a question in front of it, which has to be answered first",
};

/// How an element is pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    /// It does what a click on it does.
    Click,
    /// It is chosen among those beside it, as a row of a list is, which answers no click.
    Choose,
}

/// What of an element shows that it was pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shows {
    /// Nothing, but that its app says so.
    Nothing,
    /// Its value: 1 when it is on, 0 when it is off, and 2 when it is half ticked.
    Switch,
    /// Its value, for one of several of which one is on.
    Choice,
    /// Whether it is chosen.
    Row,
}

/// How an element stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    /// It is there, and nothing more is to be seen of it.
    There,
    /// It is on or off, or half ticked.
    On(Option<bool>),
    /// Whether it is the one of several that is on.
    Chosen(bool),
}

impl State {
    /// By the number that shows it.
    pub(crate) const fn new(shows: Shows, number: Option<i64>) -> Self {
        match (shows, number) {
            (Shows::Nothing, _) | (_, None) => Self::There,
            (Shows::Switch, Some(0)) => Self::On(Some(false)),
            (Shows::Switch, Some(1)) => Self::On(Some(true)),
            (Shows::Switch, Some(_)) => Self::On(None),
            (Shows::Choice | Shows::Row, Some(number)) => Self::Chosen(number != 0),
        }
    }
}

/// How an element is pressed, and what shows it, by what the element says right before.
pub(crate) fn way<E>(said: &Said<E>, patterns: &[String]) -> Result<(Way, Shows), PlatformError> {
    let refused = |reason| Err(PlatformError::Refused { what: "pressing it", reason });
    let does = |name: &str| patterns.iter().any(|pattern| pattern == name);
    if said.is_grey {
        refused("it is greyed out")
    } else if !said.can.press {
        if said.can.select {
            Ok((Way::Choose, Shows::Row))
        } else {
            refused("no click does anything on it")
        }
    } else if does("Toggle") {
        Ok((Way::Click, Shows::Switch))
    } else if does("SelectionItem") {
        Ok((Way::Click, Shows::Choice))
    } else {
        Ok((Way::Click, Shows::Nothing))
    }
}

/// An element that is pressed.
pub(crate) trait Pressed {
    /// Has its app do it, and gives the error that this ended with, 0 for none.
    fn go(&self, way: Way) -> Result<i32, Silence>;
    /// How it stands now, or nothing when it is gone.
    fn state(&self) -> Result<Option<State>, Silence>;
    /// Waits a moment before another look, or answers `false` when its app has had long enough.
    fn rest(&self) -> bool;
}

/// Presses an element, and says what shows that.
pub(crate) fn press(element: &impl Pressed, way: Way) -> Result<Verification, PlatformError> {
    let before = element.state().map_err(unpressed)?.ok_or(MISSING)?;
    let late = |silence: Silence| silence.error("invoke");
    let error = match element.go(way) {
        Ok(error) => error,
        // Whoever has no answer to anything else either can still do it later.
        Err(Silence::Late) => return Ok(seen(false, element.state().map_err(late)?)),
        Err(silence) => return Err(unpressed(silence)),
    };
    loop {
        let now = match element.state() {
            // Its app is at something else already.
            Err(_) if error == 0 => return Ok(seen(true, Some(State::There))),
            now => now.map_err(late)?,
        };
        let is_done = match now {
            // One that had gone before the press says the same as one that has gone with it.
            None => error != NO_ELEMENT,
            Some(State::Chosen(true)) => true,
            Some(State::There) => error == 0,
            Some(now) => now != before,
        };
        if is_done {
            return Ok(seen(true, now));
        }
        if now.is_none() || !element.rest() {
            return match way {
                Way::Click if error == 0 => Ok(seen(true, now)),
                Way::Choose if now.is_some() => {
                    Err(PlatformError::Refused { what: "choosing it", reason: "its app did not" })
                }
                Way::Click | Way::Choose => {
                    Err(PlatformError::Os { call: "AXPress", code: error.into() })
                }
            };
        }
    }
}

/// The error when an app did not answer before anything was pressed.
pub(crate) const fn unpressed(silence: Silence) -> PlatformError {
    match silence {
        Silence::Late | Silence::Unasked => BUSY,
        Silence::Forbidden => silence.error("invoke"),
    }
}

/// What was looked at after a press, and how it was: whether the element is on, when it can be. That is
/// told of a press that its app is not done with as well.
fn seen(is_done: bool, now: Option<State>) -> Verification {
    let kind = match now {
        None => "gone",
        Some(_) if !is_done => "begun",
        Some(State::There) => "answered",
        Some(State::On(_) | State::Chosen(_)) => "is_on",
    };
    let is_on = match now {
        Some(State::On(is_on)) => is_on,
        Some(State::Chosen(is_on)) => Some(is_on),
        None | Some(State::There) => None,
    };
    Verification { kind: kind.to_owned(), observed: Untrusted::new(is_on.into()) }
}

/// Which elements are in a window. An app can keep one that it has taken out of a window, and that one
/// says of itself all that it said before.
#[derive(Debug)]
pub(crate) struct Inside<E>(HashSet<E>);

impl<E: Clone + Eq + Hash> Inside<E> {
    pub(crate) fn new(window: E) -> Self {
        Self(HashSet::from([window]))
    }

    /// Whether an element is in the window. `around` says what one is in.
    pub(crate) fn has(
        &mut self,
        element: &E,
        around: impl FnMut(&E) -> Result<Option<E>, Silence>,
    ) -> Result<bool, Silence> {
        let way = way_up(element, |it| self.0.contains(it), around)?;
        let is_there = way.is_some();
        self.0.extend(way.into_iter().flatten());
        Ok(is_there)
    }
}

/// An element and all that it is in, up to the first that is one of `those`, which is left out.
/// Nothing, when it is in none of them. `around` says what an element is in.
pub(crate) fn way_up<E: Clone>(
    element: &E,
    those: impl Fn(&E) -> bool,
    mut around: impl FnMut(&E) -> Result<Option<E>, Silence>,
) -> Result<Option<Vec<E>>, Silence> {
    let mut way = Vec::new();
    let mut next = element.clone();
    while !those(&next) {
        let holder = if way.len() < DEEPEST { around(&next)? } else { None };
        let Some(holder) = holder else { return Ok(None) };
        way.push(next);
        next = holder;
    }
    Ok(Some(way))
}

/// Whether a sheet is in front of an element, by its way up to its window. `sheets` says which are on
/// the window or on another sheet.
pub(crate) fn is_covered<E: Clone + PartialEq>(
    window: &E,
    way: &[E],
    mut sheets: impl FnMut(&E) -> Result<Vec<E>, Silence>,
) -> Result<bool, Silence> {
    let mut holder = window.clone();
    // Each sheet that the element is in is on the way once.
    for _ in 0..=way.len() {
        match sheets(&holder)?.as_slice() {
            [] => return Ok(false),
            [sheet] if way.contains(sheet) => holder = sheet.clone(),
            _ => break,
        }
    }
    Ok(true)
}

/// Whether a window cannot be used while the user is not done with an alert of its app. `windows` are all
/// that the app has, from front to back, each with whether it is such an alert. Of two, the one in front
/// can be used.
pub(crate) fn has_to_wait<E: PartialEq>(window: &E, windows: &[(E, bool)]) -> bool {
    let alert = windows.iter().find(|(_, is_alert)| *is_alert);
    alert.is_some_and(|(alert, _)| alert != window)
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use eileen_contracts::ids::Untrusted;
    use eileen_platform::PlatformError;

    use super::State::{Chosen, On, There};
    use super::{
        BUSY, Inside, MISSING, NO_ELEMENT, Pressed, Shows, State, Way, has_to_wait, is_covered,
        press, way, way_up,
    };
    use crate::elements::Said;
    use crate::ffi::Silence;
    use crate::roles::{Can, Holder};

    /// An element that a test makes up.
    struct Made {
        /// How it stands at each look, the last one for all that follow.
        states: RefCell<Vec<Result<Option<State>, Silence>>>,
        answer: Result<i32, Silence>,
        pressed: Cell<u32>,
        rests: Cell<u32>,
    }

    impl Made {
        fn new(answer: Result<i32, Silence>, states: &[Result<Option<State>, Silence>]) -> Self {
            let states = RefCell::new(states.iter().rev().copied().collect());
            Self { states, answer, pressed: Cell::new(0), rests: Cell::new(3) }
        }
    }

    impl Pressed for Made {
        fn go(&self, _: Way) -> Result<i32, Silence> {
            self.pressed.set(self.pressed.get() + 1);
            self.answer
        }

        fn state(&self) -> Result<Option<State>, Silence> {
            let mut states = self.states.borrow_mut();
            if states.len() > 1 { states.pop().unwrap() } else { states[0] }
        }

        fn rest(&self) -> bool {
            let left = self.rests.get();
            self.rests.set(left.saturating_sub(1));
            left > 0
        }
    }

    /// What comes of a click, and whether it was made.
    fn click(
        answer: Result<i32, Silence>,
        states: &[Result<Option<State>, Silence>],
    ) -> (Result<(String, Option<bool>), PlatformError>, bool) {
        let made = Made::new(answer, states);
        let came = press(&made, Way::Click).map(|it| (it.kind, it.observed.get().as_bool()));
        (came, made.pressed.get() == 1)
    }

    fn saw(
        kind: &str,
        is_on: Option<bool>,
    ) -> (Result<(String, Option<bool>), PlatformError>, bool) {
        (Ok((kind.to_owned(), is_on)), true)
    }

    #[test]
    fn a_press_is_checked_by_what_the_element_shows() {
        let is = |state| Ok(Some(state));
        assert_eq!(click(Ok(0), &[is(There)]), saw("answered", None));
        let ticked = [is(On(Some(false))), is(On(Some(false))), is(On(Some(true)))];
        assert_eq!(click(Ok(0), &ticked), saw("is_on", Some(true)));
        assert_eq!(click(Ok(0), &[is(On(Some(true))), is(On(None))]), saw("is_on", None));
        // One that asks first is still what it was.
        assert_eq!(click(Ok(0), &[is(On(Some(true)))]), saw("is_on", Some(true)));
        let made = Made::new(Ok(0), &[is(Chosen(true))]);
        press(&made, Way::Click).unwrap();
        assert_eq!(made.rests.get(), 3, "nothing is waited for where nothing can change");
    }

    /// The button that closes a sheet is gone with it, and its app says that there is no such button.
    #[test]
    fn an_error_after_the_press_is_none() {
        let is = |state| Ok(Some(state));
        assert_eq!(click(Ok(-25_205), &[is(There), Ok(None)]), saw("gone", None));
        assert_eq!(click(Ok(0), &[is(There), Ok(None)]), saw("gone", None));
        let ticked = [is(On(Some(false))), is(On(Some(true)))];
        assert_eq!(click(Ok(-25_200), &ticked), saw("is_on", Some(true)));
        assert_eq!(click(Ok(0), &[is(There), Err(Silence::Late)]), saw("answered", None));
        // Where nothing shows it, nobody knows.
        let failed = |code| (Err(PlatformError::Os { call: "AXPress", code }), true);
        assert_eq!(click(Ok(-25_205), &[is(There)]), failed(-25_205));
        assert_eq!(click(Ok(-25_200), &[is(On(None))]), failed(-25_200));
        // It can have gone before the press as well as with it.
        assert_eq!(click(Ok(NO_ELEMENT), &[is(There), Ok(None)]), failed(-25_202));
        assert_eq!(click(Ok(NO_ELEMENT), &ticked), saw("is_on", Some(true)));
    }

    #[test]
    fn an_app_that_answers_something_else_has_begun() {
        let is = |state| Ok(Some(state));
        assert_eq!(click(Err(Silence::Late), &[is(There)]), saw("begun", None));
        assert_eq!(click(Err(Silence::Late), &[is(There), Ok(None)]), saw("gone", None));
        // A box that asks first whether to be ticked.
        let asks = [is(On(Some(false))), is(On(Some(false)))];
        assert_eq!(click(Err(Silence::Late), &asks), saw("begun", Some(false)));
        let turned = [is(Chosen(false)), is(Chosen(true))];
        assert_eq!(click(Err(Silence::Late), &turned), saw("begun", Some(true)));
        let hangs = [is(There), Err(Silence::Late)];
        let unknown = PlatformError::DeadlineExceeded { call: "invoke" };
        assert_eq!(click(Err(Silence::Late), &hangs), (Err(unknown), true));
    }

    /// Whoever hears that nothing was pressed can try again.
    #[test]
    fn what_was_not_pressed_is_refused() {
        assert_eq!(click(Ok(0), &[Err(Silence::Late)]), (Err(BUSY), false));
        assert_eq!(click(Ok(0), &[Ok(None)]), (Err(MISSING), false));
        assert_eq!(click(Err(Silence::Unasked), &[Ok(Some(There))]).0, Err(BUSY));
        let forbidden = click(Ok(0), &[Err(Silence::Forbidden)]);
        assert!(matches!(
            forbidden,
            (Err(PlatformError::Refused { what: "asking its app", .. }), false)
        ));
    }

    #[test]
    fn a_row_that_is_not_chosen_then_was_refused() {
        let choose = |states: &[Result<Option<State>, Silence>]| {
            press(&Made::new(Ok(0), states), Way::Choose).map(|it| it.observed)
        };
        let is = |state| Ok(Some(state));
        let on = Ok(Untrusted::new(true.into()));
        assert_eq!(choose(&[is(Chosen(false)), is(Chosen(false)), is(Chosen(true))]), on);
        assert_eq!(choose(&[is(Chosen(true))]), on);
        let refused = choose(&[is(Chosen(false))]);
        assert!(matches!(refused, Err(PlatformError::Refused { what: "choosing it", .. })));
        let gone = Made::new(Ok(NO_ELEMENT), &[is(Chosen(false)), Ok(None)]);
        let unknown = press(&gone, Way::Choose);
        assert_eq!(unknown, Err(PlatformError::Os { call: "AXPress", code: -25_202 }));
    }

    #[test]
    fn an_element_is_pressed_in_its_own_way() {
        let how = |role: &str, subrole: &str, can: Can, is_grey: bool| {
            let (role, subrole) = (role.to_owned(), subrole.to_owned());
            let said = Said::<()> { role, subrole, is_grey, can, ..Said::default() };
            let window = eileen_contracts::desktop::WindowRef { hwnd: 1, pid: 2 };
            way(&said, &said.info(Holder::Other, window).patterns)
        };
        let press = Can { press: true, ..Can::default() };
        assert_eq!(how("AXButton", "", press, false), Ok((Way::Click, Shows::Nothing)));
        assert_eq!(how("AXPopUpButton", "", press, false), Ok((Way::Click, Shows::Nothing)));
        assert_eq!(how("AXCheckBox", "", press, false), Ok((Way::Click, Shows::Switch)));
        assert_eq!(how("AXButton", "AXToggle", press, false), Ok((Way::Click, Shows::Switch)));
        assert_eq!(how("AXRadioButton", "", press, false), Ok((Way::Click, Shows::Choice)));
        let select = Can { select: true, ..Can::default() };
        assert_eq!(how("AXRow", "", select, false), Ok((Way::Choose, Shows::Row)));
        for (can, is_grey) in [(press, true), (select, true), (Can::default(), false)] {
            let refused = how("AXButton", "", can, is_grey);
            assert!(matches!(refused, Err(PlatformError::Refused { .. })), "{refused:?}");
        }
    }

    #[test]
    fn a_number_says_how_an_element_stands() {
        let of = |shows| [None, Some(0), Some(1), Some(2)].map(|number| State::new(shows, number));
        assert_eq!(of(Shows::Nothing), [There; 4]);
        assert_eq!(of(Shows::Switch), [There, On(Some(false)), On(Some(true)), On(None)]);
        for shows in [Shows::Choice, Shows::Row] {
            assert_eq!(of(shows), [There, Chosen(false), Chosen(true), Chosen(true)]);
        }
    }

    /// Each element is asked once, however many of those in it are looked for.
    #[test]
    fn an_element_is_in_a_window_when_that_is_around_it() {
        let asked = RefCell::new(Vec::new());
        let around = |element: &u32| {
            asked.borrow_mut().push(*element);
            Ok(match element {
                2..=9 => Some(element / 2),
                40 => Some(41),
                41 => Some(40),
                _ => None,
            })
        };
        let mut inside = Inside::new(1);
        assert_eq!([9, 8, 1].map(|element| inside.has(&element, around)), [Ok(true); 3]);
        assert_eq!(asked.take(), [9, 4, 2, 8]);
        // One was taken out with what holds it, and two say that they are in each other.
        assert_eq!([30, 40].map(|element| inside.has(&element, around)), [Ok(false); 2]);
        assert!(asked.take().len() < 200);
        let late = inside.has(&10, |_| Err(Silence::Late));
        assert_eq!(late, Err(Silence::Late));
    }

    /// The window 1 holds 2, which holds 3, and the sheet 10, which holds 11 and the sheet 20 with 21.
    #[test]
    fn what_a_sheet_is_in_front_of_is_covered() {
        let around = |element: &u32| {
            Ok(match element {
                2 | 10 | 30 => Some(1),
                3 => Some(2),
                11 | 20 => Some(10),
                21 => Some(20),
                _ => None,
            })
        };
        let covered = |sheets: &[(u32, u32)]| {
            [3, 11, 21].map(|element| {
                let way = way_up(&element, |it| *it == 1, around).unwrap().unwrap();
                is_covered(&1, &way, |holder| {
                    let on_it = sheets.iter().filter(|(_, on)| on == holder);
                    Ok(on_it.map(|(sheet, _)| *sheet).collect())
                })
            })
        };
        assert_eq!(covered(&[]), [Ok(false); 3]);
        assert_eq!(covered(&[(10, 1)]), [Ok(true), Ok(false), Ok(false)]);
        assert_eq!(covered(&[(10, 1), (20, 10)]), [Ok(true), Ok(true), Ok(false)]);
        // Of two on one window nobody says which is in front.
        assert_eq!(covered(&[(10, 1), (30, 1)]), [Ok(true); 3]);
        // One that says it is on itself.
        assert_eq!(covered(&[(10, 1), (10, 10)]), [Ok(true); 3]);
        assert_eq!(is_covered(&1, &[3, 2], |_| Err(Silence::Late)), Err(Silence::Late));
    }

    #[test]
    fn behind_an_alert_a_window_waits_and_of_two_the_one_in_front_does_not() {
        let quiet = [("save", false), ("letter", false)];
        assert!(!has_to_wait(&"letter", &quiet));
        let asks = [("really?", true), ("save", true), ("letter", false)];
        for (window, waits) in [("really?", false), ("save", true), ("letter", true)] {
            assert_eq!(has_to_wait(&window, &asks), waits, "{window}");
        }
        // One that lies over the alert, such as a palette, cannot be used either.
        assert!(has_to_wait(&"palette", &[("palette", false), ("really?", true)]));
        // The app does not name a window on another desktop.
        assert!(has_to_wait(&"elsewhere", &asks));
        assert!(!has_to_wait(&"elsewhere", &quiet));
    }
}
