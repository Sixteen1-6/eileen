//! What the window server tells every program, with no permission of the user: the windows on the
//! screen, front to back, and which process is in front.

use std::collections::BTreeSet;
use std::ffi::{CStr, c_char, c_void};
use std::{mem, ptr};

use eileen_platform::PlatformError;

use super::cf::{Owned, Ref, Value, array, integer};

/// A place on the screen, in points from the upper left corner of the display with the menu bar: a
/// `CGRect`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Frame {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) w: f64,
    pub(crate) h: f64,
}

/// A window as the window server describes it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Described {
    /// Its `CGWindowID`.
    pub(crate) number: u32,
    pub(crate) pid: u32,
    /// What the window server calls its process, or nothing: macOS 26 says so only to a process that
    /// may record the screen.
    pub(crate) owner: String,
    /// Its level: every window of a higher one is in front of it.
    pub(crate) level: i64,
    /// How much of it shows, from 0 to 1.
    pub(crate) alpha: f64,
    pub(crate) frame: Frame,
    pub(crate) is_on_screen: bool,
}

// CoreGraphics/CGWindow.h and CGGeometry.h.
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWindowListCopyWindowInfo(which: u32, from: u32) -> Ref;
    fn CGRectMakeWithDictionaryRepresentation(place: Ref, frame: *mut Frame) -> u8;
}

// ApplicationServices has the functions that this module looks up.
#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {}

// dlfcn.h, in libSystem, which every process links.
unsafe extern "C" {
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// Every window on the screen, front to back, whatever it is for. What the user minimized, hid or
/// has on another desktop is not on the screen.
pub(crate) fn on_screen() -> Result<Vec<Described>, PlatformError> {
    /// `kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements`.
    const ON_SCREEN: u32 = 1 | 1 << 4;
    described(ON_SCREEN)
}

/// Every window that there is, in no order that means something.
pub(crate) fn everywhere() -> Result<Vec<Described>, PlatformError> {
    /// `kCGWindowListOptionAll | kCGWindowListExcludeDesktopElements`.
    const ALL: u32 = 1 << 4;
    described(ALL)
}

fn described(which: u32) -> Result<Vec<Described>, PlatformError> {
    // SAFETY: flags of the header's, and no window to start from. The list is the caller's.
    let list = Owned::new(unsafe { CGWindowListCopyWindowInfo(which, 0) });
    // A process that has no way to the screen, such as one over SSH, gets no list.
    let list = list.ok_or(PlatformError::Unavailable { what: "the window server" })?;
    Ok(list.value().items().filter_map(description).collect())
}

/// One entry of the list, or `None` when it lacks something that the header promises.
fn description(entry: Value<'_>) -> Option<Described> {
    let id = |name| u32::try_from(entry.get(name)?.integer()?).ok();
    let mut frame = Frame::default();
    let place = entry.get("kCGWindowBounds")?;
    // SAFETY: an object, of which it takes only a dictionary, and room for a rectangle.
    let is_place =
        unsafe { CGRectMakeWithDictionaryRepresentation(place.as_ptr(), &raw mut frame) };
    if is_place == 0 {
        return None;
    }
    Some(Described {
        number: id("kCGWindowNumber")?,
        pid: id("kCGWindowOwnerPID")?,
        owner: entry.get("kCGWindowOwnerName").and_then(Value::text).unwrap_or_default(),
        level: entry.get("kCGWindowLayer")?.integer()?,
        alpha: entry.get("kCGWindowAlpha")?.number()?,
        frame,
        is_on_screen: entry.get("kCGWindowIsOnscreen").and_then(Value::flag).unwrap_or_default(),
    })
}

/// `ProcessSerialNumber`.
#[repr(C)]
#[derive(Default)]
struct SerialNumber {
    high: u32,
    low: u32,
}

/// The process in front, or `None` while there is none, for a moment when an app ends.
///
/// `NSWorkspace` tells the same, but only as of the last time that this process ran its main loop.
/// `GetFrontProcess` asks. Apple has had it deprecated since macOS 10.9, so it is looked up, and a
/// macOS without it gives an error.
pub(crate) fn front_process() -> Result<Option<u32>, PlatformError> {
    type Front = unsafe extern "C" fn(*mut SerialNumber) -> i16;
    type Pid = unsafe extern "C" fn(*const SerialNumber, *mut i32) -> i32;
    let missing = PlatformError::Unavailable { what: "which app is in front" };
    // SAFETY: null, or this function of HIServices/Processes.h, whose type this is.
    let front = unsafe { mem::transmute::<*mut c_void, Option<Front>>(found(c"GetFrontProcess")) };
    // SAFETY: as above.
    let pid_of = unsafe { mem::transmute::<*mut c_void, Option<Pid>>(found(c"GetProcessPID")) };
    let (front, pid_of) = front.zip(pid_of).ok_or(missing)?;
    let mut process = SerialNumber::default();
    // SAFETY: room for a serial number.
    let error = unsafe { front(&raw mut process) };
    if !is_there("GetFrontProcess", error.into())? {
        return Ok(None);
    }
    let mut pid = 0;
    // SAFETY: a serial number, and room for a process id.
    let error = unsafe { pid_of(&raw const process, &raw mut pid) };
    Ok(if is_there("GetProcessPID", error)? { u32::try_from(pid).ok() } else { None })
}

/// Which of these windows are on a desktop of the user's, in sight or not. One that its app keeps for later
/// is on none.
///
/// macOS has no public function for it. This one is on macOS 15, 26 and 27. For several windows it answers
/// with the desktops of them all together, so it is asked about one at a time. It is looked up, and a
/// macOS without it gives an error.
pub(crate) fn on_a_desktop(
    windows: impl Iterator<Item = u32>,
) -> Result<BTreeSet<u32>, PlatformError> {
    type Connection = unsafe extern "C" fn() -> i32;
    type Desktops = unsafe extern "C" fn(i32, i32, Ref) -> Ref;
    /// All desktops: the one in sight, others, and those of an app in full-screen mode.
    const ALL: i32 = 7;
    let missing = PlatformError::Unavailable { what: "which desktop a window is on" };
    let connection = found(c"CGSMainConnectionID");
    // SAFETY: null, or this function of the window server's, whose type this is.
    let connection = unsafe { mem::transmute::<*mut c_void, Option<Connection>>(connection) };
    let desktops = found(c"CGSCopySpacesForWindows");
    // SAFETY: as above.
    let desktops = unsafe { mem::transmute::<*mut c_void, Option<Desktops>>(desktops) };
    let (connection, desktops) = connection.zip(desktops).ok_or(missing)?;
    // SAFETY: it takes nothing.
    let connection = unsafe { connection() };
    let is_on_one = |window: &u32| {
        let window = integer((*window).into()).and_then(|window| array(&[window]));
        let desktops = window.and_then(|window| {
            // SAFETY: this process's connection and an array of one number. The answer is the caller's.
            Owned::new(unsafe { desktops(connection, ALL, window.value().as_ptr()) })
        });
        desktops.is_some_and(|desktops| desktops.value().items().next().is_some())
    };
    Ok(windows.filter(is_on_one).collect())
}

/// Whether somebody takes a film of the screen or of a window, for a recording or for a call that shares
/// it. A single picture does not count.
///
/// macOS has no public function for it. This one is on macOS 15, 26 and 27. It is looked up, and a macOS
/// without it gives an error.
pub(crate) fn is_filmed() -> Result<bool, PlatformError> {
    type Watched = unsafe extern "C" fn() -> u8;
    let missing = PlatformError::Unavailable { what: "whether the screen is being filmed" };
    let watched = found(c"CGSIsScreenWatcherPresent");
    // SAFETY: null, or this function of the window server's, whose type this is.
    let watched = unsafe { mem::transmute::<*mut c_void, Option<Watched>>(watched) };
    // SAFETY: it takes nothing.
    Ok(unsafe { watched.ok_or(missing)?() } != 0)
}

/// Asks the system to bring an app to the front, out of being hidden too, and with the window of it that
/// is above the others alone. Whether it came is another question.
///
/// `NSRunningApplication` asks for the same. On another thread than the first it waits a second for its
/// answer, unless the first one takes events. These functions do not wait, and are as old and as
/// deprecated as `GetFrontProcess`.
pub(crate) fn bring_forward(pid: u32) -> Result<(), PlatformError> {
    type Find = unsafe extern "C" fn(i32, *mut SerialNumber) -> i32;
    type Bring = unsafe extern "C" fn(*const SerialNumber, u32) -> i32;
    /// `kSetFrontProcessFrontWindowOnly`.
    const ONE_WINDOW: u32 = 1;
    let missing = PlatformError::Unavailable { what: "bringing an app to the front" };
    // SAFETY: null, or this function of HIServices/Processes.h, whose type this is.
    let find = unsafe { mem::transmute::<*mut c_void, Option<Find>>(found(c"GetProcessForPID")) };
    let bring = found(c"SetFrontProcessWithOptions");
    // SAFETY: as above.
    let bring = unsafe { mem::transmute::<*mut c_void, Option<Bring>>(bring) };
    let (find, bring) = find.zip(bring).ok_or(missing)?;
    let Ok(pid) = i32::try_from(pid) else { return Ok(()) };
    let mut process = SerialNumber::default();
    // SAFETY: a process id, for which there need not be a process, and room for a serial number.
    let error = unsafe { find(pid, &raw mut process) };
    if is_there("GetProcessForPID", error)? {
        // SAFETY: a serial number, and an option of the header's.
        let error = unsafe { bring(&raw const process, ONE_WINDOW) };
        is_there("SetFrontProcessWithOptions", error)?;
    }
    Ok(())
}

/// A function that some library of this process has, or null.
pub(super) fn found(name: &CStr) -> *mut c_void {
    /// `RTLD_DEFAULT`, which is -2.
    const ANY: *mut c_void = ptr::without_provenance_mut(usize::MAX - 1);
    // SAFETY: a handle of the header's, and a C string.
    unsafe { dlsym(ANY, name.as_ptr()) }
}

/// Whether there is a process in front, as an answer of the process manager's says.
fn is_there(call: &'static str, error: i32) -> Result<bool, PlatformError> {
    /// `procNotFound`.
    const NONE: i32 = -600;
    match error {
        0 => Ok(true),
        NONE => Ok(false),
        code => Err(PlatformError::Os { call, code: code.into() }),
    }
}
