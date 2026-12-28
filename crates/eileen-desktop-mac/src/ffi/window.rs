//! A window in the hands of its own app, which Accessibility asks to change it.

use std::ffi::c_void;

use super::accessibility::{Numbered, Silence, answers, app, ask, ended, is_element, is_window};
use super::cf::{Owned, Range, Ref, Value, flag, string};
use super::window_server::Frame;
use crate::cursor::Marked;
use crate::patience::Patience;

// HIServices/AXUIElement.h and AXValue.h.
#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXUIElementSetAttributeValue(element: Ref, name: Ref, value: Ref) -> i32;
    fn AXUIElementPerformAction(element: Ref, action: Ref) -> i32;
    fn AXValueGetTypeID() -> usize;
    fn AXValueCreate(kind: u32, value: *const c_void) -> Ref;
    fn AXValueGetValue(value: Ref, kind: u32, room: *mut c_void) -> u8;
}

/// `kAXErrorFailure`, for what could not even be asked.
pub(super) const FAILED: i32 = -25_200;

/// `kAXValueTypeCGPoint`, whose value is a `CGPoint`: two numbers.
const POINT: u32 = 1;
/// `kAXValueTypeCGSize`, whose value is a `CGSize`: two numbers as well.
const SIZE: u32 = 2;
/// `kAXValueTypeCFRange`, whose value is a `CFRange`.
const RANGE: u32 = 4;
/// `kAXValueTypeAXError`, whose value is the error of one name when several were asked for.
const ERROR: u32 = 5;

/// How a window stands, as its app says.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Stand {
    /// Where it is, or where a minimized one comes back to.
    pub(crate) frame: Frame,
    pub(crate) is_minimized: bool,
    /// Whether it is in full-screen mode, on a desktop of its own.
    pub(crate) is_full_screen: bool,
}

/// A window, for as long as its app has it. A change answers whether the app took it, which does not
/// say what came of it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Window(pub(super) Owned);

impl Window {
    /// The window with this number of the app that a process is, or nothing when the app does not name
    /// it: the window has closed, or it is on another desktop.
    pub(crate) fn find(
        pid: u32,
        number: u32,
        numbered: Numbered,
        patience: &Patience<'_>,
    ) -> Result<Option<Self>, Silence> {
        let Some(app) = app(pid) else { return Ok(None) };
        let names = ["AXWindows", "AXFocusedWindow", "AXMainWindow"];
        let Some(answer) = ask(app.value(), &names, patience)? else { return Ok(None) };
        let [listed, focused, main] = answers(&answer);
        for window in listed.into_iter().flat_map(Value::items).chain(focused).chain(main) {
            // A part of a window has the number of that window.
            if numbered.of(window, patience)? == Some(number) && says_so(window, patience)? {
                return Ok(window.keep().map(Self));
            }
        }
        Ok(None)
    }

    /// How it stands now, or nothing when it has just closed.
    pub(crate) fn stand(&self, patience: &Patience<'_>) -> Result<Option<Stand>, Silence> {
        let names = ["AXPosition", "AXSize", "AXMinimized", "AXFullScreen"];
        let Some(answer) = ask(self.0.value(), &names, patience)? else { return Ok(None) };
        let [position, size, minimized, full_screen] = answers(&answer);
        Ok(position.zip(size).and_then(|(position, size)| frame(position, size)).map(|frame| {
            Stand {
                frame,
                is_minimized: minimized.and_then(Value::flag).unwrap_or_default(),
                is_full_screen: full_screen.and_then(Value::flag).unwrap_or_default(),
            }
        }))
    }

    /// Whether it has closed. Its app then knows nothing of it any more, also when it keeps the window
    /// for later, while one that is minimized or on another desktop still has its answers.
    pub(crate) fn is_gone(&self, patience: &Patience<'_>) -> Result<bool, Silence> {
        Ok(ask(self.0.value(), &["AXRole"], patience)?.is_none())
    }

    /// Puts its upper left corner there.
    pub(crate) fn go_to(&self, x: f64, y: f64, patience: &Patience<'_>) -> Result<bool, Silence> {
        self.set_pair("AXPosition", POINT, [x, y], patience)
    }

    pub(crate) fn resize(&self, w: f64, h: f64, patience: &Patience<'_>) -> Result<bool, Silence> {
        self.set_pair("AXSize", SIZE, [w, h], patience)
    }

    /// Minimizes it, or brings it back above every other window.
    pub(crate) fn set_minimized(&self, is: bool, patience: &Patience<'_>) -> Result<bool, Silence> {
        self.set_flag("AXMinimized", is, patience)
    }

    pub(crate) fn leave_full_screen(&self, patience: &Patience<'_>) -> Result<bool, Silence> {
        self.set_flag("AXFullScreen", false, patience)
    }

    /// Puts it above every other window. The app in front stays there.
    pub(crate) fn raise(&self, patience: &Patience<'_>) -> Result<bool, Silence> {
        perform(self.0.value(), "AXRaise", patience).map(is_done)
    }

    /// The button that closes it, or nothing when it has none, or one that is greyed out: a press on
    /// that does nothing, and says that it did.
    pub(crate) fn close_button(&self, patience: &Patience<'_>) -> Result<Option<Button>, Silence> {
        let Some(answer) = ask(self.0.value(), &["AXCloseButton"], patience)? else {
            return Ok(None);
        };
        let [button] = answers(&answer);
        let Some(button) = button.filter(|button| is_element(*button)) else { return Ok(None) };
        let Some(says) = ask(button, &["AXEnabled"], patience)? else { return Ok(None) };
        let [is_enabled] = answers(&says);
        let is_greyed_out = is_enabled.and_then(Value::flag) == Some(false);
        Ok(if is_greyed_out { None } else { button.keep().map(Button) })
    }

    fn set_flag(&self, name: &str, is: bool, patience: &Patience<'_>) -> Result<bool, Silence> {
        set(self.0.value(), name, flag(is), patience).map(is_done)
    }

    fn set_pair(
        &self,
        name: &str,
        kind: u32,
        pair: [f64; 2],
        patience: &Patience<'_>,
    ) -> Result<bool, Silence> {
        let Some(value) = boxed(kind, pair) else { return Ok(false) };
        set(self.0.value(), name, value.value(), patience).map(is_done)
    }
}

/// Whether the window that the user works in is in full-screen mode, by what the app says that a process
/// is. One that has no such window, or that just starts or ends, has none.
pub(crate) fn is_full_screen(pid: u32, patience: &Patience<'_>) -> Result<bool, Silence> {
    let Some(app) = app(pid) else { return Ok(false) };
    let names = ["AXFocusedWindow", "AXMainWindow"];
    let Some(answer) = ask(app.value(), &names, patience)? else { return Ok(false) };
    let [focused, main] = answers(&answer);
    // The part of it that gets the typing, such as a sheet, is in no mode itself.
    for window in focused.into_iter().chain(main) {
        let Some(says) = ask(window, &["AXFullScreen"], patience)? else { continue };
        let [is_full] = answers(&says);
        if is_full.and_then(Value::flag) == Some(true) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether an element says of itself that it is a window.
fn says_so(element: Value<'_>, patience: &Patience<'_>) -> Result<bool, Silence> {
    let Some(answer) = ask(element, &["AXRole", "AXMinimized"], patience)? else {
        return Ok(false);
    };
    let [role, minimized] = answers(&answer);
    Ok(is_window(role, minimized))
}

/// A button of a window.
pub(crate) struct Button(Owned);

impl Button {
    /// Does what a click on it does.
    pub(crate) fn press(&self, patience: &Patience<'_>) -> Result<bool, Silence> {
        perform(self.0.value(), "AXPress", patience).map(is_done)
    }
}

/// Has an element do what it can do under this name, and gives the error that this ended with. It is 0
/// for none.
pub(super) fn perform(
    element: Value<'_>,
    action: &str,
    patience: &Patience<'_>,
) -> Result<i32, Silence> {
    let Some(action) = string(action) else { return Ok(FAILED) };
    ended(element, patience, |element| {
        // SAFETY: an element, and a text that lives until this is over.
        unsafe { AXUIElementPerformAction(element, action.value().as_ptr()) }
    })
}

/// Gives an element a value under this name, and answers as [`perform`] does.
pub(super) fn set(
    element: Value<'_>,
    name: &str,
    value: Value<'_>,
    patience: &Patience<'_>,
) -> Result<i32, Silence> {
    let Some(name) = string(name) else { return Ok(FAILED) };
    ended(element, patience, |element| {
        // SAFETY: an element, a text and an object, each of which lives until this is over.
        unsafe { AXUIElementSetAttributeValue(element, name.value().as_ptr(), value.as_ptr()) }
    })
}

const fn is_done(error: i32) -> bool {
    error == 0
}

/// The place of an element, or nothing when these are no position and no size.
pub(super) fn frame(position: Value<'_>, size: Value<'_>) -> Option<Frame> {
    let ([x, y], [w, h]) = (pair(position, POINT)?, pair(size, SIZE)?);
    Some(Frame { x, y, w, h })
}

/// The two numbers of a point or a size, or nothing when the value is of another kind.
fn pair(value: Value<'_>, kind: u32) -> Option<[f64; 2]> {
    let mut pair = [0.0; 2];
    // SAFETY: room for two numbers, as both of these kinds have.
    unsafe { unboxed(value, kind, (&raw mut pair).cast()) }.then_some(pair)
}

/// The part of a text that a range names, or nothing when the value is none, or one of nowhere.
pub(super) fn marked(value: Value<'_>) -> Option<Marked> {
    let mut range = Range { start: 0, length: 0 };
    // SAFETY: room for a range, as this kind has one.
    let is_one = unsafe { unboxed(value, RANGE, (&raw mut range).cast()) };
    let start = usize::try_from(range.start).ok().filter(|_| is_one)?;
    Some(Marked { start, length: usize::try_from(range.length).ok()? })
}

/// Whether an answer says that its name holds nothing, and not that the element does not have it.
pub(super) fn holds_nothing(answer: Value<'_>) -> bool {
    /// `kAXErrorNoValue`.
    const NO_VALUE: i32 = -25_212;
    let mut error = 0_i32;
    // SAFETY: room for an error, as this kind has one.
    let is_one = unsafe { unboxed(answer, ERROR, (&raw mut error).cast()) };
    is_one && error == NO_VALUE
}

/// Writes what a value of Accessibility's holds, if it is of this kind, and answers whether it did.
///
/// # Safety
///
/// `room` can be written to and has room for what `kind` names.
unsafe fn unboxed(value: Value<'_>, kind: u32, room: *mut c_void) -> bool {
    // SAFETY: it takes nothing.
    let is_boxed = value.kind() == unsafe { AXValueGetTypeID() };
    // SAFETY: such a value, which writes only what is of this kind, and the caller's room.
    is_boxed && unsafe { AXValueGetValue(value.as_ptr(), kind, room) } != 0
}

/// A point or a size, for an element to take.
fn boxed(kind: u32, pair: [f64; 2]) -> Option<Owned> {
    // SAFETY: two numbers, as both of these kinds have, which the value copies. It is the caller's.
    Owned::new(unsafe { AXValueCreate(kind, (&raw const pair).cast()) })
}

/// The range of a part of a text, for an element to take.
pub(super) fn range(Marked { start, length }: Marked) -> Option<Owned> {
    let range =
        Range { start: isize::try_from(start).ok()?, length: isize::try_from(length).ok()? };
    // SAFETY: a range, as this kind has one, which the value copies. It is the caller's.
    Owned::new(unsafe { AXValueCreate(RANGE, (&raw const range).cast()) })
}

#[cfg(test)]
mod tests {
    use super::{
        AXValueCreate, ERROR, Marked, Owned, POINT, RANGE, Range, SIZE, boxed, holds_nothing,
        marked, pair, range,
    };
    use crate::ffi::cf::string;

    #[test]
    fn a_point_is_one_and_no_size() {
        let point = boxed(POINT, [12.5, -40.0]).unwrap();
        assert_eq!(pair(point.value(), POINT), Some([12.5, -40.0]));
        assert_eq!(pair(point.value(), SIZE), None);
        assert_eq!(pair(string("12.5").unwrap().value(), POINT), None);
    }

    #[test]
    fn a_part_of_a_text_comes_back_as_it_was() {
        let part = Marked { start: 5, length: 4 };
        assert_eq!(marked(range(part).unwrap().value()), Some(part));
        // An app has one at no place for a text that has none.
        let nowhere = Range { start: -1, length: 0 };
        // SAFETY: a range, as this kind has one, which the value copies. It is the caller's.
        let nowhere = Owned::new(unsafe { AXValueCreate(RANGE, (&raw const nowhere).cast()) });
        assert_eq!(marked(nowhere.unwrap().value()), None);
        assert_eq!(marked(boxed(POINT, [5.0, 4.0]).unwrap().value()), None);
    }

    #[test]
    fn a_name_that_holds_nothing_is_not_one_that_is_not_there() {
        let answer = |error: i32| {
            // SAFETY: an error, as this kind has one, which the value copies. It is the caller's.
            Owned::new(unsafe { AXValueCreate(ERROR, (&raw const error).cast()) }).unwrap()
        };
        assert!(holds_nothing(answer(-25_212).value()));
        // The element does not have it, or its app did not answer.
        for error in [-25_205, -25_204, 0] {
            assert!(!holds_nothing(answer(error).value()), "{error}");
        }
        assert!(!holds_nothing(boxed(POINT, [0.0, 0.0]).unwrap().value()));
        assert!(!holds_nothing(string("").unwrap().value()));
    }
}
