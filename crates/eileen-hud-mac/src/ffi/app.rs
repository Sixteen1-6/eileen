//! `AppKit`'s side of the process: the application, the display, and the events it waits for.

use std::ffi::c_char;
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use eileen_platform::PlatformError;
use eileen_platform::hud::HudWaker;

use super::canvas::Area;
use super::cf::{Owned, Ref};
use super::front::{Spaces, hides_the_menu_bar};
use super::news::listen;
use super::objc::{Held, Object, Pool, class, messages, method};

/// `NSPoint`.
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
    GIVES_POINT: fn() -> Point;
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

// Its classes are found by name, and `news` has what it declares.
#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

// CoreFoundation/CFRunLoop.h, linked by `cf`: Foundation's `NSDefaultRunLoopMode` is this one.
unsafe extern "C" {
    static kCFRunLoopDefaultMode: Ref;
}

// CoreGraphics/CGSession.h, linked by `canvas`.
unsafe extern "C" {
    fn CGSessionCopyCurrentDictionary() -> Ref;
}

// pthread.h, in libSystem, which every process links.
unsafe extern "C" {
    fn pthread_main_np() -> i32;
}

/// `NSEventTypeLeftMouseDown`, `NSEventTypeLeftMouseUp` and `NSEventTypeLeftMouseDragged`.
const MAIN_BUTTON: [isize; 3] = [1, 2, 6];
/// `NSEventTypeApplicationDefined`, for the event that ends a wait.
const OURS: usize = 15;
/// What tells it from one that another part of the process posted.
const WAKES: i16 = 0x45;

/// Whether an event that ends a wait is on its way. There is one at a time, however often a thread
/// wakes the HUD before it looks.
static WOKEN: AtomicBool = AtomicBool::new(false);

/// This process as one with windows that never comes to the front, and has neither an icon in the
/// Dock nor menus.
pub(crate) struct App {
    /// The `NSApplication`, which lives as long as the process.
    shared: Object,
    spaces: Spaces,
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
        /// Where, in points from the window's lower left corner.
        at: (f64, f64),
        /// How long ago.
        age: Duration,
    },
    /// A waker was called, or the system told of a change that the HUD is to look at.
    Woken,
    /// Something that is the system's own.
    Other,
}

/// When a wait is over, an `NSDate`.
pub(crate) struct Until(Held);

impl App {
    /// The app that this process is, on its first thread, which alone may have windows.
    pub(crate) fn start() -> Result<Self, PlatformError> {
        /// `NSApplicationActivationPolicyProhibited`. An app that may come to the front does, now and
        /// then, when its first window shows, and the user then types into nothing.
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
        // TRIAL
        let policy = if std::env::var("EILEEN_HUD_TRIAL").as_deref() == Ok("accessory") {
            1
        } else {
            PROHIBITED
        };
        // SAFETY: the app, which takes a policy and answers whether it has it now.
        let _set = unsafe { SETS_INTEGER(app, method(c"setActivationPolicy:"), policy) };
        // SAFETY: the app, which has no loop of its own that would do this.
        unsafe { DOES(app, method(c"finishLaunching")) };
        listen(app).ok_or_else(|| missing.clone())?;
        Ok(Self { shared: app, spaces: Spaces::new().ok_or(missing)?, _activity: activity() })
    }

    /// Whether the app in front hides the menu bar, as a slide show or a game does.
    pub(crate) fn hides_the_menu_bar(&self) -> bool {
        hides_the_menu_bar(self.shared)
    }

    /// Whether an app in full-screen mode has the space that shows.
    pub(crate) fn full_screen(&self) -> bool {
        self.spaces.full_screen()
    }

    /// Waits for the next event until the time is up, which gives `None`.
    pub(crate) fn next(&self, until: &Until) -> Option<Event> {
        let _pool = Pool::new();
        let next = method(c"nextEventMatchingMask:untilDate:inMode:dequeue:");
        // SAFETY: a constant that the framework sets as it loads.
        let mode = unsafe { kCFRunLoopDefaultMode };
        // SAFETY: the app, which takes a mask of every event, a date, a mode and a `BOOL` that takes
        // the event off the queue.
        let event = unsafe { NEXT(self.shared, next, usize::MAX, until.0.as_ptr(), mode, 1) };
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
            return Some(pressed(event));
        }
        // The windows have nothing to do for the button, and a press that reached one could make it
        // the window that has the keyboard.
        if !MAIN_BUTTON.contains(&kind) {
            // SAFETY: the app and an event of its own.
            unsafe { TAKES(self.shared, method(c"sendEvent:"), event) };
        }
        Some(Event::Other)
    }
}

impl Until {
    /// This long from now, or never.
    pub(crate) fn after(timeout: Option<Duration>) -> Option<Self> {
        let _pool = Pool::new();
        let dates = class(c"NSDate")?;
        let date = match timeout {
            Some(timeout) => {
                let make = method(c"dateWithTimeIntervalSinceNow:");
                // SAFETY: `NSDate` has this method, which takes seconds.
                unsafe { FROM_NUMBER(dates, make, timeout.as_secs_f64()) }
            }
            // SAFETY: `NSDate` has this method.
            None => unsafe { GIVES(dates, method(c"distantFuture")) },
        };
        // SAFETY: a date in the pool, or nil.
        unsafe { Held::keep(date) }.map(Self)
    }

    /// Whether the time has come.
    pub(crate) fn is_over(&self) -> bool {
        self.seconds_left() <= 0.0
    }

    /// The one that comes first.
    pub(crate) fn or_sooner<'a>(&'a self, other: &'a Self) -> &'a Self {
        if other.seconds_left() < self.seconds_left() { other } else { self }
    }

    fn seconds_left(&self) -> f64 {
        // SAFETY: an `NSDate`.
        unsafe { GIVES_NUMBER(self.0.as_ptr(), method(c"timeIntervalSinceNow")) }
    }
}

/// Where and when the main button went down.
fn pressed(event: Object) -> Event {
    fields(event);
    // SAFETY: an `NSEvent` of the mouse, as in the calls below.
    let window = unsafe { GIVES_INTEGER(event, method(c"windowNumber")) };
    // SAFETY: as above.
    let Point { x, y } = unsafe { GIVES_POINT(event, method(c"locationInWindow")) };
    // SAFETY: as above.
    let then = unsafe { GIVES_NUMBER(event, method(c"timestamp")) };
    let age = uptime().map_or(0.0, |now| now - then).max(0.0);
    Event::Down { window, at: (x, y), age: Duration::try_from_secs_f64(age).unwrap_or_default() }
}

/// The seconds since the system started, as events count them.
fn uptime() -> Option<f64> {
    // SAFETY: `NSProcessInfo` has this method, which gives the one object of this process.
    let process = unsafe { GIVES(class(c"NSProcessInfo")?, method(c"processInfo")) };
    // SAFETY: an `NSProcessInfo`, or nil, which answers 0.
    Some(unsafe { GIVES_NUMBER(process, method(c"systemUptime")) })
}

/// How far apart the two clicks of a double click may be.
pub(crate) fn double_click() -> Option<Duration> {
    // SAFETY: `NSEvent` has this method, which gives seconds.
    let seconds = unsafe { GIVES_NUMBER(class(c"NSEvent")?, method(c"doubleClickInterval")) };
    Duration::try_from_secs_f64(seconds).ok()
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

// TRIAL: every field of the event that is not zero, what counts the presses, and the device that the
// event names.
#[expect(clippy::print_stderr, reason = "a trial")]
fn fields(event: Object) {
    type Copies = unsafe extern "C" fn(Object) -> Ref;
    type Sender = unsafe extern "C" fn(Ref) -> u64;
    unsafe extern "C" {
        fn CGEventGetIntegerValueField(event: Object, field: u32) -> i64;
        fn CGEventSourceCounterForEventType(state: i32, kind: u32) -> u32;
        fn CGEventSourceSecondsSinceLastEventType(state: i32, kind: u32) -> f64;
    }
    for state in [1, 0] {
        // SAFETY: a state and a type of the header's, as below.
        let count = unsafe { CGEventSourceCounterForEventType(state, 1) };
        // SAFETY: as above.
        let ago = unsafe { CGEventSourceSecondsSinceLastEventType(state, 1) };
        eprintln!("state {state} counts {count} presses, the last {ago} s ago");
    }
    // SAFETY: an `NSEvent` of the mouse.
    let event = unsafe { GIVES(event, method(c"CGEvent")) };
    if event.is_null() {
        eprintln!("no CGEvent");
        return;
    }
    let value = |field: u32| {
        // SAFETY: a `CGEvent` and the number of a field.
        (field, unsafe { CGEventGetIntegerValueField(event, field) })
    };
    let fields: Vec<_> = (0..256).map(value).filter(|(_, value)| *value != 0).collect();
    eprintln!("{fields:?}");
    let [copies, sender] =
        [c"CGEventCopyIOHIDEvent", c"IOHIDEventGetSenderID"].map(super::panel::function);
    // SAFETY: null, or the function of this name, whose type is the one other projects declare.
    let copies = unsafe { std::mem::transmute::<Object, Option<Copies>>(copies) };
    // SAFETY: as above.
    let sender = unsafe { std::mem::transmute::<Object, Option<Sender>>(sender) };
    let (Some(copies), Some(sender)) = (copies, sender) else {
        eprintln!("no functions: {} {}", copies.is_some(), sender.is_some());
        return;
    };
    // SAFETY: a `CGEvent`.
    let Some(device) = Owned::new(unsafe { copies(event) }) else {
        eprintln!("no HID event");
        return;
    };
    // SAFETY: a HID event.
    let id = unsafe { sender(device.as_ptr()) };
    eprintln!("sender {id:#x}: {}", ancestry(id));
}

/// TRIAL: the classes of a registry entry and of what it hangs from.
fn ancestry(id: u64) -> String {
    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IORegistryEntryIDMatching(id: u64) -> Object;
        fn IOServiceGetMatchingService(port: u32, matching: Object) -> u32;
        fn IORegistryEntryGetParentEntry(entry: u32, plane: *const c_char, up: *mut u32) -> i32;
        fn IOObjectGetClass(object: u32, name: *mut c_char) -> i32;
        fn IORegistryEntryGetName(entry: u32, name: *mut c_char) -> i32;
    }
    // SAFETY: a number, for which it gives a dictionary.
    let matching = unsafe { IORegistryEntryIDMatching(id) };
    // SAFETY: the default port, and a dictionary, whose reference it takes over.
    let mut entry = unsafe { IOServiceGetMatchingService(0, matching) };
    let mut classes = Vec::new();
    while entry != 0 && classes.len() < 12 {
        let (mut class, mut name) = ([0; 128], [0; 128]);
        // SAFETY: an entry, and room for an `io_name_t`, which ends with a zero.
        let _class = unsafe { IOObjectGetClass(entry, class.as_mut_ptr()) };
        // SAFETY: as above.
        let _name = unsafe { IORegistryEntryGetName(entry, name.as_mut_ptr()) };
        let text = |text: [c_char; 128]| {
            let bytes = text.into_iter().take_while(|byte| *byte != 0);
            String::from_utf8_lossy(&bytes.map(i8::cast_unsigned).collect::<Vec<_>>()).into_owned()
        };
        classes.push(format!("{} {}", text(class), text(name)));
        let mut up = 0;
        // SAFETY: an entry, the name of a plane, and room for an entry.
        let error =
            unsafe { IORegistryEntryGetParentEntry(entry, c"IOService".as_ptr(), &raw mut up) };
        entry = if error == 0 { up } else { 0 };
    }
    classes.join(" < ")
}
