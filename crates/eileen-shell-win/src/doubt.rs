//! The user's own mute when a program muted just before them.

use eileen_contracts::core_io::UserInput;

/// How long after a mute nobody vouched for a press of the user's own may still be a reaction to
/// the microphone having been on, in milliseconds. After every other mute the component gives the
/// same time (`eileen_platform::shell_component::REACTION`).
pub(crate) const DOUBT_MS: u32 = 1_000;

/// When something no device vouched for last muted, if the user has not pressed or clicked since.
/// In the wrapping milliseconds of the tick count, which message times are too.
///
/// A program can mute just as the user reaches for the hotkey to do the same. The toggle they
/// then ask for would open the microphone they meant to close.
#[derive(Debug, Default)]
pub(crate) struct Doubt(Option<u32>);

impl Doubt {
    /// What `input`, asked by a message made at `at` and judged at `now`, asks of the core in the
    /// end. The user's first toggle made before such a mute was judged, or within [`DOUBT_MS`]
    /// after, only mutes; their next one toggles again.
    ///
    /// The mute is kept by when it was judged: a message another thread sends has no time of its
    /// own, and Windows may hand a busy thread a hotkey's message before an older one.
    pub(crate) fn settle(&mut self, input: UserInput, at: u32, now: u32) -> UserInput {
        if input == UserInput::SetMute(true) {
            self.0 = Some(now);
            return input;
        }
        let over = |muted: u32| at.wrapping_sub(muted).wrapping_sub(DOUBT_MS + 1) < 1 << 31;
        let doubtful = self.0.take().is_some_and(|muted| !over(muted));
        if doubtful && input == UserInput::ToggleMute { UserInput::SetMute(true) } else { input }
    }
}

#[cfg(test)]
mod tests {
    use eileen_contracts::core_io::UserInput;

    use super::{DOUBT_MS, Doubt};

    #[test]
    fn a_mute_nobody_vouched_for_does_not_turn_the_users_own_into_an_unmute() {
        let (toggle, mute) = (UserInput::ToggleMute, UserInput::SetMute(true));
        let mut doubt = Doubt::default();
        assert_eq!(doubt.settle(toggle.clone(), 900, 900), toggle, "nothing muted before it");
        assert_eq!(doubt.settle(mute.clone(), 1_000, 1_000), mute, "a program mutes");
        assert_eq!(doubt.settle(toggle.clone(), 1_100, 1_101), mute, "the user meant the same");
        assert_eq!(doubt.settle(toggle.clone(), 1_200, 1_200), toggle, "again, so they mean it");
        assert_eq!(doubt.settle(mute.clone(), 5_000, 5_000), mute, "a program mutes again");
        let late = 5_001 + DOUBT_MS;
        assert_eq!(doubt.settle(toggle.clone(), late, late), toggle, "long enough after");
    }

    #[test]
    fn a_mute_counts_from_when_it_was_judged_not_from_the_time_its_message_claims() {
        let (toggle, mute) = (UserInput::ToggleMute, UserInput::SetMute(true));
        let mut doubt = Doubt::default();
        doubt.settle(mute.clone(), 1_000, 9_000);
        assert_eq!(doubt.settle(toggle, 9_200, 9_200), mute, "a sent message's time was stale");
    }

    #[test]
    fn a_press_made_before_the_mute_but_judged_after_it_only_mutes() {
        let (toggle, mute) = (UserInput::ToggleMute, UserInput::SetMute(true));
        let mut doubt = Doubt::default();
        doubt.settle(mute.clone(), 1_010, 1_020);
        assert_eq!(doubt.settle(toggle.clone(), 1_000, 1_021), mute, "the thread was busy");
        doubt.settle(mute.clone(), 4, 4);
        assert_eq!(doubt.settle(toggle.clone(), u32::MAX - 5, 5), mute, "across the wrap");
        doubt.settle(mute, u32::MAX - 5, u32::MAX - 5);
        assert_eq!(doubt.settle(toggle.clone(), DOUBT_MS, DOUBT_MS), toggle, "and long after it");
    }
}
