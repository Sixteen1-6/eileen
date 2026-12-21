//! The zone reader (BUILD.md section 3.3.3, decision D86): the PC's offsets from UTC and when
//! they change, for `eileen-core`'s `LocalTime`, which the fast path's "what time is it" speaks.
//! [`local_offsets`] gives, for a year, the offset in force as it starts and each change through
//! the end of the next year, as (`WallTime`, minutes east of UTC) pairs. The composition root
//! turns them into `LocalTime`, since this crate may not depend on `eileen-core`.
//!
//! - Windows keeps a zone's rules per year: `GetDynamicTimeZoneInformation` names the zone, and
//!   `GetTimeZoneInformationForYear` gives one year's bias and its two change dates, each the
//!   local clock time at which the other offset takes over. A year's rules hold for the local
//!   calendar year, so the reader asks for the year before and the two years after as well: the
//!   two UTC years it answers for start and end up to a day away from the local ones.
//! - With "Adjust for daylight saving time automatically" off, Windows marks the zone's dynamic
//!   rules disabled and keeps one fixed rule with no change dates. The reader then uses that
//!   rule for every year and asks for no year's own, so there are no changes.
//! - The zone is the system's, as the clock in the taskbar shows it; the C runtime's `TZ`
//!   variable is not read.
//! - No deadline (BUILD.md section 2.1 rule 2): the calls read this machine's registry and
//!   wait on no other process.
//!
//! # Traps
//!
//! - A change date is in the local time before the change: the date daylight time starts is in
//!   standard time, and the date it ends is in daylight time.
//! - Windows says "bias" for minutes to add to local time to get UTC, the negative of the
//!   offset east of UTC that `LocalTime` holds.
//! - A year's rules take over when the clock, still on the year before's offset, reaches
//!   midnight on January 1. Morocco's rules for 2025 end on UTC+1 and those for 2026 start on
//!   UTC+0, so Windows reads 23:00 to 24:00 UTC on 2025-12-31 as UTC+0. A year that starts on
//!   the other offset says so with a change dated midnight on January 1, which holds from the
//!   year's first instant.

use eileen_contracts::ids::{Date, WallTime};

use crate::ffi;

/// The first year [`local_offsets`] answers for: Windows' calendar starts in 1601, and the
/// reader asks for the year before.
pub const FIRST_YEAR: u16 = 1602;
/// The last year [`local_offsets`] answers for: `WallTime`'s calendar ends in 9999, and the
/// reader asks for the two years after.
pub const LAST_YEAR: u16 = 9997;

/// Microseconds in a millisecond, a second, a minute, an hour and a day: `WallTime`'s unit.
const MILLI: i64 = 1_000;
const SECOND: i64 = 1_000 * MILLI;
const MINUTE: i64 = 60 * SECOND;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// The largest offset or bias taken, in minutes: a day. Windows' zones lie within 14 hours of
/// UTC; anything past a day is not a zone.
const MAX_OFFSET_MIN: i32 = 24 * 60;

/// The PC's offsets from UTC over two years.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZoneOffsets {
    /// Minutes east of UTC just before the first year starts, and until the first change.
    pub initial_min: i32,
    /// Each change from the first year's start, 00:00 UTC on January 1, until the same instant
    /// two years later: when it takes effect and the minutes east of UTC from then on. In order,
    /// each instant once, each offset different from the one before.
    pub changes: Vec<(WallTime, i32)>,
}

/// Why the zone's rules could not be read. The caller logs it and uses UTC.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ZoneError {
    /// The year is outside [`FIRST_YEAR`] to [`LAST_YEAR`].
    #[error("the year {year} is outside {FIRST_YEAR} to {LAST_YEAR}")]
    Year {
        /// The year asked for.
        year: u16,
    },
    /// A Windows call failed.
    #[error("{call} failed: {detail}")]
    Os {
        /// The call.
        call: &'static str,
        /// Windows' message for the error.
        detail: String,
    },
    /// Windows gave rules that name no real date or offset.
    #[error("the time zone's rules cannot be read: {reason}")]
    Malformed {
        /// What is wrong with them.
        reason: &'static str,
    },
}

/// A change date as Windows writes it, a `SYSTEMTIME`. With `year` 0 it names a weekday of a
/// month: `day` is which one, 1 to 4, or 5 for the last, and `day_of_week` counts from Sunday
/// as 0. Otherwise it is a calendar date and `day_of_week` is not read. `month` 0 means no
/// change.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct RuleDate {
    pub(crate) year: u16,
    pub(crate) month: u16,
    pub(crate) day_of_week: u16,
    pub(crate) day: u16,
    pub(crate) hour: u16,
    pub(crate) minute: u16,
    pub(crate) second: u16,
    pub(crate) millisecond: u16,
}

/// One year's rules as Windows gives them, a `TIME_ZONE_INFORMATION` without its names. Local
/// time plus `bias_min` and the bias of the part of the year is UTC.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct YearRules {
    pub(crate) bias_min: i32,
    /// When standard time starts, in daylight time.
    pub(crate) standard_date: RuleDate,
    pub(crate) standard_bias_min: i32,
    /// When daylight time starts, in standard time.
    pub(crate) daylight_date: RuleDate,
    pub(crate) daylight_bias_min: i32,
}

/// The zone as `GetDynamicTimeZoneInformation` gives it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ZoneNow {
    /// Whether the zone's rules per year are off, so `fixed` holds for every year.
    pub(crate) dynamic_disabled: bool,
    /// The one rule Windows keeps beside the rules per year.
    pub(crate) fixed: YearRules,
}

/// The PC's offsets from UTC from the start of `year` to the end of the next year, read from
/// Windows' rules for the system's time zone. The caller passes the year of its own clock's
/// wall time.
pub fn local_offsets(year: u16) -> Result<ZoneOffsets, ZoneError> {
    // Before any call to Windows, so a year out of range reads nothing.
    check_year(year)?;
    let zone = ffi::zone::Zone::current()?;
    offsets(year, &zone.now(), |of| zone.rules_for(of))
}

/// [`local_offsets`] over rules from any source: `rules_for` gives a year's own rules, and is
/// not asked when `now` says the rules per year are off.
pub(crate) fn offsets(
    year: u16,
    now: &ZoneNow,
    mut rules_for: impl FnMut(u16) -> Result<YearRules, ZoneError>,
) -> Result<ZoneOffsets, ZoneError> {
    check_year(year)?;
    let mut timeline = Vec::new();
    for of in year - 1..=year + 2 {
        let rules = if now.dynamic_disabled { now.fixed } else { rules_for(of)? };
        year_timeline(of, &rules, &mut timeline)?;
    }
    Ok(in_window(timeline, start_of(year)?, start_of(year + 2)?))
}

fn check_year(year: u16) -> Result<(), ZoneError> {
    if (FIRST_YEAR..=LAST_YEAR).contains(&year) { Ok(()) } else { Err(ZoneError::Year { year }) }
}

/// 00:00 UTC on January 1 of `year`, in microseconds since the Unix epoch.
fn start_of(year: u16) -> Result<i64, ZoneError> {
    Ok(days_of(year, 1, 1)? * DAY)
}

/// The days from the Unix epoch to a calendar date.
fn days_of(year: u16, month: u16, day: u16) -> Result<i64, ZoneError> {
    let not_a_date = ZoneError::Malformed { reason: "a change date is not on the calendar" };
    let (Ok(month), Ok(day)) = (u8::try_from(month), u8::try_from(day)) else {
        return Err(not_a_date);
    };
    Date::new(year, month, day).map(Date::days_since_epoch).map_err(|_| not_a_date)
}

/// Adds the local year `year` under `rules` to `timeline`, as (instant, minutes east of UTC)
/// pairs: the offset the year starts in, at its first local midnight on the clock of the
/// timeline's last offset, and then its changes.
fn year_timeline(
    year: u16,
    rules: &YearRules,
    timeline: &mut Vec<(i64, i32)>,
) -> Result<(), ZoneError> {
    // The offset the year before ends in; the first year has none, and starts on its own.
    let before = timeline.last().map(|&(_, offset)| offset);
    let new_year = |starts_in: i32| -> Result<(i64, i32), ZoneError> {
        Ok((to_utc(start_of(year)?, before.unwrap_or(starts_in)), starts_in))
    };
    let no_dates = rules.standard_date.month == 0 && rules.daylight_date.month == 0;
    if no_dates {
        // Windows ignores the standard bias of a rule with no change dates.
        timeline.push(new_year(offset_of(rules.bias_min, 0)?)?);
        return Ok(());
    }
    if rules.standard_date.month == 0 || rules.daylight_date.month == 0 {
        return Err(ZoneError::Malformed { reason: "only one of the two change dates is set" });
    }
    let standard = offset_of(rules.bias_min, rules.standard_bias_min)?;
    let daylight = offset_of(rules.bias_min, rules.daylight_bias_min)?;
    let daylight_local = local_micros(year, &rules.daylight_date)?;
    let standard_local = local_micros(year, &rules.standard_date)?;
    // (instant, offset from then on, the local clock time the date names)
    let to_daylight = (to_utc(daylight_local, standard), daylight, daylight_local);
    let to_standard = (to_utc(standard_local, daylight), standard, standard_local);
    // North of the equator daylight time starts first and the year starts in standard time;
    // south of it the year starts in daylight time.
    let (first, second) = if to_daylight.0 <= to_standard.0 {
        (to_daylight, to_standard)
    } else {
        (to_standard, to_daylight)
    };
    // The year starts in the offset its second change goes back to, unless its first change
    // is dated midnight on January 1: Windows compares that date with the clock as the year
    // starts, so the change holds from the first instant of the year.
    let starts_in = if first.2 == start_of(year)? { first.1 } else { second.1 };
    let (starts_at, _) = new_year(starts_in)?;
    timeline.push((starts_at, starts_in));
    // A change at or before the year's first instant is already in `starts_in`.
    for (at, offset, _) in [first, second] {
        if at > starts_at {
            timeline.push((at, offset));
        }
    }
    Ok(())
}

/// Minutes east of UTC for a bias and the bias of a part of the year.
fn offset_of(bias_min: i32, part_bias_min: i32) -> Result<i32, ZoneError> {
    let too_far = ZoneError::Malformed { reason: "an offset is over a day" };
    let total = bias_min.checked_add(part_bias_min).ok_or_else(|| too_far.clone())?;
    if (-MAX_OFFSET_MIN..=MAX_OFFSET_MIN).contains(&total) { Ok(-total) } else { Err(too_far) }
}

/// The UTC instant of a local clock time under an offset. Both are within the calendar's
/// years, so the subtraction cannot overflow.
fn to_utc(local_micros: i64, offset_min: i32) -> i64 {
    local_micros - i64::from(offset_min) * MINUTE
}

/// The local clock time a change date names in `year`, in microseconds since 1970-01-01 00:00
/// on that clock.
fn local_micros(year: u16, date: &RuleDate) -> Result<i64, ZoneError> {
    if date.hour > 23 || date.minute > 59 || date.second > 59 || date.millisecond > 999 {
        return Err(ZoneError::Malformed { reason: "a change date's time of day is out of range" });
    }
    let days = if date.year == 0 {
        weekday_of_month(year, date)?
    } else if date.year == year {
        days_of(year, date.month, date.day)?
    } else {
        // GetTimeZoneInformationForYear answers for the year asked; a date fixed in another
        // year would say nothing about this one.
        return Err(ZoneError::Malformed { reason: "a change date names another year" });
    };
    let time_of_day = i64::from(date.hour) * HOUR
        + i64::from(date.minute) * MINUTE
        + i64::from(date.second) * SECOND
        + i64::from(date.millisecond) * MILLI;
    Ok(days * DAY + time_of_day)
}

/// The days from the Unix epoch to the weekday of a month that `date` names in `year`.
fn weekday_of_month(year: u16, date: &RuleDate) -> Result<i64, ZoneError> {
    if date.day_of_week > 6 || !(1..=5).contains(&date.day) {
        return Err(ZoneError::Malformed { reason: "a change date names no weekday of the month" });
    }
    let first_of_month = days_of(year, date.month, 1)?;
    let first_of_next = if date.month == 12 {
        days_of(year, 12, 31)? + 1
    } else {
        days_of(year, date.month + 1, 1)?
    };
    // 1970-01-01 was a Thursday, day 4 counting from Sunday.
    let weekday_of_first = (first_of_month + 4).rem_euclid(7);
    let to_first = (i64::from(date.day_of_week) - weekday_of_first).rem_euclid(7);
    let nth = first_of_month + to_first + 7 * (i64::from(date.day) - 1);
    // The fifth of a weekday is the last one, in a month that has only four.
    Ok(if nth < first_of_next { nth } else { nth - 7 })
}

/// The part of a timeline from `from` up to `until`: the offset in force just before `from`,
/// then the changes, in order, the later of two at one instant holding, and none that changes
/// nothing.
fn in_window(mut timeline: Vec<(i64, i32)>, from: i64, until: i64) -> ZoneOffsets {
    // Stable, so two entries at one instant keep the order they were made in.
    timeline.sort_by_key(|&(at, _)| at);
    let before = timeline.iter().take_while(|&&(at, _)| at < from).last();
    // The timeline starts a year before `from`; with nothing before it, the first entry is
    // the nearest reading.
    let initial_min = before.or_else(|| timeline.first()).map_or(0, |&(_, offset)| offset);
    let mut changes: Vec<(WallTime, i32)> = Vec::new();
    for &(at, offset) in timeline.iter().filter(|&&(at, _)| from <= at && at < until) {
        if changes.last().is_some_and(|&(last, _)| last == WallTime(at)) {
            changes.pop();
        }
        let in_force = changes.last().map_or(initial_min, |&(_, last)| last);
        if offset != in_force {
            changes.push((WallTime(at), offset));
        }
    }
    ZoneOffsets { initial_min, changes }
}

#[cfg(test)]
mod tests;
