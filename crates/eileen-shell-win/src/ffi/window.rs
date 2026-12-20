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
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::{
    GetCurrentInputMessageSource, IMDT_KEYBOARD, IMO_HARDWARE, INPUT_MESSAGE_SOURCE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EndMenu, GUI_INMENUMODE,
    GUI_POPUPMENUMODE, GUITHREADINFO, GetGUIThreadInfo, GetMessageTime, GetMessageW, HWND_MESSAGE,
    ISMEX_NOSEND, InSendMessageEx, KillTimer, MSG, PM_REMOVE, PeekMessageW, PostMessageW,
    PostQuitMessage, RegisterClassW, SetTimer, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_HOTKEY,
    WM_INPUT, WM_QUIT, WM_TIMER, WNDCLASSW,
};
use windows::core::{PCWSTR, w};

use super::raw_input;

const CLASS: PCWSTR = w!("eileen_shell");
const WM_WAKE: u32 = WM_APP + 1;
const WM_REDRAW: u32 = WM_APP + 2;
const WM_STOP: u32 = WM_APP + 3;

/// The most Raw Input messages one [`drain_input`] takes, so a flood cannot hold the thread.
/// A mouse polled at 1 000 Hz queues one a millisecond while the thread is busy, so this covers
/// about a second of moves queued ahead of a click.
const DRAIN_MAX: u32 = 1_024;

/// The timer that looks whether the tray's menu has closed and whether a tray change that
/// waits can be drawn.
const RETRY_TIMER: usize = 1;

/// What the window saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Seen {
    /// A mouse button or a modifier of the registered chord went down or up.
    Edge {
        /// Which, and whether Raw Input named a device for it.
        edge: raw_input::Edge,
        /// Its message time.
        at: u32,
    },
    /// Another thread queued a command.
    Wake,
    /// The menu's check marks may no longer show what the core said.
    Redraw,
    /// The retry timer fired.
    Retry,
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
    pub(super) const fn hwnd(self) -> HWND {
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

/// The time now, on the clock of [`message_time`].
pub(crate) fn now() -> u32 {
    // SAFETY: GetTickCount takes nothing and cannot fail.
    unsafe { GetTickCount() }
}

/// Whether the calling thread is handling a message another thread sent rather than posted,
/// by any of the send calls (`SendMessage`, `SendNotifyMessage`, `SendMessageCallback`).
pub(crate) fn handling_sent_message() -> bool {
    // SAFETY: InSendMessageEx takes a reserved null pointer and reads the calling thread's
    // own state.
    let how = unsafe { InSendMessageEx(None) };
    how != ISMEX_NOSEND
}

/// Whether Windows says a keyboard, and no program, caused the message the calling thread is
/// handling. A message a program posts or sends has no source. Windows counts the input of a
/// program with UI access (signed, installed by an administrator) as hardware.
pub(crate) fn from_a_keyboard() -> bool {
    let mut source = INPUT_MESSAGE_SOURCE::default();
    // SAFETY: `source` is a writable INPUT_MESSAGE_SOURCE that lives across the call.
    let told = unsafe { GetCurrentInputMessageSource(&raw mut source) };
    let hardware = source.originId == IMO_HARDWARE;
    #[cfg(test)]
    let hardware = hardware || outsider::passes_for_hardware(source.originId);
    told.is_ok() && source.deviceType == IMDT_KEYBOARD && hardware && !handling_sent_message()
}

/// Whether the calling thread has a menu open, the tray's popup menu included.
pub(crate) fn menu_open() -> bool {
    // SAFETY: GetCurrentThreadId takes nothing and cannot fail.
    let thread = unsafe { GetCurrentThreadId() };
    let mut info = GUITHREADINFO {
        cbSize: u32::try_from(size_of::<GUITHREADINFO>()).unwrap_or(u32::MAX),
        ..Default::default()
    };
    // SAFETY: `info` is a writable GUITHREADINFO that lives across the call, with its size
    // set as the call requires, and `thread` is this thread's own id.
    let read = unsafe { GetGUIThreadInfo(thread, &raw mut info) };
    // A failed read says the menu is open, so a change waits for the next retry instead of
    // pulling a menu out from under the user.
    read.is_err() || info.flags.0 & (GUI_INMENUMODE.0 | GUI_POPUPMENUMODE.0) != 0
}

/// Starts the retry timer, which fires every `every_ms`, or restarts it if it runs. If Windows
/// has no timer to give, the next change to the tray is where a waiting one is overtaken, and
/// the next menu command is where the menu counts as closed.
pub(crate) fn start_retry(window: WindowRef, every_ms: u32) {
    // SAFETY: the handle is this thread's own window, which outlives the timer (destroying
    // it kills the timer), and no timer procedure is given, so WM_TIMER goes to the window.
    let _id = unsafe { SetTimer(Some(window.hwnd()), RETRY_TIMER, every_ms, None) };
}

/// Stops the retry timer.
pub(crate) fn stop_retry(window: WindowRef) {
    // SAFETY: KillTimer checks the handle and the id; failing means no such timer runs.
    let _stopped = unsafe { KillTimer(Some(window.hwnd()), RETRY_TIMER) };
}

/// Handles the Raw Input messages that wait for the window now. A posted command can
/// overtake the input that caused it, so whoever judges a command by that input drains first.
/// Says whether none is left: after [`DRAIN_MAX`] messages it stops, and the rest is not known.
pub(crate) fn drain_input(window: WindowRef) -> bool {
    let mut msg = MSG::default();
    for _ in 0..DRAIN_MAX {
        // SAFETY: `msg` is a writable MSG that lives across the call, and the filter takes
        // only WM_INPUT for this thread's own window.
        let got = unsafe {
            PeekMessageW(&raw mut msg, Some(window.hwnd()), WM_INPUT, WM_INPUT, PM_REMOVE)
        };
        if !got.as_bool() {
            return true;
        }
        if msg.message == WM_QUIT {
            // PeekMessage takes WM_QUIT whatever the filter, and the thread's loop still needs it.
            // SAFETY: PostQuitMessage takes no pointer and only queues WM_QUIT for the calling
            // thread, whose queue the message came from.
            unsafe { PostQuitMessage(0) };
            return false;
        }
        // SAFETY: `msg` was filled by PeekMessageW just above.
        let _answer = unsafe { DispatchMessageW(&raw const msg) };
    }
    false
}

extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_INPUT => {
            if let Some(edge) = raw_input::read(lparam, crate::tray::watched_chord()) {
                crate::tray::on_seen(Seen::Edge { edge, at: message_time() });
            }
        }
        // Windows gives its own hotkeys negative ids, and ours fit an i32.
        WM_HOTKEY => {
            if let Ok(os_id) = i32::try_from(wparam.0) {
                crate::tray::on_hotkey(os_id);
            }
        }
        WM_WAKE => crate::tray::on_seen(Seen::Wake),
        WM_REDRAW => crate::tray::on_seen(Seen::Redraw),
        WM_TIMER if wparam.0 == RETRY_TIMER => {
            crate::tray::on_seen(Seen::Retry);
            return LRESULT(0);
        }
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

/// What the tests do to the shell as another process could: post to its windows, inject keys
/// and own a hotkey.
#[cfg(test)]
pub(crate) mod outsider {
    use std::sync::atomic::{AtomicBool, Ordering};

    use eileen_platform::InputEvent;
    use eileen_platform::chord::Chord;
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
        RegisterHotKey, SendInput, UnregisterHotKey, VIRTUAL_KEY,
    };
    use windows::Win32::UI::Input::{IMO_INJECTED, INPUT_MESSAGE_ORIGIN_ID};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GetWindowThreadProcessId, HWND_MESSAGE, PostMessageW, SendNotifyMessageW,
        WM_COMMAND, WM_HOTKEY,
    };
    use windows::core::{PCWSTR, w};

    /// The menu crate numbers its items from here, in the order they are made.
    const FIRST_COMMAND: usize = 1_000;
    /// More items than one test makes.
    const COMMANDS: usize = 32;

    /// Posts the menu command of every item this process may have made to its tray window, and
    /// says whether there is one.
    pub(crate) fn post_menu_commands() -> bool {
        let Some(window) = ours(None, w!("tray_icon_app")) else { return false };
        (FIRST_COMMAND..FIRST_COMMAND + COMMANDS).all(|command| {
            // SAFETY: PostMessageW checks the window; a menu command carries no pointer.
            unsafe { PostMessageW(Some(window), WM_COMMAND, WPARAM(command), LPARAM(0)) }.is_ok()
        })
    }

    /// Posts the message of the hotkey Windows has under `os_id` to the shell's window, and says
    /// whether there is one.
    pub(crate) fn post_hotkey(os_id: usize) -> bool {
        ours(Some(HWND_MESSAGE), super::CLASS).is_some_and(|window| {
            // SAFETY: PostMessageW checks the window; a hotkey's message carries no pointer.
            unsafe { PostMessageW(Some(window), WM_HOTKEY, WPARAM(os_id), LPARAM(0)) }.is_ok()
        })
    }

    /// Sends that message instead, from the calling thread to the shell's.
    pub(crate) fn send_hotkey(os_id: usize) -> bool {
        ours(Some(HWND_MESSAGE), super::CLASS).is_some_and(|window| {
            // SAFETY: SendNotifyMessageW checks the window and, for one of another thread, does not
            // wait; a hotkey's message carries no pointer.
            unsafe { SendNotifyMessageW(window, WM_HOTKEY, WPARAM(os_id), LPARAM(0)) }.is_ok()
        })
    }

    /// This process's window of `class` under `parent`.
    fn ours(parent: Option<HWND>, class: PCWSTR) -> Option<HWND> {
        let mut last = None;
        loop {
            // SAFETY: every caller gives a class name that is a NUL-terminated static, and
            // FindWindowExW checks the parent and the window it continues after.
            let window = unsafe { FindWindowExW(parent, last, class, None) }.ok()?;
            let mut process = 0;
            // SAFETY: `process` is a writable u32 that lives across the call, which checks the
            // window.
            let _thread = unsafe { GetWindowThreadProcessId(window, Some(&raw mut process)) };
            if process == std::process::id() {
                return Some(window);
            }
            last = Some(window);
        }
    }

    static COUNTS_AS_A_DEVICE: AtomicBool = AtomicBool::new(false);

    /// From now on this process reads injected input as if a device had made it. No test has a
    /// hand on a keyboard; this lets one check everything else on the way from a key press to
    /// the sink, the order, the times and the sources of Windows' messages above all.
    pub(crate) fn count_as_a_device() {
        COUNTS_AS_A_DEVICE.store(true, Ordering::Release);
    }

    pub(crate) fn counts_as_a_device() -> bool {
        COUNTS_AS_A_DEVICE.load(Ordering::Acquire)
    }

    pub(crate) fn passes_for_hardware(origin: INPUT_MESSAGE_ORIGIN_ID) -> bool {
        origin == IMO_INJECTED && counts_as_a_device()
    }

    /// A hotkey the calling thread owns, as another app would, given back on drop.
    pub(crate) struct Owned;

    impl Owned {
        const ID: i32 = 7;

        /// `None` when the chord is taken.
        pub(crate) fn new(chord: Chord) -> Option<Self> {
            let (held, key) = super::super::hotkey::as_windows_has_it(chord);
            // SAFETY: with no window the hotkey belongs to the calling thread, and the call
            // takes no pointer.
            unsafe { RegisterHotKey(None, Self::ID, held, key) }.ok().map(|()| Self)
        }
    }

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: the hotkey belongs to this thread, and the call takes no pointer.
            let _given_back = unsafe { UnregisterHotKey(None, Self::ID) };
        }
    }

    /// Injects a press of `chord`, and says whether Windows took every key.
    pub(crate) fn press(chord: Chord) -> bool {
        send(&chord.events())
    }

    /// Injects the keys of `events`, and says whether Windows took every one.
    pub(crate) fn send(events: &[InputEvent]) -> bool {
        let inputs: Vec<INPUT> = events
            .iter()
            .filter_map(|event| {
                let &InputEvent::Key { key, down } = event else { return None };
                let ki = KEYBDINPUT {
                    wVk: VIRTUAL_KEY(key.0),
                    dwFlags: if down { KEYBD_EVENT_FLAGS(0) } else { KEYEVENTF_KEYUP },
                    ..Default::default()
                };
                Some(INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } })
            })
            .collect();
        let size = i32::try_from(size_of::<INPUT>()).expect("the size of an INPUT");
        // SAFETY: the slice holds whole INPUTs whose `ki` matches their type, and lives across
        // the call; the size is one INPUT's.
        let taken = unsafe { SendInput(&inputs, size) };
        usize::try_from(taken).is_ok_and(|taken| taken == inputs.len())
    }
}
