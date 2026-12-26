//! What the system tells the HUD by itself: that the displays changed, that a window of the HUD's
//! moved, that an app in full-screen mode took the first display or left it, and that the app in front
//! hid the menu bar or shows it again. Each ends a wait, and the HUD then looks at all of them.

use std::ffi::{CStr, c_char, c_void};
use std::ptr::null_mut;

use super::app::wake;
use super::front::Desktop;
use super::objc::{Held, Method, Object, Selector, class, messages, method, new_class};

messages! {
    GIVES: fn() -> Object;
    FROM_TEXT: fn(*const c_char) -> Object;
    HEARS: fn(Object, Selector, Object, Object);
    WATCHES: fn(Object, Object, usize, *mut c_void);
}

// AppKit/NSApplication.h and NSWindow.h, linked by `objc`.
unsafe extern "C" {
    static NSApplicationDidChangeScreenParametersNotification: Object;
    static NSWindowDidMoveNotification: Object;
    static NSWindowDidChangeOcclusionStateNotification: Object;
}

/// Has the system tell this process of each until it ends, or `None` when it cannot. The app is the
/// process's own.
pub(super) fn listen(app: &Held, desktop: &Desktop) -> Option<()> {
    /// The one class, and the one object of it, that hear for the process.
    const NAME: &CStr = c"EileenHudNews";
    let changed = c"somethingChanged:";
    let methods = [
        Method::of_one(changed, something_did_change),
        Method::of_four(c"observeValueForKeyPath:ofObject:change:context:", app_did_change),
    ];
    // SAFETY: `NSObject` has this method, which gives the object that hears. It is never freed.
    let hears = unsafe { GIVES(new_class(NAME, &methods)?, method(c"new")) };
    // SAFETY: `NSNotificationCenter` has this method, which gives the process's own centre.
    let centre = unsafe { GIVES(class(c"NSNotificationCenter")?, method(c"defaultCenter")) };
    // SAFETY: a constant that the framework sets as it loads.
    let displays = unsafe { NSApplicationDidChangeScreenParametersNotification };
    // SAFETY: as above.
    let moves = unsafe { NSWindowDidMoveNotification };
    // SAFETY: as above.
    let shows = unsafe { NSWindowDidChangeOcclusionStateNotification };
    let hear = method(c"addObserver:selector:name:object:");
    let news = [(displays, null_mut()), (moves, null_mut()), (shows, desktop.as_ptr())];
    for (name, of) in news {
        // SAFETY: a centre, an object with that method, and the sender, or nil for any.
        unsafe { HEARS(centre, hear, hears, method(changed), name, of) };
    }
    let path = c"currentSystemPresentationOptions";
    // SAFETY: `NSString` has this method, which copies a C string.
    let path =
        unsafe { FROM_TEXT(class(c"NSString")?, method(c"stringWithUTF8String:"), path.as_ptr()) };
    let watch = method(c"addObserver:forKeyPath:options:context:");
    // SAFETY: the app, whose property this is, and an object with the method that it then calls.
    unsafe { WATCHES(app.as_ptr(), watch, hears, path, 0, null_mut()) };
    Some(())
}

unsafe extern "C" fn something_did_change(_this: Object, _method: Selector, _news: Object) {
    wake();
}

unsafe extern "C" fn app_did_change(
    _this: Object,
    _method: Selector,
    _path: Object,
    _of: Object,
    _change: Object,
    _context: *mut c_void,
) {
    wake();
}
