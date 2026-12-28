//! Whether something can be done with an element now: it is still in its window, and the user could do it
//! there themselves, because its app does not wait for them in front of it.
//!
//! An app says of an element that it has taken out of a window all that it said before, and it does behind
//! a question of its own what nobody could click there. So both are looked at right before anything is
//! done with one.

use std::collections::{BTreeSet, HashSet};
use std::hash::Hash;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_platform::PlatformError;

use crate::ffi::Silence;

/// How many elements around another one are gone through at most.
const DEEPEST: usize = 100;

/// `kAXErrorInvalidUIElement`: there is no such element.
pub(crate) const NO_ELEMENT: i32 = -25_202;

/// The element is not in its window any more.
pub(crate) const MISSING: PlatformError = PlatformError::NotFound { what: "that element" };

/// Its app has given the element to something else since its caller saw it.
pub(crate) const CHANGED: &str = "it is called something else by now, so nothing was done";

/// The user has to be done with what is in front of the element first. A click of theirs does nothing on
/// it until then. One without the pointer would do it behind a sheet, and nothing behind an alert, and
/// the app says each time that it did.
pub(crate) const COVERED: &str =
    "its app has put a question in front of it, which has to be answered first";

/// Two things that are done in an app at once would take the cursor from each other.
pub(crate) const TAKEN: &str = "its app is not done with another change yet, so nothing was done";

/// The letters that the user types would go where the text goes.
pub(crate) const USED: &str = "the user is typing or clicking in its app, so nothing was done";

/// How long the user has to have pressed no key before the cursor is taken from them. Between the letters
/// of a word it is less.
const PAUSED: Duration = Duration::from_millis(500);

/// What is done with an element, for the errors of whoever wanted it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Deed {
    Press,
    Choose,
    Fill,
}

impl Deed {
    /// The call, for an error that says no more than which one it was.
    pub(crate) const fn call(self) -> &'static str {
        match self {
            Self::Press | Self::Choose => "invoke",
            Self::Fill => "set_value",
        }
    }

    /// What of the user's windows it is that this needs.
    pub(crate) const fn needs(self) -> &'static str {
        match self {
            Self::Press | Self::Choose => "pressing what is in that window",
            Self::Fill => "filling in what is in that window",
        }
    }

    pub(crate) const fn refused(self, reason: &'static str) -> PlatformError {
        let what = match self {
            Self::Press => "pressing it",
            Self::Choose => "choosing it",
            Self::Fill => "filling it in",
        };
        PlatformError::Refused { what, reason }
    }

    /// The error when an app did not answer before anything was done.
    pub(crate) const fn undone(self, silence: Silence) -> PlatformError {
        match silence {
            Silence::Late | Silence::Unasked => {
                self.refused("its app did not answer in time, so nothing was done")
            }
            Silence::Forbidden => silence.error(self.call()),
        }
    }
}

/// Looks again and again whether something is so, until it is, or `rest` says that there is no time for
/// another look.
pub(crate) fn comes(is_so: impl Fn() -> bool, rest: impl Fn() -> bool) -> bool {
    loop {
        if is_so() {
            return true;
        }
        if !rest() {
            return false;
        }
    }
}

/// Whether the user can be in the middle of a word in the app that a process is, or has just clicked on
/// something there: by the process in front, if anybody knows it, and the seconds since they last pressed
/// a key or a mouse button.
pub(crate) fn is_used(
    pid: u32,
    front: &Result<Option<u32>, PlatformError>,
    seconds_since_press: f64,
) -> bool {
    let is_in_front = front.as_ref().map_or(true, |front| *front == Some(pid));
    is_in_front && seconds_since_press < PAUSED.as_secs_f64()
}

/// The apps in which something is done now, by their processes.
#[derive(Debug, Default)]
pub(crate) struct Busy(Mutex<BTreeSet<u32>>);

/// Something that is done in an app while nothing else is.
#[derive(Debug)]
pub(crate) struct Turn<'a> {
    busy: &'a Busy,
    pid: u32,
}

impl Busy {
    pub(crate) const fn new() -> Self {
        Self(Mutex::new(BTreeSet::new()))
    }

    /// Waits until nothing is done in an app, and has all others wait for as long as the answer lives.
    /// Nothing, when there is no time for that.
    pub(crate) fn turn(&self, pid: u32, rest: impl Fn() -> bool) -> Option<Turn<'_>> {
        // One that is made and dropped would end the turn of whoever has it.
        comes(|| self.apps().insert(pid), rest).then(|| Turn { busy: self, pid })
    }

    fn apps(&self) -> MutexGuard<'_, BTreeSet<u32>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.busy.apps().remove(&self.pid);
    }
}

/// The answer of an app that can be too busy for one at first. It is asked again each time that it is
/// late, until its caller has no time left for a question.
pub(crate) fn once_it_answers<T>(
    mut ask: impl FnMut() -> Result<T, Silence>,
) -> Result<T, Silence> {
    loop {
        let answer = ask();
        if !matches!(answer, Err(Silence::Late)) {
            return answer;
        }
    }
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

    use eileen_platform::PlatformError;

    use super::{
        Busy, Deed, Inside, comes, has_to_wait, is_covered, is_used, once_it_answers, way_up,
    };
    use crate::ffi::Silence;

    /// Whoever hears that nothing was done can try again.
    #[test]
    fn an_app_that_says_nothing_beforehand_is_named_as_the_reason() {
        let deeds = [Deed::Press, Deed::Choose, Deed::Fill];
        for (deed, what) in deeds.into_iter().zip(["pressing it", "choosing it", "filling it in"]) {
            for silence in [Silence::Late, Silence::Unasked] {
                assert_eq!(
                    deed.undone(silence).to_string(),
                    format!(
                        "{what} was refused: its app did not answer in time, so nothing was done"
                    )
                );
            }
        }
        let forbidden = Deed::Press.undone(Silence::Forbidden);
        assert!(matches!(forbidden, PlatformError::Refused { what: "asking its app", .. }));
    }

    /// Each element is asked once, however many of those in it are looked for.
    #[test]
    fn an_app_that_is_late_is_asked_again_and_no_other() {
        let asked = |mut answers: Vec<Result<u8, Silence>>| {
            let answer = once_it_answers(|| answers.remove(0));
            (answer, answers.len())
        };
        let late = Err(Silence::Late);
        assert_eq!(asked(vec![late, late, Ok(1), Ok(2)]), (Ok(1), 1));
        for last in [Err(Silence::Unasked), Err(Silence::Forbidden)] {
            assert_eq!(asked(vec![late, last, Ok(2)]), (last, 1));
        }
    }

    #[test]
    fn one_thing_is_done_in_an_app_at_a_time() {
        let busy = Busy::new();
        let never = || panic!("nothing is done in that app");
        let first = busy.turn(1, never).unwrap();
        let _other = busy.turn(2, never).unwrap();
        // One that has no time to wait leaves the turn to whoever has it.
        for _ in 0..2 {
            assert!(busy.turn(1, || false).is_none());
        }
        let (first, rests) = (Cell::new(Some(first)), Cell::new(0));
        let second = busy.turn(1, || {
            rests.set(rests.get() + 1);
            if rests.get() == 3 {
                first.take();
            }
            rests.get() < 9
        });
        assert!(second.is_some());
        assert_eq!(rests.get(), 3);
        assert!(busy.turn(1, || false).is_none());
        drop(second);
        assert!(busy.turn(1, never).is_some());
        assert!(busy.turn(2, || false).is_none(), "that one is not over with it");
        assert!(busy.turn(2, || false).is_none(), "that app's turn goes on");
    }

    #[test]
    fn what_comes_is_looked_for_until_no_time_is_left() {
        let (looks, rests) = (Cell::new(0), Cell::new(0));
        let look = |comes_at| {
            looks.set(looks.get() + 1);
            looks.get() == comes_at
        };
        let rest = || {
            rests.set(rests.get() + 1);
            rests.get() < 4
        };
        assert!(comes(|| look(3), rest));
        assert_eq!((looks.take(), rests.take()), (3, 2));
        assert!(!comes(|| look(9), rest));
        assert_eq!((looks.take(), rests.take()), (4, 4));
    }

    /// Nobody waits for the user to have done with another app. When nobody can tell which one is in front,
    /// it can be this one.
    #[test]
    fn the_user_is_at_something_in_the_app_in_front_when_they_pressed_a_key_just_now() {
        let unknown = Err(PlatformError::Unavailable { what: "which app is in front" });
        for (front, seconds, is) in [
            (Ok(Some(1)), 0.0, true),
            (Ok(Some(1)), 0.49, true),
            (Ok(Some(1)), 0.5, false),
            (Ok(Some(2)), 0.0, false),
            (Ok(None), 0.0, false),
            (unknown.clone(), 0.3, true),
            (unknown, 0.6, false),
        ] {
            assert_eq!(is_used(1, &front, seconds), is, "{front:?} {seconds}");
        }
    }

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
