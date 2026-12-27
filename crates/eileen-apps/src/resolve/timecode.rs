//! Where a moment stands on a timeline (BUILD.md section 2.7 and story E7): its frame, the
//! timecode that Resolve takes and shows for it, and its time in seconds.
//!
//! A timecode counts whole frames in a second, 24 of them at 23.976 and 30 at 29.97, so there its
//! seconds are a thousandth longer than a clock's. Someone who edits reads a time off Resolve's
//! window. So a second is always one of the timecode's here, in what an op takes and in what it
//! gives. By a clock "go to 15:30" would end 22 frames too early at 23.976.
//!
//! Times count from the timeline's first frame ([`Ruler::at`]). A timeline that starts shortly
//! before a whole hour has a leader there, such as bars and a slate, and its times count from the
//! hour. A time that is said as the window shows it goes by the window ([`Ruler::said`]).
//!
//! Drop-frame timecode stays with the clock by leaving out numbers, never frames: at 29.97 the
//! first two of each minute but every tenth, at 59.94 four and at 119.88 eight. A number that is
//! left out stands for the first frame after it.

use std::time::Duration;

use super::bridge::methods::timeline::Timeline;

const NANOS_PER_SECOND: u128 = 1_000_000_000;
/// How far the rate that Resolve gives may be from the real one: it says 23.976 or 23.98.
const RATE_SLACK: f64 = 0.01;
/// A leader is shorter than this, in seconds.
const LEADER: u32 = 600;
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
    /// Its time in seconds of the timecode. In a leader it is negative.
    pub offset_s: f64,
}

/// Why there is no such place.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum NoPlace {
    /// No timecode counts at this rate.
    #[error("Resolve says {0} frames a second for this timeline, and no timecode counts that way")]
    Rate(f64),
    /// The timeline's start timecode, first frame, end and rate do not belong together.
    #[error("what Resolve says of where this timeline starts and ends does not add up")]
    Unclear,
    /// It is not in the form of a timecode.
    #[error("a timecode has hours, minutes, seconds and frames, as in 01:15:30:00")]
    Form,
    /// The timeline has fewer frames in a second.
    #[error("a second of this timeline has only the frames 0 to {last}")]
    Frame {
        /// The highest.
        last: u32,
    },
    /// The timeline has no clips.
    #[error("there is nothing on this timeline yet")]
    Empty,
    /// The timeline does not go that far, or starts later.
    #[error("that is not on this timeline, which goes from {first} to {end}")]
    Outside {
        /// Its first timecode.
        first: String,
        /// The one at its end.
        end: String,
    },
}

/// Tells the places on one timeline.
///
/// Its numbers go on after midnight, where the timecode starts again at 00:00:00:00.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ruler {
    numbers: Numbers,
    /// The number of the first frame.
    start: u32,
    /// The number from which times count.
    zero: u32,
    /// How many frames there are, at most as many as have a timecode of their own.
    length: u32,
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
        let start_tc = timeline.start_tc.trim();
        let start = numbers.read(start_tc).map_err(|_| NoPlace::Unclear)?;
        // Either kind of timecode will do: how Resolve counts the first frame of a timeline with
        // drop-frame timecode was never measured.
        let fits = |drop_frame| {
            Numbers::new(timeline.fps, drop_frame).is_ok_and(|numbers| {
                u64::from(numbers.frames(numbers.kept(start))) == timeline.start_frame
            })
        };
        let fits = timeline.start_frame == 0 || fits(false) || fits(true);
        let length = timeline.end_frame.checked_sub(timeline.start_frame).filter(|_| fits);
        let length = u32::try_from(length.ok_or(NoPlace::Unclear)?).unwrap_or(u32::MAX);
        let length = length.min(numbers.frames(numbers.in_a_day()) - 1);

        let start = numbers.kept(start);
        let hour = 3_600 * numbers.per_second;
        let next_hour = start - start % hour + hour;
        let has_leader = next_hour - start < LEADER * numbers.per_second
            && numbers.frames(next_hour) - numbers.frames(start) < length;
        Ok(Self {
            numbers,
            start,
            zero: if has_leader { next_hour } else { start },
            length,
            start_frame: timeline.start_frame,
            mark: if start_tc.contains(';') { ';' } else { ':' },
            digits: start_tc.rsplit(MARKS).next().map_or(2, str::len).max(2),
        })
    }

    /// The place at a time.
    pub fn at(self, offset_s: f64) -> Result<Place, NoPlace> {
        self.counted(offset_s).ok_or_else(|| self.outside())
    }

    /// The place that the user means by a time that they say as Resolve's window shows it
    /// (`as_shown` in the contract), and the other one that they may mean by it.
    ///
    /// They leave out an hour that is always the same. So "15:30" is a time from the start, and
    /// "1:15:30" is the timecode itself, also on two hours that start at one hour. When the
    /// timeline has no such place, it is the other way round.
    pub fn said(self, time_s: f64) -> Result<(Place, Option<Place>), NoPlace> {
        let counted = self.counted(time_s);
        let shown = self.number(time_s).and_then(|number| self.shows(number));
        let in_order = if time_s < 3_600.0 { [counted, shown] } else { [shown, counted] };
        let mut places = in_order.into_iter().flatten();
        let place = places.next().ok_or_else(|| self.outside())?;
        let other = places.next().filter(|other| *other != place);
        Ok((place, other))
    }

    /// The place that someone means by a whole timecode. One that is not on the timeline is a time
    /// from the start: `00:15:30:00` on a timeline that starts at one hour.
    pub fn find(self, tc: &str) -> Result<Place, NoPlace> {
        let number = self.numbers.read(tc)?;
        let place = self.shows(number).or_else(|| self.on_it(self.zero + number));
        place.ok_or_else(|| self.outside())
    }

    /// The place of a timecode that Resolve gave. The playhead can stand past the end, but after
    /// midnight only a place on the timeline is known.
    pub fn shown(self, tc: &str) -> Result<Place, NoPlace> {
        let number = self.numbers.read(tc)?;
        self.place(number).or_else(|| self.shows(number)).ok_or_else(|| self.outside())
    }

    /// The place of a clip's frame.
    pub fn frame(self, frame: u64) -> Result<Place, NoPlace> {
        self.nth(frame.checked_sub(self.start_frame))
    }

    /// The place of a marker's frame, which Resolve counts from the timeline's first. It also keeps
    /// markers that stand before that, or past the end.
    pub fn marker(self, frame: i64) -> Result<Place, NoPlace> {
        self.nth(u64::try_from(frame).ok())
    }

    /// The place this many frames from the first, or `None` for one before it.
    fn nth(self, from_start: Option<u64>) -> Result<Place, NoPlace> {
        let frames = from_start
            .and_then(|frames| u32::try_from(frames).ok())
            .filter(|frames| *frames < self.numbers.frames(self.numbers.in_a_day()))
            .map(|frames| self.numbers.frames(self.start) + frames);
        let place = frames.and_then(|frames| self.place(self.numbers.of_frame(frames)));
        place.ok_or_else(|| self.outside())
    }

    /// The number of a time, and of the nearer frame when it is between two.
    fn number(self, time_s: f64) -> Option<u32> {
        let time = Duration::try_from_secs_f64(time_s).ok()?;
        let numbers = time.as_nanos() * u128::from(self.numbers.per_second);
        u32::try_from((numbers + NANOS_PER_SECOND / 2) / NANOS_PER_SECOND).ok()
    }

    /// The place on the timeline at a time, counted from `zero`.
    fn counted(self, offset_s: f64) -> Option<Place> {
        let number = self.number(offset_s.abs())?;
        self.on_it(if offset_s < 0.0 {
            self.zero.checked_sub(number)?
        } else {
            self.zero.checked_add(number)?
        })
    }

    /// The place on the timeline whose timecode has this number, today or after midnight.
    fn shows(self, number: u32) -> Option<Place> {
        let after_midnight = number.checked_add(self.numbers.in_a_day());
        self.on_it(number).or_else(|| self.on_it(after_midnight?))
    }

    /// The place with this number, when it is on the timeline or at its end.
    fn on_it(self, number: u32) -> Option<Place> {
        self.place(number).filter(|place| place.from_start <= self.length)
    }

    /// The place with this number, when it is not before the first frame.
    fn place(self, number: u32) -> Option<Place> {
        let numbers = self.numbers;
        let number = numbers.kept(number);
        let from_start = numbers.frames(number).checked_sub(numbers.frames(self.start))?;
        Some(Place {
            frame: self.start_frame + u64::from(from_start),
            from_start,
            tc: self.write(number),
            offset_s: (f64::from(number) - f64::from(self.zero)) / f64::from(numbers.per_second),
        })
    }

    fn outside(self) -> NoPlace {
        if self.length == 0 {
            return NoPlace::Empty;
        }
        let end = self.numbers.of_frame(self.numbers.frames(self.start) + self.length);
        NoPlace::Outside { first: self.write(self.start), end: self.write(end) }
    }

    fn write(self, number: u32) -> String {
        let per_second = self.numbers.per_second;
        let (seconds, frame) = (number / per_second, number % per_second);
        let (hours, minutes, seconds) = (seconds / 3_600 % 24, seconds / 60 % 60, seconds % 60);
        let Self { mark, digits, .. } = self;
        format!("{hours:02}:{minutes:02}:{seconds:02}{mark}{frame:0digits$}")
    }
}

/// Whether a timeline of this rate can have drop-frame timecode.
pub(super) fn can_drop(fps: f64) -> bool {
    Numbers::new(fps, true).is_ok_and(|numbers| numbers.left_out > 0)
}

/// Whether a timeline has drop-frame timecode, by its first frame: yes when its count fits no other
/// kind, and no when its timecode is one that drop-frame timecode leaves out. `None` when it does
/// not say.
pub(super) fn drops_by_first_frame(fps: f64, start_tc: &str, start_frame: u64) -> Option<bool> {
    let numbers = Numbers::new(fps, true).ok()?;
    let start = numbers.read(start_tc).ok()?;
    if numbers.kept(start) != start {
        return Some(false);
    }
    let frames = numbers.frames(start);
    (frames != start && u64::from(frames) == start_frame).then_some(true)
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
        if parts.next().is_some() || hours > 23 || minutes > 59 || seconds > 59 {
            return Err(NoPlace::Form);
        }
        if frame >= self.per_second {
            return Err(NoPlace::Frame { last: self.per_second - 1 });
        }
        Ok(((hours * 60 + minutes) * 60 + seconds) * self.per_second + frame)
    }
}

#[cfg(test)]
mod tests;
