//! What the user does with the keyboard and the pointing devices, as macOS counts it for the hardware.

/// `kCGEventSourceStateHIDSystemState`: what came from the hardware. A program that takes the user's
/// place there counts too, and one that sends its events to an app or to the session does not.
const HARDWARE: i32 = 1;

// CoreGraphics/CGEventSource.h.
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceSecondsSinceLastEventType(state: i32, kind: u32) -> f64;
    fn CGEventSourceButtonState(state: i32, button: u32) -> u8;
    fn CGEventSourceFlagsState(state: i32) -> u64;
}

/// How many seconds ago the user last pressed, moved or touched something.
pub(crate) fn seconds_since_input() -> f64 {
    /// `kCGAnyInputEventType`.
    const ANY: u32 = u32::MAX;
    // SAFETY: a state and a kind of the headers'.
    unsafe { CGEventSourceSecondsSinceLastEventType(HARDWARE, ANY) }
}

/// How many seconds ago the user last pressed a key or a mouse button.
pub(crate) fn seconds_since_press() -> f64 {
    /// `kCGEventKeyDown`, `...LeftMouseDown`, `...RightMouseDown` and `...OtherMouseDown`.
    const PRESSES: [u32; 4] = [10, 1, 3, 25];
    // SAFETY: a state and a kind of the headers'.
    let since = |kind| unsafe { CGEventSourceSecondsSinceLastEventType(HARDWARE, kind) };
    PRESSES.into_iter().map(since).fold(f64::INFINITY, f64::min)
}

/// Whether the user holds a mouse button, or a key that changes what the others do. To hold one makes no
/// event: it is a drag that has come to rest, or the list of apps that Command and Tab show.
pub(crate) fn holds_something() -> bool {
    /// The three buttons that have a name of their own: left, right and middle.
    const BUTTONS: [u32; 3] = [0, 1, 2];
    /// `kCGEventFlagMaskShift`, `...Control`, `...Alternate` and `...Command`. Caps Lock stays on by
    /// itself.
    const KEYS: u64 = 1 << 17 | 1 << 18 | 1 << 19 | 1 << 20;
    // SAFETY: a state and a button of the headers'.
    let is_down = |button| unsafe { CGEventSourceButtonState(HARDWARE, button) } != 0;
    // SAFETY: a state of the header's.
    let flags = unsafe { CGEventSourceFlagsState(HARDWARE) };
    flags & KEYS != 0 || BUTTONS.into_iter().any(is_down)
}
