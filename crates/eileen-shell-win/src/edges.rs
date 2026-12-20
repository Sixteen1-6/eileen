//! When a device last did something, and whether that vouches for a message that followed.
//!
//! Windows' own messages for a menu command and a hotkey say nothing about who caused them.
//! The shell thread notes here when Raw Input saw a device make the click or the key press, and
//! the message counts as the user's own only when such an edge came just before it.

use eileen_contracts::core_io::UserInput;

/// How long before a message a device's edge still vouches for it, in milliseconds: the bound
/// BUILD.md section 2.9 gives the hotkey chords.
pub(crate) const VOUCH_MS: u32 = 50;

/// How many of the latest edges are kept: a click's down and up, and room for an edge that was
/// handled after the message it would otherwise hide.
const KEPT: usize = 4;

/// The latest edges a device made. Each is a message time, in the wrapping milliseconds of
/// `GetMessageTime`, and nothing else: no key, no button, no position (check 25).
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Edges {
    /// Newest first.
    times: [Option<u32>; KEPT],
}

impl Edges {
    /// Notes an edge a device made at `at`.
    pub(crate) const fn note(&mut self, at: u32) {
        self.times.rotate_right(1);
        if let Some(newest) = self.times.first_mut() {
            *newest = Some(at);
        }
    }

    /// Forgets every edge.
    pub(crate) const fn clear(&mut self) {
        self.times = [None; KEPT];
    }

    /// Whether an edge came within [`VOUCH_MS`] before a message at `at`. The edges up to `at`
    /// are spent either way, so one physical act cannot carry a second message; a later edge
    /// belongs to a message still to come and stays.
    pub(crate) fn vouch(&mut self, at: u32) -> bool {
        let mut vouched = false;
        for kept in &mut self.times {
            // The times wrap every 49.7 days, so an age is a wrapping difference, and one past
            // half the range is an edge stamped after the message.
            if let Some(age) = kept.map(|edge| at.wrapping_sub(edge)).filter(|age| *age < 1 << 31) {
                vouched |= age <= VOUCH_MS;
                *kept = None;
            }
        }
        vouched
    }
}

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

    use super::{DOUBT_MS, Doubt, Edges, VOUCH_MS};

    fn noted(times: &[u32]) -> Edges {
        let mut edges = Edges::default();
        for &at in times {
            edges.note(at);
        }
        edges
    }

    #[test]
    fn an_edge_vouches_only_just_before_the_message() {
        assert!(noted(&[1_000]).vouch(1_000), "at the same time");
        assert!(noted(&[1_000]).vouch(1_000 + VOUCH_MS), "at the bound");
        assert!(!noted(&[1_000]).vouch(1_001 + VOUCH_MS), "one millisecond past it");
        assert!(!noted(&[1_000]).vouch(999), "stamped after the message");
        assert!(!noted(&[]).vouch(1_000), "no edge at all");
        assert!(noted(&[u32::MAX - 3]).vouch(5), "the time wrapped between them");
    }

    #[test]
    fn an_edge_vouches_once_and_a_later_one_waits_for_its_own_message() {
        let mut edges = noted(&[1_000, 1_020]);
        assert!(edges.vouch(1_010), "the edge at 1 000");
        assert!(!edges.vouch(1_010), "which is spent");
        assert!(edges.vouch(1_021), "the edge at 1 020 was kept for the next message");
        assert_eq!(edges, Edges::default(), "nothing is left");
    }

    #[test]
    fn only_the_latest_edges_are_kept() {
        let mut edges = noted(&[1_000, 1_001, 1_002, 1_003, 1_004]);
        assert!(!edges.vouch(1_000), "the oldest of five made room");
        assert!(edges.vouch(1_004), "the others stayed");
        edges.note(2_000);
        edges.clear();
        assert!(!edges.vouch(2_000), "cleared");
    }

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
