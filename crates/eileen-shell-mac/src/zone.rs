//! The zone reader (BUILD.md section 3.3.3, decision D86): the Mac's offsets from UTC and when
//! they change, for `eileen-core`'s `LocalTime`, which the fast path's "what time is it" speaks.
//! [`local_offsets`] has the shape of `eileen-shell-win`'s zone reader: for a year, the offset
//! in force as it starts and each change through the end of the next year, as (`WallTime`,
//! minutes east of UTC) pairs that the composition root turns into `LocalTime`, since this crate
//! may not depend on `eileen-core`.
//!
//! - libSystem names a zone's offset at an instant (`localtime_r`) and never its changes, so the
//!   reader asks for one instant a day and, where two days differ, halves the time between them
//!   down to the second the change takes effect: about 800 calls, under a millisecond. Since
//!   1970 no zone of tzdata 2026f has changed twice within 6 days, so a day hides no change.
//! - Offsets are whole minutes, rounded to the nearest. No zone has had an offset with seconds
//!   since January 1972.
//! - Read once at start, as on Windows: a daylight-saving change in the two years needs no
//!   restart, and a Mac that travels to another zone speaks the old one until the next start.
//! - A process's first `localtime_r` asks `notifyd` to tell it of a change of zone, and waits for
//!   the answer without a limit. So the reader runs on a thread of its own and is given up after
//!   2 s (BUILD.md section 2.1 rule 2). A thread given up on keeps libSystem's lock on the zone,
//!   so nothing else in the process gets a local time until `notifyd` answers.
//!
//! # Why `localtime_r`, and what it costs
//!
//! Unlike the Windows and Linux readers, this one follows the `TZ` variable: started from a
//! terminal that sets it, Eileen speaks that zone, as `date` there does, and not the menu bar
//! clock's. An app started from the Finder, the Dock or at login has no `TZ`. No call of
//! libSystem reads the system's zone past `TZ`, and taking the variable out for the call would
//! take it from every thread and every child started meanwhile. The two ways around it cost more
//! today: `CFTimeZone` takes a zone by name, but links the first framework (docs/MACOS.md section
//! 2); and reading `/etc/localtime` needs a `TZif` parser, which `eileen-shell-linux` has, so the
//! better step is one neutral parser for both rather than a second one here.
//!
//! # Traps
//!
//! - libSystem falls back to UTC without an error. So the reader first opens the file libSystem
//!   will read, the system's or the one `TZ` names, and fails when that is missing, not a file or
//!   too short for a header. It does not judge what the file says: a damaged one still reads as
//!   UTC, and so does a `TZ` with a digit that is neither a zone's name nor a rule.

use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use eileen_contracts::ids::{Date, WallTime};
use eileen_platform::PlatformError;
use eileen_stdx::thread::spawn_named;

use crate::ffi;

/// Where libSystem looks up the zone `TZ` names.
const ZONES: &str = "/var/db/timezone/zoneinfo";

/// The system's zone: a link into [`ZONES`], which System Settings writes.
const LOCALTIME: &str = "/etc/localtime";

/// The bytes of a `TZif` file's header (RFC 9636 section 3.1).
const HEADER: usize = 44;

/// How long the start waits for the zone, which takes under a millisecond.
const DEADLINE: Duration = Duration::from_secs(2);

/// Seconds in a day: how far apart the reader asks for the offset.
const DAY: i64 = 24 * 60 * 60;

/// Microseconds in a second, `WallTime`'s unit.
const MICROS: i64 = 1_000_000;

/// The Mac's offsets from UTC over two years.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZoneOffsets {
    /// Minutes east of UTC just before the first year starts, and until the first change.
    pub initial_min: i32,
    /// Each change from the first year's start, 00:00 UTC on January 1, until the same instant
    /// two years later: when it takes effect and the minutes east of UTC from then on. In order,
    /// each instant once, each offset different from the one before.
    pub changes: Vec<(WallTime, i32)>,
}

/// The Mac's offsets from UTC from the start of `year` to the end of the next year. The caller
/// passes the year of its own clock's wall time, logs an error and then uses UTC.
///
/// # Errors
///
/// `PlatformError::Invalid` for a year the calendar's end, 9999, comes too soon after,
/// `PlatformError::Io` when the zone's file cannot be read, and `PlatformError::DeadlineExceeded`
/// when libSystem does not answer in time.
pub fn local_offsets(year: u16) -> Result<ZoneOffsets, PlatformError> {
    let tz = std::env::var_os("TZ").map(|tz| tz.to_string_lossy().into_owned());
    read(zone_file(tz.as_deref()), year, DEADLINE, ffi::utc_offset_seconds)
}

/// The file libSystem takes the zone from when `TZ` is `tz`, or `None` when there may be none: an
/// empty `TZ` is UTC, and one with a digit may be a rule, such as "EST5EDT", unless a colon says
/// that it is a name.
fn zone_file(tz: Option<&str>) -> Option<PathBuf> {
    let name = match tz {
        None => LOCALTIME,
        Some(tz) => match tz.strip_prefix(':') {
            Some(name) => name,
            None if tz.is_empty() || tz.contains(|c: char| c.is_ascii_digit()) => return None,
            None => tz,
        },
    };
    // An absolute name replaces the folder, as it does in libSystem.
    Some(Path::new(ZONES).join(name))
}

/// [`local_offsets`] from `seconds_at`, the seconds east of UTC at an instant, once `file` reads,
/// and within `limit`.
fn read(
    file: Option<PathBuf>,
    year: u16,
    limit: Duration,
    seconds_at: impl Fn(i64) -> Result<i64, PlatformError> + Send + 'static,
) -> Result<ZoneOffsets, PlatformError> {
    let (from, until) = (start_of(year)?, start_of(year.saturating_add(2))?);
    let find = move || {
        if let Some(file) = file {
            File::open(file)
                .and_then(|mut file| file.read_exact(&mut [0; HEADER]))
                .map_err(|error| PlatformError::io("the Mac's time zone", &error))?;
        }
        offsets(from, until, |at| minutes(seconds_at(at)?))
    };
    let (answer, answered) = mpsc::sync_channel(1);
    // Detached: it answers through `answered`, or no one waits for it.
    drop(
        spawn_named("eileen-zone", move || answer.send(find()))
            .map_err(|error| PlatformError::io("the time zone's thread", &error))?,
    );
    let late = PlatformError::DeadlineExceeded { call: "localtime_r" };
    answered.recv_timeout(limit).unwrap_or(Err(late))
}

/// 00:00 UTC on January 1 of `year`, in seconds since the Unix epoch.
fn start_of(year: u16) -> Result<i64, PlatformError> {
    let first = Date::new(year, 1, 1).map_err(|_| PlatformError::Invalid {
        what: "year",
        detail: format!("{year} is not on the calendar"),
    })?;
    Ok(first.days_since_epoch() * DAY)
}

/// Seconds to the nearest whole minute.
fn minutes(seconds: i64) -> Result<i32, PlatformError> {
    i32::try_from((seconds + 30).div_euclid(60)).map_err(|_| PlatformError::Invalid {
        what: "offset from UTC",
        detail: format!("{seconds} s"),
    })
}

/// The offset just before `from` and each change from then until `until`, both in seconds since
/// the Unix epoch, where `offset_at` gives the minutes east of UTC in force at an instant.
fn offsets(
    from: i64,
    until: i64,
    mut offset_at: impl FnMut(i64) -> Result<i32, PlatformError>,
) -> Result<ZoneOffsets, PlatformError> {
    let mut at = from - 1;
    let initial_min = offset_at(at)?;
    let mut in_force = initial_min;
    let mut changes = Vec::new();
    while at < until - 1 {
        // `in_force` holds at `at`, and `next` at `after`, a later instant.
        let mut after = (at + DAY).min(until - 1);
        let mut next = offset_at(after)?;
        if next == in_force {
            at = after;
            continue;
        }
        while after - at > 1 {
            let middle = at + (after - at) / 2;
            let offset = offset_at(middle)?;
            if offset == in_force {
                at = middle;
            } else {
                (after, next) = (middle, offset);
            }
        }
        changes.push((WallTime(after * MICROS), next));
        (at, in_force) = (after, next);
    }
    Ok(ZoneOffsets { initial_min, changes })
}

#[cfg(test)]
mod tests;
