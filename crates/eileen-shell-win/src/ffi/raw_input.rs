//! Raw Input for the shell thread: whether a mouse button edge, or an edge of one of the
//! registered hotkey's modifiers, came from a device.
//!
//! Check 25 holds this module to that. A key's code is compared with the chord's modifiers in
//! [`read`] and goes no further: any other key is dropped there. The module keeps nothing
//! between calls, and never looks at the pointer's position or which button moved.

use std::ptr;

use eileen_platform::PlatformError;
use eileen_platform::chord::Chord;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTDEVICE_FLAGS, RAWINPUTHEADER,
    RID_INPUT, RIDEV_INPUTSINK, RIDEV_REMOVE, RIM_TYPEKEYBOARD, RIM_TYPEMOUSE,
    RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::RI_KEY_BREAK;

use super::window::WindowRef;
use crate::click::is_button_edge;
use crate::hotkey::modifier_of;

/// The HID usage page of mice and keyboards, and the usage of each.
const GENERIC_DESKTOP: u16 = 0x01;
const MOUSE: u16 = 0x02;
const KEYBOARD: u16 = 0x06;

/// What one Raw Input message was, as far as the shell thread may know it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Edge {
    pub(crate) what: What,
    /// Whether a device made it. Injected input names no device.
    pub(crate) from_device: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum What {
    /// A mouse button went down or up.
    Button,
    /// A modifier of the registered chord, by its place in the list of four, went down or up.
    Modifier { place: usize, down: bool },
}

fn size_of_u32<T>() -> u32 {
    u32::try_from(size_of::<T>()).unwrap_or(u32::MAX)
}

fn register(usage: u16, flags: RAWINPUTDEVICE_FLAGS, target: HWND) -> Result<(), PlatformError> {
    let device = RAWINPUTDEVICE {
        usUsagePage: GENERIC_DESKTOP,
        usUsage: usage,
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
    register(MOUSE, RIDEV_INPUTSINK, window.hwnd())
}

/// Sends every keyboard's Raw Input to `window` likewise, for the registered hotkey.
pub(crate) fn watch_keyboard(window: WindowRef) -> Result<(), PlatformError> {
    register(KEYBOARD, RIDEV_INPUTSINK, window.hwnd())
}

/// Ends [`watch_mouse`].
pub(crate) fn unwatch_mouse() {
    // Removing a registration takes no target window. A failure means there was none.
    let _removed = register(MOUSE, RIDEV_REMOVE, HWND(ptr::null_mut()));
}

/// Ends [`watch_keyboard`].
pub(crate) fn unwatch_keyboard() {
    let _removed = register(KEYBOARD, RIDEV_REMOVE, HWND(ptr::null_mut()));
}

/// For the `WM_INPUT` message whose `lparam` this is: `None` unless it is a mouse button or a
/// modifier of `chord` going down or up.
pub(crate) fn read(lparam: LPARAM, chord: Option<Chord>) -> Option<Edge> {
    let handle = HRAWINPUT(ptr::with_exposed_provenance_mut(lparam.0.cast_unsigned()));
    let mut input = RAWINPUT::default();
    let mut size = size_of_u32::<RAWINPUT>();
    // SAFETY: `input` is a writable RAWINPUT and `size` its size, so the call cannot write
    // past it; a larger input (a HID report) fails instead. The handle is the WM_INPUT
    // message's; any program can post one, so the call checks it and fails on one that is not
    // this process's live input.
    let copied = unsafe {
        GetRawInputData(
            handle,
            RID_INPUT,
            Some((&raw mut input).cast()),
            &raw mut size,
            size_of_u32::<RAWINPUTHEADER>(),
        )
    };
    if copied == u32::MAX {
        return None;
    }
    let what = if input.header.dwType == RIM_TYPEMOUSE.0 {
        // SAFETY: the header says the input is a mouse's, so `mouse` is the union's live member.
        let mouse = unsafe { input.data.mouse };
        // SAFETY: both members of this union are plain integers over the same four bytes, so
        // reading the whole word is always valid; its low half holds the button flags.
        let buttons = unsafe { mouse.Anonymous.ulButtons };
        let flags = u16::try_from(buttons & 0xFFFF).unwrap_or(0);
        is_button_edge(flags).then_some(What::Button)?
    } else if input.header.dwType == RIM_TYPEKEYBOARD.0 {
        // SAFETY: the header says the input is a keyboard's, so `keyboard` is the live member.
        let key = unsafe { input.data.keyboard };
        let place = modifier_of(chord?, key.VKey)?;
        What::Modifier { place, down: u32::from(key.Flags) & RI_KEY_BREAK == 0 }
    } else {
        return None;
    };
    let from_device = !input.header.hDevice.0.is_null();
    #[cfg(test)]
    let from_device = from_device || super::window::outsider::counts_as_a_device();
    Some(Edge { what, from_device })
}
