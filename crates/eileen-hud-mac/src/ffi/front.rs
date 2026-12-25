//! What the app in front does with the screen, as the system tells every program: whether it hides
//! the menu bar, whether it is in full-screen mode, and whether it keeps the display awake then.

use std::ptr;

use super::cf::{Owned, Ref, Value};
use super::objc::{Held, Object, Pool, messages, method};
use super::panel::window;

messages! {
    GIVES_BOOL: fn() -> u8;
    GIVES_INTEGER: fn() -> isize;
    TAKES_INTEGER: fn(isize);
}

// CoreGraphics/CGWindow.h, linked by `canvas`.
unsafe extern "C" {
    fn CGWindowListCopyWindowInfo(which: u32, from: u32) -> Ref;
}

// IOKit/pwr_mgt/IOPMLib.h.
#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMCopyAssertionsByProcess(by_process: *mut Ref) -> i32;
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

/// Whether the app in front hides the menu bar, as a slide show or a game does. The bar that hides
/// by itself all day, because the user set it so, does not count: an app that asks for that has to
/// ask it of the Dock too.
pub(super) fn hides_the_menu_bar(app: Object) -> bool {
    /// `NSApplicationPresentationHideMenuBar`.
    const HIDES: isize = 1 << 3;
    /// `NSApplicationPresentationAutoHideMenuBar`.
    const HIDES_BY_ITSELF: isize = 1 << 2;
    /// `NSApplicationPresentationAutoHideDock` and `...HideDock`.
    const HIDES_THE_DOCK: isize = 1 | 1 << 1;
    // SAFETY: the app of this process, whose property is a set of flags.
    let options = unsafe { GIVES_INTEGER(app, method(c"currentSystemPresentationOptions")) };
    options & HIDES != 0 || options & HIDES_BY_ITSELF != 0 && options & HIDES_THE_DOCK != 0
}

/// Whether an app with a window from the left side of the first display to its right one, which is
/// this far away, keeps the display awake. An app does while it shows a film or holds a call.
///
/// Who asks for it matters, because a display is also kept awake all day by a tool made for that,
/// and by the system itself for as long as music plays on the display's own speakers.
pub(crate) fn wide_app_keeps_awake(width: f64) -> bool {
    /// `kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements`.
    const ON_SCREEN: u32 = 1 | 1 << 4;
    // SAFETY: flags of the header's, and no window to start from. The list is the caller's.
    let windows = Owned::new(unsafe { CGWindowListCopyWindowInfo(ON_SCREEN, 0) });
    let mut by_process = ptr::null();
    // SAFETY: room for a dictionary, which is the caller's to release.
    let error = unsafe { IOPMCopyAssertionsByProcess(&raw mut by_process) };
    let by_process = Owned::new(by_process).filter(|_| error == 0);
    let (Some(windows), Some(by_process)) = (windows, by_process) else { return false };
    let mut wide = windows.value().items().filter(|window| is_wide(*window, width) == Some(true));
    wide.any(|window| {
        let asks = window.get("kCGWindowOwnerPID").and_then(|pid| by_process.value().under(pid));
        asks.into_iter().flat_map(Value::items).any(keeps_the_display_awake)
    })
}

/// Whether an app's window, as the system lists it, goes over the whole width.
fn is_wide(window: Value<'_>, width: f64) -> Option<bool> {
    let place = window.get("kCGWindowBounds")?;
    let (left, wide) = (place.get("X")?.number()?, place.get("Width")?.number()?);
    let level = window.get("kCGWindowLayer")?.number()?;
    // `kCGNormalWindowLevel`.
    Some(level.abs() < 0.5 && left <= 0.0 && left + wide >= width)
}

/// Whether what a process asks of the system's power management is that.
fn keeps_the_display_awake(asks: Value<'_>) -> bool {
    /// `kIOPMAssertionTypePreventUserIdleDisplaySleep` and the older
    /// `kIOPMAssertionTypeNoDisplaySleep`, which browsers use.
    const KINDS: [&str; 2] = ["PreventUserIdleDisplaySleep", "NoDisplaySleepAssertion"];
    asks.get("AssertType").is_some_and(|kind| KINDS.iter().any(|name| kind.is(name)))
}

#[cfg(test)]
mod tests {
    use std::ptr;

    use super::super::cf::{Owned, Ref, dictionary, string, utf16};
    use super::{is_wide, keeps_the_display_awake};

    unsafe extern "C" {
        fn CFNumberCreate(allocator: Ref, kind: isize, number: *const f64) -> Ref;
    }

    fn text(text: &str) -> Owned {
        string(&utf16(text)).unwrap()
    }

    fn number(number: f64) -> Owned {
        // SAFETY: a number of the type that `kCFNumberDoubleType` names.
        Owned::new(unsafe { CFNumberCreate(ptr::null(), 13, &raw const number) }).unwrap()
    }

    /// A dictionary of these names, as the system answers with.
    fn holds<const N: usize>(entries: [(&str, Owned); N]) -> Owned {
        let entries = entries.map(|(name, value)| (text(name), value));
        let all = entries.each_ref().map(|(name, value)| (name.as_ptr(), value.as_ptr()));
        dictionary(all).unwrap()
    }

    #[test]
    fn a_window_is_wide_from_one_side_of_the_display_to_the_other() {
        let window = |level: f64, left: f64, width: f64| {
            let place = holds([("X", number(left)), ("Width", number(width))]);
            holds([("kCGWindowLayer", number(level)), ("kCGWindowBounds", place)])
        };
        for (level, left, width, wide) in [
            (0.0, 0.0, 1728.0, true),
            (0.0, -10.0, 1738.0, true),
            (0.0, 0.0, 1727.0, false),
            (0.0, 1.0, 1728.0, false),
            (0.0, 1728.0, 1920.0, false),
            (25.0, 0.0, 1728.0, false),
            (-1.0, 0.0, 1728.0, false),
        ] {
            let window = window(level, left, width);
            assert_eq!(is_wide(window.value(), 1728.0), Some(wide), "{level} {left} {width}");
        }
        let nowhere = holds([("kCGWindowLayer", number(0.0)), ("kCGWindowBounds", text("wide"))]);
        assert_eq!(is_wide(nowhere.value(), 1728.0), None);
        assert_eq!(is_wide(text("a window").value(), 1728.0), None);
    }

    /// Both names of the one assertion about the display, and none of those about the system.
    #[test]
    fn only_what_keeps_the_display_awake_counts() {
        for (kind, counts) in [
            ("PreventUserIdleDisplaySleep", true),
            ("NoDisplaySleepAssertion", true),
            ("PreventUserIdleSystemSleep", false),
            ("NoIdleSleepAssertion", false),
            ("UserIsActive", false),
        ] {
            let asks = holds([("AssertType", text(kind)), ("AssertLevel", number(255.0))]);
            assert_eq!(keeps_the_display_awake(asks.value()), counts, "{kind}");
        }
        let unknown = holds([("AssertType", number(1.0))]);
        assert!(!keeps_the_display_awake(unknown.value()));
    }
}
