//! `AppKit`'s side of the process: the application, the display, and the events it waits for.

use std::ffi::{c_char, c_void};
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use eileen_platform::PlatformError;
use eileen_platform::hud::HudWaker;

use super::canvas::Area;
use super::cf::{Owned, Ref};
use super::front::{Desktop, has_its_own_full_screen, hides_the_menu_bar};
use super::news::listen;
use super::objc::{Held, Object, Pool, class, messages, method};

/// `CGPoint`, which `NSPoint` is too.
#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}

messages! {
    DOES: fn();
    GIVES: fn() -> Object;
    GIVES_INTEGER: fn() -> isize;
    GIVES_SHORT: fn() -> i16;
    GIVES_NUMBER: fn() -> f64;
    GIVES_AREA: fn() -> Area;
    SETS_INTEGER: fn(isize) -> u8;
    TAKES: fn(Object);
    TAKES_AND_A_BOOL: fn(Object, u8);
    FROM_TEXT: fn(*const c_char) -> Object;
    FROM_NUMBER: fn(f64) -> Object;
    FROM_OPTIONS: fn(u64, Object) -> Object;
    NEXT: fn(usize, Object, Ref, u8) -> Object;
    MAKES_AN_EVENT: fn(usize, Point, usize, f64, isize, Object, i16, isize, isize) -> Object;
}

// CoreFoundation/CFRunLoop.h, linked by `cf`: Foundation's `NSDefaultRunLoopMode` is this one.
unsafe extern "C" {
    static kCFRunLoopDefaultMode: Ref;
}

// CoreGraphics/CGSession.h and CoreGraphics/CGEvent.h, linked by `canvas`.
unsafe extern "C" {
    fn CGSessionCopyCurrentDictionary() -> Ref;
    fn CGEventGetLocation(event: Object) -> Point;
    fn CGEventGetIntegerValueField(event: Object, field: u32) -> i64;
}

// pthread.h, time.h and dlfcn.h, in libSystem, which every process links.
unsafe extern "C" {
    fn pthread_main_np() -> i32;
    fn clock_gettime_nsec_np(clock: u32) -> u64;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// `NSEventTypeLeftMouseDown`, `NSEventTypeLeftMouseUp` and `NSEventTypeLeftMouseDragged`.
const MAIN_BUTTON: [isize; 3] = [1, 2, 6];
/// `NSEventTypeApplicationDefined`, for the event that ends a wait.
const OURS: usize = 15;
/// What tells it from one that another part of the process posted.
const WAKES: i16 = 0x45;

/// Whether this process started its app. What the system tells it, and what wakes it, is for one
/// pair of windows.
static STARTED: AtomicBool = AtomicBool::new(false);

/// Whether an event that ends a wait is on its way. There is one at a time, however often a thread
/// wakes the HUD before it looks.
static WOKEN: AtomicBool = AtomicBool::new(false);

/// This process as an app with windows that never comes to the front, and has neither an icon in the
/// Dock nor menus.
pub(crate) struct App {
    /// The `NSApplication`, the one of the process.
    shared: Held,
    desktop: Desktop,
    /// Tells the system that what this does is for the user, so that it does not slow the process
    /// down while its windows are hidden.
    _activity: Option<Held>,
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

/// What a wait ended with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Event {
    /// The main button went down on the window of this number.
    Down {
        window: isize,
        /// Where, in points from the upper left corner of the first display. The window can have
        /// another place or size by now.
        at: (f64, f64),
        /// How long ago.
        age: Duration,
        source: Source,
    },
    /// A waker was called, or the system told of a change that the HUD is to look at.
    Woken,
    /// Something that is the system's own.
    Other,
}

/// What macOS says of where a press came from (docs/MACOS.md section 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Source {
    /// The process that made it, or 0.
    pub(crate) pid: i64,
    /// Whether it carries the event of a device, or `None` when this macOS does not say.
    pub(crate) device: Option<bool>,
}

/// When a wait is over, by [`uptime`], which goes on when somebody sets the clock back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Until(Duration);

impl App {
    /// The app that this process is, once, and on its first thread, which alone may have windows.
    pub(crate) fn start() -> Result<Self, PlatformError> {
        /// `NSApplicationActivationPolicyProhibited`. An app that may come to the front does so when
        /// its first window shows, and the user then types into nothing.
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
        if STARTED.swap(true, Ordering::AcqRel) {
            let reason = "a process starts its windows once";
            return Err(PlatformError::Refused { what: "the HUD", reason });
        }
        let missing = PlatformError::Unavailable { what: "AppKit" };
        let class = class(c"NSApplication").ok_or_else(|| missing.clone())?;
        // SAFETY: `NSApplication` has this method, which gives the one app, or nil.
        let app = unsafe { GIVES(class, method(c"sharedApplication")) };
        // SAFETY: that object, or nil.
        let shared = unsafe { Held::keep(app) }.ok_or_else(|| missing.clone())?;
        // SAFETY: the app, which takes a policy and answers whether it has it now.
        let _set = unsafe { SETS_INTEGER(app, method(c"setActivationPolicy:"), PROHIBITED) };
        // SAFETY: the app, which has no loop of its own that would do this.
        unsafe { DOES(app, method(c"finishLaunching")) };
        let desktop = Desktop::new().ok_or_else(|| missing.clone())?;
        listen(&shared, &desktop).ok_or(missing)?;
        Ok(Self { shared, desktop, _activity: activity() })
    }

    /// Waits until the system has told this process who has the display, which takes it some moments
    /// after the start.
    pub(crate) fn settle(&self) {
        /// About twice the longest that it took on GitHub's Macs, 259 ms.
        const SETTLES: Duration = Duration::from_millis(500);
        let until = Until::after(SETTLES);
        while self.next(until).is_some() {}
    }

    /// Follows the first display, after a change to any.
    pub(crate) fn follow(&self) {
        self.desktop.show();
    }

    /// Whether it still looks at this display, the first.
    pub(crate) fn follows(&self, display: &Display) -> bool {
        self.desktop.is_on(display.whole)
    }

    /// Whether an app has the first display in full-screen mode, the system's or one of its own.
    pub(crate) fn full_screen(&self) -> bool {
        self.desktop.is_away() || has_its_own_full_screen(self.options())
    }

    /// Whether the app in front hides the menu bar, as a slide show or a game does.
    pub(crate) fn hides_the_menu_bar(&self) -> bool {
        hides_the_menu_bar(self.options())
    }

    /// What the app in front does with the menu bar and the Dock.
    fn options(&self) -> isize {
        let options = method(c"currentSystemPresentationOptions");
        // SAFETY: the app, whose property is a set of flags.
        unsafe { GIVES_INTEGER(self.shared.as_ptr(), options) }
    }

    /// Waits for the next event until the time is up, which gives `None`.
    pub(crate) fn next(&self, until: Until) -> Option<Event> {
        /// A day. A wait that goes on for longer asks again.
        const LONGEST: Duration = Duration::from_hours(24);
        let left = until.0.saturating_sub(uptime()).min(LONGEST).as_secs_f64();
        let make = method(c"dateWithTimeIntervalSinceNow:");
        // SAFETY: `NSDate` has this method, which takes seconds.
        let until = unsafe { FROM_NUMBER(class(c"NSDate")?, make, left) };
        let next = method(c"nextEventMatchingMask:untilDate:inMode:dequeue:");
        // SAFETY: a constant that the framework sets as it loads.
        let mode = unsafe { kCFRunLoopDefaultMode };
        // SAFETY: the app, which takes a mask of every event, a date, a mode and a `BOOL` that takes
        // the event off the queue.
        let event = unsafe { NEXT(self.shared.as_ptr(), next, usize::MAX, until, mode, 1) };
        if event.is_null() {
            return None;
        }
        // SAFETY: an `NSEvent`, as in the calls below.
        let kind = unsafe { GIVES_INTEGER(event, method(c"type")) };
        if usize::try_from(kind) == Ok(OURS) {
            // SAFETY: as above, and of a type that has a subtype.
            let ours = unsafe { GIVES_SHORT(event, method(c"subtype")) } == WAKES;
            // The swap sees what the thread that posted the event did before.
            return Some(if ours && WOKEN.swap(false, Ordering::AcqRel) {
                Event::Woken
            } else {
                Event::Other
            });
        }
        if let [down, ..] = MAIN_BUTTON
            && kind == down
        {
            return Some(pressed(event).unwrap_or(Event::Other));
        }
        // The windows have nothing to do for the button, and a press that reached one could make it
        // the window that has the keyboard.
        if !MAIN_BUTTON.contains(&kind) {
            // SAFETY: the app and an event of its own.
            unsafe { TAKES(self.shared.as_ptr(), method(c"sendEvent:"), event) };
        }
        Some(Event::Other)
    }
}

impl Until {
    /// The end of a wait that has none.
    pub(crate) const NEVER: Self = Self(Duration::MAX);

    /// This long from now.
    pub(crate) fn after(time: Duration) -> Self {
        Self(uptime().saturating_add(time))
    }

    /// Whether the time has come.
    pub(crate) fn is_over(self) -> bool {
        self.0 <= uptime()
    }
}

/// Where and when the main button went down, or `None` for an event that no press made.
fn pressed(event: Object) -> Option<Event> {
    // SAFETY: an `NSEvent` of the mouse, as in the calls below.
    let window = unsafe { GIVES_INTEGER(event, method(c"windowNumber")) };
    // SAFETY: as above.
    let then = unsafe { GIVES_NUMBER(event, method(c"timestamp")) };
    let then = Duration::try_from_secs_f64(then).unwrap_or_default();
    // SAFETY: as above. This gives the `CGEvent` that it stands for, or null.
    let press = unsafe { GIVES(event, method(c"CGEvent")) };
    if press.is_null() {
        return None;
    }
    // SAFETY: a `CGEvent`.
    let Point { x, y } = unsafe { CGEventGetLocation(press) };
    let (age, source) = (uptime().saturating_sub(then), Source::of(press));
    Some(Event::Down { window, at: (x, y), age, source })
}

impl Source {
    /// Where this press came from, a `CGEvent`.
    fn of(press: Object) -> Self {
        /// `kCGEventSourceUnixProcessID`.
        const PROCESS: u32 = 41;
        // SAFETY: a `CGEvent` and the number of a field that holds an integer.
        let pid = unsafe { CGEventGetIntegerValueField(press, PROCESS) };
        let device = copies_device_event().map(|copies| {
            // SAFETY: a `CGEvent`. What this gives is the caller's, or null.
            Owned::new(unsafe { copies(press) }).is_some()
        });
        Self { pid, device }
    }
}

/// `CGEventCopyIOHIDEvent`, which gives the event of the device that a `CGEvent` was made from.
/// Apple does not document it, so it is looked for by its name, and a macOS may be without it.
fn copies_device_event() -> Option<unsafe extern "C" fn(Object) -> Ref> {
    /// `RTLD_DEFAULT`: in every library that the process has loaded.
    const ANYWHERE: *mut c_void = std::ptr::without_provenance_mut(usize::MAX - 1);
    // SAFETY: a handle of the header's and a C string.
    let found = unsafe { dlsym(ANYWHERE, c"CGEventCopyIOHIDEvent".as_ptr()) };
    // SAFETY: null, or the function of this name, which has this type wherever it is declared.
    unsafe { std::mem::transmute(found) }
}

/// The time since the system started, without the time that it slept, as events count it.
fn uptime() -> Duration {
    /// `CLOCK_UPTIME_RAW`.
    const UPTIME: u32 = 8;
    // SAFETY: a clock of the header's.
    Duration::from_nanos(unsafe { clock_gettime_nsec_np(UPTIME) })
}

/// How far apart the two clicks of a double click may be.
pub(crate) fn double_click() -> Option<Duration> {
    // SAFETY: `NSEvent` has this method, which gives seconds.
    let seconds = unsafe { GIVES_NUMBER(class(c"NSEvent")?, method(c"doubleClickInterval")) };
    Duration::try_from_secs_f64(seconds).ok()
}

/// The first display, or `None` while there is none.
pub(crate) fn display() -> Option<Display> {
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

/// What ends a wait from any thread.
pub(crate) fn waker() -> HudWaker {
    Arc::new(wake)
}

pub(super) fn wake() {
    if !WOKEN.swap(true, Ordering::AcqRel) && post().is_none() {
        WOKEN.store(false, Ordering::Release);
    }
}

/// Puts the event that ends a wait before all others, or `None` when there is no such event.
fn post() -> Option<()> {
    const NOWHERE: Point = Point { x: 0.0, y: 0.0 };
    let _pool = Pool::new();
    let make = c"otherEventWithType:location:modifierFlags:timestamp:windowNumber:context:subtype:\
        data1:data2:";
    let events = class(c"NSEvent")?;
    // SAFETY: `NSEvent` has this method, for an event of this type, with nil for no context.
    let event = unsafe {
        MAKES_AN_EVENT(events, method(make), OURS, NOWHERE, 0, 0.0, 0, null_mut(), WAKES, 0, 0)
    };
    // SAFETY: `NSApplication` has this method, which gives the one app.
    let app = unsafe { GIVES(class(c"NSApplication")?, method(c"sharedApplication")) };
    if event.is_null() || app.is_null() {
        return None;
    }
    // SAFETY: the app and an event, which it takes from any thread.
    unsafe { TAKES_AND_A_BOOL(app, method(c"postEvent:atStart:"), event, 1) };
    Some(())
}

/// Tells the system that this process works for the user until it ends, or `None` when the system
/// cannot be told.
fn activity() -> Option<Held> {
    /// `NSActivityUserInitiatedAllowingIdleSystemSleep`.
    const FOR_THE_USER: u64 = 0x00ff_ffff & !(1 << 20);
    // SAFETY: `NSProcessInfo` has this method, which gives the one object of this process.
    let process = unsafe { GIVES(class(c"NSProcessInfo")?, method(c"processInfo")) };
    let why = c"Eileen's HUD follows what she does";
    // SAFETY: `NSString` has this method, which copies a C string.
    let why =
        unsafe { FROM_TEXT(class(c"NSString")?, method(c"stringWithUTF8String:"), why.as_ptr()) };
    let begin = method(c"beginActivityWithOptions:reason:");
    // SAFETY: an `NSProcessInfo`, or nil, which answers nil, and a reason that has something in it.
    let activity = unsafe { FROM_OPTIONS(process, begin, FOR_THE_USER, why) };
    // SAFETY: an object in the caller's pool, or nil.
    unsafe { Held::keep(activity) }
}
