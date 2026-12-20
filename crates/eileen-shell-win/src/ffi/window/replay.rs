//! What Windows does with a Raw Input message another process made up or passed on. Microsoft's
//! pages do not say, and the checks of a click and a hotkey rest on it. One process plays the
//! outsider: this test binary started again with [`ROLE`] set.

use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Command, Stdio};

use windows::Win32::Foundation::LPARAM;
use windows::Win32::UI::WindowsAndMessaging::{
    MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PEEK_MESSAGE_REMOVE_TYPE, PM_NOREMOVE,
    PM_QS_INPUT, PM_QS_POSTMESSAGE, QS_RAWINPUT,
};

use super::{
    DispatchMessageW, GetMessageW, MSG, PM_REMOVE, PeekMessageW, PostMessageW, WM_INPUT, WPARAM,
    WindowRef, create, outsider, raw_input,
};
use crate::hotkey;

const ROLE: &str = "EILEEN_REPLAY_ROLE";
const CHORD: &str = "ctrl+alt+shift+f20";

fn say(text: &str) {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{text}").expect("stdout");
    out.flush().expect("stdout");
}

/// The outsider: says the handle of the first Raw Input message it gets and keeps the message
/// undispatched, so the handle stays good, until its stdin says more.
#[test]
fn outsider_entry() {
    if std::env::var_os(ROLE).is_none() {
        return;
    }
    let chord = hotkey::chord(CHORD).expect("a chord");
    let window = create().expect("a window");
    raw_input::watch_keyboard(window).expect("a keyboard watch");
    say("outsider ready");
    let mut msg = MSG::default();
    // SAFETY: `msg` is a writable MSG that lives across the call.
    while unsafe { GetMessageW(&raw mut msg, None, 0, 0) }.0 > 0 {
        if msg.message == WM_INPUT {
            let own = raw_input::read(msg.lParam, Some(chord));
            say(&format!("outsider handle {} own {own:?}", msg.lParam.0));
            let mut line = String::new();
            let _read = std::io::stdin().read_line(&mut line);
            return;
        }
        // SAFETY: `msg` was filled by GetMessageW just above.
        let _answer = unsafe { DispatchMessageW(&raw const msg) };
    }
}

/// Whether a Raw Input message waits for `window` in the part of the queue `from` names.
fn waits(window: WindowRef, from: PEEK_MESSAGE_REMOVE_TYPE) -> bool {
    let mut msg = MSG::default();
    let how = PM_NOREMOVE | from;
    // SAFETY: `msg` is a writable MSG that lives across the call, which takes nothing off the
    // queue.
    unsafe { PeekMessageW(&raw mut msg, Some(window.hwnd()), WM_INPUT, WM_INPUT, how) }.as_bool()
}

#[test]
fn what_windows_does_with_raw_input_from_elsewhere() {
    let chord = hotkey::chord(CHORD).expect("a chord");
    let mut other = Command::new(std::env::current_exe().expect("this binary"))
        .args(["ffi::window::replay::outsider_entry", "--exact", "--nocapture"])
        .env(ROLE, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the outsider");
    let mut lines = BufReader::new(other.stdout.take().expect("its stdout")).lines();
    let mut heard = |what: &str| loop {
        let line = lines.next().expect("the outsider still runs").expect("a line");
        if let Some((_, rest)) = line.split_once(what) {
            return rest.to_owned();
        }
    };
    heard("outsider ready");
    assert!(outsider::press(chord), "Windows took the keys");
    let passed = heard("outsider handle ");
    let handle: isize = passed.split(' ').next().unwrap_or_default().parse().expect("a handle");
    let replayed = raw_input::read(LPARAM(handle), Some(chord));

    // The same question of this process's own queue: can a posted message be told from input?
    let window = create().expect("a window");
    raw_input::watch_keyboard(window).expect("a keyboard watch");
    // SAFETY: PostMessageW checks the window, and the made-up handle is only ever given to
    // GetRawInputData, which checks it.
    unsafe { PostMessageW(Some(window.hwnd()), WM_INPUT, WPARAM(0), LPARAM(handle)) }
        .expect("posted");
    let posted = (waits(window, PM_QS_INPUT), waits(window, PM_QS_POSTMESSAGE));
    let mut msg = MSG::default();
    // SAFETY: `msg` is a writable MSG that lives across the call.
    let _taken =
        unsafe { PeekMessageW(&raw mut msg, Some(window.hwnd()), WM_INPUT, WM_INPUT, PM_REMOVE) };
    assert!(outsider::press(chord), "Windows took the keys");
    // SAFETY: the call takes no handles and no pointer.
    let _woke =
        unsafe { MsgWaitForMultipleObjectsEx(None, 5_000, QS_RAWINPUT, MWMO_INPUTAVAILABLE) };
    let real = (waits(window, PM_QS_INPUT), waits(window, PM_QS_POSTMESSAGE));
    drop(other.stdin.take());
    let _ended = other.wait();
    panic!(
        "MEASURED replayed handle read here: {replayed:?}; the outsider's own: {passed}; a posted \
         WM_INPUT waits as (input, posted): {posted:?}; a real one: {real:?}"
    );
}
