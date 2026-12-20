use std::cmp::Ordering;

use eileen_contracts::ids::{Date, WallTime};

use super::{
    DAY, FIRST_YEAR, HOUR, LAST_YEAR, MILLI, MINUTE, RuleDate, SECOND, YearRules, ZoneError,
    ZoneNow, ZoneOffsets, in_window, local_offsets, offsets,
};
use crate::ffi::zone::Zone;

/// 2026-01-01T00:00:00Z in microseconds, written out so the calendar is checked once
/// against a known instant.
const MIDNIGHT_2026_UTC: i64 = 1_767_225_600_000_000;

/// A UTC instant.
fn utc(year: u16, month: u8, day: u8, hour: i64) -> WallTime {
    let date = Date::new(year, month, day).expect("a test date is on the calendar");
    WallTime(date.days_since_epoch() * DAY + hour * HOUR)
}

/// The `day`th `day_of_week` (Sunday is 0) of `month`, at `hour` o'clock.
const fn weekday(month: u16, day: u16, day_of_week: u16, hour: u16) -> RuleDate {
    RuleDate { year: 0, month, day_of_week, day, hour, minute: 0, second: 0, millisecond: 0 }
}

/// Rules with daylight time an hour ahead.
const fn rules(bias_min: i32, daylight_date: RuleDate, standard_date: RuleDate) -> YearRules {
    YearRules {
        bias_min,
        standard_date,
        standard_bias_min: 0,
        daylight_date,
        daylight_bias_min: -60,
    }
}

/// Rules with no daylight time.
fn fixed(bias_min: i32) -> YearRules {
    YearRules { bias_min, ..YearRules::default() }
}

/// Windows' "Eastern Standard Time" since 2007: the second Sunday of March and the first
/// of November, at 2 am.
const NEW_YORK: YearRules = rules(300, weekday(3, 2, 0, 2), weekday(11, 1, 0, 2));
/// "GMT Standard Time": the last Sundays of March, at 1 am, and of October, at 2 am.
const LONDON: YearRules = rules(0, weekday(3, 5, 0, 1), weekday(10, 5, 0, 2));
/// "AUS Eastern Standard Time": daylight time from the first Sunday of October, at 2 am,
/// to the first Sunday of April, at 3 am.
const SYDNEY: YearRules = rules(-600, weekday(10, 1, 0, 2), weekday(4, 1, 0, 3));

/// The offsets when every year has the same rules.
fn every_year(year: u16, rules: YearRules) -> Result<ZoneOffsets, ZoneError> {
    offsets(year, &ZoneNow::default(), |_| Ok(rules))
}

/// The offset in force at `at`, as `eileen-core`'s `LocalTime::offset_at` reads the pairs.
fn offset_at(zone: &ZoneOffsets, at: WallTime) -> i32 {
    let in_force = zone.changes.iter().filter(|&&(from, _)| from <= at);
    in_force.max_by_key(|&&(from, _)| from).map_or(zone.initial_min, |&(_, offset)| offset)
}

#[test]
fn new_york_changes_twice_a_year() {
    let zone = every_year(2026, NEW_YORK).expect("the rules read");
    assert_eq!(zone.initial_min, -300, "standard time as 2026 starts");
    assert_eq!(
        zone.changes,
        [
            (utc(2026, 3, 8, 7), -240),
            (utc(2026, 11, 1, 6), -300),
            (utc(2027, 3, 14, 7), -240),
            (utc(2027, 11, 7, 6), -300),
        ],
        "2 am standard is 07:00 UTC, 2 am daylight is 06:00 UTC"
    );
    // The instants eileen-core's own test of the hour moving uses.
    let spring = WallTime(MIDNIGHT_2026_UTC + 66 * DAY + 7 * HOUR);
    let fall = WallTime(MIDNIGHT_2026_UTC + 304 * DAY + 6 * HOUR);
    assert_eq!(zone.changes.first(), Some(&(spring, -240)), "spring");
    assert_eq!(zone.changes.get(1), Some(&(fall, -300)), "fall");
}

#[test]
fn the_last_weekday_of_a_month_is_its_fifth_or_its_fourth() {
    let zone = every_year(2026, LONDON).expect("the rules read");
    assert_eq!(zone.initial_min, 0, "winter");
    assert_eq!(
        zone.changes,
        [
            (utc(2026, 3, 29, 1), 60),
            (utc(2026, 10, 25, 1), 0),
            (utc(2027, 3, 28, 1), 60),
            (utc(2027, 10, 31, 1), 0),
        ],
        "March 2026 has five Sundays, October 2026 four"
    );
}

#[test]
fn a_southern_year_starts_in_daylight_time() {
    let zone = every_year(2026, SYDNEY).expect("the rules read");
    assert_eq!(zone.initial_min, 660, "summer as 2026 starts");
    assert_eq!(
        zone.changes,
        [
            (utc(2026, 4, 4, 16), 600),
            (utc(2026, 10, 3, 16), 660),
            (utc(2027, 4, 3, 16), 600),
            (utc(2027, 10, 2, 16), 660),
        ],
        "3 am daylight and 2 am standard are both 16:00 UTC the day before"
    );
}

#[test]
fn a_half_hour_change_and_a_change_on_a_calendar_date_read() {
    // Lord Howe's half hour of daylight time, with 2026's dates written as calendar dates
    // and a time with every field set.
    let on = |month, day, hour| RuleDate {
        year: 2026,
        month,
        day_of_week: 0,
        day,
        hour,
        minute: 30,
        second: 15,
        millisecond: 500,
    };
    let lord_howe = YearRules {
        bias_min: -630,
        standard_date: on(4, 5, 2),
        standard_bias_min: 0,
        daylight_date: on(10, 4, 2),
        daylight_bias_min: -30,
    };
    let zone = offsets(2026, &ZoneNow::default(), |year| {
        Ok(if year == 2026 { lord_howe } else { fixed(-630) })
    })
    .expect("the rules read");
    let past_the_hour = 30 * MINUTE + 15 * SECOND + 500 * MILLI;
    // 2026 starts in daylight time at its first local midnight, 13:00 UTC the day before.
    assert_eq!(zone.initial_min, 660, "daylight time as 2026 starts in UTC");
    assert_eq!(
        zone.changes,
        [
            (WallTime(utc(2026, 4, 4, 15).0 + past_the_hour), 630),
            (WallTime(utc(2026, 10, 3, 15).0 + 30 * MINUTE + past_the_hour), 660),
            // 2027 has no daylight time, from its first local midnight on 2026's last
            // offset, UTC+11.
            (utc(2026, 12, 31, 13), 630),
        ],
        "02:30:15.5 daylight is 15:30:15.5 UTC the day before, and standard 16:00:15.5"
    );
}

#[test]
fn a_zone_with_no_change_dates_keeps_one_offset() {
    let india = every_year(2026, fixed(-330)).expect("the rules read");
    assert_eq!(india, ZoneOffsets { initial_min: 330, changes: Vec::new() }, "UTC+5:30");
    let with_standard_bias = YearRules { standard_bias_min: 15, ..fixed(-330) };
    assert_eq!(
        every_year(2026, with_standard_bias).expect("the rules read"),
        india,
        "the standard bias counts only beside change dates"
    );
    let honolulu = every_year(2026, fixed(600)).expect("the rules read");
    assert_eq!(honolulu, ZoneOffsets { initial_min: -600, changes: Vec::new() }, "UTC-10");
}

#[test]
fn a_new_bias_takes_effect_at_the_local_new_year() {
    let zone = offsets(2026, &ZoneNow::default(), |year| {
        Ok(if year <= 2026 { fixed(300) } else { fixed(240) })
    })
    .expect("the rules read");
    assert_eq!(zone.initial_min, -300, "2026");
    assert_eq!(zone.changes, [(utc(2027, 1, 1, 5), -240)], "midnight on 2026's UTC-5");
}

#[test]
fn a_year_takes_over_at_midnight_on_the_clock_of_the_year_before() {
    // Windows' rules for "Morocco Standard Time": UTC+1 but in Ramadan, written as daylight
    // time over a UTC bias. 2025 ends on UTC+1; 2026's rules start on UTC+0.
    let morocco = |standard_date, daylight_date| YearRules {
        bias_min: 0,
        standard_date,
        standard_bias_min: 0,
        daylight_date,
        daylight_bias_min: -60,
    };
    let in_2025 = morocco(weekday(2, 5, 0, 3), weekday(4, 1, 0, 2));
    let in_2026 = morocco(weekday(9, 3, 0, 2), weekday(3, 4, 0, 2));
    let zone =
        offsets(2026, &ZoneNow::default(), |year| Ok(if year <= 2025 { in_2025 } else { in_2026 }))
            .expect("the rules read");
    // Midnight at UTC+1 is 23:00 UTC, an hour before the window opens.
    assert_eq!(zone.initial_min, 0, "UTC+0 from 2025-12-31T23:00Z");
    assert_eq!(
        zone.changes.first(),
        Some(&(utc(2026, 3, 22, 2), 60)),
        "the fourth Sunday of March, 2 am at UTC+0"
    );
}

#[test]
fn a_change_dated_midnight_on_january_1_holds_from_the_years_first_instant() {
    // Venezuela's move from UTC-4 to UTC-4:30 on 2007-12-09, as Windows writes 2007: a
    // bias of UTC-4:30 with "daylight time" at UTC-4 from midnight on January 1.
    let on = |month, day, hour| RuleDate { year: 2007, month, day, hour, ..RuleDate::default() };
    let in_2007 = YearRules {
        bias_min: 270,
        standard_date: on(12, 9, 3),
        standard_bias_min: 0,
        daylight_date: on(1, 1, 0),
        daylight_bias_min: -30,
    };
    let zone = offsets(2007, &ZoneNow::default(), |year| {
        Ok(match year.cmp(&2007) {
            Ordering::Less => fixed(240),
            Ordering::Equal => in_2007,
            Ordering::Greater => fixed(270),
        })
    })
    .expect("the rules read");
    assert_eq!(zone.initial_min, -240, "UTC-4 through the new year");
    assert_eq!(
        zone.changes,
        [(utc(2007, 12, 9, 7), -270)],
        "no half hour of UTC-4:30 as 2007 starts; 3 am at UTC-4 is 07:00 UTC"
    );
}

#[test]
fn with_automatic_daylight_saving_off_the_fixed_rule_holds_and_no_year_is_asked() {
    let now = ZoneNow { dynamic_disabled: true, fixed: fixed(300) };
    let zone = offsets(2026, &now, |_| {
        Err(ZoneError::Malformed { reason: "a year's own rules were asked for" })
    });
    assert_eq!(zone, Ok(ZoneOffsets { initial_min: -300, changes: Vec::new() }), "no changes");
    // A fixed rule that still has change dates applies to every year.
    let now = ZoneNow { dynamic_disabled: true, fixed: NEW_YORK };
    let zone = offsets(2026, &now, |_| Ok(fixed(0))).expect("the rules read");
    assert_eq!(zone, every_year(2026, NEW_YORK).expect("the rules read"), "the fixed dates");
}

#[test]
fn rules_that_name_no_date_or_offset_are_refused() {
    let malformed = |reason| Err(ZoneError::Malformed { reason });
    let with_daylight = |date| every_year(2026, rules(300, date, weekday(11, 1, 0, 2)));
    let not_a_date = "a change date is not on the calendar";
    let no_weekday = "a change date names no weekday of the month";
    let no_time = "a change date's time of day is out of range";
    assert_eq!(with_daylight(weekday(13, 2, 0, 2)), malformed(not_a_date), "month 13");
    assert_eq!(with_daylight(weekday(3, 0, 0, 2)), malformed(no_weekday), "the zeroth Sunday");
    assert_eq!(with_daylight(weekday(3, 6, 0, 2)), malformed(no_weekday), "the sixth Sunday");
    assert_eq!(with_daylight(weekday(3, 2, 7, 2)), malformed(no_weekday), "weekday 7");
    assert_eq!(with_daylight(weekday(3, 2, 0, 24)), malformed(no_time), "24 o'clock");
    let minute_60 = RuleDate { minute: 60, ..weekday(3, 2, 0, 2) };
    assert_eq!(with_daylight(minute_60), malformed(no_time), "minute 60");
    let second_60 = RuleDate { second: 60, ..weekday(3, 2, 0, 2) };
    assert_eq!(with_daylight(second_60), malformed(no_time), "second 60");
    let millisecond_1000 = RuleDate { millisecond: 1000, ..weekday(3, 2, 0, 2) };
    assert_eq!(with_daylight(millisecond_1000), malformed(no_time), "millisecond 1000");
    let february_30 = RuleDate { year: 2026, ..weekday(2, 30, 0, 2) };
    let asked: Vec<u16> = (2025..=2028).collect();
    let only_2026 = offsets(2026, &ZoneNow::default(), |year| {
        assert!(asked.contains(&year), "the year before and the two after: {year}");
        Ok(if year == 2026 { rules(300, february_30, weekday(11, 1, 0, 2)) } else { fixed(300) })
    });
    assert_eq!(only_2026, malformed(not_a_date), "February 30");
    let in_2025 = RuleDate { year: 2025, ..weekday(3, 8, 0, 2) };
    assert_eq!(
        with_daylight(in_2025),
        malformed("a change date names another year"),
        "a calendar date of another year"
    );
    assert_eq!(
        with_daylight(RuleDate::default()),
        malformed("only one of the two change dates is set"),
        "standard time starts but daylight time never does"
    );
    let too_far = malformed("an offset is over a day");
    assert_eq!(every_year(2026, fixed(1441)), too_far, "a bias over a day");
    assert_eq!(every_year(2026, fixed(-1441)), too_far, "a bias over a day east");
    let overflowing = YearRules { daylight_bias_min: i32::MAX, ..NEW_YORK };
    assert_eq!(every_year(2026, overflowing), too_far, "a sum past i32");
}

#[test]
fn a_year_out_of_range_is_refused_before_anything_is_read() {
    for year in [0, FIRST_YEAR - 1, LAST_YEAR + 1, u16::MAX] {
        let refused = Err(ZoneError::Year { year });
        let read = offsets(year, &ZoneNow::default(), |_| {
            Err(ZoneError::Malformed { reason: "a year's rules were asked for" })
        });
        assert_eq!(read, refused, "{year}, over given rules");
        assert_eq!(local_offsets(year), refused, "{year}, over Windows' rules");
    }
    for year in [FIRST_YEAR, LAST_YEAR] {
        let zone = every_year(year, NEW_YORK).expect("the first and last years read");
        assert_eq!(zone.changes.len(), 4, "{year}");
    }
}

#[test]
fn the_window_keeps_one_change_an_instant_and_none_that_changes_nothing() {
    let timeline = vec![
        (5, 10),   // before the window, replaced by the next
        (90, 60),  // in force as the window starts
        (100, 60), // at the start, and no change
        (150, 120),
        (150, 180), // the later of two at one instant holds
        (170, 180),
        (160, 0),   // out of order
        (200, 240), // at the end, so outside
    ];
    let zone = in_window(timeline, 100, 200);
    assert_eq!(zone.initial_min, 60, "the offset just before the window");
    assert_eq!(
        zone.changes,
        [(WallTime(150), 180), (WallTime(160), 0), (WallTime(170), 180)],
        "in order, each instant once"
    );
    let at_the_start = in_window(vec![(0, 60), (100, 120)], 100, 200);
    assert_eq!(at_the_start.initial_min, 60, "before the window");
    assert_eq!(at_the_start.changes, [(WallTime(100), 120)], "a change as the window starts");
    // Two at one instant that end where they began leave no change.
    let back_again = in_window(vec![(0, 60), (150, 120), (150, 60)], 100, 200);
    assert_eq!(back_again, ZoneOffsets { initial_min: 60, changes: Vec::new() }, "no change");
    let nothing_before = in_window(vec![(150, 120)], 100, 200);
    assert_eq!(nothing_before.initial_min, 120, "the nearest reading");
    assert_eq!(in_window(Vec::new(), 100, 200).initial_min, 0, "UTC with no reading at all");
}

/// The offset Windows itself gives `zone` at `at`, through its own conversion of a UTC
/// time to the zone's local time.
fn windows_offset(zone: &Zone, at: WallTime) -> i32 {
    let day = at.0.div_euclid(DAY);
    let date = Date::from_days_since_epoch(day);
    let of_day = at.0 - day * DAY;
    let field = |micros: i64| u16::try_from(micros).expect("a field of a time of day");
    let utc = RuleDate {
        year: date.y,
        month: u16::from(date.m),
        day_of_week: 0,
        day: u16::from(date.d),
        hour: field(of_day / HOUR),
        minute: field(of_day % HOUR / MINUTE),
        second: field(of_day % MINUTE / SECOND),
        millisecond: field(of_day % SECOND / MILLI),
    };
    let local = zone.local_time(&utc).expect("Windows converts the time");
    let local_date = u8::try_from(local.month)
        .ok()
        .zip(u8::try_from(local.day).ok())
        .and_then(|(month, day)| Date::new(local.year, month, day).ok())
        .expect("Windows gives a calendar date");
    let local_micros = local_date.days_since_epoch() * DAY
        + i64::from(local.hour) * HOUR
        + i64::from(local.minute) * MINUTE
        + i64::from(local.second) * SECOND
        + i64::from(local.millisecond) * MILLI;
    i32::try_from((local_micros - at.0).div_euclid(MINUTE)).expect("an offset in minutes")
}

/// Where the reader's `offsets` for `zone` and `year` differ from Windows' own conversion:
/// each hour of the first day, at each change and the second before it, and every third day
/// through the two years.
fn differences(zone: &Zone, year: u16, differences: &mut Vec<String>) {
    let name = zone.key_name();
    let read = match offsets(year, &zone.now(), |of| zone.rules_for(of)) {
        Ok(read) => read,
        Err(error) => {
            differences.push(format!("{name} {year}: {error}"));
            return;
        }
    };
    let from = utc(year, 1, 1, 0).0;
    let first_day = (0..24).map(|hour| from + hour * HOUR);
    // At 13:07 UTC, an hour no zone changes at, and often enough that a missed change shows:
    // no zone changes and changes back within three days.
    let through = (0..730).step_by(3).map(|day| from + day * DAY + 13 * HOUR + 7 * MINUTE);
    let around_changes = read.changes.iter().flat_map(|&(at, _)| [at.0 - SECOND, at.0]);
    for at in first_day.chain(through).chain(around_changes).map(WallTime) {
        let (ours, windows) = (offset_at(&read, at), windows_offset(zone, at));
        if ours != windows {
            differences.push(format!("{name} {year} at {}: {ours}, Windows {windows}", at.0));
        }
    }
}

#[test]
fn every_zone_of_this_pc_reads_as_windows_converts() {
    let zones = Zone::all().expect("Windows lists its zones");
    assert!(zones.len() > 100, "Windows ships over a hundred zones: {}", zones.len());
    let mut found = Vec::new();
    for zone in &zones {
        // 2026 and 2027 are the years Eileen first runs in; 2007 is the year the United
        // States' rule changed, so its two years have different rules.
        for year in [2007, 2026, 2027] {
            differences(zone, year, &mut found);
        }
    }
    assert!(found.is_empty(), "{} differences:\n{}", found.len(), found.join("\n"));
}

#[test]
fn every_zone_with_daylight_time_off_reads_as_windows_converts() {
    let mut found = Vec::new();
    for zone in Zone::all().expect("Windows lists its zones") {
        let zone = zone.with_daylight_off();
        differences(&zone, 2026, &mut found);
        let read = offsets(2026, &zone.now(), |of| zone.rules_for(of)).expect("it reads");
        assert!(read.changes.is_empty(), "{} has no changes", zone.key_name());
    }
    assert!(found.is_empty(), "{} differences:\n{}", found.len(), found.join("\n"));
}

#[test]
fn this_pcs_zone_reads_as_windows_converts() {
    let zone = Zone::current().expect("Windows names its zone");
    let read = local_offsets(2026).expect("this PC's zone reads");
    let (from, until) = (utc(2026, 1, 1, 0), utc(2028, 1, 1, 0));
    let mut in_force = read.initial_min;
    let mut last = None;
    for &(at, offset) in &read.changes {
        assert!(from <= at && at < until, "inside the two years: {at:?}");
        assert!(last < Some(at), "in order, each instant once: {at:?}");
        assert_ne!(offset, in_force, "each change changes the offset: {at:?}");
        (in_force, last) = (offset, Some(at));
    }
    let mut found = Vec::new();
    differences(&zone, 2026, &mut found);
    assert!(found.is_empty(), "{} differences:\n{}", found.len(), found.join("\n"));
    assert_eq!(read, offsets(2026, &zone.now(), |of| zone.rules_for(of)).expect("it reads"));
}
