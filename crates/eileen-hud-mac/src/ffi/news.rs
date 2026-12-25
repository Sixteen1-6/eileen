//! What the system tells the HUD by itself: that the displays changed, that another space shows, and
//! that the app in front hid the menu bar or shows it again. Each ends a wait, and the HUD looks at
//! all of them then.

use std::ffi::{CStr, c_char, c_void};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};

use super::app::wake;
use super::objc::{Method, Object, Selector, class, messages, method, new_class};

messages! {
    GIVES: fn() -> Object;
    FROM_TEXT: fn(*const c_char) -> Object;
    HEARS: fn(Object, Selector, Object, Object);
    WATCHES: fn(Object, Object, usize, *mut c_void);
}

// AppKit/NSApplication.h and NSWorkspace.h, linked by `app`.
unsafe extern "C" {
    static NSApplicationDidChangeScreenParametersNotification: Object;
    static NSWorkspaceActiveSpaceDidChangeNotification: Object;
    // TRIAL
    static NSApplicationDidBecomeActiveNotification: Object;
}

/// Whether the system said that the displays changed, and nobody asked since.
static DISPLAYS: AtomicBool = AtomicBool::new(false);

/// Whether the displays changed since this was asked last.
pub(crate) fn displays_changed() -> bool {
    DISPLAYS.swap(false, Ordering::AcqRel)
}

/// Has the system tell this process of each until it ends, or `None` when it cannot. The app is
/// this process's own.
pub(super) fn listen(app: Object) -> Option<()> {
    /// The one class, and the one object of it, that hear for the process.
    const NAME: &CStr = c"EileenHudNews";
    if class(NAME).is_some() {
        return Some(());
    }
    let (moved, changed) = (c"displaysChanged:", c"changed:");
    // TRIAL
    let active = c"active:";
    let methods = [
        Method::of_one(moved, displays_did_change),
        Method::of_one(changed, something_changed),
        Method::of_one(active, became_active),
        Method::of_four(c"observeValueForKeyPath:ofObject:change:context:", app_changed),
    ];
    // SAFETY: `NSObject` has this method, which gives the object that hears. It is never freed.
    let hears = unsafe { GIVES(new_class(NAME, &methods)?, method(c"new")) };
    // SAFETY: `NSNotificationCenter` has this method, which gives the process's own centre.
    let centre = unsafe { GIVES(class(c"NSNotificationCenter")?, method(c"defaultCenter")) };
    // SAFETY: `NSWorkspace` has this method, which gives the one object of this process.
    let workspace = unsafe { GIVES(class(c"NSWorkspace")?, method(c"sharedWorkspace")) };
    // SAFETY: an `NSWorkspace`, whose news come through a centre of its own.
    let spaces = unsafe { GIVES(workspace, method(c"notificationCenter")) };
    // SAFETY: a constant that the framework sets as it loads.
    let displays = unsafe { NSApplicationDidChangeScreenParametersNotification };
    // SAFETY: as above.
    let space = unsafe { NSWorkspaceActiveSpaceDidChangeNotification };
    let hear = method(c"addObserver:selector:name:object:");
    for (centre, call, name) in [(centre, moved, displays), (spaces, changed, space)] {
        // SAFETY: a centre, an object with that method, and nil for any sender.
        unsafe { HEARS(centre, hear, hears, method(call), name, null_mut()) };
    }
    // TRIAL
    // SAFETY: as above.
    let name = unsafe { NSApplicationDidBecomeActiveNotification };
    // SAFETY: as above.
    unsafe { HEARS(centre, hear, hears, method(active), name, null_mut()) };
    let path = c"currentSystemPresentationOptions";
    // SAFETY: `NSString` has this method, which copies a C string.
    let path =
        unsafe { FROM_TEXT(class(c"NSString")?, method(c"stringWithUTF8String:"), path.as_ptr()) };
    let watch = method(c"addObserver:forKeyPath:options:context:");
    // SAFETY: the app, whose property this is, and an object with the method that it calls.
    unsafe { WATCHES(app, watch, hears, path, 0, null_mut()) };
    Some(())
}

unsafe extern "C" fn displays_did_change(_this: Object, _method: Selector, _notification: Object) {
    DISPLAYS.store(true, Ordering::Release);
    wake();
}

unsafe extern "C" fn something_changed(_this: Object, _method: Selector, _notification: Object) {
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

// TRIAL
#[expect(clippy::print_stderr, reason = "a trial")]
unsafe extern "C" fn became_active(_this: Object, _method: Selector, _notification: Object) {
    messages! {
        DOES: fn();
        TAKES: fn(Object);
    }
    let how = std::env::var("EILEEN_HUD_TRIAL").unwrap_or_default();
    eprintln!("became active, {how}");
    let Some(apps) = class(c"NSApplication") else { return };
    // SAFETY: `NSApplication` has this method.
    let app = unsafe { GIVES(apps, method(c"sharedApplication")) };
    match how.as_str() {
        // SAFETY: the app.
        "deactivates" => unsafe { DOES(app, method(c"deactivate")) },
        "hides" => {
            // SAFETY: the app.
            unsafe { TAKES(app, method(c"hide:"), null_mut()) };
            // SAFETY: the app.
            unsafe { DOES(app, method(c"unhideWithoutActivation")) };
        }
        _ => {}
    }
}
