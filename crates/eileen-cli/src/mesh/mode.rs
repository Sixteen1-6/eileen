//! What a person reads of the bypass mode in the terminal of `eileen mesh serve`, both where they
//! turned it on and on each computer that it covers (BUILD.md section 2.20). No IO.
//!
//! - **Time is rounded up.** Nobody may think that the mode is over while everything is still
//!   allowed, and a fresh hour is an hour.
//! - **One title for all that is on**, since a computer can be the home of some agents and run those
//!   of another home, in one terminal. It says how long the last of them lasts. That comes first,
//!   because a narrow tab shows the beginning.
//! - **The same words end it on both computers** ([`is_off`]), so nobody has to know which one they
//!   sit at.
//!
//! What a computer shows of the mode that its homes have turned on is in `mode::node`.

pub(super) mod node;

use std::time::Duration;

/// How long after one line about the mode the next one comes.
pub const SAYS_AGAIN: Duration = Duration::from_mins(5);

const MINUTE: Duration = Duration::from_mins(1);

/// One time that the mode is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct On {
    /// What it allows, as `everything allowed on desk`. A name in it has gone through `asks::name`.
    pub what: String,
    /// How long it lasts yet; `None` until somebody turns it off.
    pub left: Option<Duration>,
}

/// The title of the window while these are `on`, if any is.
#[must_use]
pub fn title(on: &[On]) -> Option<String> {
    let (first, others) = on.split_first()?;
    let longest = on.iter().try_fold(Duration::ZERO, |longest, one| Some(longest.max(one.left?)));
    let time = longest.map_or_else(
        || "until you turn it off".to_owned(),
        |longest| format!("{} left", left(longest)),
    );
    let more = match others.len() {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    Some(format!("{time}: {}{more}", first.what))
}

/// The time that is `left` in words, as `1 hour 5 minutes`.
#[must_use]
pub fn left(left: Duration) -> String {
    if left < MINUTE {
        return "less than a minute".to_owned();
    }
    let minutes = left.as_nanos().div_ceil(MINUTE.as_nanos());
    let count = |number: u128, one: &str| {
        if number == 1 { format!("1 {one}") } else { format!("{number} {one}s") }
    };
    match (minutes / 60, minutes % 60) {
        (0, minutes) => count(minutes, "minute"),
        (hours, 0) => count(hours, "hour"),
        (hours, minutes) => format!("{} {}", count(hours, "hour"), count(minutes, "minute")),
    }
}

/// Whether the person who typed this `line` ends the mode.
#[must_use]
pub fn is_off(line: &str) -> bool {
    is_one_of(line, &["off", "stop", "turn it off", "ask me again"])
}

/// Whether this `line` is what remains of `off` where a question came up while it was typed, since
/// that throws away what was typed until then (`talk::tty`). Take it for `off` while the mode is on:
/// that costs nothing but a check to turn it on again.
#[must_use]
pub fn is_rest_of_off(line: &str) -> bool {
    is_one_of(line, &["ff", "f"])
}

fn is_one_of(line: &str, these: &[&str]) -> bool {
    let line = line.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '.' | '!'));
    let words: Vec<_> = line.split_whitespace().collect();
    let typed = words.join(" ");
    these.iter().any(|one| typed.eq_ignore_ascii_case(one))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn on(what: &str, minutes: Option<u64>) -> On {
        On { what: what.to_owned(), left: minutes.map(Duration::from_mins) }
    }

    #[test]
    fn the_title_says_how_long_everything_is_still_allowed() {
        let (desk, studio) = ("everything allowed on desk", "everything allowed for studio");
        for (on, says) in [
            (vec![], None),
            (vec![on(desk, Some(42))], Some("42 minutes left: everything allowed on desk")),
            (vec![on(desk, Some(0))], Some("less than a minute left: everything allowed on desk")),
            (vec![on(desk, None)], Some("until you turn it off: everything allowed on desk")),
            // The first is named, and the one that lasts the longest counts.
            (
                vec![on(desk, Some(5)), on(studio, Some(42))],
                Some("42 minutes left: everything allowed on desk and 1 more"),
            ),
            (
                vec![on(desk, Some(42)), on(studio, None), on(studio, Some(5))],
                Some("until you turn it off: everything allowed on desk and 2 more"),
            ),
        ] {
            assert_eq!(title(&on).as_deref(), says, "{on:?}");
        }
    }

    #[test]
    fn a_time_is_told_in_whole_minutes_and_rounded_up() {
        for (seconds, told) in [
            (0, "less than a minute"),
            (59, "less than a minute"),
            (60, "1 minute"),
            (61, "2 minutes"),
            (59 * 60, "59 minutes"),
            (59 * 60 + 1, "1 hour"),
            (60 * 60, "1 hour"),
            (60 * 60 + 1, "1 hour 1 minute"),
            (65 * 60, "1 hour 5 minutes"),
            (120 * 60, "2 hours"),
            (49 * 60 * 60 + 30 * 60, "49 hours 30 minutes"),
        ] {
            assert_eq!(left(Duration::from_secs(seconds)), told, "{seconds}");
        }
        assert_eq!(left(MINUTE + Duration::from_nanos(1)), "2 minutes");
        assert_ne!(left(Duration::MAX), "");
    }

    #[test]
    fn the_same_few_words_end_it() {
        for line in
            ["off", "Off.", " OFF. ", "stop", "Stop!", "turn it off.", "Ask  me again", "off . !"]
        {
            assert!(is_off(line), "{line:?}");
        }
        for line in
            ["", ".", "no", "yes", "ask again", "ask me again studio", "turn off", "offer", "o f f"]
        {
            assert!(!is_off(line), "{line:?}");
        }
        for (line, is_rest) in [("ff", true), ("F.", true), ("off", false), ("", false)] {
            assert_eq!(is_rest_of_off(line), is_rest, "{line:?}");
        }
    }

    proptest! {
        #[test]
        fn no_time_is_told_shorter_than_it_is(millis in any::<u32>()) {
            let time = Duration::from_millis(millis.into());
            let words = left(time);
            let numbers: Vec<u64> = words.split(' ').filter_map(|word| word.parse().ok()).collect();
            let told = match (numbers.as_slice(), words.contains("hour")) {
                ([], _) => MINUTE,
                ([hours], true) => MINUTE * 60 * u32::try_from(*hours).unwrap(),
                ([minutes], false) => Duration::from_mins(*minutes),
                ([hours, minutes], _) => Duration::from_mins(hours * 60 + minutes),
                _ => panic!("{words}"),
            };
            let more = told.checked_sub(time);
            prop_assert!(more.is_some_and(|more| more <= MINUTE), "{words}: {time:?}");
        }
    }
}
