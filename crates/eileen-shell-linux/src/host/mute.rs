//! What the shell's own events ask of the core ([`super`]'s doc, "Inputs"): the mute hotkey's
//! press mutes and unmutes, the tray's mute item only mutes, and no event approves or denies.

use std::time::Duration;

use eileen_contracts::core_io::UserInput;
use eileen_contracts::ids::MonoTime;

use super::LinuxShellEvent;

/// The id of the tray item whose choice mutes (`TrayItem::id`), as `eileen-shell-win`'s.
pub const MUTE_ITEM: &str = "mute";

/// The id `register_hotkey` takes for the hotkey that mutes and unmutes, as `eileen-shell-win`'s.
pub const MUTE_HOTKEY: u32 = 1;

/// How long after a mute no press asked for a press of the user's may still be a reaction to the
/// microphone having been on: `eileen-shell-win`'s `DOUBT_MS`.
const DOUBT: Duration = Duration::from_secs(1);

/// What `event` asks of the core on its own, before [`Unmuting`] settles it: `ToggleMute` for a
/// press of [`MUTE_HOTKEY`] whose times vouch for it ([`LinuxShellEvent::Hotkey`]'s `made`),
/// `SetMute(true)` for any other press of it and for a choice of [`MUTE_ITEM`], and nothing for
/// any other event. The press is the portal's, so the user's as far as Linux can tell (BUILD.md
/// section 2.9); a choice can be any program's on the session bus, so it only mutes, which is
/// always safe. No event approves or denies.
fn mute_input(event: &LinuxShellEvent) -> Option<UserInput> {
    match event {
        LinuxShellEvent::Hotkey { id: MUTE_HOTKEY, made: Some(_) } => Some(UserInput::ToggleMute),
        LinuxShellEvent::Hotkey { id: MUTE_HOTKEY, made: None } => Some(UserInput::SetMute(true)),
        LinuxShellEvent::TrayChoice(item) if item == MUTE_ITEM => Some(UserInput::SetMute(true)),
        LinuxShellEvent::Hotkey { .. }
        | LinuxShellEvent::TrayChoice(_)
        | LinuxShellEvent::ShortcutsBound(_)
        | LinuxShellEvent::ShortcutsRefused(_) => None,
    }
}

/// What settles whether a press unmutes: whether the tray shows the core muted, and when something
/// no press asked for last muted, if no press has come since.
///
/// A toggle flips whatever the core has once it gets there, so a press made to mute would open
/// the microphone if a mute of another's overtook it. So a press toggles only a mute the tray has
/// shown by the time it was made, and not again until the tray shows what that did or a press has
/// muted. The first made before a mute that no press asked for, or within [`DOUBT`] after, only
/// mutes, as `eileen-shell-win`'s `Doubt` has it; the next toggles again. A press too soon after
/// the one before it, as a doubled one is, comes here with no `made` and only mutes.
#[derive(Debug, Default)]
pub(super) struct Unmuting {
    /// Since when the tray has shown the core muted: `None` while it does not, as while no watcher
    /// has its item, and for a root that does not follow the core, which leaves every press a mute.
    muted: Option<MonoTime>,
    /// Whether the last press toggled and the tray has shown no change since, so `muted` may be
    /// out of date.
    toggled: bool,
    /// Whether a press asked for the mute the tray is to show next.
    pressed: bool,
    /// When a mute no press asked for was last seen, if no press has come since.
    doubt: Option<MonoTime>,
}

impl Unmuting {
    /// Takes whether the tray shows the core muted, at `now`: the tray holder's word, and
    /// `set_tray`'s for an unmute. A mute that no press of the hotkey asked for, such as a choice of
    /// the tray's, a spoken one, or one a new watcher shows again with no press while none did,
    /// starts the doubt.
    pub(super) fn shown(&mut self, muted: bool, now: MonoTime) {
        if muted == self.muted.is_some() {
            return;
        }
        self.muted = muted.then_some(now);
        self.toggled = false;
        if muted && !std::mem::take(&mut self.pressed) {
            self.doubt = Some(now);
        }
    }

    /// What `event`, judged at `now`, asks of the core in the end: [`mute_input`]'s answer, with a
    /// toggle left only to a press that may unmute what the tray shows muted.
    pub(super) fn settle(&mut self, event: &LinuxShellEvent, now: MonoTime) -> Option<UserInput> {
        let input = mute_input(event)?;
        let LinuxShellEvent::Hotkey { made, .. } = event else {
            self.doubt = Some(now);
            return Some(input);
        };
        let over = |muted: MonoTime| {
            made.is_some_and(|made| Duration::from_nanos(made.0.saturating_sub(muted.0)) > DOUBT)
        };
        let doubtful = self.doubt.take().is_some_and(|muted| !over(muted));
        let known_muted = self.muted.filter(|_since| !self.toggled);
        self.pressed = known_muted.is_none();
        let seen = made.zip(known_muted).is_some_and(|(made, since)| made >= since);
        self.toggled = seen && !doubtful && input == UserInput::ToggleMute;
        Some(if self.toggled { input } else { UserInput::SetMute(true) })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use eileen_contracts::core_io::UserInput;
    use eileen_contracts::ids::{MonoTime, Untrusted};
    use proptest::prelude::*;

    use super::{MUTE_HOTKEY, MUTE_ITEM, Unmuting, mute_input};
    use crate::{BoundHotkey, DbusError, LinuxShellEvent, ShortcutId};

    /// Which shape `event` has. A shape added to `LinuxShellEvent` fails to compile here until
    /// the test below lists events of it.
    const fn shape(event: &LinuxShellEvent) -> u8 {
        match event {
            LinuxShellEvent::Hotkey { made: Some(_), .. } => 0,
            LinuxShellEvent::Hotkey { made: None, .. } => 1,
            LinuxShellEvent::ShortcutsBound(_) => 2,
            LinuxShellEvent::ShortcutsRefused(_) => 3,
            LinuxShellEvent::TrayChoice(_) => 4,
        }
    }

    /// A time `ms` milliseconds in.
    const fn at(ms: u64) -> MonoTime {
        MonoTime(ms * 1_000_000)
    }

    /// A press of the hotkey `id` made `ms` milliseconds in.
    fn press(id: u32, ms: u64) -> LinuxShellEvent {
        LinuxShellEvent::Hotkey { id, made: Some(at(ms)) }
    }

    /// A press of the mute hotkey that its times do not vouch for.
    const UNSURE: LinuxShellEvent = LinuxShellEvent::Hotkey { id: MUTE_HOTKEY, made: None };

    /// A choice of the tray's item `id`.
    fn choice(id: &str) -> LinuxShellEvent {
        LinuxShellEvent::TrayChoice(id.to_owned())
    }

    #[test]
    fn only_a_vouched_for_press_of_the_mute_hotkey_asks_for_more_than_a_mute() {
        let bound =
            BoundHotkey { id: ShortcutId::Hotkey(MUTE_HOTKEY), trigger: Untrusted::default() };
        let refused = DbusError::Refused { what: "GlobalShortcuts binding", reason: "cancelled" };
        let mute = Some(UserInput::SetMute(true));
        let events = [
            (press(MUTE_HOTKEY, 0), Some(UserInput::ToggleMute)),
            (UNSURE, mute.clone()),
            (choice(MUTE_ITEM), mute),
            (press(0, 0), None),
            (press(2, 0), None),
            (LinuxShellEvent::Hotkey { id: u32::MAX, made: None }, None),
            (choice("Mute"), None),
            (choice("unmute"), None),
            (choice("mute "), None),
            (choice(""), None),
            (choice("quit"), None),
            (choice("approve"), None),
            (choice("deny"), None),
            (LinuxShellEvent::ShortcutsBound(vec![bound]), None),
            (LinuxShellEvent::ShortcutsBound(Vec::new()), None),
            (LinuxShellEvent::ShortcutsRefused(refused), None),
        ];
        for (event, expected) in &events {
            assert_eq!(mute_input(event), *expected, "{event:?}");
        }
        let shapes: BTreeSet<u8> = events.iter().map(|(event, _input)| shape(event)).collect();
        assert_eq!(shapes.len(), 5, "events of every shape");
    }

    /// The core's mute as the tray shows it, and the shell's answers to each event after.
    fn muted_since(ms: u64) -> Unmuting {
        let mut unmuting = Unmuting::default();
        unmuting.shown(true, at(ms));
        unmuting
    }

    #[test]
    fn a_press_toggles_only_a_mute_the_tray_has_shown() {
        let (toggle, mute) = (Some(UserInput::ToggleMute), Some(UserInput::SetMute(true)));
        let mut unmuting = Unmuting::default();
        assert_eq!(unmuting.settle(&press(1, 0), at(0)), mute, "not known to be muted");
        assert_eq!(unmuting.settle(&press(1, 650), at(650)), mute, "nor shown muted yet");
        unmuting.shown(true, at(700));
        assert_eq!(unmuting.settle(&press(1, 699), at(701)), mute, "made before it was shown");
        assert_eq!(unmuting.settle(&press(1, 1_400), at(1_400)), toggle, "the user's own, shown");
        unmuting.shown(false, at(1_500));
        assert_eq!(unmuting.settle(&press(1, 9_000), at(9_000)), mute, "the microphone is on");
        unmuting.shown(true, at(9_100));
        assert_eq!(unmuting.settle(&UNSURE, at(9_200)), mute, "a press its times do not vouch for");
    }

    #[test]
    fn a_second_press_before_the_tray_shows_the_first_ones_unmute_mutes() {
        let (toggle, mute) = (Some(UserInput::ToggleMute), Some(UserInput::SetMute(true)));
        let mut unmuting = muted_since(0);
        assert_eq!(unmuting.settle(&press(1, 2_000), at(2_000)), toggle, "the first unmutes");
        assert_eq!(unmuting.settle(&press(1, 2_700), at(2_700)), mute, "whatever the core has");
        // The core went from muted to on and back before the tray was told, so it is told nothing.
        assert_eq!(unmuting.settle(&press(1, 3_400), at(3_400)), toggle, "known muted again");
        unmuting.shown(false, at(3_450));
        assert_eq!(unmuting.settle(&press(1, 4_100), at(4_100)), mute, "shown on");
        unmuting.shown(true, at(4_150));
        assert_eq!(unmuting.settle(&press(1, 4_800), at(4_800)), toggle, "the user's own mute");
    }

    #[test]
    fn a_mute_no_press_asked_for_does_not_turn_the_users_own_into_an_unmute() {
        let (toggle, mute) = (Some(UserInput::ToggleMute), Some(UserInput::SetMute(true)));
        // Shown muted, which a spoken mute or another program asked for.
        let mut unmuting = muted_since(1_000);
        assert_eq!(unmuting.settle(&press(1, 1_100), at(1_101)), mute, "the user meant the same");
        assert_eq!(unmuting.settle(&press(1, 1_800), at(1_800)), toggle, "again, so they mean it");
        // The tray's item, which any program can choose.
        assert_eq!(unmuting.settle(&choice(MUTE_ITEM), at(5_000)), mute, "a program mutes again");
        assert_eq!(unmuting.settle(&press(1, 6_000), at(6_000)), mute, "a second after at most");
        assert_eq!(unmuting.settle(&choice(MUTE_ITEM), at(7_000)), mute, "and again");
        assert_eq!(unmuting.settle(&press(1, 8_001), at(8_001)), toggle, "long enough after");
        // Between the two the user pressed too, which the choice before it still leaves in doubt.
        let mut unmuting = Unmuting::default();
        assert_eq!(unmuting.settle(&press(1, 0), at(0)), mute, "the user mutes");
        assert_eq!(unmuting.settle(&choice(MUTE_ITEM), at(10)), mute, "and a program");
        unmuting.shown(true, at(20));
        assert_eq!(unmuting.settle(&press(1, 30), at(30)), mute, "the user pressed before it");
    }

    #[test]
    fn a_spoken_mute_after_a_press_that_unmuted_leaves_the_users_own_in_doubt() {
        let (toggle, mute) = (Some(UserInput::ToggleMute), Some(UserInput::SetMute(true)));
        let mut unmuting = muted_since(0);
        assert_eq!(unmuting.settle(&press(1, 2_000), at(2_000)), toggle, "the user unmutes");
        unmuting.shown(false, at(2_010));
        // No press and no choice between: the user said it, or the core did it on its own.
        unmuting.shown(true, at(5_000));
        assert_eq!(
            unmuting.settle(&press(1, 5_900), at(5_900)),
            mute,
            "they may have meant it too"
        );
        assert_eq!(unmuting.settle(&press(1, 6_600), at(6_600)), toggle, "again, so they mean it");
    }

    #[test]
    fn a_mute_shown_again_is_in_doubt_unless_a_press_came_while_none_showed_it() {
        let (toggle, mute) = (Some(UserInput::ToggleMute), Some(UserInput::SetMute(true)));
        let mut unmuting = muted_since(0);
        unmuting.shown(false, at(2_000));
        unmuting.shown(true, at(7_000));
        assert_eq!(unmuting.settle(&press(1, 7_001), at(7_001)), mute, "no press asked for it");
        let mut unmuting = muted_since(0);
        unmuting.shown(false, at(2_000));
        assert_eq!(unmuting.settle(&press(1, 3_000), at(3_000)), mute, "no tray shows the mute");
        unmuting.shown(true, at(7_000));
        assert_eq!(unmuting.settle(&press(1, 7_001), at(7_001)), toggle, "the press asked for it");
    }

    #[test]
    fn a_press_made_before_the_mute_but_judged_after_it_only_mutes() {
        let mute = Some(UserInput::SetMute(true));
        let mut unmuting = muted_since(1_020);
        assert_eq!(unmuting.settle(&press(1, 1_000), at(2_000)), mute, "read late");
        let mut unmuting = muted_since(1_020);
        assert_eq!(unmuting.settle(&press(1, 2_020), at(2_900)), mute, "made in the second after");
        let mut unmuting = muted_since(1_020);
        assert_eq!(unmuting.settle(&UNSURE, at(9_000)), mute, "nothing says when it was made");
    }

    /// An event of any shape, with any hotkey id or tray item.
    fn any_event() -> impl Strategy<Value = LinuxShellEvent> {
        let bound = |id: u32| BoundHotkey {
            id: ShortcutId::Hotkey(id),
            trigger: Untrusted::new(format!("Press {id}")),
        };
        let hotkey = |(id, made): (u32, Option<u64>)| LinuxShellEvent::Hotkey {
            id,
            made: made.map(MonoTime),
        };
        let mute = move |made: Option<u64>| hotkey((MUTE_HOTKEY, made));
        prop_oneof![
            any::<(u32, Option<u64>)>().prop_map(hotkey),
            any::<Option<u64>>().prop_map(mute),
            ".{0,12}".prop_map(LinuxShellEvent::TrayChoice),
            prop::sample::select(vec![MUTE_ITEM, "unmute", "approve", "deny"]).prop_map(choice),
            prop::collection::vec(any::<u32>().prop_map(bound), 0..4)
                .prop_map(LinuxShellEvent::ShortcutsBound),
            Just(LinuxShellEvent::ShortcutsRefused(DbusError::Unavailable { what: "session" })),
        ]
    }

    proptest! {
        /// Whatever came before it, no event approves, denies or sets the microphone on, and one
        /// toggles only as a press of the mute hotkey its times vouch for, while the tray shows
        /// the core muted.
        #[test]
        fn no_event_ever_asks_for_more_than_a_mute_but_the_mute_hotkeys_press(
            steps in prop::collection::vec((any_event(), any::<Option<bool>>(), any::<u64>()), 1..8)
        ) {
            let mut unmuting = Unmuting::default();
            let mut muted = false;
            for (event, shown, now) in steps {
                if let Some(shown) = shown {
                    unmuting.shown(shown, MonoTime(now));
                    muted = shown;
                }
                let pressed =
                    matches!(event, LinuxShellEvent::Hotkey { id: MUTE_HOTKEY, made: Some(_) });
                let input = unmuting.settle(&event, MonoTime(now));
                let allowed = match &input {
                    None | Some(UserInput::SetMute(true)) => true,
                    Some(UserInput::ToggleMute) => pressed && muted,
                    Some(_) => false,
                };
                prop_assert!(allowed, "{:?} asked for {:?}, muted: {}", event, input, muted);
            }
        }
    }
}
