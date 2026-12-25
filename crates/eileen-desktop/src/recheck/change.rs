//! How a name reads in two reads of a window: as it did, but for a clock or a percentage that
//! moved, but for its numbers, or differently.

use crate::refind::parts;

/// How a name changed, the least change first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Change {
    /// It says the same.
    None,
    /// A clock went on by the time that has passed.
    Clock,
    /// A percentage moved, and maybe a clock went on.
    Percent,
    /// Its numbers differ.
    Numbers,
    Words,
}

/// A run of a name.
#[derive(Debug, PartialEq, Eq)]
enum Run<'a> {
    /// A time or a length of time (`3:20`), in its last unit.
    Time(u64),
    /// The number of a percentage (`43 %`, `%43`).
    Percent(&'a str),
    Number(&'a str),
    Text(&'a str),
}

/// By how many seconds a clock can be off, because reading a window takes a while.
const OFF: u64 = 2;

/// What percentages are marked with.
const PERCENT: [char; 3] = ['%', '\u{066a}', '\u{ff05}'];

/// What editors put at a name in a title for unsaved work.
const MARKS: [char; 3] = ['*', '\u{2022}', '\u{25cf}'];

/// How `is` differs from `was`, when `waited` seconds have passed.
///
/// A clock runs at its own pace, and what it shows can be hours and minutes. A time that is off by
/// more or less than that is another time, as in a list of appointments.
pub(super) fn change(was: &str, is: &str, waited: u64) -> Change {
    change_by(was, is, |moved| moved <= waited / 60 + 1 || moved.abs_diff(waited) <= OFF)
}

/// How `is` differs from `was`, when a clock can have moved by so much.
fn change_by(was: &str, is: &str, is_clock: impl Fn(u64) -> bool) -> Change {
    if was == is {
        return Change::None;
    }
    let (was, is) = (runs(was), runs(is));
    if was.len() != is.len() {
        return Change::Words;
    }
    let changes = was.iter().zip(&is).map(|pair| match pair {
        (was, is) if was == is => Change::None,
        (Run::Percent(_), Run::Percent(_)) => Change::Percent,
        (Run::Time(was), Run::Time(is)) if is_clock(was.abs_diff(*is)) => Change::Clock,
        (Run::Text(_), _) | (_, Run::Text(_)) => Change::Words,
        _ => Change::Numbers,
    });
    changes.max().unwrap_or(Change::None)
}

/// Whether a title still has all that it said, in the same order, and none of it has changed by
/// more than `most`. Marks for unsaved work and a count of what is unread say nothing, and a part
/// that is only a time or a percentage may go. A clock in a title may run at up to twice its pace,
/// as a player's can.
pub(super) fn is_same_title(was: &str, is: &str, waited: u64, most: Change) -> bool {
    let off = waited.saturating_mul(2).saturating_add(OFF);
    let is_same = |was: &String, is: &String| change_by(was, is, |moved| moved <= off) <= most;
    let (was, was_moving) = said(was);
    let (is, is_moving) = said(is);
    let mut is = is.iter();
    was.iter().all(|was| is.any(|is| is_same(was, is)))
        && was_moving.iter().zip(&is_moving).all(|(was, is)| is_same(was, is))
}

/// What each part of a title says, and apart from these the parts that are only a time or a
/// percentage.
fn said(title: &str) -> (Vec<String>, Vec<String>) {
    let says = |c: char| c.is_alphanumeric() || PERCENT.contains(&c);
    let words = |part: &str| {
        let words = part.split_whitespace().map(|word| word.trim_matches(MARKS));
        words.filter(|word| word.contains(says)).collect::<Vec<_>>().join(" ")
    };
    let says_more = |run: &Run<'_>| match run {
        Run::Time(_) | Run::Percent(_) => false,
        Run::Number(_) => true,
        Run::Text(text) => text.contains(char::is_alphanumeric),
    };
    let parts = parts(title).into_iter().map(words).filter(|part| !part.is_empty());
    parts.partition(|part| runs(part).iter().any(says_more))
}

/// The runs of a name, in order. A sign before a number stands at it: `VAT 19% 50 EUR` has one
/// percentage.
fn runs(name: &str) -> Vec<Run<'_>> {
    let mut runs = Vec::new();
    let mut rest = name;
    while let Some(first) = rest.chars().next() {
        let is_number = first.is_numeric();
        let end = rest.char_indices().find(|(at, c)| {
            let goes_on = c.is_numeric() || (['.', ',', ':'].contains(c) && joins(rest, *at));
            if is_number { !goes_on } else { c.is_numeric() }
        });
        let (run, after) = rest.split_at(end.map_or(rest.len(), |(at, _)| at));
        let is_percent = after.trim_start().starts_with(PERCENT)
            || matches!(runs.last(), Some(Run::Text(before)) if before.ends_with(PERCENT));
        runs.push(match time(run) {
            _ if !is_number => Run::Text(run),
            Some(time) => Run::Time(time),
            None if is_percent => Run::Percent(run),
            None => Run::Number(run),
        });
        rest = after;
    }
    runs
}

/// Whether the character at `at` stands before a digit.
fn joins(text: &str, at: usize) -> bool {
    let after = text.get(at..).and_then(|text| text.chars().nth(1));
    after.is_some_and(char::is_numeric)
}

/// A time in its last unit, a fraction of it aside.
fn time(number: &str) -> Option<u64> {
    if !number.contains(':') {
        return None;
    }
    let whole = number.split(['.', ',']).next()?;
    whole
        .split(':')
        .try_fold(0_u64, |time, part| time.checked_mul(60)?.checked_add(part.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::{Change, change, is_same_title};

    #[test]
    fn a_clock_goes_on_by_the_time_that_has_passed() {
        for (was, is) in [
            ("0:41", "0:51"),
            ("0:55 / 3:20", "1:05 / 3:20"),
            ("59:58", "1:00:10"),
            ("29:41 left", "29:33 left"),
            ("Recording 00:01:02.250", "Recording 00:01:12.750"),
            ("At 9:59", "At 10:00"),
            ("0:41: Ana", "0:51: Ana"),
        ] {
            assert_eq!(change(was, is, 10), Change::Clock, "{was} to {is}");
        }
        for (was, is) in [
            ("43%", "44,5%"),
            ("43 % abgeschlossen", "100 % abgeschlossen"),
            ("%43 tamamlandı", "%44 tamamlandı"),
            ("43%, 0:41", "44%, 0:51"),
        ] {
            assert_eq!(change(was, is, 10), Change::Percent, "{was} to {is}");
        }
        for (is, waited) in [("0:54", 10), ("0:48", 10), ("0:43", 10), ("0:44", 119), ("2:45", 121)]
        {
            assert_eq!(change("0:41", is, waited), Change::Numbers, "to {is} in {waited}");
        }
        for (is, waited) in [("0:42", 59), ("0:43", 60), ("0:43", 119), ("0:44", 121)] {
            assert_eq!(change("0:41", is, waited), Change::Clock, "to {is} in {waited}");
        }
        assert_eq!(change("Thursday 10:00", "Thursday 17:30", 60), Change::Numbers);
        assert_eq!(change("0:41", "00:41", 0), Change::None);
    }

    #[test]
    fn what_else_differs_is_a_number_or_a_word() {
        for (was, is) in [
            ("12 MB of 40 MB", "13 MB of 40 MB"),
            ("50 EUR", "5,000.00 EUR"),
            ("-12.3 dB", "-9 dB"),
            ("Track 1", "Track 2"),
            ("Inbox (3)", "Inbox (12)"),
            ("5% of 40", "5% of 41"),
            ("VAT 19% 50 EUR", "VAT 19% 60 EUR"),
        ] {
            assert_eq!(change(was, is, 60), Change::Numbers, "{was} to {is}");
        }
        for (was, is) in [
            ("Ana", "Ben"),
            ("Ana, 2 days", "Ben, 2 days"),
            ("2 days", "2 days."),
            ("2 days", "2"),
            ("Pause", ""),
            ("0:41", "now"),
        ] {
            assert_eq!(change(was, is, 60), Change::Words, "{was} to {is}");
        }
        assert_eq!(change("Ana", "Ana", 0), Change::None);
    }

    #[test]
    fn a_title_may_say_more_and_be_marked() {
        for (was, is) in [
            ("*notes.txt - Notepad", "notes.txt - Notepad"),
            ("notes.blend* - Blender", "notes.blend - Blender"),
            ("\u{25cf} main.rs - Code", "main.rs - Code"),
            ("\u{280b} Fix the tests", "\u{2819} Fix the tests"),
            ("(3) Inbox - Mail", "Inbox - Mail"),
            ("general - Acme - Slack", "general - Acme - 1 new item - Slack"),
            ("43% complete", "44% complete"),
            ("43 % abgeschlossen", "44 % abgeschlossen"),
            ("43% - Blender", "Blender"),
            ("0:41 - Player", "Player"),
            ("Recording 0:09", "Recording 0:31"),
            ("", "Notepad"),
        ] {
            assert!(is_same_title(was, is, 10, Change::Percent), "{was} to {is}");
        }
        for (was, is) in [
            ("notes.txt - Notepad", "aims.txt - Notepad"),
            ("notes.txt - Notepad", "Notepad"),
            ("4711 - Notepad", "Notepad"),
            ("Backup 43% - Copy", "Copy"),
            ("Ticket 4711 - Support", "Ticket 4712 - Support"),
            ("Call with Ana", "Call with Ben"),
            ("C++ - Wiki", "C# - Wiki"),
            ("2025 - Notes", "2026 - Notes"),
            ("Recording 0:09", "Recording 0:32"),
            ("Dentist - 10:00 - Calendar", "Dentist - 17:30 - Calendar"),
            ("old.txt - new.txt - Compare", "new.txt - old.txt - Compare"),
        ] {
            assert!(!is_same_title(was, is, 10, Change::Percent), "{was} to {is}");
        }
        assert!(is_same_title("Recording 0:09", "Recording 0:32", u64::MAX, Change::Clock));
        for title in ["{} complete", "Offer {} - Shop", "{} - Shop"] {
            let [was, is] = ["5 %", "90 %"].map(|rate| title.replace("{}", rate));
            assert!(is_same_title(&was, &is, 10, Change::Percent));
            assert!(!is_same_title(&was, &is, 10, Change::Clock), "{was} to {is}");
        }
    }
}
