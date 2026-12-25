//! What the shell's own events ask of the core ([`super`]'s doc, "Inputs"): the mute hotkey's
//! press mutes and unmutes, the tray's mute item only mutes, and no event approves or denies.

use std::time::Duration;

use eileen_contracts::core_io::UserInput;
use eileen_contracts::hud::MuteSeen;
use eileen_contracts::ids::{MonoTime, PressId};

use super::LinuxShellEvent;

/// The id of the tray item whose choice mutes (`TrayItem::id`), as `eileen-shell-win`'s.
pub const MUTE_ITEM: &str = "mute";

/// The id `register_hotkey` takes for the hotkey that mutes and unmutes, as `eileen-shell-win`'s.
pub const MUTE_HOTKEY: u32 = 1;

/// How long after a mute no press asked for a press of the user's may still be a reaction to the
/// microphone having been on: `eileen-shell-win`'s `DOUBT_MS`.
const DOUBT: Duration = Duration::from_secs(1);

/// Whether `event` asks anything of the core: a press of [`MUTE_HOTKEY`] and a choice of
/// [`MUTE_ITEM`] do, a mute each unless [`Unmuting`] settles that the press may unmute, and no
/// other event does. The press is the portal's, so the user's as far as Linux can tell (BUILD.md
/// section 2.9); a choice can be any program's on the session bus, so it only mutes, which is
/// always safe. No event approves or denies.
fn asks(event: &LinuxShellEvent) -> bool {
    match event {
        LinuxShellEvent::Hotkey { id, .. } => *id == MUTE_HOTKEY,
        LinuxShellEvent::TrayChoice(item) => item == MUTE_ITEM,
        LinuxShellEvent::ShortcutsBound(_) | LinuxShellEvent::ShortcutsRefused(_) => false,
    }
}

/// What settles whether a press unmutes: the mute the tray shows, by the number the core gave it
/// (`MuteMark::epoch`), and when something no press asked for last muted, if no press has come
/// since.
///
/// A press may unmute only a mute the tray has shown by the time it was made, and not again until
/// the tray shows what that did or a press has muted. It names that mute (`MutePress`), and the
/// core unmutes only while its mute is still that one, so a mute that the tray has yet to show is
/// not undone. The first made before a mute that no press asked for, or within [`DOUBT`] after,
/// only mutes, as `eileen-shell-win`'s `Doubt` has it; the next may unmute again. A press too soon
/// after the one before it, as a doubled one is, comes here with no `made` and only mutes.
///
/// It lives as long as the shell, past any session of the portal's and any holder, and so do the
/// presses' numbers. A core that starts again comes with a new shell, since the driver runs one
/// core with one start of each component, so nothing here outlives the core's own numbers.
#[derive(Debug, Default)]
pub(super) struct Unmuting {
    /// The number of the mute the tray shows, and since when it has: `None` while it shows none,
    /// as while no watcher has its item, and for a root that does not follow the core, which
    /// leaves every press a mute.
    muted: Option<(u64, MonoTime)>,
    /// Whether the last press may have unmuted and the tray has shown no change since, so `muted`
    /// may be out of date.
    unmuted: bool,
    /// Whether a press asked for the mute the tray is to show next.
    pressed: bool,
    /// When a mute no press asked for was last seen, if no press has come since.
    doubt: Option<MonoTime>,
    /// The next `MutePress`'s number: above every one before it, and every one the core answered.
    next_press: u64,
}

impl Unmuting {
    /// Takes the number of the mute the tray shows, or that it shows none, at `now`: the tray
    /// holder's word, and `set_tray`'s for an unmute. A mute that no press of the hotkey asked for,
    /// such as a choice of the tray's, a spoken one, one that took the place of the mute shown
    /// before, or one a new watcher shows again with no press while none did, starts the doubt.
    pub(super) fn shown(&mut self, mute: Option<u64>, now: MonoTime) {
        if mute == self.muted.map(|(epoch, _since)| epoch) {
            return;
        }
        self.muted = mute.map(|epoch| (epoch, now));
        self.unmuted = false;
        if mute.is_some() && !std::mem::take(&mut self.pressed) {
            self.doubt = Some(now);
        }
    }

    /// Takes the last press the core has answered (`MuteMark::answers`): the next is numbered
    /// above it.
    pub(super) fn answered(&mut self, press: Option<PressId>) {
        if let Some(PressId(answered)) = press {
            self.next_press = self.next_press.max(answered.saturating_add(1));
        }
    }

    /// What `event`, judged at `now`, asks of the core: nothing, a mute, or, for a press that may
    /// unmute, a `MutePress` naming the mute the tray showed when it was made.
    pub(super) fn settle(&mut self, event: &LinuxShellEvent, now: MonoTime) -> Option<UserInput> {
        if !asks(event) {
            return None;
        }
        let LinuxShellEvent::Hotkey { made, .. } = event else {
            self.doubt = Some(now);
            return Some(UserInput::SetMute(true));
        };
        let over = |muted: MonoTime| {
            made.is_some_and(|made| Duration::from_nanos(made.0.saturating_sub(muted.0)) > DOUBT)
        };
        let doubtful = self.doubt.take().is_some_and(|muted| !over(muted));
        let known = self.muted.filter(|_mute| !self.unmuted);
        self.pressed = known.is_none();
        let seen = known.filter(|(_epoch, since)| made.is_some_and(|made| made >= *since));
        let seen = seen.filter(|_mute| !doubtful);
        self.unmuted = seen.is_some();
        let Some((epoch, _since)) = seen else { return Some(UserInput::SetMute(true)) };
        let press = PressId(self.next_press);
        self.next_press = self.next_press.saturating_add(1);
        Some(UserInput::MutePress { press, seen: Some(MuteSeen { muted: true, epoch }) })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use eileen_contracts::core_io::UserInput;
    use eileen_contracts::hud::MuteSeen;
    use eileen_contracts::ids::{MonoTime, PressId, Untrusted};
    use proptest::prelude::*;

    use super::{MUTE_HOTKEY, MUTE_ITEM, Unmuting};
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

    /// The most a press asks: to unmute the core's mute `epoch`, as its press `press`.
    fn unmute(press: u64, epoch: u64) -> UserInput {
        let seen = Some(MuteSeen { muted: true, epoch });
        UserInput::MutePress { press: PressId(press), seen }
    }

    /// The most any other event asks.
    const MUTE: Option<UserInput> = Some(UserInput::SetMute(true));

    #[test]
    fn only_a_vouched_for_press_of_the_mute_hotkey_asks_for_more_than_a_mute() {
        let bound =
            BoundHotkey { id: ShortcutId::Hotkey(MUTE_HOTKEY), trigger: Untrusted::default() };
        let refused = DbusError::Refused { what: "GlobalShortcuts binding", reason: "cancelled" };
        let events = [
            (press(MUTE_HOTKEY, 9_000), Some(unmute(0, 5))),
            (UNSURE, MUTE),
            (choice(MUTE_ITEM), MUTE),
            (press(0, 9_000), None),
            (press(2, 9_000), None),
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
            // The tray has shown the core muted for long, so nothing else is in doubt.
            let input = muted_since(0, 5).settle(event, at(9_000));
            assert_eq!(input, *expected, "{event:?}");
        }
        let shapes: BTreeSet<u8> = events.iter().map(|(event, _input)| shape(event)).collect();
        assert_eq!(shapes.len(), 5, "events of every shape");
    }

    /// The core's mute `epoch` as the tray shows it, and the shell's answers to each event after.
    fn muted_since(ms: u64, epoch: u64) -> Unmuting {
        let mut unmuting = Unmuting::default();
        unmuting.shown(Some(epoch), at(ms));
        unmuting
    }

    #[test]
    fn a_press_unmutes_only_a_mute_the_tray_has_shown() {
        let mut unmuting = Unmuting::default();
        assert_eq!(unmuting.settle(&press(1, 0), at(0)), MUTE, "not known to be muted");
        assert_eq!(unmuting.settle(&press(1, 650), at(650)), MUTE, "nor shown muted yet");
        unmuting.shown(Some(1), at(700));
        assert_eq!(unmuting.settle(&press(1, 699), at(701)), MUTE, "made before it was shown");
        let own = unmuting.settle(&press(1, 1_400), at(1_400));
        assert_eq!(own, Some(unmute(0, 1)), "the user's own, shown");
        unmuting.shown(None, at(1_500));
        assert_eq!(unmuting.settle(&press(1, 9_000), at(9_000)), MUTE, "the microphone is on");
        unmuting.shown(Some(3), at(9_100));
        assert_eq!(unmuting.settle(&UNSURE, at(9_200)), MUTE, "a press its times do not vouch for");
    }

    #[test]
    fn a_second_press_before_the_tray_shows_the_first_ones_unmute_mutes() {
        let mut unmuting = muted_since(0, 1);
        let first = unmuting.settle(&press(1, 2_000), at(2_000));
        assert_eq!(first, Some(unmute(0, 1)), "the first unmutes");
        assert_eq!(unmuting.settle(&press(1, 2_700), at(2_700)), MUTE, "whatever the core has");
        // The core went from muted to on and back, and the tray has shown neither: the press names
        // the mute it shows, which the core no longer has, so it mutes.
        let third = unmuting.settle(&press(1, 3_400), at(3_400));
        assert_eq!(third, Some(unmute(1, 1)), "the old mute, not the new one");
        unmuting.shown(None, at(3_450));
        assert_eq!(unmuting.settle(&press(1, 4_100), at(4_100)), MUTE, "shown on");
        unmuting.shown(Some(5), at(4_150));
        let own = unmuting.settle(&press(1, 4_800), at(4_800));
        assert_eq!(own, Some(unmute(2, 5)), "the user's own mute");
    }

    #[test]
    fn a_mute_drawn_in_place_of_another_is_one_the_user_has_yet_to_see() {
        let mut unmuting = muted_since(0, 1);
        // Something else unmuted the core and muted it again, and the tray drew the last alone.
        unmuting.shown(Some(3), at(5_000));
        let before = unmuting.settle(&press(1, 4_999), at(5_001));
        assert_eq!(before, MUTE, "made while the tray showed the old one");
        let after = unmuting.settle(&press(1, 5_700), at(5_700));
        assert_eq!(after, Some(unmute(0, 3)), "again, so they mean it, and it names the new one");
        let mut unmuting = muted_since(0, 1);
        unmuting.shown(Some(3), at(5_000));
        let soon = unmuting.settle(&press(1, 6_000), at(6_000));
        assert_eq!(soon, MUTE, "within a second of a mute no press asked for");
        // The user's own: unmuted and muted again before the tray drew either.
        let mut unmuting = muted_since(0, 1);
        assert_eq!(
            unmuting.settle(&press(1, 2_000), at(2_000)),
            Some(unmute(0, 1)),
            "the user unmutes"
        );
        assert_eq!(unmuting.settle(&press(1, 2_700), at(2_700)), MUTE, "and mutes");
        unmuting.shown(Some(3), at(2_800));
        let own = unmuting.settle(&press(1, 3_400), at(3_400));
        assert_eq!(own, Some(unmute(1, 3)), "their own mute leaves no doubt");
    }

    #[test]
    fn a_press_is_numbered_above_the_last_and_above_the_last_the_core_answered() {
        let mut unmuting = Unmuting::default();
        let mut next = |answered: Option<u64>, ms: u64| {
            unmuting.answered(answered.map(PressId));
            unmuting.shown(None, at(ms));
            unmuting.shown(Some(ms), at(ms));
            let mute = unmuting.settle(&choice(MUTE_ITEM), at(ms));
            assert_eq!(mute, MUTE, "which takes no number");
            unmuting.settle(&press(1, ms + 2_000), at(ms + 2_000))
        };
        assert_eq!(next(None, 0), Some(unmute(0, 0)), "the first");
        assert_eq!(
            next(None, 10_000),
            Some(unmute(1, 10_000)),
            "above the one before, unanswered yet"
        );
        assert_eq!(
            next(Some(0), 20_000),
            Some(unmute(2, 20_000)),
            "an older answer takes none back"
        );
        assert_eq!(next(Some(7), 30_000), Some(unmute(8, 30_000)), "above one it never made");
        assert_eq!(next(None, 40_000), Some(unmute(9, 40_000)), "and on from there");
    }

    #[test]
    fn a_mute_no_press_asked_for_does_not_turn_the_users_own_into_an_unmute() {
        // Shown muted, which a spoken mute or another program asked for.
        let mut unmuting = muted_since(1_000, 1);
        assert_eq!(unmuting.settle(&press(1, 1_100), at(1_101)), MUTE, "the user meant the same");
        let again = unmuting.settle(&press(1, 1_800), at(1_800));
        assert_eq!(again, Some(unmute(0, 1)), "again, so they mean it");
        // The tray's item, which any program can choose.
        assert_eq!(unmuting.settle(&choice(MUTE_ITEM), at(5_000)), MUTE, "a program mutes again");
        assert_eq!(unmuting.settle(&press(1, 6_000), at(6_000)), MUTE, "a second after at most");
        assert_eq!(unmuting.settle(&choice(MUTE_ITEM), at(7_000)), MUTE, "and again");
        let after = unmuting.settle(&press(1, 8_001), at(8_001));
        assert_eq!(after, Some(unmute(1, 1)), "long enough after");
        // Between the two the user pressed too, which the choice before it still leaves in doubt.
        let mut unmuting = Unmuting::default();
        assert_eq!(unmuting.settle(&press(1, 0), at(0)), MUTE, "the user mutes");
        assert_eq!(unmuting.settle(&choice(MUTE_ITEM), at(10)), MUTE, "and a program");
        unmuting.shown(Some(1), at(20));
        assert_eq!(unmuting.settle(&press(1, 30), at(30)), MUTE, "the user pressed before it");
    }

    #[test]
    fn a_spoken_mute_after_a_press_that_unmuted_leaves_the_users_own_in_doubt() {
        let mut unmuting = muted_since(0, 1);
        assert_eq!(
            unmuting.settle(&press(1, 2_000), at(2_000)),
            Some(unmute(0, 1)),
            "the user unmutes"
        );
        unmuting.shown(None, at(2_010));
        // No press and no choice between: the user said it, or the core did it on its own.
        unmuting.shown(Some(3), at(5_000));
        assert_eq!(
            unmuting.settle(&press(1, 5_900), at(5_900)),
            MUTE,
            "they may have meant it too"
        );
        let again = unmuting.settle(&press(1, 6_600), at(6_600));
        assert_eq!(again, Some(unmute(1, 3)), "again, so they mean it");
    }

    #[test]
    fn a_mute_shown_again_is_in_doubt_unless_a_press_came_while_none_showed_it() {
        let mut unmuting = muted_since(0, 1);
        unmuting.shown(None, at(2_000));
        unmuting.shown(Some(1), at(7_000));
        assert_eq!(unmuting.settle(&press(1, 7_001), at(7_001)), MUTE, "no press asked for it");
        let mut unmuting = muted_since(0, 1);
        unmuting.shown(None, at(2_000));
        assert_eq!(unmuting.settle(&press(1, 3_000), at(3_000)), MUTE, "no tray shows the mute");
        unmuting.shown(Some(1), at(7_000));
        let asked = unmuting.settle(&press(1, 7_001), at(7_001));
        assert_eq!(asked, Some(unmute(0, 1)), "the press asked for it");
    }

    #[test]
    fn a_press_made_before_the_mute_but_judged_after_it_only_mutes() {
        let mut unmuting = muted_since(1_020, 1);
        assert_eq!(unmuting.settle(&press(1, 1_000), at(2_000)), MUTE, "read late");
        let mut unmuting = muted_since(1_020, 1);
        assert_eq!(unmuting.settle(&press(1, 2_020), at(2_900)), MUTE, "made in the second after");
        let mut unmuting = muted_since(1_020, 1);
        assert_eq!(unmuting.settle(&UNSURE, at(9_000)), MUTE, "nothing says when it was made");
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
        /// asks to unmute only as a press of the mute hotkey its times vouch for, the mute the tray
        /// shows by then and no other, each numbered above the last.
        #[test]
        fn no_event_ever_asks_for_more_than_a_mute_but_the_mute_hotkeys_press(
            steps in prop::collection::vec(
                (any_event(), any::<Option<Option<u64>>>(), any::<u64>()),
                1..8,
            )
        ) {
            let mut unmuting = Unmuting::default();
            let (mut mute, mut last) = (None, None);
            for (event, shown, now) in steps {
                if let Some(shown) = shown {
                    unmuting.shown(shown, MonoTime(now));
                    mute = shown;
                }
                let pressed =
                    matches!(event, LinuxShellEvent::Hotkey { id: MUTE_HOTKEY, made: Some(_) });
                let input = unmuting.settle(&event, MonoTime(now));
                let allowed = match &input {
                    None | Some(UserInput::SetMute(true)) => true,
                    Some(UserInput::MutePress { press, seen: Some(seen) }) => {
                        let above = last.replace(*press) < Some(*press);
                        pressed && above && seen.muted && mute == Some(seen.epoch)
                    }
                    Some(_) => false,
                };
                prop_assert!(allowed, "{:?} asked for {:?}, shown: {:?}", event, input, mute);
            }
        }
    }
}
