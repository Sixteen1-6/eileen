//! What the shell's own events ask of the core ([`super`]'s doc, "Inputs"): the mute hotkey's
//! press and the tray's mute item each mute, and no event unmutes, approves or denies.

use eileen_contracts::core_io::UserInput;

use super::LinuxShellEvent;

/// The id of the tray item whose choice mutes (`TrayItem::id`), as `eileen-shell-win`'s.
pub const MUTE_ITEM: &str = "mute";

/// The id `register_hotkey` takes for the hotkey that mutes, as `eileen-shell-win`'s.
pub const MUTE_HOTKEY: u32 = 1;

/// What `event` asks of the core: `SetMute(true)` for a press of [`MUTE_HOTKEY`] or a choice of
/// [`MUTE_ITEM`], and nothing for any other event. Neither names a device, so neither can
/// unmute: stopping the microphone is always safe, as the owner's Windows shell has it for a
/// press or a click nothing vouches for, and starting it again waits for the device rule's Linux
/// form, as approving and denying do.
#[must_use]
pub fn mute_input(event: &LinuxShellEvent) -> Option<UserInput> {
    match event {
        LinuxShellEvent::Hotkey(MUTE_HOTKEY) => Some(UserInput::SetMute(true)),
        LinuxShellEvent::TrayChoice(item) if item == MUTE_ITEM => Some(UserInput::SetMute(true)),
        LinuxShellEvent::Hotkey(_)
        | LinuxShellEvent::TrayChoice(_)
        | LinuxShellEvent::ShortcutsBound(_)
        | LinuxShellEvent::ShortcutsRefused(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use eileen_contracts::core_io::UserInput;
    use eileen_contracts::ids::Untrusted;
    use proptest::prelude::*;

    use super::{MUTE_HOTKEY, MUTE_ITEM, mute_input};
    use crate::{BoundHotkey, DbusError, LinuxShellEvent, ShortcutId};

    /// Which shape `event` has. A shape added to `LinuxShellEvent` fails to compile here until
    /// the test below lists events of it.
    const fn shape(event: &LinuxShellEvent) -> u8 {
        match event {
            LinuxShellEvent::Hotkey(_) => 0,
            LinuxShellEvent::ShortcutsBound(_) => 1,
            LinuxShellEvent::ShortcutsRefused(_) => 2,
            LinuxShellEvent::TrayChoice(_) => 3,
        }
    }

    #[test]
    fn only_the_mute_hotkey_and_item_ask_anything_and_that_is_a_mute() {
        let bound =
            BoundHotkey { id: ShortcutId::Hotkey(MUTE_HOTKEY), trigger: Untrusted::default() };
        let refused = DbusError::Refused { what: "GlobalShortcuts binding", reason: "cancelled" };
        let mute = Some(UserInput::SetMute(true));
        let events = [
            (LinuxShellEvent::Hotkey(MUTE_HOTKEY), mute.clone()),
            (LinuxShellEvent::TrayChoice(MUTE_ITEM.to_owned()), mute),
            (LinuxShellEvent::Hotkey(0), None),
            (LinuxShellEvent::Hotkey(2), None),
            (LinuxShellEvent::Hotkey(u32::MAX), None),
            (LinuxShellEvent::TrayChoice("Mute".to_owned()), None),
            (LinuxShellEvent::TrayChoice("unmute".to_owned()), None),
            (LinuxShellEvent::TrayChoice("mute ".to_owned()), None),
            (LinuxShellEvent::TrayChoice(String::new()), None),
            (LinuxShellEvent::TrayChoice("quit".to_owned()), None),
            (LinuxShellEvent::ShortcutsBound(vec![bound]), None),
            (LinuxShellEvent::ShortcutsBound(Vec::new()), None),
            (LinuxShellEvent::ShortcutsRefused(refused), None),
        ];
        for (event, expected) in &events {
            assert_eq!(mute_input(event), *expected, "{event:?}");
        }
        let shapes: BTreeSet<u8> = events.iter().map(|(event, _input)| shape(event)).collect();
        assert_eq!(shapes.len(), 4, "events of every shape");
    }

    /// An event of any shape, with any hotkey id or tray item.
    fn any_event() -> impl Strategy<Value = LinuxShellEvent> {
        let bound = |id: u32| BoundHotkey {
            id: ShortcutId::Hotkey(id),
            trigger: Untrusted::new(format!("Press {id}")),
        };
        prop_oneof![
            any::<u32>().prop_map(LinuxShellEvent::Hotkey),
            Just(LinuxShellEvent::Hotkey(MUTE_HOTKEY)),
            ".{0,12}".prop_map(LinuxShellEvent::TrayChoice),
            Just(LinuxShellEvent::TrayChoice(MUTE_ITEM.to_owned())),
            prop::collection::vec(any::<u32>().prop_map(bound), 0..4)
                .prop_map(LinuxShellEvent::ShortcutsBound),
            Just(LinuxShellEvent::ShortcutsRefused(DbusError::Unavailable { what: "session" })),
        ]
    }

    proptest! {
        #[test]
        fn no_event_ever_asks_for_more_than_a_mute(event in any_event()) {
            let input = mute_input(&event);
            prop_assert!(
                matches!(input, None | Some(UserInput::SetMute(true))),
                "{:?} asked for {:?}",
                event,
                input
            );
        }
    }
}
