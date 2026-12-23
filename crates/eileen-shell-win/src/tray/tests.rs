//! The tray's drawing, and on a real desktop the way from Windows' messages to the sink.

use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::time::Duration;

use eileen_contracts::core_io::UserInput;
use eileen_platform::shell_component::GONE;
use eileen_platform::{PlatformError, ShellHost, TrayItem, TrayState};

use super::{ICON_EDGE, icon_pixels, same_shape};
use crate::ffi::window::{self, Note, outsider};
use crate::{MUTE_HOTKEY, MUTE_ITEM, WinShell, hotkey};

/// Longer than any message takes to arrive, so a test that waits this long has failed.
const SOON: Duration = Duration::from_secs(10);

fn item(id: &str, label: &str, checked: Option<bool>) -> TrayItem {
    TrayItem { id: id.to_owned(), label: label.to_owned(), checked }
}

#[test]
fn a_menu_keeps_its_shape_when_only_labels_and_marks_change() {
    let drawn = [item("mute", "Mute", Some(false)), item("quit", "Quit", None)];
    let relabelled = [item("mute", "Unmute", Some(true)), item("quit", "Quit Eileen", None)];
    assert!(same_shape(&drawn, &relabelled), "labels and marks are written in place");
    let reordered = [item("quit", "Quit", None), item("mute", "Mute", Some(false))];
    assert!(!same_shape(&drawn, &reordered), "another order");
    let unchecked = [item("mute", "Mute", None), item("quit", "Quit", None)];
    assert!(!same_shape(&drawn, &unchecked), "a toggle became a plain item");
    assert!(!same_shape(&drawn, &drawn[..1]), "an item fewer");
}

/// A started shell, and what it asks.
fn shell() -> (WinShell, Receiver<UserInput>) {
    let (asked, heard) = sync_channel(4);
    let shell = WinShell::start(move |input| {
        let _full = asked.try_send(input);
    });
    (shell.expect("the shell thread"), heard)
}

/// The whole path from the tray's window to the sink, on a real desktop: what another
/// process of the same user can post with no click and no open menu.
#[test]
fn a_posted_menu_command_reaches_the_sink_and_only_mutes() {
    let (shell, heard) = shell();
    let menu = vec![item("about", "About", None), item(MUTE_ITEM, "Mute", Some(true))];
    let muted = TrayState { muted: true, tooltip: "Eileen test".to_owned(), menu };
    shell.set_tray(muted).expect("the icon and its menu");
    assert!(outsider::post_menu_commands(), "this process has a tray window");
    assert_eq!(
        heard.recv_timeout(SOON),
        Ok(UserInput::SetMute(true)),
        "the mute item's command, which nothing vouches for"
    );
    drop(shell);
    assert_eq!(
        heard.recv_timeout(SOON),
        Err(RecvTimeoutError::Disconnected),
        "one input for the mute item and none for the others"
    );
}

/// A chord no app or keyboard has, so pressing it does nothing else.
const CHORD: &str = "ctrl+alt+shift+f20";

/// The whole path from injected keys to the sink, on a real desktop.
#[test]
fn an_injected_hotkey_press_only_mutes() {
    let (shell, heard) = shell();
    shell.register_hotkey(CHORD, MUTE_HOTKEY).expect("the chord is free");
    assert!(outsider::press(hotkey::chord(CHORD).expect("a chord")), "Windows took the keys");
    assert_eq!(heard.recv_timeout(SOON), Ok(UserInput::SetMute(true)), "no device made it");
}

/// The same path with the one thing no test has, a hand on a keyboard, made up: the keys
/// count as a device's. It shows that Windows gives the hotkey's message a source, that Raw
/// Input's account of the modifiers is there by the time the message is judged, and that the
/// times of the two fit.
#[test]
fn a_hotkey_press_from_a_device_toggles_mute_each_time() {
    outsider::count_as_a_device();
    let (shell, heard) = shell();
    shell.register_hotkey(CHORD, MUTE_HOTKEY).expect("the chord is free");
    let chord = hotkey::chord(CHORD).expect("a chord");
    for press in ["the first press", "the second"] {
        assert!(outsider::press(chord), "Windows took the keys");
        assert_eq!(heard.recv_timeout(SOON), Ok(UserInput::ToggleMute), "{press}");
    }
}

/// What a program can post without pressing anything: before a press of the user's, and
/// just after one while they still hold its modifiers.
#[test]
fn a_posted_hotkey_message_only_mutes_and_so_does_the_press_that_meant_to() {
    outsider::count_as_a_device();
    let (shell, heard) = shell();
    shell.register_hotkey(CHORD, MUTE_HOTKEY).expect("the chord is free");
    let chord = hotkey::chord(CHORD).expect("a chord");
    let mute = Ok(UserInput::SetMute(true));
    assert!(outsider::post_hotkey(1), "this process has a shell window");
    assert_eq!(heard.recv_timeout(SOON), mute, "nothing was pressed");
    assert!(outsider::press(chord), "Windows took the keys");
    assert_eq!(heard.recv_timeout(SOON), mute, "the microphone was on when they reached for it");
    let keys = chord.events();
    let (down, up) = keys.split_at(keys.len() / 2);
    assert!(outsider::send(down), "Windows took the keys");
    assert_eq!(heard.recv_timeout(SOON), Ok(UserInput::ToggleMute), "their next press");
    assert!(outsider::post_hotkey(1), "this process has a shell window");
    let posted = heard.recv_timeout(SOON);
    assert!(outsider::send(up), "Windows took the keys");
    assert_eq!(posted, mute, "a posted message has no source, whatever came before it");
}

/// On its own, since a mute nobody vouched for would make the next message a mute anyway.
#[test]
fn a_sent_hotkey_message_only_mutes_while_the_modifiers_are_held() {
    outsider::count_as_a_device();
    let (shell, heard) = shell();
    shell.register_hotkey(CHORD, MUTE_HOTKEY).expect("the chord is free");
    let keys = hotkey::chord(CHORD).expect("a chord").events();
    let (down, up) = keys.split_at(keys.len() / 2);
    assert!(outsider::send(down), "Windows took the keys");
    assert_eq!(heard.recv_timeout(SOON), Ok(UserInput::ToggleMute), "the user's own press");
    assert!(outsider::send_hotkey(1), "this process has a shell window");
    let sent = heard.recv_timeout(SOON);
    assert!(outsider::send(up), "Windows took the keys");
    assert_eq!(sent, Ok(UserInput::SetMute(true)), "a sent message has no source");
}

/// Any program of the same user can post the note that ends the shell's loop.
#[test]
fn a_shell_whose_thread_ended_says_so_and_another_can_start() {
    let (ended, _heard) = shell();
    let window = ended.thread.as_ref().expect("a started shell").window;
    window::post(window, Note::Stop).expect("the shell's window");
    // Windows ends the loop only once nothing else is posted, so a call or two may still be served.
    let says_so = || ended.register_hotkey(CHORD, MUTE_HOTKEY) == Err(GONE);
    assert!((0..100).any(|_| says_so()), "its queue went with its thread");
    assert!(says_so(), "for good");
    drop(ended);
    let (another, _heard) = shell();
    another.register_hotkey(CHORD, MUTE_HOTKEY).expect("the chord went with it too");
}

#[test]
fn a_new_chord_takes_over_and_one_another_app_has_leaves_the_old_one() {
    let (shell, heard) = shell();
    let other = "ctrl+alt+shift+f19";
    shell.register_hotkey(other, MUTE_HOTKEY).expect("the first chord");
    shell.register_hotkey(CHORD, MUTE_HOTKEY).expect("the chord that takes over");
    shell.register_hotkey(CHORD, MUTE_HOTKEY).expect("the same chord again changes nothing");
    let taken = outsider::Owned::new(hotkey::chord(other).expect("a chord"));
    assert!(taken.is_some(), "the first chord was given back");
    assert_eq!(
        shell.register_hotkey(other, MUTE_HOTKEY),
        Err(PlatformError::Refused { what: "the hotkey", reason: "another app has this chord" }),
        "someone else has it now"
    );
    assert!(outsider::press(hotkey::chord(CHORD).expect("a chord")), "Windows took the keys");
    assert_eq!(heard.recv_timeout(SOON), Ok(UserInput::SetMute(true)), "the one it had works");
}

#[test]
fn the_icon_is_a_disc_that_turns_red_when_muted() {
    let edge = usize::try_from(ICON_EDGE).unwrap();
    let (live, muted) = (icon_pixels(false), icon_pixels(true));
    assert_eq!(live.len(), edge * edge * 4, "four bytes a pixel");
    assert_eq!(muted.len(), live.len(), "the same size muted");
    let centre = (edge / 2 * edge + edge / 2) * 4;
    assert_eq!(muted[centre..centre + 4], [0xD0, 0x30, 0x30, 0xFF], "red when muted");
    assert_eq!(live[centre..centre + 4], [0xE0, 0xE0, 0xE0, 0xFF], "grey when listening");
    assert_eq!(live[..4], [0; 4], "the corner is clear");
}
