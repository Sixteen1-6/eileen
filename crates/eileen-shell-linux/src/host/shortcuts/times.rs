//! When a hotkey's press was made, as its `Activated` signals' own times tell. A press may unmute
//! only when they do (`super::super::mute`): the holder may read a signal late, and GNOME sends
//! `Activated` again while a key is held.
//!
//! The portal gives each signal the time of its key event, in milliseconds from a base it does
//! not say (GNOME 50 passes on mutter's event time). So one time alone says nothing, and each is
//! compared with those the session's earlier signals gave. What that cannot show is a delay that
//! every signal of the session has had so far.

use std::time::Duration;

use eileen_contracts::ids::MonoTime;

use super::PRESS_GAP;

/// How much later than the session's promptest signal one may be read, for its press to count as
/// made just now. As long as the doubt a press meets after a mute it did not ask for.
const LATE: Duration = Duration::from_secs(1);

/// How far apart two `Activated` of a hotkey are, with no `Deactivated` between, before the second
/// cannot be the held key's first repeat: past the longest delay GNOME's Settings offer, 2 s.
const HELD: Duration = Duration::from_millis(2_500);

/// How far a time falls when GNOME's 32 bits of milliseconds start over, at the least: half their
/// range. One that falls by less is an old signal's.
const WRAP: u64 = 1 << 31;

/// What the hotkeys' `Activated` signals of one session have said of time.
#[derive(Debug, Default)]
pub(super) struct Times(Option<Heard>);

/// The latest signal's own time, in milliseconds, and how far behind its own time the promptest
/// was read. The two clocks' bases differ, so that is a difference between readings and no delay.
#[derive(Debug, Clone, Copy)]
struct Heard {
    latest: u64,
    least: i128,
}

impl Times {
    /// Takes the `Activated` that says `time`, read at `at`, of a hotkey that was `up`: let go, or
    /// never pressed, in this session. Answers when its press was made, by the reader's clock, or
    /// `None` when the times do not vouch for a press made just now:
    ///
    /// - the session's first, which nothing says is not late, or a repeat of a key held since the
    ///   session before;
    /// - one whose time is not past the latest's, which is a replay and measures nothing after it,
    ///   or a portal that gives none. Only one that fell by [`WRAP`] or more is the first of a new
    ///   count, as the session's first is;
    /// - one read more than [`LATE`] behind the promptest;
    /// - one up to [`PRESS_GAP`] after the latest: a key that bounced, or a press doubled by
    ///   accident;
    /// - one of a hotkey not seen let go, up to [`HELD`] after the latest: a held key's repeat.
    pub(super) fn activated(&mut self, time: u64, at: MonoTime, up: bool) -> Option<MonoTime> {
        let read = Duration::from_nanos(at.0);
        let behind = i128::try_from(read.as_millis()).ok()? - i128::from(time);
        let first = Heard { latest: time, least: behind };
        let heard = self.0.get_or_insert(first);
        if time <= heard.latest {
            if heard.latest - time >= WRAP {
                *heard = first;
            }
            return None;
        }
        let since = Duration::from_millis(time - heard.latest);
        *heard = Heard { latest: time, least: heard.least.min(behind) };
        let late = Duration::from_millis(u64::try_from(behind - heard.least).ok()?);
        let pressed = since > if up { PRESS_GAP } else { HELD };
        let made = read.checked_sub(late).filter(|_made| pressed && late <= LATE)?;
        u64::try_from(made.as_nanos()).ok().map(MonoTime)
    }
}

#[cfg(test)]
mod tests {
    use eileen_contracts::ids::MonoTime;

    use super::Times;

    /// What a session's times answer for each `(time, read, up)`, all in milliseconds, in turn.
    fn made(signals: &[(u64, u64, bool)]) -> Vec<Option<u64>> {
        let mut times = Times::default();
        let mut made = |&(time, read, up): &(u64, u64, bool)| {
            let made = times.activated(time, MonoTime(read * 1_000_000), up)?;
            Some(made.0 / 1_000_000)
        };
        signals.iter().map(&mut made).collect()
    }

    #[test]
    fn a_press_is_vouched_for_by_the_times_of_the_signals_before_it() {
        // The portal's base is far from the reader's, either way.
        for base in [0, 7_000_000, u64::MAX - 10_000] {
            let answers = made(&[
                (base + 100, 5_100, true),
                (base + 1_100, 6_100, true),
                (base + 1_701, 6_701, true),
            ]);
            assert_eq!(answers, [None, Some(6_100), Some(6_701)], "from {base}: all but the first");
        }
    }

    #[test]
    fn a_doubled_press_is_not_vouched_for() {
        // A key that bounced, one pressed twice by accident, and the user's next press.
        let doubled = [(0, 0, true), (3_000, 3_000, true), (3_020, 3_020, true)];
        assert_eq!(made(&doubled), [None, Some(3_000), None], "20 ms after");
        let gap = [(0, 0, true), (600, 600, true), (1_201, 1_201, true)];
        assert_eq!(made(&gap), [None, None, Some(1_201)], "the whole gap after, then past it");
        // The signals' own times tell, however far apart they were read.
        let apart = [(0, 0, true), (3_000, 3_000, true), (3_300, 3_900, true)];
        assert_eq!(made(&apart), [None, Some(3_000), None], "read past the gap");
    }

    #[test]
    fn a_press_read_late_was_made_earlier_and_past_a_second_is_not_vouched_for() {
        let signals =
            [(1_000, 0, true), (2_000, 1_400, true), (4_000, 4_000, true), (9_000, 9_001, true)];
        // 0, 400, 1000 and 1001 ms later than the first was read.
        assert_eq!(made(&signals), [None, Some(1_000), Some(3_000), None], "made, not read");
        let after_a_late_first = [(1_000, 3_000, true), (9_000, 8_000, true), (9_700, 9_701, true)];
        assert_eq!(
            made(&after_a_late_first),
            [None, Some(8_000), None],
            "the promptest is the measure, whichever it was"
        );
    }

    #[test]
    fn a_replayed_time_is_not_vouched_for_nor_one_from_a_portal_that_gives_none() {
        let first = [(500, 0, true), (1_500, 1_000, true)];
        let again = [first[1], (1_500, 1_001, true), (500, 1_002, true)];
        assert_eq!(made(&[first[0], again[0], again[1], again[2]])[1..], [Some(1_000), None, None]);
        // Two in their order, as one signal after another: the first is no measure of the second.
        let pair = [first[0], first[1], (500, 9_000, true), (1_500, 10_000, true)];
        assert_eq!(made(&pair), [None, Some(1_000), None, None], "heard before, both of them");
        let then_new = [pair[0], pair[1], pair[2], pair[3], (20_500, 20_000, true)];
        assert_eq!(made(&then_new)[4], Some(20_000), "and a new press counts after them");
        let replayed_late = [(500, 0, true), (500, 5_000, true), (1_500, 6_000, true)];
        assert_eq!(made(&replayed_late), [None; 3], "which is no measure of a prompt one");
        assert_eq!(made(&[(0, 0, true), (0, 5_000, true)]), [None, None], "no times at all");
        // GNOME's times have 32 bits, so they start over after 49.7 days.
        let over = [(u64::from(u32::MAX), 0, true), (10, 11, true), (3_010, 3_011, true)];
        assert_eq!(made(&over), [None, None, Some(3_011)], "one press, then as before");
    }

    #[test]
    fn a_repeat_of_a_held_key_is_not_vouched_for() {
        let held = [(0, 0, true), (2_000, 2_000, false), (2_030, 2_900, false)];
        assert_eq!(made(&held), [None, None, None], "the longest delay, then a repeat read late");
        let let_go_unheard = [(0, 0, true), (2_500, 2_500, false), (5_001, 5_001, false)];
        assert_eq!(made(&let_go_unheard), [None, None, Some(5_001)], "too long for a repeat");
    }
}
