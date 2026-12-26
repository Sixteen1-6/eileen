//! The displays, as `AppKit` describes them.

use std::ptr;
use std::time::Duration;

use eileen_platform::PlatformError;

use super::cf::{Owned, Ref, Value};
use super::first_thread;
use super::objc::{Object, Pool, class, messages, method};
use super::window_server::Frame;

messages! {
    GIVES: fn() -> Object;
    GIVES_AREA: fn() -> Frame;
}

/// How long the first thread has for an answer.
const PATIENCE: Duration = Duration::from_millis(500);

/// A display. Its places are in points from the lower left corner of the first one, with y upwards.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Display {
    /// Its `CGDirectDisplayID`.
    pub(crate) number: u32,
    /// What macOS knows it by wherever it is plugged in, if it has such a thing.
    pub(crate) uuid: Option<String>,
    /// What System Settings calls it.
    pub(crate) name: String,
    pub(crate) whole: Frame,
    /// What the menu bar and the Dock leave of it.
    pub(crate) free: Frame,
}

// ColorSync/ColorSyncDevice.h, which ApplicationServices brings with it.
#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGDisplayCreateUUIDFromDisplayID(display: u32) -> Ref;
}

// CoreGraphics/CGDirectDisplay.h.
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGGetActiveDisplayList(room: u32, displays: *mut u32, count: *mut u32) -> i32;
    fn CGDisplayBounds(display: u32) -> Frame;
}

// CoreFoundation/CFUUID.h.
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFUUIDCreateString(allocator: Ref, uuid: Ref) -> Ref;
}

/// The displays, the one with the menu bar first. Those that show the same are one.
pub(crate) fn displays() -> Result<Vec<Display>, PlatformError> {
    let displays = first_thread::ask("NSScreen", PATIENCE, on_first_thread)?;
    // A Mac with no display at all still has one that nobody sees.
    if displays.is_empty() {
        return Err(PlatformError::Unavailable { what: "the list of screens" });
    }
    Ok(displays)
}

/// Where the displays are, in points from the upper left corner of the one with the menu bar, for any
/// thread.
pub(crate) fn places() -> Result<Vec<Frame>, PlatformError> {
    // No Mac takes as many.
    let mut displays = [0; 32];
    let room = u32::try_from(displays.len()).unwrap_or_default();
    let mut count = 0;
    // SAFETY: room for as many numbers as it says, and for how many there are.
    let error = unsafe { CGGetActiveDisplayList(room, displays.as_mut_ptr(), &raw mut count) };
    if error != 0 {
        return Err(PlatformError::Os { call: "CGGetActiveDisplayList", code: error.into() });
    }
    let count = usize::try_from(count).unwrap_or(displays.len());
    // SAFETY: a display's number, which may have been unplugged since.
    let place = |display| unsafe { CGDisplayBounds(display) };
    Ok(displays.into_iter().take(count).map(place).collect())
}

fn on_first_thread() -> Vec<Display> {
    let pool = Pool::new();
    // SAFETY: `NSScreen` has this method, and this is the first thread.
    let ask = |class| unsafe { GIVES(class, method(c"screens")) };
    let Some(screens) = class(c"NSScreen").map(ask) else { return Vec::new() };
    // SAFETY: an `NSArray` that the pool has.
    let screens = unsafe { Value::kept_by(screens, &pool) };
    screens.into_iter().flat_map(Value::items).filter_map(|screen| display(screen, &pool)).collect()
}

/// A display, or `None` when the system does not say which one it is.
fn display(screen: Value<'_>, pool: &Pool) -> Option<Display> {
    let screen = screen.as_ptr().cast_mut();
    let of = |name| {
        // SAFETY: an `NSScreen`, on the first thread, and a method of its that gives an object.
        let object = unsafe { GIVES(screen, method(name)) };
        // SAFETY: an object that the screen or the pool has, or nil.
        unsafe { Value::kept_by(object, pool) }
    };
    // SAFETY: as above, and a method that gives a rectangle.
    let area = |name| unsafe { GIVES_AREA(screen, method(name)) };
    let number = of(c"deviceDescription")?.get("NSScreenNumber")?.integer()?;
    let number = u32::try_from(number).ok()?;
    Some(Display {
        number,
        uuid: uuid(number),
        name: of(c"localizedName").and_then(Value::text).unwrap_or_default(),
        whole: area(c"frame"),
        free: area(c"visibleFrame"),
    })
}

fn uuid(display: u32) -> Option<String> {
    // SAFETY: any number, for which there need not be a display. The answer is the caller's.
    let uuid = Owned::new(unsafe { CGDisplayCreateUUIDFromDisplayID(display) })?;
    // SAFETY: a UUID. The text is the caller's.
    let text = Owned::new(unsafe { CFUUIDCreateString(ptr::null(), uuid.value().as_ptr()) })?;
    text.value().text()
}
