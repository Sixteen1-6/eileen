//! The inputs `LinuxShell::with_inputs` hands the core: the mute hotkey's press and the tray's
//! mute item, each a mute and nothing more while the tray does not show a mute of the core's by
//! its number, as it may from its first state on (`shell_unmute` has the other presses that
//! unmute), through a bridge on the private bus, against the `GlobalShortcuts` portal fake and the
//! tray watcher fake, with `shell_host`'s, `shell_shortcuts`' and `tray`'s rigs. The hotkeys'
//! presses are timed by a `ManualClock` the test moves.

use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::core_io::UserInput;
use eileen_contracts::hud::{MuteMark, MuteSeen};
use eileen_contracts::ids::PressId;
use eileen_dbus_linux::DEFAULT_DEADLINE;
use eileen_dbus_linux::testing::PrivateBus;
use eileen_platform::{ShellHost, TrayState};
use eileen_shell_linux::{LinuxShellEvent, MUTE_HOTKEY, MUTE_ITEM, PRESS_GAP};
use eileen_stdx::clock::ManualClock;
use tokio::sync::mpsc;

use crate::shell_host::{Fakes, shell_on};
use crate::shell_shortcuts::{bind_of, events_sink, presses};
use crate::shortcuts::{FakeShortcuts, Modes, press, press_at};
use crate::tray::{Registration, Rig, state};

/// A sink for the shell's inputs, and what it receives.
fn inputs_sink() -> (Arc<dyn Fn(UserInput) + Send + Sync>, mpsc::Receiver<UserInput>) {
    let (inputs, received) = mpsc::channel(64);
    let sink = move |input| {
        let _ignored = inputs.try_send(input);
    };
    (Arc::new(sink), received)
}

/// The inputs `inputs` holds now. Each event reaches the inputs sink before the events sink, so
/// once a test has an event, it has every input made before it.
fn inputs_now(inputs: &mut mpsc::Receiver<UserInput>) -> Vec<UserInput> {
    std::iter::from_fn(|| inputs.try_recv().ok()).collect()
}

#[test]
fn the_mute_hotkey_mutes_once_for_each_press_and_no_other_hotkey_asks_anything() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&bus, fake);
    let (sink, mut events) = events_sink();
    let (on_input, mut inputs) = inputs_sink();
    let still = Arc::new(ManualClock::default());
    let shell = shell_on(&bus, DEFAULT_DEADLINE).with_events(sink).with_inputs(on_input);
    let shell = shell.with_clock(still);
    shell.register_hotkey("ctrl+alt+m", MUTE_HOTKEY).unwrap();
    shell.register_hotkey("ctrl+alt+shift+b", 2).unwrap();
    let bind = bind_of(&mut reports, 2);
    let send = |member: &str, id: &str| {
        fakes.runtime.block_on(press(&portal, &bind.caller, member, &bind.session, id));
    };
    // A press held through three repeats, the other hotkey's press, both let go, the mute
    // hotkey's second press with a repeat, and the other's second press.
    let held = [("Activated", "hotkey-1"); 4];
    let other =
        [("Activated", "hotkey-2"), ("Deactivated", "hotkey-2"), ("Deactivated", "hotkey-1")];
    let again = [("Activated", "hotkey-1"), ("Activated", "hotkey-1"), ("Activated", "hotkey-2")];
    for (member, id) in held.into_iter().chain(other).chain(again) {
        send(member, id);
    }
    let (mute, other) = (
        LinuxShellEvent::Hotkey { id: MUTE_HOTKEY, made: None },
        LinuxShellEvent::Hotkey { id: 2, made: None },
    );
    assert_eq!(
        presses(&mut events, 4),
        [mute.clone(), other.clone(), mute, other],
        "one press for each hold of either hotkey"
    );
    let muted = UserInput::SetMute(true);
    assert_eq!(
        inputs_now(&mut inputs),
        [muted.clone(), muted],
        "a mute for each press of the mute hotkey, none for its repeats or the other hotkey"
    );
}

#[test]
fn a_mute_press_whose_release_never_came_leaves_the_next_press_muting() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&bus, fake);
    let (sink, mut events) = events_sink();
    let (on_input, mut inputs) = inputs_sink();
    let clock = Arc::new(ManualClock::default());
    let shell = shell_on(&bus, DEFAULT_DEADLINE).with_events(sink).with_inputs(on_input);
    let shell = shell.with_clock(Arc::<ManualClock>::clone(&clock));
    shell.register_hotkey("ctrl+alt+m", MUTE_HOTKEY).unwrap();
    shell.register_hotkey("ctrl+alt+shift+b", 2).unwrap();
    let bind = bind_of(&mut reports, 2);
    let send = |member: &str, id: &str| {
        fakes.runtime.block_on(press(&portal, &bind.caller, member, &bind.session, id));
    };
    // The mute hotkey's `Activated`, `after` past the one before, then the other hotkey's press
    // and release: the sink hears that press once the holder has taken the mute hotkey's signal,
    // so the clock moves only between the holder's readings. Answers the presses before it.
    let mut activated = |after: Duration| {
        clock.advance(after);
        for (member, id) in [("Activated", "hotkey-1"), ("Activated", "hotkey-2")] {
            send(member, id);
        }
        send("Deactivated", "hotkey-2");
        let mut heard = Vec::new();
        loop {
            match events.blocking_recv().unwrap() {
                LinuxShellEvent::Hotkey { id: 2, .. } => return heard,
                LinuxShellEvent::Hotkey { id, .. } => heard.push(id),
                LinuxShellEvent::ShortcutsBound(_)
                | LinuxShellEvent::ShortcutsRefused(_)
                | LinuxShellEvent::TrayChoice(_) => {}
            }
        }
    };
    assert_eq!(activated(Duration::ZERO), [MUTE_HOTKEY], "the first press");
    // GNOME's repeats while the key is held: 500 ms after the press, then every 30 ms.
    let waits = std::iter::once(500).chain([30; 10]).map(Duration::from_millis);
    let repeats: Vec<_> = waits.flat_map(&mut activated).collect();
    assert_eq!(repeats, Vec::<u32>::new(), "the repeats are no press");
    // The user let Ctrl go before M, so GNOME sent no `Deactivated`, and pressed again later.
    assert_eq!(activated(Duration::from_secs(1)), [MUTE_HOTKEY], "the second press");
    let muted = UserInput::SetMute(true);
    assert_eq!(inputs_now(&mut inputs), [muted.clone(), muted], "and a mute for each");
}

#[test]
fn the_trays_mute_item_mutes_and_no_other_item_asks_anything() {
    let mut rig = Rig::new();
    let mut registrations = rig.watcher();
    let (shell, mut events) = rig.shell();
    let (on_input, mut inputs) = inputs_sink();
    let shell = shell.with_inputs(on_input);
    shell.set_tray(state()).unwrap();
    let Registration { service: item, .. } = rig.registered(&mut registrations);
    let (_revision, root) = rig.layout(&item, 0, -1);
    let (mute, quit) = (root.children[0].id, root.children[1].id);
    for id in [quit, mute, quit, mute] {
        rig.menu_event(&item, id, "clicked").unwrap();
    }
    let chosen: Vec<_> = (0..4).map(|_| rig.event(&mut events)).collect();
    let choice = |id: &str| LinuxShellEvent::TrayChoice(id.to_owned());
    let (mute, quit) = (choice(MUTE_ITEM), choice("quit"));
    assert_eq!(chosen, [quit.clone(), mute.clone(), quit, mute], "each choice, as before");
    let muted = UserInput::SetMute(true);
    assert_eq!(
        inputs_now(&mut inputs),
        [muted.clone(), muted],
        "a mute for each choice of the mute item alone"
    );
}

/// As in `eileen run --muted`, whose first snapshot can come before the tray's first call.
#[test]
fn a_press_unmutes_a_tray_muted_from_its_first_state() {
    let mut rig = Rig::new();
    let _registrations = rig.watcher();
    let mut fakes = Fakes::new();
    let (fake, mut reports) = FakeShortcuts::new(Modes::GRANT);
    let portal = fakes.shortcuts(&rig.bus, fake);
    let (shell, mut events) = rig.shell();
    let (on_input, mut inputs) = inputs_sink();
    let clock = Arc::new(ManualClock::default());
    let shell = shell.with_inputs(on_input).with_clock(Arc::<ManualClock>::clone(&clock));
    shell.register_hotkey("ctrl+alt+m", MUTE_HOTKEY).unwrap();
    let bind = bind_of(&mut reports, 1);
    let mark = MuteMark { epoch: 6, answers: Some(PressId(3)) };
    shell.set_tray_for(TrayState { muted: true, ..state() }, mark).unwrap();
    // Each press comes a millisecond past the gap after the last, by both clocks.
    let gap = PRESS_GAP + Duration::from_millis(1);
    let mut time = 7_000_000;
    let mut asked = || {
        clock.advance(gap);
        time += u64::try_from(gap.as_millis()).unwrap();
        for member in ["Activated", "Deactivated"] {
            let (caller, session) = (&bind.caller, &bind.session);
            let press = press_at(&portal, caller, member, session, "hotkey-1", time);
            fakes.runtime.block_on(press);
        }
        presses(&mut events, 1);
        inputs_now(&mut inputs)
    };
    assert_eq!(asked(), [UserInput::SetMute(true)], "the session's first press only mutes");
    let seen = Some(MuteSeen { muted: true, epoch: 6 });
    let unmute = UserInput::MutePress { press: PressId(4), seen };
    assert_eq!(asked(), [unmute], "the next unmutes what the tray shows");
    // `set_tray` alone does not say which mute of the core's it shows.
    shell.set_tray(TrayState { muted: true, ..state() }).unwrap();
    for press in ["the first after", "the next"] {
        assert_eq!(asked(), [UserInput::SetMute(true)], "{press}: a mute with no number");
    }
}
