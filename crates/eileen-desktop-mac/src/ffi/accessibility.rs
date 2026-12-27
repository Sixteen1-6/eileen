//! Accessibility: what an app says of its own windows. The user allows it in System Settings, and
//! each question waits for the app's main thread.

use std::ffi::c_void;
use std::time::Duration;
use std::{mem, ptr};

use eileen_platform::PlatformError;

use super::cf::{Owned, Ref, Value, strings};
use super::found;
use super::window::Window;
use crate::patience::Patience;
use crate::within::NO_ELEMENT;

// HIServices/AXUIElement.h.
#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXUIElementGetTypeID() -> usize;
    fn AXUIElementCreateApplication(pid: i32) -> Ref;
    fn AXUIElementSetMessagingTimeout(element: Ref, seconds: f32) -> i32;
    fn AXUIElementCopyMultipleAttributeValues(
        element: Ref,
        names: Ref,
        options: u32,
        values: *mut Ref,
    ) -> i32;
}

/// Why nobody knows what an app says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Silence {
    /// It did not answer in its time: it is busy, or it hangs.
    Late,
    /// No time was left to ask it.
    Unasked,
    /// The user lets this process ask other apps, and not this one.
    Forbidden,
}

impl Silence {
    /// The error for whoever wanted to know.
    pub(crate) const fn error(self, call: &'static str) -> PlatformError {
        match self {
            Self::Late | Self::Unasked => PlatformError::DeadlineExceeded { call },
            Self::Forbidden => PlatformError::Refused {
                what: "asking its app",
                reason: "the user has chosen which apps may be controlled, and it is none of them: \
                         System Settings, Privacy & Security, System & App Protection Override",
            },
        }
    }
}

/// What an app says of its windows.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Said {
    /// The number of the one that gets what the user types while the app is in front.
    pub(crate) focused: Option<u32>,
    /// The number of the one that the user works in, while a part of it can have the typing.
    pub(crate) main: Option<u32>,
    pub(crate) windows: Vec<SaidWindow>,
}

/// A window as its app describes it.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct SaidWindow {
    /// Its `CGWindowID`.
    pub(crate) number: u32,
    pub(crate) title: String,
    /// What kind of window it is, such as `AXStandardWindow`.
    pub(crate) kind: String,
    /// What the app calls it for programs, which is the same in every language.
    pub(crate) identifier: String,
    /// Whether it has a button to close it.
    pub(crate) closes: bool,
    pub(crate) is_minimized: bool,
    /// The window itself.
    pub(crate) window: Option<Window>,
}

impl SaidWindow {
    /// What the window itself says of it now, or nothing when it has closed. It answers on every desktop
    /// of the user's, while its app names only the windows of the one that the user is on.
    pub(crate) fn again(&self, patience: &Patience<'_>) -> Result<Option<Self>, Silence> {
        let Some(Window(window)) = &self.window else { return Ok(None) };
        described(window.value(), self.number, patience)
    }
}

/// Whether the user lets this process ask apps for what they show. It does not ask the user.
pub(crate) fn is_allowed() -> bool {
    // SAFETY: it takes nothing.
    unsafe { AXIsProcessTrusted() != 0 }
}

/// What the app that a process is says of its windows, or nothing when it is no app, or one that just
/// starts or ends.
pub(crate) fn said(
    pid: u32,
    numbered: Numbered,
    patience: &Patience<'_>,
) -> Result<Option<Said>, Silence> {
    let Some(app) = app(pid) else { return Ok(None) };
    let names = ["AXWindows", "AXFocusedWindow", "AXMainWindow"];
    let Some(answer) = ask(app.value(), &names, patience)? else { return Ok(None) };
    let [listed, focused, main] = answers(&answer);
    let number =
        |window: Option<Value<'_>>| window.map_or(Ok(None), |window| numbered.of(window, patience));
    let mut said = Said { focused: number(focused)?, main: number(main)?, windows: Vec::new() };
    // An app can leave the window that the user is in out of its list.
    for window in listed.into_iter().flat_map(Value::items).chain(focused).chain(main) {
        let Some(number) = numbered.of(window, patience)? else { continue };
        if !said.windows.iter().any(|window| window.number == number) {
            said.windows.extend(described(window, number, patience)?);
        }
    }
    Ok(Some(said))
}

/// What a window's app says of it, or nothing when it has just closed or is none.
fn described(
    window: Value<'_>,
    number: u32,
    patience: &Patience<'_>,
) -> Result<Option<SaidWindow>, Silence> {
    let names = ["AXRole", "AXSubrole", "AXIdentifier", "AXTitle", "AXMinimized", "AXCloseButton"];
    let Some(answer) = ask(window, &names, patience)? else { return Ok(None) };
    let [role, kind, identifier, title, minimized, close] = answers(&answer);
    if !is_window(role, minimized) {
        return Ok(None);
    }
    Ok(Some(SaidWindow {
        number,
        title: title.and_then(Value::text).unwrap_or_default(),
        kind: kind.and_then(Value::text).unwrap_or_default(),
        identifier: identifier.and_then(Value::text).unwrap_or_default(),
        closes: close.is_some_and(is_element),
        is_minimized: minimized.and_then(Value::flag).unwrap_or_default(),
        window: window.keep().map(Window),
    }))
}

/// Whether an element that an app names as a window is one. While the user is in Safari's address
/// field, the first ones that Safari names are the pictures below it. A window can say that it is
/// something else, as in Emacs 28, where it is a text field, but nothing else can be minimized.
pub(super) fn is_window(role: Option<Value<'_>>, minimized: Option<Value<'_>>) -> bool {
    let is_called_one = role.and_then(Value::text).as_deref() == Some("AXWindow");
    is_called_one || minimized.and_then(Value::flag).is_some()
}

/// The element that stands for the app that a process is.
pub(super) fn app(pid: u32) -> Option<Owned> {
    let pid = i32::try_from(pid).ok()?;
    // SAFETY: a process id, for which there need not be a process. The element is the caller's.
    Owned::new(unsafe { AXUIElementCreateApplication(pid) })
}

/// Puts a question to the app that an element belongs to, and says whether it was answered. One that
/// has just gone does not answer, and neither does what is no element.
pub(super) fn put(
    element: Value<'_>,
    patience: &Patience<'_>,
    question: impl FnOnce(Ref) -> i32,
) -> Result<bool, Silence> {
    ended(element, patience, question).map(|error| error == 0)
}

/// The same with the error that it ended with, 0 for none.
pub(super) fn ended(
    element: Value<'_>,
    patience: &Patience<'_>,
    question: impl FnOnce(Ref) -> i32,
) -> Result<i32, Silence> {
    if !is_element(element) {
        return Ok(NO_ELEMENT);
    }
    let question = |wait: Duration| {
        let element = element.as_ptr();
        // SAFETY: an element, for which it sets how long a question may take, in seconds.
        let _error = unsafe { AXUIElementSetMessagingTimeout(element, wait.as_secs_f32()) };
        question(element)
    };
    let (error, is_late) = patience.ask(question).ok_or(Silence::Unasked)?;
    answered(error, is_late)
}

/// What came of a question, by the error that it ended with and whether it took all of its time.
const fn answered(error: i32, is_late: bool) -> Result<i32, Silence> {
    /// `kAXErrorCannotComplete`: there was no answer in time, or at once that there is nobody to ask.
    const NO_ANSWER: i32 = -25_204;
    /// `kAXErrorAPIDisabled`: the user has not allowed it. From macOS 27.3 on they can choose the apps
    /// that this process may ask, and with one of them it counts as allowed.
    const FORBIDDEN: i32 = -25_211;
    match error {
        FORBIDDEN => Err(Silence::Forbidden),
        NO_ANSWER if is_late => Err(Silence::Late),
        _ => Ok(error),
    }
}

/// What an element says under these names, or nothing when it has no answer to give.
pub(super) fn ask(
    element: Value<'_>,
    names: &[&str],
    patience: &Patience<'_>,
) -> Result<Option<Owned>, Silence> {
    let Some(names) = strings(names) else { return Ok(None) };
    let (names, mut values) = (names.value().as_ptr(), ptr::null());
    let is_answered = put(element, patience, |element| {
        // SAFETY: an element, an array of texts, no option, and room for the answer, which is the
        // caller's.
        unsafe { AXUIElementCopyMultipleAttributeValues(element, names, 0, &raw mut values) }
    })?;
    Ok(Owned::new(values).filter(|_| is_answered))
}

/// The answers to as many names, in their order. A name that the element does not have, or that holds
/// nothing, has an error for an answer, which is of no kind that anybody asks for.
pub(super) fn answers<const N: usize>(answer: &Owned) -> [Option<Value<'_>>; N] {
    let mut values = answer.value().items();
    std::array::from_fn(|_| values.next())
}

pub(super) fn is_element(value: Value<'_>) -> bool {
    // SAFETY: it takes nothing.
    value.kind() == unsafe { AXUIElementGetTypeID() }
}

/// `_AXUIElementGetWindow`, the one way to tell which of the window server's windows an app means.
/// Apple's headers do not have it, though every macOS since 10.6 does.
#[derive(Clone, Copy)]
pub(crate) struct Numbered(unsafe extern "C" fn(Ref, *mut u32) -> i32);

impl Numbered {
    /// The function, or an error on a macOS that has it no more.
    pub(crate) fn find() -> Result<Self, PlatformError> {
        type Number = unsafe extern "C" fn(Ref, *mut u32) -> i32;
        let found = found(c"_AXUIElementGetWindow");
        // SAFETY: null, or this function, whose type this is.
        let number = unsafe { mem::transmute::<*mut c_void, Option<Number>>(found) };
        number.map(Self).ok_or(PlatformError::Unavailable { what: "which window an app means" })
    }

    /// The number of a window, or nothing when it has just closed.
    pub(super) fn of(
        self,
        window: Value<'_>,
        patience: &Patience<'_>,
    ) -> Result<Option<u32>, Silence> {
        let mut number = 0;
        // SAFETY: an element, and room for a number.
        let ask = |window| unsafe { self.0(window, &raw mut number) };
        let is_answered = put(window, patience, ask)?;
        Ok((is_answered && number != 0).then_some(number))
    }
}

#[cfg(test)]
mod tests {
    use eileen_platform::PlatformError;

    use super::{Silence, answered};

    /// Such an app would else count as one that has closed its window.
    #[test]
    fn an_app_that_nobody_may_ask_is_not_one_that_is_gone() {
        assert_eq!(answered(-25_211, false), Err(Silence::Forbidden));
        assert_eq!(answered(-25_204, true), Err(Silence::Late));
        for gone in [-25_204, -25_202] {
            assert_eq!(answered(gone, false), Ok(gone));
        }
        assert_eq!(answered(0, true), Ok(0));
    }

    #[test]
    fn the_user_is_told_where_they_can_allow_an_app() {
        let error = Silence::Forbidden.error("focus");
        assert!(matches!(error, PlatformError::Refused { .. }), "{error:?}");
        assert!(error.to_string().ends_with("System & App Protection Override"), "{error}");
        let late = PlatformError::DeadlineExceeded { call: "focus" };
        assert_eq!(
            [Silence::Late, Silence::Unasked].map(|it| it.error("focus")),
            [late.clone(), late]
        );
    }
}
