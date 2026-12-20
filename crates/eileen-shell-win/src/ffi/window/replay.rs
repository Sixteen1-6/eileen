//! What Windows does with a Raw Input message another process made up or passed on. Microsoft's
//! pages do not say, and the checks of a click and a hotkey rest on it. One process plays the
//! outsider: this test binary started again with [`ROLE`] set.

use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Command, Stdio};

use eileen_stdx::clock::Clock as _;
use windows::Win32::Foundation::LPARAM;
use windows::Win32::UI::WindowsAndMessaging::{
    GetQueueStatus, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_NOREMOVE, PM_QS_INPUT,
    QS_ALLINPUT,
};

use super::{
    DispatchMessageW, GetMessageW, MSG, PM_REMOVE, PeekMessageW, WM_INPUT, WindowRef, create,
    outsider, raw_input,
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

/// Another process's handle to a Raw Input message cannot be read here, even while that process
/// still holds the message, so a message it passes on or makes up is no edge at all.
#[test]
#[expect(clippy::disallowed_methods, reason = "a short-lived copy of this test binary")]
fn another_process_s_raw_input_cannot_be_read_here() {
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
    let (handle, own) = passed.split_once(" own ").expect("both");
    assert!(own.starts_with("Some("), "the outsider can read its own: {own}");
    let handle: isize = handle.parse().expect("a handle");
    assert_eq!(raw_input::read(LPARAM(handle), Some(chord)), None, "and this process cannot");
    drop(other.stdin.take());
    let _ended = other.wait();
}

/// Looks at the queue without taking anything, each way there is, and says what it found.
fn looks(window: WindowRef) -> String {
    let ours = Some(window.hwnd());
    let all = [
        ("both", ours, WM_INPUT, PM_NOREMOVE),
        ("both+input", ours, WM_INPUT, PM_NOREMOVE | PM_QS_INPUT),
        ("message", None, WM_INPUT, PM_NOREMOVE),
        ("window", ours, 0, PM_NOREMOVE),
        ("any", None, 0, PM_NOREMOVE),
        ("any+input", None, 0, PM_NOREMOVE | PM_QS_INPUT),
    ];
    let mut said = String::new();
    for (name, of, message, how) in all {
        let mut msg = MSG::default();
        // SAFETY: `msg` is a writable MSG that lives across the call.
        let found = unsafe { PeekMessageW(&raw mut msg, of, message, message, how) }.as_bool();
        said.push_str(&format!(" {name}={:?}", found.then_some(msg.message)));
    }
    said
}

/// What the queue gives after one press of the chord, in order.
fn account(registered: bool) -> String {
    let chord = hotkey::chord(CHORD).expect("a chord");
    let window = create().expect("a window");
    raw_input::watch_keyboard(window).expect("a keyboard watch");
    if registered {
        crate::ffi::hotkey::register(window, 1, chord).expect("a hotkey");
    }
    let clock = eileen_stdx::clock::system();
    let began = clock.mono().0;
    let us = || (clock.mono().0 - began) / 1_000;
    assert!(outsider::press(chord), "Windows took the keys");
    let mut said = format!("registered={registered} pressed at {}us", us());
    for step in 0..40 {
        if us() > 400_000 {
            break;
        }
        // SAFETY: the call takes no handles and no pointer.
        let woke =
            unsafe { MsgWaitForMultipleObjectsEx(None, 100, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        // SAFETY: GetQueueStatus takes no pointer.
        let status = unsafe { GetQueueStatus(QS_ALLINPUT) };
        said.push_str(&format!("\n{}us woke {:#x} status {status:#x}", us(), woke.0));
        if step < 4 {
            said.push_str(&looks(window));
        }
        let mut msg = MSG::default();
        // SAFETY: `msg` is a writable MSG that lives across the call.
        let got = unsafe { PeekMessageW(&raw mut msg, None, 0, 0, PM_REMOVE) }.as_bool();
        if !got {
            continue;
        }
        let edge = (msg.message == WM_INPUT).then(|| raw_input::read(msg.lParam, Some(chord)));
        said.push_str(&format!(
            " got {:#x} time {} ours {} {edge:?}",
            msg.message,
            msg.time,
            msg.hwnd == window.hwnd()
        ));
        if msg.message == super::WM_HOTKEY {
            said.push_str(&format!(" then{}", looks(window)));
        }
        // SAFETY: `msg` was filled by PeekMessageW just above.
        let _answer = unsafe { DispatchMessageW(&raw const msg) };
    }
    said
}

#[test]
fn account_of_a_press_without_a_hotkey() {
    panic!("MEASURED {}", account(false));
}

#[test]
fn account_of_a_press_with_a_hotkey() {
    panic!("MEASURED {}", account(true));
}
