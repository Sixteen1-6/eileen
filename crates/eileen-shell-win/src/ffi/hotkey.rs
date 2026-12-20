//! Global hotkeys for the shell thread: `RegisterHotKey` on its hidden window. Windows posts
//! `WM_HOTKEY` there for each press, whoever pressed the keys.

use eileen_platform::PlatformError;
use eileen_platform::chord::{Chord, Modifiers};
use windows::Win32::Foundation::ERROR_HOTKEY_ALREADY_REGISTERED;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey,
};
use windows::core::HRESULT;

use super::window::WindowRef;

/// `chord` as `RegisterHotKey` takes it: the modifiers, with holding the chord down counted as
/// one press, and the key's code.
pub(crate) fn as_windows_has_it(chord: Chord) -> (HOT_KEY_MODIFIERS, u32) {
    let flags = [
        (Modifiers::CTRL, MOD_CONTROL),
        (Modifiers::ALT, MOD_ALT),
        (Modifiers::SHIFT, MOD_SHIFT),
        (Modifiers::WIN, MOD_WIN),
    ];
    let held = flags
        .into_iter()
        .filter(|(modifier, _)| chord.modifiers().contains(*modifier))
        .fold(MOD_NOREPEAT, |all, (_, flag)| all | flag);
    (held, u32::from(chord.key().0))
}

/// Registers `chord` under `os_id` for the calling thread's own `window`.
pub(crate) fn register(window: WindowRef, os_id: i32, chord: Chord) -> Result<(), PlatformError> {
    let (held, key) = as_windows_has_it(chord);
    // SAFETY: RegisterHotKey checks the window, which belongs to this thread, and takes no
    // pointer.
    unsafe { RegisterHotKey(Some(window.hwnd()), os_id, held, key) }.map_err(|error| {
        if error.code() == HRESULT::from_win32(ERROR_HOTKEY_ALREADY_REGISTERED.0) {
            PlatformError::Refused { what: "the hotkey", reason: "another app has this chord" }
        } else {
            PlatformError::Os { call: "RegisterHotKey", code: i64::from(error.code().0) }
        }
    })
}

/// Gives the chord registered under `os_id` back.
pub(crate) fn unregister(window: WindowRef, os_id: i32) {
    // SAFETY: UnregisterHotKey checks the window and the id; failing means none was registered.
    let _given_back = unsafe { UnregisterHotKey(Some(window.hwnd()), os_id) };
}
