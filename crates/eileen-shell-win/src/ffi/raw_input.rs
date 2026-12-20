//! Raw Input for the shell thread: whether a mouse button edge came from a device.
//!
//! Check 25 holds this module to that one flag. It reads no key, keeps nothing between
//! calls, and never looks at the pointer's position or which button moved.

use std::ptr;

use eileen_platform::PlatformError;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTDEVICE_FLAGS, RAWINPUTHEADER,
    RID_INPUT, RIDEV_INPUTSINK, RIDEV_REMOVE, RIM_TYPEMOUSE, RegisterRawInputDevices,
};

use super::window::WindowRef;
use crate::click::is_button_edge;

/// The HID usage page and usage of a mouse.
const GENERIC_DESKTOP: u16 = 0x01;
const MOUSE: u16 = 0x02;

fn size_of_u32<T>() -> u32 {
    u32::try_from(size_of::<T>()).unwrap_or(u32::MAX)
}

fn register(flags: RAWINPUTDEVICE_FLAGS, target: HWND) -> Result<(), PlatformError> {
    let device = RAWINPUTDEVICE {
        usUsagePage: GENERIC_DESKTOP,
        usUsage: MOUSE,
        dwFlags: flags,
        hwndTarget: target,
    };
    // SAFETY: the slice holds one RAWINPUTDEVICE that lives across the call, and the size is
    // that struct's.
    unsafe { RegisterRawInputDevices(&[device], size_of_u32::<RAWINPUTDEVICE>()) }.map_err(|e| {
        PlatformError::Os { call: "RegisterRawInputDevices", code: i64::from(e.code().0) }
    })
}

/// Sends every mouse's Raw Input to `window`, also while another app has the focus. A
/// process has one target per kind of device, so this replaces an earlier one.
pub(crate) fn watch_mouse(window: WindowRef) -> Result<(), PlatformError> {
    register(RIDEV_INPUTSINK, window.hwnd())
}

/// Ends [`watch_mouse`].
pub(crate) fn unwatch_mouse() {
    // Removing a registration takes no target window. A failure means there was none.
    let _removed = register(RIDEV_REMOVE, HWND(ptr::null_mut()));
}

/// For the `WM_INPUT` message whose `lparam` this is: `None` unless it is a mouse button
/// going down or up, and then whether a device made it. Injected input names no device.
pub(crate) fn read_button(lparam: LPARAM) -> Option<bool> {
    let handle = HRAWINPUT(ptr::with_exposed_provenance_mut(lparam.0.cast_unsigned()));
    let mut input = RAWINPUT::default();
    let mut size = size_of_u32::<RAWINPUT>();
    // SAFETY: `input` is a writable RAWINPUT and `size` its size, so the call cannot write
    // past it; a larger input (a HID report) fails instead. The handle is the one Windows
    // sent with WM_INPUT, valid while that message is handled.
    let copied = unsafe {
        GetRawInputData(
            handle,
            RID_INPUT,
            Some((&raw mut input).cast()),
            &raw mut size,
            size_of_u32::<RAWINPUTHEADER>(),
        )
    };
    if copied == u32::MAX || input.header.dwType != RIM_TYPEMOUSE.0 {
        return None;
    }
    // SAFETY: the header says the input is a mouse's, so `mouse` is the union's live member.
    let mouse = unsafe { input.data.mouse };
    // SAFETY: both members of this union are plain integers over the same four bytes, so
    // reading the whole word is always valid; its low half holds the button flags.
    let buttons = unsafe { mouse.Anonymous.ulButtons };
    let flags = u16::try_from(buttons & 0xFFFF).unwrap_or(0);
    is_button_edge(flags).then(|| !input.header.hDevice.0.is_null())
}
