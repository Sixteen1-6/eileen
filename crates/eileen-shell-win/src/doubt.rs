//! The user's own mute when a program muted just before them.

use eileen_contracts::core_io::UserInput;

/// How long after a mute nobody vouched for a press of the user's own may still be a reaction to
/// the microphone having been on, in milliseconds.
pub(crate) const DOUBT_MS: u32 = 1_000;

/// When something no device vouched for last muted, if the user has not pressed or clicked since.
///
/// A program can mute just as the user reaches for the hotkey to do the same. The toggle they
/// then ask for would open the microphone they meant to close.
#[derive(Debug, Default)]
pub(crate) struct Doubt(Option<u32>);

impl Doubt {
    /// What `input`, asked by a message at `at`, asks of the core in the end. The user's first
    /// toggle within [`DOUBT_MS`] of such a mute only mutes; their next one toggles again.
    pub(crate) fn settle(&mut self, input: UserInput, at: u32) -> UserInput {
        if input == UserInput::SetMute(true) {
            self.0 = Some(at);
            return input;
        }
        let doubtful = self.0.take().is_some_and(|muted| at.wrapping_sub(muted) <= DOUBT_MS);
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
        assert_eq!(doubt.settle(toggle.clone(), 900), toggle, "nothing muted before it");
        assert_eq!(doubt.settle(mute.clone(), 1_000), mute, "a program mutes");
        assert_eq!(doubt.settle(toggle.clone(), 1_100), mute, "the user meant to do the same");
        assert_eq!(doubt.settle(toggle.clone(), 1_200), toggle, "pressed again, they mean it");
        assert_eq!(doubt.settle(mute.clone(), 5_000), mute, "a program mutes again");
        assert_eq!(doubt.settle(toggle.clone(), 5_001 + DOUBT_MS), toggle, "long enough after");
    }
}
