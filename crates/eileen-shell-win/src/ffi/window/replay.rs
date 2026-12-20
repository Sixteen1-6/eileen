//! What Windows does with a Raw Input message another process made up or passed on. Microsoft's
//! pages do not say, and the checks of a click and a hotkey rest on it. One process plays the
//! outsider: this test binary started again with [`ROLE`] set.

use std::fmt::Write as _;
use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Command, Stdio};

use eileen_platform::InputEvent;
use eileen_stdx::clock::Clock as _;
use windows::Win32::Foundation::LPARAM;
use windows::Win32::UI::Input::{GetCurrentInputMessageSource, INPUT_MESSAGE_SOURCE};
use windows::Win32::UI::WindowsAndMessaging::{
    MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, QS_ALLINPUT,
};

use super::{
    DispatchMessageW, GetMessageW, MSG, PM_REMOVE, PeekMessageW, WM_INPUT, create, outsider,
    raw_input,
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

/// What Windows says of where the message being handled came from.
fn source() -> String {
    let mut source = INPUT_MESSAGE_SOURCE::default();
    // SAFETY: `source` is a writable INPUT_MESSAGE_SOURCE that lives across the call.
    let asked = unsafe { GetCurrentInputMessageSource(&raw mut source) };
    format!("device {} origin {} ok {}", source.deviceType.0, source.originId.0, asked.is_ok())
}

/// What the queue gives while the chord is pressed as a hand does it: the modifiers one after
/// the other, the key `downs` times without a release between them (as a held key repeats), its
/// release, and the modifiers' release.
fn account(registered: bool, downs: usize) -> String {
    let chord = hotkey::chord(CHORD).expect("a chord");
    let window = create().expect("a window");
    raw_input::watch_keyboard(window).expect("a keyboard watch");
    if registered {
        crate::ffi::hotkey::register(window, 1, chord).expect("a hotkey");
    }
    let mut steps = chord.events();
    let key = steps
        .iter()
        .position(|step| matches!(step, InputEvent::Key { key, .. } if *key == chord.key()))
        .expect("the chord has its key");
    let again = steps.get(key).cloned().expect("its place");
    for _ in 1..downs {
        steps.insert(key, again.clone());
    }
    let clock = eileen_stdx::clock::system();
    let began = clock.mono().0;
    let us = || (clock.mono().0 - began) / 1_000;
    let mut said = format!("registered={registered} downs={downs}");
    for step in steps {
        write!(said, "\n{}us send {step:?}", us()).expect("a string");
        assert!(outsider::send(&[step]), "Windows took the key");
        let until = us() + 40_000;
        while us() < until {
            // SAFETY: the call takes no handles and no pointer.
            let _woke =
                unsafe { MsgWaitForMultipleObjectsEx(None, 10, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
            let mut msg = MSG::default();
            // SAFETY: `msg` is a writable MSG that lives across the call.
            if !unsafe { PeekMessageW(&raw mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                continue;
            }
            let edge = (msg.message == WM_INPUT).then(|| raw_input::read(msg.lParam, Some(chord)));
            write!(
                said,
                "\n  {}us got {:#x} time {} {} {edge:?}",
                us(),
                msg.message,
                msg.time,
                source()
            )
            .expect("a string");
            // SAFETY: `msg` was filled by PeekMessageW just above.
            let _answer = unsafe { DispatchMessageW(&raw const msg) };
        }
    }
    said
}

#[test]
fn account_of_a_held_key_without_a_hotkey() {
    panic!("MEASURED {}", account(false, 3));
}

#[test]
fn account_of_a_held_key_with_a_hotkey() {
    panic!("MEASURED {}", account(true, 3));
}

#[test]
fn account_of_a_tap_with_a_hotkey() {
    panic!("MEASURED {}", account(true, 1));
}
