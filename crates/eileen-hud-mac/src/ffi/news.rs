//! What the system tells the HUD by itself: that the displays changed. It ends a wait.

use std::ffi::CStr;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};

use super::app::wake;
use super::objc::{Method, Object, Selector, class, messages, method, new_class};

messages! {
    GIVES: fn() -> Object;
    HEARS: fn(Object, Selector, Object, Object);
}

// AppKit/NSApplication.h, linked by `objc`.
unsafe extern "C" {
    static NSApplicationDidChangeScreenParametersNotification: Object;
}

/// Whether the system said that the displays changed, and nobody asked since.
static DISPLAYS: AtomicBool = AtomicBool::new(false);

/// Whether the displays changed since this was asked last.
pub(crate) fn displays_changed() -> bool {
    DISPLAYS.swap(false, Ordering::AcqRel)
}

/// Has the system tell this process of each change until it ends, or `None` when it cannot.
pub(super) fn listen() -> Option<()> {
    /// The one class, and the one object of it, that hear for the process.
    const NAME: &CStr = c"EileenHudNews";
    if class(NAME).is_some() {
        return Some(());
    }
    let changed = c"displaysChanged:";
    let class_of_ours = new_class(NAME, &[Method::of_one(changed, displays_did_change)])?;
    // SAFETY: `NSObject` has this method, which gives the object that hears. It is never freed.
    let hears = unsafe { GIVES(class_of_ours, method(c"new")) };
    // SAFETY: `NSNotificationCenter` has this method, which gives the process's own centre.
    let centre = unsafe { GIVES(class(c"NSNotificationCenter")?, method(c"defaultCenter")) };
    // SAFETY: a constant that the framework sets as it loads.
    let displays = unsafe { NSApplicationDidChangeScreenParametersNotification };
    let hear = method(c"addObserver:selector:name:object:");
    // SAFETY: a centre, an object with that method, and nil for any sender.
    unsafe { HEARS(centre, hear, hears, method(changed), displays, null_mut()) };
    Some(())
}

unsafe extern "C" fn displays_did_change(_this: Object, _method: Selector, _notification: Object) {
    DISPLAYS.store(true, Ordering::Release);
    wake();
}
