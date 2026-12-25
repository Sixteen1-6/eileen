//! `AppKit`'s side of the process: the application, and the display that the HUD is on.

use eileen_platform::PlatformError;

use super::canvas::Area;
use super::cf::{Owned, Ref};
use super::objc::{Object, Pool, class, messages, method};

messages! {
    DOES: fn();
    GIVES: fn() -> Object;
    GIVES_NUMBER: fn() -> f64;
    GIVES_AREA: fn() -> Area;
    SETS_INTEGER: fn(isize) -> u8;
}

// CoreGraphics/CGSession.h, linked by `canvas`.
unsafe extern "C" {
    fn CGSessionCopyCurrentDictionary() -> Ref;
}

// pthread.h, in libSystem, which every process links.
unsafe extern "C" {
    fn pthread_main_np() -> i32;
}

/// The first display, the one with the menu bar, in the points that the system counts from its
/// lower left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Display {
    /// All of it.
    pub(crate) whole: Area,
    /// What the menu bar and the Dock leave.
    pub(crate) free: Area,
    /// Its pixels for each point.
    pub(crate) scale: f64,
}

/// Makes this process an app with windows that never comes to the front, and has neither an icon in
/// the Dock nor menus. Only on its first thread, which alone may have windows.
pub(crate) fn start_app() -> Result<(), PlatformError> {
    /// `NSApplicationActivationPolicyProhibited`. An app that may come to the front does so when its
    /// first window shows, and the user then types into nothing.
    const PROHIBITED: isize = 2;
    // SAFETY: it takes nothing and always answers.
    if unsafe { pthread_main_np() } == 0 {
        let reason = "only the process's first thread has windows";
        return Err(PlatformError::Refused { what: "the HUD", reason });
    }
    // AppKit ends a process that has no way to the screen, such as one over SSH.
    // SAFETY: it takes nothing and gives a dictionary, or null for a session with no screen.
    if Owned::new(unsafe { CGSessionCopyCurrentDictionary() }).is_none() {
        return Err(PlatformError::Unavailable { what: "a session with a screen" });
    }
    let _pool = Pool::new();
    let missing = PlatformError::Unavailable { what: "AppKit" };
    let class = class(c"NSApplication").ok_or_else(|| missing.clone())?;
    // SAFETY: `NSApplication` has this method. The one app lives as long as the process.
    let app = unsafe { GIVES(class, method(c"sharedApplication")) };
    if app.is_null() {
        return Err(missing);
    }
    // SAFETY: the app, which takes a policy and answers whether it has it now.
    let _set = unsafe { SETS_INTEGER(app, method(c"setActivationPolicy:"), PROHIBITED) };
    // SAFETY: the app, which has no loop of its own that would do this.
    unsafe { DOES(app, method(c"finishLaunching")) };
    Ok(())
}

/// The first display, or `None` while there is none.
pub(crate) fn display() -> Option<Display> {
    let _pool = Pool::new();
    // SAFETY: `NSScreen` has this method, which gives an array.
    let screens = unsafe { GIVES(class(c"NSScreen")?, method(c"screens")) };
    // SAFETY: an array, or nil, which answers nil.
    let first = unsafe { GIVES(screens, method(c"firstObject")) };
    if first.is_null() {
        return None;
    }
    // SAFETY: an `NSScreen`, as in the two calls below.
    let whole = unsafe { GIVES_AREA(first, method(c"frame")) };
    // SAFETY: as above.
    let free = unsafe { GIVES_AREA(first, method(c"visibleFrame")) };
    // SAFETY: as above.
    let scale = unsafe { GIVES_NUMBER(first, method(c"backingScaleFactor")) };
    Some(Display { whole, free, scale })
}
