//! Where a moment stands on a timeline (BUILD.md section 2.7 and story E7): its frame, the
//! timecode that Resolve takes and shows for it, and its seconds from the timeline's start.
//!
//! A timecode counts whole frames in a second, 24 of them at 23.976 and 30 at 29.97, so there its
//! seconds are a thousandth longer than a clock's. Someone who edits reads a time off Resolve's
//! window. So a second is always one of the timecode's here, in what Eileen takes and in what she
//! gives: "go to 15:30" ends where the window shows 15:30. By a clock it would end 22 frames
//! earlier at 23.976.
//!
//! Drop-frame timecode stays with the clock by leaving out numbers, never frames: at 29.97 the
//! first two of each minute but every tenth, at 59.94 four and at 119.88 eight. A time whose
//! number is left out means the first frame after it.

use std::time::Duration;

use super::bridge::methods::timeline::Timeline;

const NANOS_PER_SECOND: u128 = 1_000_000_000;
/// How far the rate that Resolve gives may be from the real one: it says 23.976 or 23.98.
const RATE_SLACK: f64 = 0.01;
/// What people and programs write between the parts of a timecode.
const MARKS: [char; 4] = [':', ';', '.', ','];

/// A place on a timeline, in each of the ways that it is said.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    /// The frame, as Resolve counts them for clips.
    pub frame: u64,
    /// Frames from the timeline's first, as Resolve counts them for markers.
    pub from_start: u32,
    /// The timecode that Resolve shows there.
    pub tc: String,
    /// Seconds from the timeline's start, as its timecode counts them.
    pub offset_s: f64,
}

/// Why there is no such place.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum NoPlace {
    /// No timecode counts at this rate.
    #[error("Resolve says {0} frames a second for this timeline, and no timecode counts that way")]
    Rate(f64),
    /// Where the timeline starts is unknown.
    #[error("Resolve gives a start timecode for this timeline that cannot be read")]
    Start,
    /// It is not in the form of a timecode.
    #[error("a timecode has hours, minutes, seconds and frames, as in 01:15:30:00")]
    Form,
    /// The timeline has fewer frames in a second.
    #[error("a second of this timeline has only the frames 0 to {last}")]
    Frame {
        /// The highest.
        last: u32,
    },
    /// It is before the timeline's first frame.
    #[error("that is before the start of the timeline")]
    BeforeStart,
    /// Timecodes end at 24 hours.
    #[error("that is past 24 hours, where timecodes end")]
    PastMidnight,
}

/// Tells the places on one timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ruler {
    numbers: Numbers,
    /// The number of the first frame.
    start: u32,
    /// The first frame, as Resolve counts them for clips.
    start_frame: u64,
    /// What stands before the frame in a timecode, and how many digits the frame has at least. Both
    /// are as Resolve writes them in the first one.
    mark: char,
    digits: usize,
}

impl Ruler {
    /// The ruler of a timeline, as `timeline_info` gave it.
    pub fn of(timeline: &Timeline) -> Result<Self, NoPlace> {
        let numbers = Numbers::new(timeline.fps, timeline.drop_frame)?;
        let start = numbers.read(&timeline.start_tc).map_err(|_| NoPlace::Start)?;
        let start_tc = timeline.start_tc.trim();
        Ok(Self {
            numbers,
            start: numbers.kept(start),
            start_frame: timeline.start_frame,
            mark: if start_tc.contains(';') { ';' } else { ':' },
            digits: start_tc.rsplit(MARKS).next().map_or(2, str::len).max(2),
        })
    }

    /// The place this many seconds from the start.
    pub fn at(self, offset_s: f64) -> Result<Place, NoPlace> {
        if offset_s < 0.0 {
            return Err(NoPlace::BeforeStart);
        }
        let offset = Duration::try_from_secs_f64(offset_s).map_err(|_| NoPlace::PastMidnight)?;
        let per_second = u128::from(self.numbers.per_second);
        let from_start = (offset.as_nanos() * per_second + NANOS_PER_SECOND / 2) / NANOS_PER_SECOND;
        self.numbered(u32::try_from(from_start).map_err(|_| NoPlace::PastMidnight)?)
    }

    /// The place of a timecode. One before the timeline's first is a time from the start, as
    /// `00:15:30:00` is on a timeline that starts at one hour.
    pub fn find(self, tc: &str) -> Result<Place, NoPlace> {
        let number = self.numbers.read(tc)?;
        self.numbered(number.checked_sub(self.start).unwrap_or(number))
    }

    /// The place of a clip's frame.
    pub fn frame(self, frame: u64) -> Result<Place, NoPlace> {
        self.nth(frame.checked_sub(self.start_frame))
    }

    /// The place of a marker's frame, which Resolve counts from the timeline's first.
    pub fn marker(self, frame: i64) -> Result<Place, NoPlace> {
        self.nth(u64::try_from(frame).ok())
    }

    /// The place this many frames from the start, or `None` for one before it.
    fn nth(self, from_start: Option<u64>) -> Result<Place, NoPlace> {
        let from_start = from_start.ok_or(NoPlace::BeforeStart)?;
        let last = self.numbers.frames(self.numbers.in_a_day() - 1);
        let frames = u32::try_from(from_start).ok();
        let frames = frames.and_then(|frames| frames.checked_add(self.numbers.frames(self.start)));
        let frames = frames.filter(|frames| *frames <= last).ok_or(NoPlace::PastMidnight)?;
        self.numbered(self.numbers.of_frame(frames) - self.start)
    }

    /// The place whose number is this much higher than the first frame's.
    fn numbered(self, from_start: u32) -> Result<Place, NoPlace> {
        let numbers = self.numbers;
        let number = self.start.checked_add(from_start).filter(|at| *at < numbers.in_a_day());
        let number = numbers.kept(number.ok_or(NoPlace::PastMidnight)?);
        let from_start = numbers.frames(number) - numbers.frames(self.start);
        let frame = self.start_frame.checked_add(from_start.into()).ok_or(NoPlace::PastMidnight)?;
        Ok(Place {
            frame,
            from_start,
            tc: self.write(number),
            offset_s: f64::from(number - self.start) / f64::from(numbers.per_second),
        })
    }

    fn write(self, number: u32) -> String {
        let per_second = self.numbers.per_second;
        let (seconds, frame) = (number / per_second, number % per_second);
        let (hours, minutes, seconds) = (seconds / 3_600, seconds / 60 % 60, seconds % 60);
        let Self { mark, digits, .. } = self;
        format!("{hours:02}:{minutes:02}:{seconds:02}{mark}{frame:0digits$}")
    }
}

/// Whether a timeline of this rate can have drop-frame timecode.
pub(super) fn can_drop(fps: f64) -> bool {
    Numbers::new(fps, true).is_ok_and(|numbers| numbers.left_out > 0)
}

/// Whether a timeline has drop-frame timecode, by the count of its first frame. From the first
/// minute on, the two kinds give each timecode another frame. `None` when both fit, or neither.
pub(super) fn drops_by_first_frame(fps: f64, start_tc: &str, start_frame: u64) -> Option<bool> {
    let fits = |drop_frame| {
        let numbers = Numbers::new(fps, drop_frame).ok()?;
        let first = numbers.kept(numbers.read(start_tc).ok()?);
        Some(u64::from(numbers.frames(first)) == start_frame)
    };
    let (drops, counts_all) = (fits(true)?, fits(false)?);
    (drops != counts_all).then_some(drops)
}

/// The numbers that a timecode gives the frames of a day, all of them and those it leaves out.
/// The first is 0, and the one at 00:00:01:00 is the number of frames in a second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Numbers {
    /// In a second, at most 1,000.
    per_second: u32,
    /// Left out at the start of a minute.
    left_out: u32,
}

impl Numbers {
    fn new(fps: f64, drop_frame: bool) -> Result<Self, NoPlace> {
        let near = |rate: f64| (rate - fps).abs() < RATE_SLACK;
        let per_second = (1..=1_000)
            .find(|whole| near(f64::from(*whole)) || near(f64::from(*whole) / 1.001))
            .ok_or(NoPlace::Rate(fps))?;
        let can_drop = matches!(per_second, 30 | 60 | 120);
        Ok(Self { per_second, left_out: if drop_frame && can_drop { per_second / 15 } else { 0 } })
    }

    const fn per_minute(self) -> u32 {
        60 * self.per_second
    }

    const fn in_a_day(self) -> u32 {
        24 * 60 * self.per_minute()
    }

    /// This number, or the first after it that is not left out.
    const fn kept(self, number: u32) -> u32 {
        let (minute, in_minute) = (number / self.per_minute(), number % self.per_minute());
        if in_minute < self.left_out && minute % 10 != 0 {
            number - in_minute + self.left_out
        } else {
            number
        }
    }

    /// How many frames come before the one with this number, which is not left out.
    const fn frames(self, number: u32) -> u32 {
        let minutes = number / self.per_minute();
        number - self.left_out * (minutes - minutes / 10)
    }

    /// The number of the frame that this many come before.
    const fn of_frame(self, frames: u32) -> u32 {
        let short = self.per_minute() - self.left_out;
        let ten_minutes = self.per_minute() + 9 * short;
        let (tens, rest) = (frames / ten_minutes, frames % ten_minutes);
        let short_ones =
            if rest < self.per_minute() { 0 } else { 1 + (rest - self.per_minute()) / short };
        frames + self.left_out * (9 * tens + short_ones)
    }

    /// The number in a timecode, whichever marks stand between its parts.
    fn read(self, tc: &str) -> Result<u32, NoPlace> {
        let mut parts = tc.trim().split(MARKS).map(|part| {
            let digits = matches!(part.len(), 1..=3) && part.bytes().all(|b| b.is_ascii_digit());
            part.parse::<u32>().ok().filter(|_| digits)
        });
        let mut next = || parts.next().flatten().ok_or(NoPlace::Form);
        let (hours, minutes, seconds, frame) = (next()?, next()?, next()?, next()?);
        if parts.next().is_some() || minutes > 59 || seconds > 59 {
            return Err(NoPlace::Form);
        }
        if hours > 23 {
            return Err(NoPlace::PastMidnight);
        }
        if frame >= self.per_second {
            return Err(NoPlace::Frame { last: self.per_second - 1 });
        }
        Ok(((hours * 60 + minutes) * 60 + seconds) * self.per_second + frame)
    }
}

#[cfg(test)]
mod tests;
