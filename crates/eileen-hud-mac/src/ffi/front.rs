//! What other apps do with the first display, as the system tells every program: whether the app in
//! front hides the menu bar or has it hide by itself, whether one in full-screen mode has the
//! display, and whether one keeps it awake.

use std::ptr;

use super::canvas::Area;
use super::cf::{Owned, Ref, Value};
use super::objc::{Held, Object, messages, method};
use super::panel::without_frame;

messages! {
    DOES: fn();
    GIVES_INTEGER: fn() -> isize;
    GIVES_AREA: fn() -> Area;
    TAKES_AREA: fn(Area, u8);
    TAKES_BOOL: fn(u8);
    TAKES_INTEGER: fn(isize);
    TAKES_NUMBER: fn(f64);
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

/// A window on every desktop of the first display, which shows beside no app in full-screen mode. So
/// it knows whether such an app has the display. The system itself says no more than whether a window
/// is on the space that is active, which can be another display's.
///
/// It is a point wide and high and all but clear, and it lets clicks through.
pub(super) struct Desktop(Held);

impl Desktop {
    /// `None` when there can be no such window.
    pub(super) fn new() -> Option<Self> {
        /// `NSWindowStyleMaskBorderless`.
        const STYLE: usize = 0;
        /// `NSStatusWindowLevel`: no app's window covers it.
        const LEVEL: isize = 25;
        /// `NSWindowCollectionBehaviorCanJoinAllSpaces`, `...Stationary`, `...IgnoresCycle` and
        /// `...FullScreenNone`.
        const DESKTOPS: isize = 1 | 1 << 4 | 1 << 6 | 1 << 9;
        /// `NSWindowSharingNone`.
        const NOT_SHARED: isize = 0;
        let desktop = Self(without_frame(c"NSWindow", STYLE)?);
        let window = desktop.as_ptr();
        let looks = [(c"setIgnoresMouseEvents:", 1), (c"setMovable:", 0), (c"setCanHide:", 0)];
        for (set, value) in looks {
            // SAFETY: an `NSWindow`, each of whose setters here takes a `BOOL`.
            unsafe { TAKES_BOOL(window, method(set), value) };
        }
        let places = [
            (c"setLevel:", LEVEL),
            (c"setCollectionBehavior:", DESKTOPS),
            (c"setSharingType:", NOT_SHARED),
        ];
        for (set, value) in places {
            // SAFETY: an `NSWindow`, each of whose setters here takes a number of the header's.
            unsafe { TAKES_INTEGER(window, method(set), value) };
        }
        // SAFETY: an `NSWindow`, whose property is a number.
        unsafe { TAKES_NUMBER(window, method(c"setAlphaValue:"), 0.01) };
        desktop.show();
        Some(desktop)
    }

    /// Shows it on the first display, from whose lower left corner the system counts.
    pub(super) fn show(&self) {
        const CORNER: Area = Area { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };
        // SAFETY: an `NSWindow`, which takes a frame and a `BOOL`.
        unsafe { TAKES_AREA(self.as_ptr(), method(c"setFrame:display:"), CORNER, 0) };
        // SAFETY: an `NSWindow`, which this shows without bringing the app to the front.
        unsafe { DOES(self.as_ptr(), method(c"orderFrontRegardless")) };
    }

    /// Whether it stands on this display, the first. Something else can have moved it, as it can the
    /// HUD's own.
    pub(super) fn is_on(&self, display: Area) -> bool {
        // SAFETY: an `NSWindow`, whose property is a rectangle.
        let Area { x, y, .. } = unsafe { GIVES_AREA(self.as_ptr(), method(c"frame")) };
        (0.0..display.w).contains(&x) && (0.0..display.h).contains(&y)
    }

    /// Whether an app in full-screen mode has the display.
    pub(super) fn is_away(&self) -> bool {
        /// `NSWindowOcclusionStateVisible`.
        const SHOWS: isize = 1 << 1;
        // SAFETY: an `NSWindow`, whose property is a set of flags.
        unsafe { GIVES_INTEGER(self.as_ptr(), method(c"occlusionState")) & SHOWS == 0 }
    }

    pub(super) const fn as_ptr(&self) -> Object {
        self.0.as_ptr()
    }
}

/// Whether the app in front hides the menu bar with these `NSApplicationPresentationOptions`, as a
/// slide show or a game does.
pub(super) const fn hides_the_menu_bar(options: isize) -> bool {
    /// `NSApplicationPresentationHideMenuBar`.
    const HIDES: isize = 1 << 3;
    options & HIDES != 0
}

/// Whether the app in front has a full-screen mode of its own with these options, as many terminals,
/// editors and players do: a window over the whole display, and a menu bar that hides by itself.
///
/// The bar that hides by itself all day, because the user set it so, does not count: an app that
/// asks for that has to ask it of the Dock too, and the user's own setting for the Dock never shows
/// here.
pub(super) const fn has_its_own_full_screen(options: isize) -> bool {
    /// `NSApplicationPresentationAutoHideMenuBar`.
    const HIDES_BY_ITSELF: isize = 1 << 2;
    /// `NSApplicationPresentationAutoHideDock` and `...HideDock`.
    const HIDES_THE_DOCK: isize = 1 | 1 << 1;
    options & HIDES_BY_ITSELF != 0 && options & HIDES_THE_DOCK != 0
}

/// Whether the app in front of all that have a window from one side of the first display to the other
/// keeps the display awake, as one does while it shows a film.
///
/// Who asks for it matters, because a display is also kept awake all day by a tool made for that,
/// and by the system itself for as long as music plays on the display's own speakers.
pub(crate) fn wide_app_keeps_awake(display: Area) -> bool {
    /// `kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements`.
    const ON_SCREEN: u32 = 1 | 1 << 4;
    // SAFETY: flags of the header's, and no window to start from. The list is the caller's.
    let windows = Owned::new(unsafe { CGWindowListCopyWindowInfo(ON_SCREEN, 0) });
    let mut by_process = ptr::null();
    // SAFETY: room for a dictionary, which is the caller's to release.
    let error = unsafe { IOPMCopyAssertionsByProcess(&raw mut by_process) };
    let by_process = Owned::new(by_process).filter(|_| error == 0);
    let (Some(windows), Some(by_process)) = (windows, by_process) else { return false };
    front_one_keeps_awake(windows.value(), by_process.value(), display)
}

/// The same, given the windows from the front to the back and what each process asks of the system's
/// power management. What is behind the first wide window counts for nothing: the user does not see
/// it, though the system lists it as on the screen.
fn front_one_keeps_awake(windows: Value<'_>, by_process: Value<'_>, display: Area) -> bool {
    let front = windows.items().find(|window| is_wide(*window, display) == Some(true));
    let asks = front.and_then(|window| by_process.under(window.get("kCGWindowOwnerPID")?));
    asks.into_iter().flat_map(Value::items).any(keeps_the_display_awake)
}

/// Whether an app's window, as the system lists it, goes over the whole width of the first display,
/// from whose upper left corner the list counts.
fn is_wide(window: Value<'_>, display: Area) -> Option<bool> {
    let place = window.get("kCGWindowBounds")?;
    let side = |name| place.get(name)?.number();
    let (left, top, wide, high) = (side("X")?, side("Y")?, side("Width")?, side("Height")?);
    // Another display can be above or below, and as wide.
    let here = (0.0..display.h).contains(&(top + high / 2.0));
    // From `kCGNormalWindowLevel` to the one under `kCGDockWindowLevel`. A player can have its window
    // above those of other apps.
    let apps = (0.0..20.0).contains(&window.get("kCGWindowLayer")?.number()?);
    Some(apps && left <= 0.0 && left + wide >= display.w && here)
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

    use super::super::canvas::Area;
    use super::super::cf::{Owned, Ref, dictionary, string, utf16};
    use super::{
        front_one_keeps_awake, has_its_own_full_screen, hides_the_menu_bar, is_wide,
        keeps_the_display_awake,
    };

    unsafe extern "C" {
        static kCFTypeArrayCallBacks: [usize; 5];
        fn CFNumberCreate(allocator: Ref, kind: isize, number: *const f64) -> Ref;
        fn CFArrayCreate(
            allocator: Ref,
            objects: *const Ref,
            count: isize,
            callbacks: *const [usize; 5],
        ) -> Ref;
    }

    const DISPLAY: Area = Area { x: 0.0, y: 0.0, w: 1728.0, h: 1117.0 };

    fn text(text: &str) -> Owned {
        string(&utf16(text)).unwrap()
    }

    fn number(number: f64) -> Owned {
        // SAFETY: a number of the type that `kCFNumberDoubleType` names.
        Owned::new(unsafe { CFNumberCreate(ptr::null(), 13, &raw const number) }).unwrap()
    }

    fn list<const N: usize>(objects: &[Owned; N]) -> Owned {
        let (all, count) = (objects.each_ref().map(Owned::as_ptr), isize::try_from(N).unwrap());
        let callbacks = &raw const kCFTypeArrayCallBacks;
        // SAFETY: `count` objects, each of which the array keeps a reference to.
        Owned::new(unsafe { CFArrayCreate(ptr::null(), all.as_ptr(), count, callbacks) }).unwrap()
    }

    /// A dictionary of these names, as the system answers with.
    fn holds<const N: usize>(entries: [(&str, Owned); N]) -> Owned {
        let entries = entries.map(|(name, value)| (text(name), value));
        let all = entries.each_ref().map(|(name, value)| (name.as_ptr(), value.as_ptr()));
        dictionary(all).unwrap()
    }

    /// A window of this process, as the system lists it.
    fn window(pid: f64, level: f64, [left, top, width, height]: [f64; 4]) -> Owned {
        let place = [("X", left), ("Y", top), ("Width", width), ("Height", height)];
        let place = holds(place.map(|(name, length)| (name, number(length))));
        let (pid, level) = (number(pid), number(level));
        holds([("kCGWindowOwnerPID", pid), ("kCGWindowLayer", level), ("kCGWindowBounds", place)])
    }

    /// 0, 4 and 10 are what macOS 15.8, 26.7 and 27.0 gave for an app in full-screen mode, for a bar
    /// that the user has set to hide by itself, with the Dock or without, and for slides. An app's own
    /// full-screen mode gives 5.
    #[test]
    fn an_app_that_hides_the_bar_is_told_from_one_whose_bar_hides_by_itself() {
        for (options, hides, its_own) in [
            (0, false, false),
            (1, false, false),
            (2, false, false),
            (4, false, false),
            (4 | 1, false, true),
            (4 | 2, false, true),
            (8 | 2, true, false),
            (1024 | 8 | 2, true, false),
        ] {
            let found = (hides_the_menu_bar(options), has_its_own_full_screen(options));
            assert_eq!(found, (hides, its_own), "{options}");
        }
    }

    #[test]
    fn a_window_is_wide_from_one_side_of_the_display_to_the_other() {
        for (level, [left, top, width, height], wide) in [
            (0.0, [0.0, 0.0, 1728.0, 1117.0], true),
            // Below the camera of a laptop, and over both sides.
            (0.0, [0.0, 37.0, 1728.0, 1080.0], true),
            (0.0, [-10.0, 0.0, 1748.0, 1117.0], true),
            (0.0, [0.0, 0.0, 1727.0, 1117.0], false),
            (0.0, [1.0, 0.0, 1728.0, 1117.0], false),
            // On another display: beside this one, above it and below it.
            (0.0, [1728.0, 0.0, 2560.0, 1440.0], false),
            (0.0, [-416.0, -1440.0, 2560.0, 1440.0], false),
            (0.0, [-416.0, 1117.0, 2560.0, 1440.0], false),
            // A player that stays above the other apps.
            (3.0, [0.0, 0.0, 1728.0, 1117.0], true),
            // The system's own, above and below every app's: the Dock, the menu bar and the picture
            // behind all windows.
            (20.0, [0.0, 0.0, 1728.0, 1117.0], false),
            (24.0, [0.0, 0.0, 1728.0, 1117.0], false),
            (-1.0, [0.0, 0.0, 1728.0, 1117.0], false),
        ] {
            let window = window(1.0, level, [left, top, width, height]);
            let found = is_wide(window.value(), DISPLAY);
            assert_eq!(found, Some(wide), "{level} {left} {top} {width}");
        }
        let nowhere = holds([("kCGWindowLayer", number(0.0)), ("kCGWindowBounds", text("wide"))]);
        assert_eq!(is_wide(nowhere.value(), DISPLAY), None);
        assert_eq!(is_wide(text("a window").value(), DISPLAY), None);
    }

    /// A film behind the window of the app that the user works in does not count, and neither does one
    /// in a window that leaves something of the display free.
    #[test]
    fn a_film_counts_in_the_front_one_of_the_wide_windows() {
        const ALL: [f64; 4] = [0.0, 0.0, 1728.0, 1117.0];
        const PART: [f64; 4] = [200.0, 100.0, 800.0, 600.0];
        for (front, back, counts) in [
            ((1.0, ALL), (2.0, ALL), true),
            ((2.0, ALL), (1.0, ALL), false),
            ((2.0, PART), (1.0, ALL), true),
            ((1.0, PART), (2.0, ALL), false),
            ((1.0, PART), (2.0, PART), false),
        ] {
            let windows = [front, back].map(|(pid, place)| window(pid, 0.0, place));
            let windows = list(&windows);
            let film = holds([("AssertType", text("PreventUserIdleDisplaySleep"))]);
            let (pid, asks) = (number(1.0), list(&[film]));
            let by_process = dictionary([(pid.as_ptr(), asks.as_ptr())]).unwrap();
            let found = front_one_keeps_awake(windows.value(), by_process.value(), DISPLAY);
            assert_eq!(found, counts, "{front:?} {back:?}");
        }
        let nothing = list(&[]);
        assert!(!front_one_keeps_awake(nothing.value(), nothing.value(), DISPLAY));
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
