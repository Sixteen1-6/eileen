//! The times Eileen says, in the user's own time: the fast path's "what time is it" (BUILD.md
//! section 2.4), and when a limit of the plan resets (section 2.3). Both come from a wall-clock
//! instant and the PC's offsets from UTC, which the runtime read from the time zone's rules at
//! start ([`LocalTime`], section 3.3.3). The core reads no clock of its own.

use eileen_contracts::ids::{Date, WallTime};

/// Microseconds in a minute.
const MICROS_PER_MINUTE: i64 = 60_000_000;
/// Minutes in a day.
const MINUTES_PER_DAY: i64 = 1_440;
const WEEKDAYS: [&str; 7] =
    ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// The PC's local time (section 3.3.3), which the fast path's "what time is it" speaks. The
/// runtime fills it at start from the time zone's rules for the current year and the next, so
/// a daylight-saving change while Eileen runs moves the hour with no restart; a change of time
/// zone takes effect at the next start. When the runtime cannot read the zone's rules it logs a
/// warning and uses UTC, which is also the default: `initial_offset_min` 0 and no changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalTime {
    /// Minutes east of UTC before the first change, or always with none.
    pub initial_offset_min: i32,
    /// The changes of offset. The runtime sorts them by `from`, but the core does not rely on
    /// the order.
    pub changes: Vec<LocalOffset>,
}

/// One change of the PC's offset from UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalOffset {
    /// When the offset takes effect.
    pub from: WallTime,
    /// Minutes east of UTC from `from` on.
    pub offset_min: i32,
}

impl LocalTime {
    /// An offset that never changes, `offset_min` minutes east of UTC.
    #[must_use]
    pub const fn fixed(offset_min: i32) -> Self {
        Self { initial_offset_min: offset_min, changes: Vec::new() }
    }

    /// The offset in force at `at`, in minutes east of UTC: the change with the latest `from`
    /// at or before `at`, whatever the order of the list, or the initial offset before the
    /// first change.
    #[must_use]
    pub fn offset_at(&self, at: WallTime) -> i32 {
        let in_force = self.changes.iter().filter(|change| change.from <= at);
        in_force
            .max_by_key(|change| change.from)
            .map_or(self.initial_offset_min, |change| change.offset_min)
    }
}

/// What `local`'s clocks and calendar show at `at`, as if it were UTC.
fn shown(at: WallTime, local: &LocalTime) -> WallTime {
    let offset = i64::from(local.offset_at(at)).saturating_mul(MICROS_PER_MINUTE);
    WallTime(at.0.saturating_add(offset))
}

/// The day of `at` on `local`'s calendar.
pub(crate) fn local_day(at: WallTime, local: &LocalTime) -> Date {
    shown(at, local).date()
}

/// The spoken answer for `at` in `local`'s time: "It's 3:05 pm."
pub(crate) fn spoken_time(at: WallTime, local: &LocalTime) -> String {
    let (_, minute_of_day) = day_and_minute(at, local);
    format!("It's {}.", twelve_hour(minute_of_day))
}

/// When something is over that ends at `at`, as said at `now`: "3:45 pm", with its day when that is
/// not today. A minute that has begun by then counts, or the user would come back too early.
pub(crate) fn spoken_end(at: WallTime, now: WallTime, local: &LocalTime) -> String {
    let whole = WallTime(at.0.saturating_add(MICROS_PER_MINUTE - 1));
    let (day, minute_of_day) = day_and_minute(whole, local);
    let (today, _) = day_and_minute(now, local);
    let time = twelve_hour(minute_of_day);
    match day.saturating_sub(today) {
        ..=0 => time,
        1 => format!("tomorrow at {time}"),
        // 1970-01-01 was a Thursday.
        2..=6 => format!("{} at {time}", nth(&WEEKDAYS, day.saturating_add(3).rem_euclid(7))),
        _ => {
            let Date { m, d, .. } = Date::from_days_since_epoch(day);
            format!("{} {d} at {time}", nth(&MONTHS, i64::from(m) - 1))
        }
    }
}

/// The day of `at` in `local`'s time, counted from 1970-01-01, and the minute of that day.
fn day_and_minute(at: WallTime, local: &LocalTime) -> (i64, i64) {
    let minutes = shown(at, local).0.div_euclid(MICROS_PER_MINUTE);
    (minutes.div_euclid(MINUTES_PER_DAY), minutes.rem_euclid(MINUTES_PER_DAY))
}

/// "3:05 pm" for the 905th minute of a day.
fn twelve_hour(minute_of_day: i64) -> String {
    let (hour, minute) = (minute_of_day / 60, minute_of_day % 60);
    let (hour, half) = match hour {
        0 => (12, "am"),
        1..=11 => (hour, "am"),
        12 => (12, "pm"),
        _ => (hour - 12, "pm"),
    };
    format!("{hour}:{minute:02} {half}")
}

/// The name at `index`, which is always one of `names`'.
fn nth(names: &[&'static str], index: i64) -> &'static str {
    usize::try_from(index).ok().and_then(|index| names.get(index)).copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use eileen_contracts::ids::WallTime;

    use super::{LocalOffset, LocalTime, spoken_end, spoken_time};

    /// 2026-01-01T00:00:00Z in microseconds.
    const MIDNIGHT_UTC: i64 = 1_767_225_600_000_000;
    const MINUTE: i64 = 60_000_000;
    const HOUR: i64 = 60 * MINUTE;
    const DAY: i64 = 24 * HOUR;
    /// 2026-03-08T07:00:00Z: 2 am Eastern Standard Time becomes 3 am daylight time.
    const DST_BEGINS: i64 = MIDNIGHT_UTC + 66 * DAY + 7 * HOUR;
    /// 2026-11-01T06:00:00Z: 2 am Eastern Daylight Time becomes 1 am standard time.
    const DST_ENDS: i64 = MIDNIGHT_UTC + 304 * DAY + 6 * HOUR;

    /// New York's rules for 2026, as the runtime would read them, in the given order.
    fn new_york(changes: [(i64, i32); 2]) -> LocalTime {
        let changes =
            changes.map(|(from, offset_min)| LocalOffset { from: WallTime(from), offset_min });
        LocalTime { initial_offset_min: -300, changes: changes.to_vec() }
    }

    #[test]
    fn the_time_is_spoken_in_twelve_hour_form() {
        let utc = LocalTime::default();
        let at = |minutes: i64| spoken_time(WallTime(MIDNIGHT_UTC + minutes * MINUTE), &utc);
        assert_eq!(at(0), "It's 12:00 am.", "midnight");
        assert_eq!(at(905), "It's 3:05 pm.", "15:05");
        assert_eq!(at(720), "It's 12:00 pm.", "noon");
        assert_eq!(at(59), "It's 12:59 am.", "00:59");
    }

    #[test]
    fn the_local_offset_moves_the_hour_across_midnight() {
        assert_eq!(
            spoken_time(WallTime(MIDNIGHT_UTC + 30 * MINUTE), &LocalTime::fixed(-360)),
            "It's 6:30 pm.",
            "UTC-6 is the evening before"
        );
        assert_eq!(
            spoken_time(WallTime(MIDNIGHT_UTC), &LocalTime::fixed(330)),
            "It's 5:30 am.",
            "UTC+5:30"
        );
    }

    /// 2026-01-01 was a Thursday.
    #[test]
    fn an_end_is_said_with_its_day_when_that_is_not_today() {
        let now = MIDNIGHT_UTC + 20 * HOUR;
        let said = |at: i64| spoken_end(WallTime(at), WallTime(now), &LocalTime::fixed(-300));
        for (at, words) in [
            (now + 45 * MINUTE, "3:45 pm"),
            (now + 45 * MINUTE - 1, "3:45 pm"),
            (now + 45 * MINUTE + 1, "3:46 pm"),
            (MIDNIGHT_UTC + 29 * HOUR - MINUTE, "11:59 pm"),
            (MIDNIGHT_UTC + 29 * HOUR - 1, "tomorrow at 12:00 am"),
            (MIDNIGHT_UTC + 52 * HOUR, "tomorrow at 11:00 pm"),
            (MIDNIGHT_UTC + 53 * HOUR, "Saturday at 12:00 am"),
            (now + 4 * DAY, "Monday at 3:00 pm"),
            (now + 6 * DAY, "Wednesday at 3:00 pm"),
            (now + 7 * DAY, "January 8 at 3:00 pm"),
            (now + 364 * DAY, "December 31 at 3:00 pm"),
        ] {
            assert_eq!(said(at), words);
        }
    }

    /// The day is that of each instant's own offset: the clock goes back between the two.
    #[test]
    fn an_end_after_a_daylight_saving_change_has_the_hour_of_its_own_day() {
        let local = new_york([(DST_BEGINS, -240), (DST_ENDS, -300)]);
        let now = WallTime(DST_ENDS - 8 * HOUR);
        assert_eq!(spoken_time(now, &local), "It's 6:00 pm.", "the evening before");
        assert_eq!(spoken_end(WallTime(DST_ENDS + 11 * HOUR), now, &local), "tomorrow at 12:00 pm");
        let late = WallTime(DST_ENDS + 22 * HOUR + 30 * MINUTE);
        assert_eq!(spoken_end(late, now, &local), "tomorrow at 11:30 pm", "a day of 25 hours");
    }

    #[test]
    fn the_hour_moves_at_a_daylight_saving_change() {
        let sorted = new_york([(DST_BEGINS, -240), (DST_ENDS, -300)]);
        let unsorted = new_york([(DST_ENDS, -300), (DST_BEGINS, -240)]);
        for local in [&sorted, &unsorted] {
            let at = |micros: i64| spoken_time(WallTime(micros), local);
            assert_eq!(at(MIDNIGHT_UTC + 17 * HOUR), "It's 12:00 pm.", "January, standard time");
            assert_eq!(at(DST_BEGINS - MINUTE), "It's 1:59 am.", "the minute before spring");
            assert_eq!(at(DST_BEGINS), "It's 3:00 am.", "the hour skipped in spring");
            assert_eq!(at(DST_ENDS - 10 * MINUTE), "It's 1:50 am.", "daylight time, November");
            assert_eq!(at(DST_ENDS), "It's 1:00 am.", "the hour repeated in the fall");
            assert_eq!(at(DST_ENDS + 10 * MINUTE), "It's 1:10 am.", "standard time again");
            assert_eq!(local.offset_at(WallTime(i64::MIN)), -300, "before every change");
        }
    }
}
