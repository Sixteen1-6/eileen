//! The tray on a real desktop: the shell thread starts, draws and stops. These tests make one
//! notification-area icon each and remove it; they send no input and touch no other window.
//! What a click means is tested without a desktop, in the crate's `click` module.

use std::sync::{Arc, Mutex};

use eileen_contracts::core_io::UserInput;
use eileen_platform::{PlatformError, ShellHost, TrayItem, TrayState};
use eileen_shell_win::{MUTE_HOTKEY, MUTE_ITEM, WinShell};

fn tray(muted: bool) -> TrayState {
    TrayState {
        muted,
        tooltip: if muted { "Eileen test (muted)" } else { "Eileen test" }.to_owned(),
        menu: vec![
            TrayItem { id: MUTE_ITEM.to_owned(), label: "Mute".to_owned(), checked: Some(muted) },
            TrayItem { id: "quit".to_owned(), label: "Quit".to_owned(), checked: None },
        ],
    }
}

/// A shell whose inputs land in the returned list.
fn shell() -> (WinShell, Arc<Mutex<Vec<UserInput>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&asked);
    let shell = WinShell::start(move |input| sink.lock().unwrap().push(input)).unwrap();
    (shell, asked)
}

#[test]
fn the_tray_draws_each_state_and_asks_nothing_unclicked() {
    let (shell, asked) = shell();
    shell.set_tray(tray(false)).expect("the icon and its menu");
    shell.set_tray(tray(true)).expect("muted, written into the same menu");
    let mut longer = tray(false);
    longer.menu.push(TrayItem { id: "about".to_owned(), label: "About".to_owned(), checked: None });
    shell.set_tray(longer).expect("a menu of another shape");
    drop(shell);
    assert_eq!(*asked.lock().unwrap(), [], "drawing the tray is not a click");
}

#[test]
fn a_shell_stops_when_dropped_and_another_can_start() {
    let (first, _asked) = shell();
    first.set_tray(tray(false)).expect("the first icon");
    drop(first);
    let (second, _asked) = shell();
    second.set_tray(tray(true)).expect("the second shell has its own window and icon");
}

#[test]
fn a_second_shell_is_refused_while_one_runs() {
    let (first, _asked) = shell();
    let second = WinShell::start(|_input| {});
    assert!(
        matches!(second, Err(PlatformError::Refused { what: "WinShell::start", .. })),
        "one Raw Input mouse target per process: {second:?}"
    );
    first.set_tray(tray(false)).expect("the first shell keeps its tray");
}

#[test]
fn a_started_shell_still_refuses_what_is_not_built() {
    let (shell, _asked) = shell();
    assert_eq!(
        shell.register_hotkey("ctrl+alt+shift+f18", MUTE_HOTKEY + 1),
        Err(PlatformError::Unavailable { what: "a hotkey other than mute" }),
        "the others follow the mute hotkey"
    );
    assert_eq!(
        shell.session_locked(),
        Err(PlatformError::Unavailable { what: "the Windows shell" }),
        "nor is the session watched yet"
    );
}
