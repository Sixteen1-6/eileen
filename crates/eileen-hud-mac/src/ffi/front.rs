//! What the app in front does with the screen, as the system tells every program: whether it hides
//! the menu bar, whether it is in full-screen mode, and whether something keeps the display awake.

use std::ffi::c_char;
use std::ptr;

use super::cf::{Owned, Ref};
use super::objc::{Held, Object, Pool, class, messages, method};
use super::panel::window;

messages! {
    GIVES_BOOL: fn() -> u8;
    GIVES_INTEGER: fn() -> isize;
    TAKES_INTEGER: fn(isize);
    FROM_TEXT: fn(*const c_char) -> Object;
    FROM_ONE: fn(Object) -> Object;
}

// IOKit/pwr_mgt/IOPMLib.h.
#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMCopyAssertionsStatus(status: *mut Ref) -> i32;
}

/// Knows whether the space that shows is one that an app in full-screen mode has for itself.
///
/// The system says that of this process's own windows only, so this asks it of a window that goes
/// on every space but those. It never shows.
pub(crate) struct Spaces(Held);

impl Spaces {
    pub(crate) fn new() -> Option<Self> {
        /// `NSWindowCollectionBehaviorCanJoinAllSpaces` and `...FullScreenNone`.
        const EVERY_OTHER: isize = 1 | 1 << 9;
        /// `NSWindowStyleMaskBorderless`.
        const BORDERLESS: usize = 0;
        let _pool = Pool::new();
        let window = window(c"NSWindow", BORDERLESS)?;
        // SAFETY: an `NSWindow`, which takes flags of the header's.
        unsafe { TAKES_INTEGER(window.as_ptr(), method(c"setCollectionBehavior:"), EVERY_OTHER) };
        Some(Self(window))
    }

    /// Whether an app in full-screen mode has the space that shows.
    pub(crate) fn full_screen(&self) -> bool {
        // SAFETY: an `NSWindow`, which says it of where it would show when it does not.
        unsafe { GIVES_BOOL(self.0.as_ptr(), method(c"isOnActiveSpace")) == 0 }
    }
}

/// Whether the app in front hides the menu bar, as a slide show or a game does.
pub(super) fn hides_the_menu_bar(app: Object) -> bool {
    /// `NSApplicationPresentationAutoHideMenuBar` and `...HideMenuBar`.
    const HIDES: isize = 1 << 2 | 1 << 3;
    // SAFETY: the app of this process, whose property is a set of flags.
    let options = unsafe { GIVES_INTEGER(app, method(c"currentSystemPresentationOptions")) };
    options & HIDES != 0
}

/// Whether an app keeps the display awake, as one does while it plays a film, shows slides or
/// holds a call.
pub(crate) fn display_is_kept_awake() -> bool {
    kept_awake().unwrap_or(false)
}

/// `None` when the system does not say.
fn kept_awake() -> Option<bool> {
    let _pool = Pool::new();
    let mut status = ptr::null();
    // SAFETY: room for a dictionary, which is the caller's to release.
    let error = unsafe { IOPMCopyAssertionsStatus(&raw mut status) };
    let status = Owned::new(status).filter(|_| error == 0)?;
    // `kIOPMAssertionTypePreventUserIdleDisplaySleep`.
    let kind = c"PreventUserIdleDisplaySleep".as_ptr();
    // SAFETY: `NSString` has this method, which copies a C string.
    let kind = unsafe { FROM_TEXT(class(c"NSString")?, method(c"stringWithUTF8String:"), kind) };
    // SAFETY: a dictionary, which is an `NSDictionary` too, and a key that is not nil.
    let level = unsafe { FROM_ONE(status.as_ptr().cast_mut(), method(c"objectForKey:"), kind) };
    // SAFETY: an `NSNumber`, or nil, which answers 0.
    Some(unsafe { GIVES_INTEGER(level, method(c"integerValue")) } != 0)
}
