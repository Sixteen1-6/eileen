//! What the system tells the HUD by itself: that the displays changed, and that the app in front
//! took the screen for itself or gave it back. Each ends a wait, and the HUD looks at both then.

use std::ffi::{CStr, c_char, c_void};
use std::ptr::null_mut;

use super::app::wake;
use super::objc::{Method, Object, Selector, class, messages, method, new_class};

messages! {
    GIVES: fn() -> Object;
    FROM_TEXT: fn(*const c_char) -> Object;
    HEARS: fn(Object, Selector, Object, Object);
    WATCHES: fn(Object, Object, usize, *mut c_void);
}

// AppKit/NSApplication.h, linked by `app`.
unsafe extern "C" {
    static NSApplicationDidChangeScreenParametersNotification: Object;
}

/// Has the system tell this process of both until it ends, or `None` when it cannot. The app is
/// this process's own.
pub(super) fn listen(app: Object) -> Option<()> {
    /// The one class, and the one object of it, that hear for the process.
    const NAME: &CStr = c"EileenHudNews";
    if class(NAME).is_some() {
        return Some(());
    }
    let changed = c"displaysChanged:";
    let methods = [
        Method::of_one(changed, displays_changed),
        Method::of_four(c"observeValueForKeyPath:ofObject:change:context:", app_changed),
    ];
    // SAFETY: `NSObject` has this method, which gives the object that hears. It is never freed.
    let hears = unsafe { GIVES(new_class(NAME, &methods)?, method(c"new")) };
    // SAFETY: `NSNotificationCenter` has this method, which gives the process's own centre.
    let centre = unsafe { GIVES(class(c"NSNotificationCenter")?, method(c"defaultCenter")) };
    // SAFETY: a constant that the framework sets as it loads.
    let name = unsafe { NSApplicationDidChangeScreenParametersNotification };
    let hear = method(c"addObserver:selector:name:object:");
    // SAFETY: a centre, an object with that method, and nil for any sender.
    unsafe { HEARS(centre, hear, hears, method(changed), name, null_mut()) };
    let path = c"currentSystemPresentationOptions";
    // SAFETY: `NSString` has this method, which copies a C string.
    let path =
        unsafe { FROM_TEXT(class(c"NSString")?, method(c"stringWithUTF8String:"), path.as_ptr()) };
    let watch = method(c"addObserver:forKeyPath:options:context:");
    // SAFETY: the app, whose property this is, and an object with the method that it calls.
    unsafe { WATCHES(app, watch, hears, path, 0, null_mut()) };
    Some(())
}

unsafe extern "C" fn displays_changed(_this: Object, _method: Selector, _notification: Object) {
    wake();
}

unsafe extern "C" fn app_changed(
    _this: Object,
    _method: Selector,
    _path: Object,
    _of: Object,
    _change: Object,
    _context: *mut c_void,
) {
    wake();
}
