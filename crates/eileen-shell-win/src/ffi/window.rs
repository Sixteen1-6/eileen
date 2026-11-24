//! The shell thread's hidden window and message loop.
//!
//! The window is message-only: it is never shown, takes no broadcasts, and exists to receive
//! Raw Input and the notes other threads post to the shell thread. Its procedure hands what
//! it sees to [`crate::tray::on_seen`], on whichever loop dispatches it, the thread's own or a
//! menu's modal one.

use std::ffi::c_void;
use std::ptr;

use eileen_platform::PlatformError;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EndMenu, GetMessageTime,
    GetMessageW, HWND_MESSAGE, InSendMessage, MSG, PM_REMOVE, PeekMessageW, PostMessageW,
    PostQuitMessage, RegisterClassW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_INPUT, WNDCLASSW,
};
use windows::core::{PCWSTR, w};

use super::raw_input;

const CLASS: PCWSTR = w!("eileen_shell");
const WM_WAKE: u32 = WM_APP + 1;
const WM_REDRAW: u32 = WM_APP + 2;
const WM_STOP: u32 = WM_APP + 3;

/// The most Raw Input messages one [`drain_input`] takes, so a flood cannot hold the thread.
const DRAIN_MAX: u32 = 64;

/// What the window saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Seen {
    /// A mouse button went down or up at message time `at`.
    Button {
        /// Whether Raw Input named a device for it.
        from_device: bool,
        /// Its message time.
        at: u32,
    },
    /// Another thread queued a command.
    Wake,
    /// The menu's check marks may no longer show what the core said.
    Redraw,
}

/// A note for the shell thread, posted from any thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Note {
    /// A command waits in the queue.
    Wake,
    /// Draw the menu's check marks again.
    Redraw,
    /// End the message loop.
    Stop,
}

/// The window's handle as an address, so other threads can hold it and post to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WindowRef(usize);

impl WindowRef {
    pub(super) fn hwnd(self) -> HWND {
        HWND(ptr::with_exposed_provenance_mut::<c_void>(self.0))
    }
}

fn os_error(call: &'static str, error: &windows::core::Error) -> PlatformError {
    PlatformError::Os { call, code: i64::from(error.code().0) }
}

/// Makes the window on the calling thread, which must then run [`run_loop`].
pub(crate) fn create() -> Result<WindowRef, PlatformError> {
    let class =
        WNDCLASSW { lpfnWndProc: Some(window_proc), lpszClassName: CLASS, ..Default::default() };
    // SAFETY: `class` lives across the call and its name is a NUL-terminated static. A second
    // registration in one process fails and leaves the first in place, which is the same class.
    let _atom = unsafe { RegisterClassW(&raw const class) };
    // SAFETY: the class name and the empty window name are NUL-terminated statics, and
    // HWND_MESSAGE as the parent makes a message-only window, which needs nothing else.
    let made = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            w!(""),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )
    };
    let hwnd = made.map_err(|e| os_error("CreateWindowExW", &e))?;
    Ok(WindowRef(hwnd.0.expose_provenance()))
}

/// Destroys the window. Only its own thread may, after its loop has ended.
pub(crate) fn destroy(window: WindowRef) {
    // SAFETY: DestroyWindow checks the handle and fails on one that is gone or belongs to
    // another thread; there is nothing to do about either.
    let _gone = unsafe { DestroyWindow(window.hwnd()) };
}

/// Runs the calling thread's message loop until a [`Note::Stop`] arrives.
pub(crate) fn run_loop() {
    let mut msg = MSG::default();
    loop {
        // SAFETY: `msg` is a writable MSG that lives across the call.
        let got = unsafe { GetMessageW(&raw mut msg, None, 0, 0) };
        // Zero is WM_QUIT and a negative value is an error; either ends the loop.
        if got.0 <= 0 {
            return;
        }
        // SAFETY: `msg` was filled by GetMessageW just above.
        let _answer = unsafe { DispatchMessageW(&raw const msg) };
    }
}

/// Posts `note` to the window, from any thread.
pub(crate) fn post(window: WindowRef, note: Note) -> Result<(), PlatformError> {
    let message = match note {
        Note::Wake => WM_WAKE,
        Note::Redraw => WM_REDRAW,
        Note::Stop => WM_STOP,
    };
    // SAFETY: PostMessageW checks the handle and fails if the window is gone; the message
    // carries no pointer.
    unsafe { PostMessageW(Some(window.hwnd()), message, WPARAM(0), LPARAM(0)) }
        .map_err(|e| os_error("PostMessageW", &e))
}

/// The time of the message the calling thread is handling, in wrapping milliseconds.
pub(crate) fn message_time() -> u32 {
    // SAFETY: GetMessageTime takes nothing and reads the calling thread's own state.
    unsafe { GetMessageTime() }.cast_unsigned()
}

/// Whether the calling thread is handling a message another thread sent rather than posted.
pub(crate) fn handling_sent_message() -> bool {
    // SAFETY: InSendMessage takes nothing and reads the calling thread's own state.
    unsafe { InSendMessage() }.as_bool()
}

/// Handles the Raw Input messages that wait for the window now. A posted command can
/// overtake the input that caused it, so whoever judges a command by that input drains first.
pub(crate) fn drain_input(window: WindowRef) {
    let mut msg = MSG::default();
    for _ in 0..DRAIN_MAX {
        // SAFETY: `msg` is a writable MSG that lives across the call, and the filter takes
        // only WM_INPUT for this thread's own window.
        let got = unsafe {
            PeekMessageW(&raw mut msg, Some(window.hwnd()), WM_INPUT, WM_INPUT, PM_REMOVE)
        };
        if !got.as_bool() {
            return;
        }
        // SAFETY: `msg` was filled by PeekMessageW just above.
        let _answer = unsafe { DispatchMessageW(&raw const msg) };
    }
}

extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_INPUT => {
            if let Some(from_device) = raw_input::read_button(lparam) {
                crate::tray::on_seen(Seen::Button { from_device, at: message_time() });
            }
        }
        WM_WAKE => crate::tray::on_seen(Seen::Wake),
        WM_REDRAW => crate::tray::on_seen(Seen::Redraw),
        WM_STOP => {
            // A menu left open would keep its modal loop running. EndMenu fails when no menu
            // is open, which is the usual case.
            // SAFETY: EndMenu takes no argument and acts only on the calling thread's menu.
            let _ended = unsafe { EndMenu() };
            // SAFETY: PostQuitMessage takes no pointer and only queues WM_QUIT for the
            // calling thread, which is the one that runs this window's loop.
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: the arguments are the ones Windows gave this procedure, passed on unchanged;
    // for WM_INPUT this call also frees the input's buffer.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}
