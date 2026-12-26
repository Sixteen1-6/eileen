//! What the system tells the HUD by itself: that the displays changed, and that a window of the
//! HUD's moved. Each ends a wait, and the HUD then looks at both.

use std::ffi::CStr;
use std::ptr::null_mut;

use super::app::wake;
use super::objc::{Method, Object, Selector, class, messages, method, new_class};

messages! {
    GIVES: fn() -> Object;
    HEARS: fn(Object, Selector, Object, Object);
}

// AppKit/NSApplication.h and NSWindow.h, linked by `objc`.
unsafe extern "C" {
    static NSApplicationDidChangeScreenParametersNotification: Object;
    static NSWindowDidMoveNotification: Object;
}

/// Has the system tell this process of each until it ends, or `None` when it cannot.
pub(super) fn listen() -> Option<()> {
    /// The one class, and the one object of it, that hear for the process.
    const NAME: &CStr = c"EileenHudNews";
    let changed = c"somethingChanged:";
    let class_of_ours = new_class(NAME, &[Method::of_one(changed, something_did_change)])?;
    // SAFETY: `NSObject` has this method, which gives the object that hears. It is never freed.
    let hears = unsafe { GIVES(class_of_ours, method(c"new")) };
    // SAFETY: `NSNotificationCenter` has this method, which gives the process's own centre.
    let centre = unsafe { GIVES(class(c"NSNotificationCenter")?, method(c"defaultCenter")) };
    // SAFETY: a constant that the framework sets as it loads.
    let displays = unsafe { NSApplicationDidChangeScreenParametersNotification };
    // SAFETY: as above.
    let moves = unsafe { NSWindowDidMoveNotification };
    let hear = method(c"addObserver:selector:name:object:");
    for name in [displays, moves] {
        // SAFETY: a centre, an object with that method, and nil for any sender.
        unsafe { HEARS(centre, hear, hears, method(changed), name, null_mut()) };
    }
    Some(())
}

unsafe extern "C" fn something_did_change(_this: Object, _method: Selector, _news: Object) {
    wake();
}
