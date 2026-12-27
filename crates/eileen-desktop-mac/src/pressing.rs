//! What a click on an element does, made without the pointer, and what shows that it was made.
//!
//! An app says that it has done it once it is done with it. One that asks the user something first says
//! nothing until they have answered, though it answers everything else. An app takes one question after
//! the other, so once it answers a later one, it has begun with the press.
//!
//! What it says can be wrong both ways. An app says that it did what a greyed-out button cannot do, so
//! an element is asked what it can do right before it is pressed. Where a press takes the element away,
//! as on the button that closes a sheet, the app can say that there is no such element.

use eileen_contracts::core_io::Verification;
use eileen_contracts::ids::Untrusted;
use eileen_platform::PlatformError;

use crate::elements::Said;
use crate::ffi::Silence;
use crate::within::{Deed, MISSING, NO_ELEMENT, once_it_answers};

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
    let refused = |reason| Err(Deed::Press.refused(reason));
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
    let undone = |silence| Deed::Press.undone(silence);
    let before = element.state().map_err(undone)?.ok_or(MISSING)?;
    let late = |silence: Silence| silence.error(Deed::Press.call());
    let error = match element.go(way) {
        Ok(error) => error,
        // Whoever has no answer to anything else either can still do it later.
        Err(Silence::Late) => {
            let now = once_it_answers(|| element.state()).map_err(late)?;
            return Ok(seen(false, now));
        }
        Err(silence) => return Err(undone(silence)),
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
                Way::Choose if now.is_some() => Err(Deed::Choose.refused("its app did not")),
                Way::Click | Way::Choose => {
                    Err(PlatformError::Os { call: "AXPress", code: error.into() })
                }
            };
        }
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

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use eileen_contracts::ids::Untrusted;
    use eileen_platform::PlatformError;

    use super::State::{Chosen, On, There};
    use super::{Pressed, Shows, State, Way, press, way};
    use crate::elements::Said;
    use crate::ffi::Silence;
    use crate::roles::{Can, Holder};
    use crate::within::{Deed, MISSING, NO_ELEMENT};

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
        assert_eq!(click(Ok(0), &[is(Chosen(false))]), saw("is_on", Some(false)));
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
        let hangs = click(Ok(-25_200), &[is(There), Err(Silence::Late)]);
        assert_eq!(hangs.0, Err(PlatformError::DeadlineExceeded { call: "invoke" }));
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
        // One that is slow to open its question answers by and by, or in no time that anybody has.
        let slow = [is(There), Err(Silence::Late), Err(Silence::Late), is(There)];
        assert_eq!(click(Err(Silence::Late), &slow), saw("begun", None));
        let hangs = [is(There), Err(Silence::Late), Err(Silence::Unasked)];
        let unknown = PlatformError::DeadlineExceeded { call: "invoke" };
        assert_eq!(click(Err(Silence::Late), &hangs), (Err(unknown), true));
    }

    /// Whoever hears that nothing was pressed can try again.
    #[test]
    fn what_was_not_pressed_is_refused() {
        let busy = Deed::Press.undone(Silence::Late);
        assert_eq!(click(Ok(0), &[Err(Silence::Late)]), (Err(busy.clone()), false));
        assert_eq!(click(Ok(0), &[Ok(None)]), (Err(MISSING), false));
        assert_eq!(click(Err(Silence::Unasked), &[Ok(Some(There))]).0, Err(busy));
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
        assert_eq!(gone.rests.get(), 3, "nothing comes of it any more");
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
}
