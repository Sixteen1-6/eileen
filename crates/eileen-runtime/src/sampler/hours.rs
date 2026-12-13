//! The sampler's hourly summaries and the usual memory they give (BUILD.md section 2.16, WP2
//! acceptance 14).
//!
//! The readings of each hour, on a grid from the first reading as the 30 s windows are, become
//! one `HourSummary`, which a sampler reading real memory appends to the machine-wide
//! `memory-hours.jsonl`; the file's newest-line rule keeps the PC to one line per hour however
//! many runtimes run. The first reading starts the grid without joining an hour, as it does for
//! the windows.
//!
//! The usual memory reaches the core as `MachineEvent::Usual`. Once the file's last 7 days hold
//! 24 hours of at least 360 readings, it is `samples::usual_of` over them, read at the first
//! reading and after each hour. Until then it is the highest available reading of the first
//! minute after start, with `hours` 0, sent when that minute is over and again after each hour.

use std::time::Duration;

use eileen_buildguard::samples::{self, HOUR, HourSummary, Source, Usual};
use eileen_contracts::ids::MonoTime;
use eileen_contracts::machine::UsualMemory;

use super::{EVERY, nanos};

/// The first minute after start, whose readings stand in for the usual memory until the file
/// has enough hours.
pub(super) const FIRST_MINUTE: Duration = Duration::from_secs(60);
/// The most readings an hour, or the first minute, keeps; an hour of 5 s readings is 720.
const MOST_READINGS: usize = 1_000;

/// What one reading adds to its hour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Kept {
    /// Available memory, MB.
    pub(super) available_mb: u32,
    /// Commit headroom, MB.
    pub(super) headroom_mb: u32,
    /// The paging rate, KB/s.
    pub(super) paging_kb_s: u32,
    /// What the plan's own items held, MB.
    pub(super) plan_items_mb: u32,
    /// Whether a build slot was held.
    pub(super) slot_held: bool,
}

/// Why the usual memory is due now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UsualDue {
    /// The first reading: the file's usual memory, if it has one.
    Start,
    /// The first minute is over: its reading, unless the file had one at start.
    FirstMinute,
    /// An hour has closed: the file's, or else the first minute's.
    Hour,
}

/// What a reading closed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Closed {
    /// The hour it closed, if any.
    pub(super) hour: Option<HourSummary>,
    /// Whether the usual memory is due, and why.
    pub(super) usual: Option<UsualDue>,
}

/// The hour being summarised and the first minute's readings.
#[derive(Debug, Default)]
pub(super) struct Hours {
    /// The first reading's monotonic time and wall time in ms.
    origin: Option<(MonoTime, u64)>,
    /// The grid index of the end of the hour being filled.
    next: u64,
    hour: Vec<Kept>,
    first_minute: Vec<Kept>,
    /// The first minute's usual memory, once that minute is over.
    pub(super) fallback: Option<UsualMemory>,
}

impl Hours {
    /// Adds one reading. A reading up to half a period before an hour's end closes that hour,
    /// stamped with the grid end, so one runtime's hours are always whole hours apart. A reading
    /// after a gap that skipped an hour's end closes the hour being filled at its own end,
    /// without the reading, which starts the next one; nor does it join the first minute.
    pub(super) fn add(&mut self, mono: MonoTime, at_ms: u64, kept: Kept) -> Closed {
        let Some((origin, origin_ms)) = self.origin else {
            *self = Self {
                origin: Some((mono, at_ms)),
                next: 1,
                first_minute: vec![kept],
                ..Self::default()
            };
            return Closed { hour: None, usual: Some(UsualDue::Start) };
        };
        let since = mono.0.saturating_sub(origin.0).saturating_add(nanos(EVERY) / 2);
        let mut closed = Closed::default();
        if self.fallback.is_none() {
            let in_minute = since <= nanos(FIRST_MINUTE).saturating_add(nanos(EVERY));
            if in_minute && self.first_minute.len() < MOST_READINGS {
                self.first_minute.push(kept);
            }
            if since >= nanos(FIRST_MINUTE) {
                self.fallback = first_minute_usual(&self.first_minute);
                self.first_minute = Vec::new();
                closed.usual = Some(UsualDue::FirstMinute);
            }
        }
        let reached = since / nanos(HOUR).max(1);
        let gap = reached > self.next;
        if !gap && self.hour.len() < MOST_READINGS {
            self.hour.push(kept);
        }
        if reached >= self.next {
            let hour_ms = u64::try_from(HOUR.as_millis()).unwrap_or(u64::MAX);
            let end = if gap { self.next } else { reached };
            closed.hour =
                summary(&self.hour, origin_ms.saturating_add(end.saturating_mul(hour_ms)));
            closed.usual = Some(UsualDue::Hour);
            self.hour.clear();
            if gap {
                self.hour.push(kept);
            }
            self.next = reached.saturating_add(1);
        }
        closed
    }
}

/// The contracts' form of the file's usual memory.
pub(super) const fn usual_memory(usual: Usual) -> UsualMemory {
    UsualMemory {
        hours: usual.hours,
        available_mb: usual.available_mb,
        plan_items_mb: usual.plan_items_mb,
        headroom_p10_mb: usual.headroom_p10_mb,
    }
}

/// The first minute's stand-in: its highest available reading with what the plan's items held
/// at that same reading, since the usual free memory is the two added together, and the 10th
/// percentile of the minute's headroom.
fn first_minute_usual(readings: &[Kept]) -> Option<UsualMemory> {
    let highest = readings.iter().max_by_key(|kept| kept.available_mb)?;
    let headroom: Vec<u32> = readings.iter().map(|kept| kept.headroom_mb).collect();
    Some(UsualMemory {
        hours: 0,
        available_mb: highest.available_mb,
        plan_items_mb: highest.plan_items_mb,
        headroom_p10_mb: samples::percentile(&headroom, 10)?,
    })
}

/// One hour's summary of `readings`, ending at `end_ms`; `None` for no readings.
fn summary(readings: &[Kept], end_ms: u64) -> Option<HourSummary> {
    let field = |value: fn(&Kept) -> u32| readings.iter().map(value).collect::<Vec<u32>>();
    let available = field(|kept| kept.available_mb);
    let count = u64::try_from(readings.len()).ok().filter(|&count| count > 0)?;
    let held = readings.iter().filter(|kept| kept.slot_held).count();
    let held_pct = (u64::try_from(held).ok()? * 100).saturating_add(count / 2) / count;
    Some(HourSummary {
        at_ms: end_ms,
        avail_p10_mb: samples::percentile(&available, 10)?,
        avail_p50_mb: samples::percentile(&available, 50)?,
        avail_p90_mb: samples::percentile(&available, 90)?,
        headroom_p10_mb: samples::percentile(&field(|kept| kept.headroom_mb), 10)?,
        paging_p75_kb_s: samples::percentile(&field(|kept| kept.paging_kb_s), 75)?,
        plan_items_mb: samples::percentile(&field(|kept| kept.plan_items_mb), 50)?,
        slot_held_pct: u8::try_from(held_pct).unwrap_or(u8::MAX),
        samples: u32::try_from(count).unwrap_or(u32::MAX),
        src: Source::Runtime,
    })
}

#[cfg(test)]
mod tests;
