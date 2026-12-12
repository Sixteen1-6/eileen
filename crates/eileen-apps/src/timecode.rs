//! Absolute targets for Resolve's `goto` (BUILD.md sections 2.7 and 6.8).

use std::time::Duration;

// In each ten-minute block at 29.97 drop-frame, the first minute keeps all its
// labels. Each of the other nine skips 00 and 01 at the start of the minute.
const FULL_MINUTE: u64 = 30 * 60;
const SHORT_MINUTE: u64 = FULL_MINUTE - 2;
const TEN_MINUTES: u64 = FULL_MINUTE + 9 * SHORT_MINUTE;

/// Where to seek and which frame to check when reading the playhead back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GotoTarget {
    /// Absolute frame number, in the same units as the timeline's start frame.
    pub frame: u64,
    /// The label to send to `SetCurrentTimecode`.
    pub timecode: String,
}

/// Why an offset cannot be turned into a Resolve timecode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TimecodeError {
    /// The frame rate or its combination with drop-frame numbering is unsupported.
    #[error("unsupported frame rate or drop-frame setting")]
    UnsupportedRate,
    /// Wrapping to zero could put the playhead before the timeline starts.
    #[error("the target is outside the 24-hour timecode range")]
    OutOfRange,
}

/// Add the elapsed time to the absolute start frame from the bridge's `timeline_info`.
///
/// Round to the nearest frame, with ties going forward. Supports 24, 25 and 30 fps
/// with continuous numbering, and 29.97 fps with either numbering system. A rate
/// reported as 29.97 or 30,000/1,001 always uses 30,000/1,001 for the calculation.
pub fn goto_target(
    start_frame: u64,
    fps: f64,
    drop_frame: bool,
    offset: Duration,
) -> Result<GotoTarget, TimecodeError> {
    const NTSC: f64 = 30_000.0 / 1_001.0;
    let (nominal, numerator, denominator): (u64, u128, u128) = match (fps, drop_frame) {
        (24.0, false) => (24, 24, 1),
        (25.0, false) => (25, 25, 1),
        (29.97 | NTSC, _) => (30, 30_000, 1_001),
        (30.0, false) => (30, 30, 1),
        _ => return Err(TimecodeError::UnsupportedRate),
    };

    // Even Duration::MAX in nanoseconds times 30,000 fits in u128.
    let divisor = denominator * 1_000_000_000;
    let elapsed = (offset.as_nanos() * numerator + divisor / 2) / divisor;
    let frame =
        u64::try_from(u128::from(start_frame) + elapsed).map_err(|_| TimecodeError::OutOfRange)?;
    let frames_per_day = if drop_frame { 24 * 6 * TEN_MINUTES } else { 86_400 * nominal };
    if frame >= frames_per_day {
        return Err(TimecodeError::OutOfRange);
    }

    let (label, separator) = if drop_frame { (drop_frame_label(frame), ';') } else { (frame, ':') };
    let seconds = label / nominal;
    let timecode = format!(
        "{:02}:{:02}:{:02}{separator}{:02}",
        seconds / 3_600,
        seconds / 60 % 60,
        seconds % 60,
        label % nominal
    );
    Ok(GotoTarget { frame, timecode })
}

/// Advance the label by every number skipped since midnight, even before the timeline starts.
const fn drop_frame_label(frame: u64) -> u64 {
    let blocks = frame / TEN_MINUTES;
    let within = frame % TEN_MINUTES;
    let short_minutes =
        if within < FULL_MINUTE { 0 } else { 1 + (within - FULL_MINUTE) / SHORT_MINUTE };
    frame + 2 * (9 * blocks + short_minutes)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{TimecodeError, goto_target};

    #[test]
    fn goto_from_one_hour() {
        // E7's 15:30 is elapsed time. The four timelines start at the same hour label.
        let offset = Duration::from_secs(15 * 60 + 30);
        for (start, fps, drop, frame, tc) in [
            (86_400, 24.0, false, 108_720, "01:15:30:00"),
            (90_000, 25.0, false, 113_250, "01:15:30:00"),
            (107_892, 29.97, true, 135_764, "01:15:30;00"),
            (108_000, 30.0, false, 135_900, "01:15:30:00"),
        ] {
            let target = goto_target(start, fps, drop, offset).unwrap();
            assert_eq!(target.frame, frame, "absolute frame at {fps} fps");
            assert_eq!(target.timecode, tc, "absolute timecode at {fps} fps");
        }
    }

    #[test]
    fn drop_frame_minute_boundaries() {
        // Walk the day one minute at a time, counting how many frames each minute holds.
        let mut frame = 0;
        for minute in 0..(24 * 60) {
            let first = if minute % 10 == 0 { 0 } else { 2 };
            let prefix = format!("{:02}:{:02}", minute / 60, minute % 60);
            // Cross the boundary from the preceding frame whenever there is one.
            let start = if frame == 0 {
                goto_target(0, 29.97, true, Duration::ZERO)
            } else {
                goto_target(frame - 1, 29.97, true, Duration::from_millis(33))
            }
            .unwrap();
            assert_eq!(start.frame, frame, "the next frame stays consecutive");
            assert_eq!(start.timecode, format!("{prefix}:00;{first:02}"), "first label");
            frame += 1_800 - first;
            let end = goto_target(frame - 1, 29.97, true, Duration::ZERO).unwrap();
            assert_eq!(end.timecode, format!("{prefix}:59;29"), "last label");
        }
        assert_eq!(frame, 2_589_408, "frames per drop-frame day");
    }

    #[test]
    fn rounds_once_at_the_playback_rate() {
        let before = goto_target(49, 25.0, false, Duration::from_nanos(19_999_999)).unwrap();
        let half = goto_target(49, 25.0, false, Duration::from_millis(20)).unwrap();
        assert_eq!(before.timecode, "00:00:01:24", "just below half a frame");
        assert_eq!(half.timecode, "00:00:02:00", "half a frame rounds forward");

        // Over ten hours the rounded decimal rate would lose a frame.
        let offset = Duration::from_secs(36_000);
        let drop = goto_target(0, 29.97, true, offset).unwrap();
        let non_drop = goto_target(0, 30_000.0 / 1_001.0, false, offset).unwrap();
        assert_eq!(drop.frame, 1_078_921, "30,000/1,001 frames per second");
        assert_eq!(non_drop.frame, drop.frame, "only numbering changes");
        assert_eq!(drop.timecode, "10:00:00;01", "drop-frame labels");
        assert_eq!(non_drop.timecode, "09:59:24:01", "continuous labels");
    }

    #[test]
    fn rejects_unsupported_rates() {
        for (fps, drop) in [(30.0, true), (24.0, true), (0.0, false), (f64::NAN, false)] {
            assert_eq!(
                goto_target(0, fps, drop, Duration::ZERO),
                Err(TimecodeError::UnsupportedRate),
                "cannot assume a rate for {fps} fps with drop_frame={drop}"
            );
        }
    }

    #[test]
    fn refuses_to_wrap_before_the_start() {
        for (fps, drop, last) in [(24.0, false, 2_073_599), (29.97, true, 2_589_407)] {
            for (start, offset) in [
                (last, Duration::from_secs(1)),
                (last + 1, Duration::ZERO),
                (u64::MAX, Duration::from_secs(1)),
                (0, Duration::MAX),
            ] {
                assert_eq!(
                    goto_target(start, fps, drop, offset),
                    Err(TimecodeError::OutOfRange),
                    "target past 24 hours from frame {start} at {fps} fps"
                );
            }
        }
    }
}
