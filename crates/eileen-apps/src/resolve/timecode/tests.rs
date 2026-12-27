use proptest::prelude::*;

use super::{NoPlace, Numbers, Place, Ruler, can_drop, drops_by_first_frame};
use crate::resolve::bridge::methods::timeline::Timeline;

/// The rates that Resolve offers for a timeline, how many frames their timecode has in a second,
/// and whether that can be drop-frame timecode.
const RATES: [(f64, u32, bool); 18] = [
    (16.0, 16, false),
    (18.0, 18, false),
    (23.976, 24, false),
    (24.0, 24, false),
    (25.0, 25, false),
    (29.97, 30, true),
    (30.0, 30, true),
    (47.952, 48, false),
    (48.0, 48, false),
    (50.0, 50, false),
    (59.94, 60, true),
    (60.0, 60, true),
    (72.0, 72, false),
    (95.904, 96, false),
    (96.0, 96, false),
    (100.0, 100, false),
    (119.88, 120, true),
    (120.0, 120, true),
];

fn timeline(fps: f64, start_tc: &str, start_frame: u64, frames: u64) -> Timeline {
    Timeline {
        name: "Party".to_owned(),
        start_frame,
        end_frame: start_frame.saturating_add(frames),
        start_tc: start_tc.to_owned(),
        fps,
        drop_frame: start_tc.contains(';'),
        page: None,
        playhead_tc: None,
    }
}

/// The ruler of a timeline with this many frames.
fn ruler(fps: f64, start_tc: &str, start_frame: u64, frames: u64) -> Ruler {
    Ruler::of(&timeline(fps, start_tc, start_frame, frames)).unwrap()
}

/// 40 minutes that start at one hour.
fn party() -> Ruler {
    ruler(24.0, "01:00:00:00", 86_400, 57_600)
}

fn outside(first: &str, end: &str) -> NoPlace {
    NoPlace::Outside { first: first.to_owned(), end: end.to_owned() }
}

#[test]
fn go_to_15_30_ends_where_resolve_shows_15_30() {
    let cases = [
        (23.976, "01:00:00:00", 86_400, 108_720, "01:15:30:00"),
        (24.0, "01:00:00:00", 86_400, 108_720, "01:15:30:00"),
        (25.0, "01:00:00:00", 90_000, 113_250, "01:15:30:00"),
        (29.97, "01:00:00;00", 107_892, 135_764, "01:15:30;00"),
        (29.97, "01:00:00:00", 108_000, 135_900, "01:15:30:00"),
        (30.0, "01:00:00:00", 108_000, 135_900, "01:15:30:00"),
        (59.94, "01:00:00;00", 215_784, 271_528, "01:15:30;00"),
        (100.0, "01:00:00:00", 360_000, 453_000, "01:15:30:00"),
        (119.88, "01:00:00;000", 431_568, 543_056, "01:15:30;000"),
        // Another hour, a leader before it, and one before midnight.
        (24.0, "00:00:00:00", 0, 22_320, "00:15:30:00"),
        (24.0, "00:59:50:00", 86_160, 108_720, "01:15:30:00"),
        (29.97, "00:59:50;00", 107_592, 135_764, "01:15:30;00"),
        (25.0, "09:58:00:00", 897_000, 923_250, "10:15:30:00"),
        (25.0, "23:58:30:00", 2_157_750, 2_183_250, "00:15:30:00"),
        // The first frame counted from the timeline's own start, or as without drop-frame timecode.
        (24.0, "01:00:00:00", 0, 22_320, "01:15:30:00"),
        (29.97, "01:00:00;00", 108_000, 135_872, "01:15:30;00"),
    ];
    for (fps, start_tc, start_frame, frame, tc) in cases {
        let ruler = ruler(fps, start_tc, start_frame, 200_000);
        let from_start = u32::try_from(frame - start_frame).unwrap();
        let spoken = Place { frame, from_start, tc: tc.to_owned(), offset_s: 930.0 };
        assert_eq!(ruler.at(930.0).as_ref(), Ok(&spoken), "{fps} from {start_tc}");
        assert_eq!(ruler.said(930.0), Ok((spoken.clone(), None)), "{fps} from {start_tc}");
        assert_eq!(ruler.find(tc).as_ref(), Ok(&spoken), "{fps} from {start_tc}");
        assert_eq!(ruler.shown(tc).as_ref(), Ok(&spoken), "{fps} from {start_tc}");
        assert_eq!(ruler.marker(from_start.into()).as_ref(), Ok(&spoken), "{fps} from {start_tc}");
        assert_eq!(ruler.frame(frame), Ok(spoken), "{fps} from {start_tc}");
    }
}

#[test]
fn times_count_from_the_hour_after_a_leader() {
    let with_leader = ruler(25.0, "00:58:30:00", 87_750, 60_000);
    for (offset_s, tc) in [
        (-90.0, "00:58:30:00"),
        (-1.0, "00:59:59:00"),
        (-0.02, "00:59:59:24"),
        (0.0, "01:00:00:00"),
        (5.0, "01:00:05:00"),
    ] {
        assert_eq!(with_leader.at(offset_s).unwrap().tc, tc, "{offset_s}");
        assert_eq!(with_leader.at(offset_s), with_leader.find(tc), "{offset_s}");
    }
    assert_eq!(with_leader.at(-90.04), Err(outside("00:58:30:00", "01:38:30:00")));

    for (fps, start_tc, start_frame, frames, first) in [
        (25.0, "00:50:00:01", 75_001, 60_000, -599.96),
        (25.0, "00:59:50:00", 89_750, 251, -10.0),
        (25.0, "23:59:00:00", 2_158_500, 60_000, -60.0),
        // The hour is 2,698 frames on, though its number is 2,700 higher.
        (29.97, "00:58:30;00", 105_194, 2_699, -90.0),
        // Too long for a leader, nothing after it, and no hour near.
        (25.0, "00:50:00:00", 75_000, 60_000, 0.0),
        (25.0, "00:59:50:00", 89_750, 250, 0.0),
        (29.97, "00:58:30;00", 105_194, 2_698, 0.0),
        (25.0, "01:00:00:00", 90_000, 200_000, 0.0),
        (25.0, "01:12:34:00", 108_850, 200_000, 0.0),
    ] {
        let ruler = ruler(fps, start_tc, start_frame, frames);
        let there = ruler.frame(start_frame).unwrap();
        assert!((there.offset_s - first).abs() < 1e-9, "{start_tc}, {frames} frames: {there:?}");
    }
}

#[test]
fn what_the_user_says_is_what_the_window_shows() {
    let hour = 3_600;
    for (start_tc, start_s, long_s, said, tc, other) in [
        // Forty minutes that start at one hour, an hour and a half, and two hours.
        ("01:00:00:00", hour, 2_400, "0:15:30", "01:15:30:00", None),
        ("01:00:00:00", hour, 2_400, "1:15:30", "01:15:30:00", None),
        ("01:00:00:00", hour, 5_400, "1:15:30", "01:15:30:00", Some("02:15:30:00")),
        ("01:00:00:00", hour, 5_400, "1:30:01", "01:30:01:00", None),
        ("01:00:00:00", hour, 7_200, "1:00:00", "01:00:00:00", Some("02:00:00:00")),
        ("01:00:00:00", hour, 7_200, "0:59:59", "01:59:59:00", None),
        // No timecode there is a time of an hour or two.
        ("00:00:00:00", 0, 7_200, "1:15:30", "01:15:30:00", None),
        ("10:00:00:00", 10 * hour, 7_200, "1:15:30", "11:15:30:00", None),
        ("10:00:00:00", 10 * hour, 7_200, "10:15:30", "10:15:30:00", None),
        // A leader, the time of day, and an odd start.
        ("00:58:30:00", hour - 90, 6_000, "1:15:30", "01:15:30:00", Some("02:15:30:00")),
        ("00:58:30:00", hour - 90, 6_000, "0:59:00", "01:59:00:00", Some("00:59:00:00")),
        ("00:58:30:00", hour - 90, 6_000, "0:59:59", "01:59:59:00", Some("00:59:59:00")),
        ("00:58:30:00", hour - 90, 2_400, "0:59:00", "00:59:00:00", None),
        ("14:23:17:00", 51_797, hour, "0:15:30", "14:38:47:00", None),
        ("14:23:17:00", 51_797, hour, "14:30:00", "14:30:00:00", None),
        ("00:10:00:00", 600, 1_200, "0:20:00", "00:30:00:00", Some("00:20:00:00")),
        ("00:10:00:00", 600, 1_200, "0:20:01", "00:20:01:00", None),
        // Across midnight.
        ("23:30:00:00", 84_600, 7_200, "0:10:00", "23:40:00:00", Some("00:10:00:00")),
        ("23:30:00:00", 84_600, 7_200, "1:10:00", "01:10:00:00", Some("00:40:00:00")),
        ("23:30:00:00", 84_600, 7_200, "24:10:00", "00:10:00:00", None),
    ] {
        let ruler = ruler(24.0, start_tc, start_s * 24, long_s * 24);
        let seconds = said.split(':').fold(0, |all, part| all * 60 + part.parse::<u32>().unwrap());
        let (place, second) = ruler.said(seconds.into()).unwrap();
        let second = second.map(|second| second.tc);
        let meant = (place.tc.as_str(), second.as_deref());
        assert_eq!(meant, (tc, other), "{said} on {long_s} s from {start_tc}");
    }
    for (start_tc, start_frame) in [("00:59:50:00", 86_160), ("23:58:30:00", 2_071_440)] {
        let with_leader = ruler(24.0, start_tc, start_frame, 60_000);
        assert_eq!(with_leader.said(-5.0).unwrap(), (with_leader.at(-5.0).unwrap(), None));
    }
}

#[test]
fn a_whole_timecode_that_the_timeline_does_not_have_is_a_time() {
    assert_eq!(party().find("01:15:30:00"), party().at(930.0));
    assert_eq!(party().find("00:15:30:00"), party().at(930.0));
    let with_leader = ruler(24.0, "00:59:50:00", 86_160, 60_000);
    for (tc, there) in [("00:00:21:03", "01:00:21:03"), ("00:59:55:00", "00:59:55:00")] {
        assert_eq!(with_leader.find(tc).unwrap().tc, there);
    }
    // In two hours each has a place of its own.
    let film = ruler(24.0, "01:00:00:00", 86_400, 172_800);
    for tc in ["01:15:30:00", "02:15:30:00"] {
        assert_eq!(film.find(tc).unwrap().tc, tc);
    }
}

#[test]
fn what_is_not_on_the_timeline_is_refused_with_where_it_goes() {
    let party_ends = outside("01:00:00:00", "01:40:00:00");
    let text = "that is not on this timeline, which goes from 01:00:00:00 to 01:40:00:00";
    assert_eq!(party_ends.to_string(), text);

    assert_eq!(party().at(2_400.0).unwrap().tc, "01:40:00:00", "the end is on it");
    // The third is 15:30 again if its number does not fit.
    let never = [6_000.04, -0.04, 178_957_900.666_666_7, 1e9, -1e9, 1e300].into_iter().chain([
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
    ]);
    for offset_s in never {
        assert_eq!(party().at(offset_s).as_ref(), Err(&party_ends), "{offset_s}");
        assert_eq!(party().said(offset_s), Err(party_ends.clone()), "{offset_s}");
    }
    for offset_s in [2_400.04, 4_530.0] {
        assert_eq!(party().at(offset_s).as_ref(), Err(&party_ends), "{offset_s}: nobody said it");
    }
    for tc in ["00:40:00:01", "01:40:00:01", "02:00:00:00", "23:59:59:23"] {
        assert_eq!(party().find(tc).as_ref(), Err(&party_ends), "{tc}");
    }
    let from_zero = ruler(24.0, "00:00:00:00", 0, 86_400);
    assert_eq!(from_zero.at(-1.0), Err(outside("00:00:00:00", "01:00:00:00")));
    let late = ruler(25.0, "10:00:00:00", 900_000, 90_000);
    assert_eq!(late.find("09:59:50:00"), Err(outside("10:00:00:00", "11:00:00:00")));

    // What Resolve gives can be past the end, but not before the first frame.
    assert_eq!(party().shown("02:00:00:00").unwrap().from_start, 86_400);
    assert_eq!(party().shown("00:15:30:00").as_ref(), Err(&party_ends));
    assert_eq!(party().frame(172_800).unwrap().tc, "02:00:00:00");
    assert_eq!(party().frame(86_399).as_ref(), Err(&party_ends));
    assert_eq!(party().marker(86_400).unwrap().tc, "02:00:00:00");
    assert_eq!(party().marker(-1).as_ref(), Err(&party_ends));

    let empty = ruler(24.0, "01:00:00:00", 86_400, 0);
    assert_eq!(empty.at(0.0).unwrap().tc, "01:00:00:00");
    assert_eq!(empty.at(930.0), Err(NoPlace::Empty));
}

#[test]
fn a_timeline_goes_on_after_midnight() {
    let night = ruler(24.0, "23:30:00:00", 2_030_400, 172_800);
    let there = night.at(2_400.0);
    assert_eq!(there.as_ref().unwrap().tc, "00:10:00:00");
    for tc in ["00:10:00:00", "00:40:00:00"] {
        // The second is there too, so it is no time from the start.
        assert_eq!(night.find(tc).unwrap().tc, tc);
    }
    assert_eq!(night.shown("00:10:00:00"), there);
    assert_eq!(night.frame(2_088_000), there);
    assert_eq!(night.at(7_201.0), Err(outside("23:30:00:00", "01:30:00:00")));

    // The first minute after midnight has every number, the second has not.
    let drop_frame = ruler(29.97, "23:50:00;00", 2_571_426, 100_000);
    let second = drop_frame.at(660.0).unwrap();
    assert_eq!((second.frame, second.tc.as_str()), (2_591_208, "00:01:00;02"));

    // No timeline is longer than a day, or some timecodes would mean two frames.
    let longest = ruler(24.0, "01:00:00:00", 86_400, u64::MAX);
    assert_eq!(longest.outside(), outside("01:00:00:00", "00:59:59:23"));
    assert_eq!(longest.find("00:59:59:23").unwrap().from_start, 2_073_599);
    for past in [2_160_000, u64::from(u32::MAX), (1 << 32) + 86_400, u64::MAX] {
        assert_eq!(longest.frame(past), Err(longest.outside()), "{past}");
    }
    assert_eq!(longest.marker(i64::MAX), Err(longest.outside()));

    // A day of drop-frame timecode has 2,592 frames fewer.
    let longest = ruler(29.97, "01:00:00;00", 107_892, u64::MAX);
    assert_eq!(longest.outside(), outside("01:00:00;00", "00:59:59;29"));
    let last = longest.marker(2_589_407).unwrap();
    assert_eq!(longest.find("00:59:59;29"), Ok(last));
    assert_eq!(longest.marker(2_589_408), Err(longest.outside()));
}

#[test]
fn a_time_between_two_frames_is_the_nearer_one() {
    let ruler = ruler(25.0, "01:00:00:00", 90_000, 60_000);
    for (offset_s, tc) in [
        (0.0, "01:00:00:00"),
        (-0.0, "01:00:00:00"),
        (0.019, "01:00:00:00"),
        (0.02, "01:00:00:01"),
        (0.99, "01:00:01:00"),
        (1.04, "01:00:01:01"),
    ] {
        assert_eq!(ruler.at(offset_s).unwrap().tc, tc, "{offset_s}");
    }
}

/// Counts the numbers of drop-frame timecode as a counter with four wheels does, which knows only
/// where it leaves some out.
fn wheels(per_second: u32, left_out: u32) -> impl Iterator<Item = [u32; 4]> {
    let next = move |[hours, minutes, seconds, frame]: &[u32; 4]| {
        Some(match (*minutes + 1, *seconds + 1, *frame + 1) {
            (_, _, frame) if frame < per_second => [*hours, *minutes, *seconds, frame],
            (_, seconds, _) if seconds < 60 => [*hours, *minutes, seconds, 0],
            (minutes, ..) if minutes < 60 && minutes % 10 == 0 => [*hours, minutes, 0, 0],
            (minutes, ..) if minutes < 60 => [*hours, minutes, 0, left_out],
            _ => [*hours + 1, 0, 0, 0],
        })
    };
    std::iter::successors(Some([0; 4]), next)
}

#[test]
fn every_frame_has_the_number_that_a_counter_gives_it() {
    // A whole day at 29.97, and more than an hour of the faster ones.
    for (fps, left_out, frames) in
        [(29.97, 2, 2_589_408), (59.94, 4, 250_000), (119.88, 8, 500_000)]
    {
        let numbers = Numbers::new(fps, true).unwrap();
        assert_eq!(numbers.left_out, left_out);
        let mut last = [0; 4];
        for (at, wheels) in (0..frames).zip(wheels(numbers.per_second, left_out)) {
            let [hours, minutes, seconds, frame] = wheels;
            let number = ((hours * 60 + minutes) * 60 + seconds) * numbers.per_second + frame;
            assert_eq!(numbers.of_frame(at), number, "frame {at} at {fps}");
            assert_eq!(numbers.frames(number), at, "{wheels:?} at {fps}");
            assert_eq!(numbers.kept(number), number, "{wheels:?} at {fps}");
            last = wheels;
        }
        if fps < 30.0 {
            assert_eq!(last, [23, 59, 59, 29], "a day has {frames} frames");
        }
    }
}

#[test]
fn a_number_that_is_left_out_stands_for_the_first_frame_after_it() {
    for (fps, start_tc, start_frame, frame, first) in [
        (29.97, "01:00:00;00", 107_892, 109_692, "01:01:00;02"),
        (59.94, "01:00:00;00", 215_784, 219_384, "01:01:00;04"),
        (119.88, "01:00:00;000", 431_568, 438_768, "01:01:00;008"),
    ] {
        let from_the_hour = ruler(fps, start_tc, start_frame, 100_000);
        let after = from_the_hour.at(60.0).unwrap();
        assert_eq!((after.frame, after.tc.as_str()), (frame, first));
        assert_eq!(from_the_hour.find("01:01:00;00").as_ref(), Ok(&after));
        assert_eq!(from_the_hour.find("01:01:00:01").as_ref(), Ok(&after));
        let before = from_the_hour.frame(frame - 1).unwrap().tc;
        assert!(before.starts_with("01:00:59;"), "{before} is one frame before {first}");
        // Every tenth minute has them all.
        assert_eq!(from_the_hour.at(600.0).unwrap().tc, start_tc.replace("01:00", "01:10"));

        // A timeline can start there, whichever of these Resolve calls it.
        for start_tc in [first, "01:01:00;00", "01:01:00;01"] {
            let from_there = ruler(fps, start_tc, frame, 100_000);
            for tc in [first, "01:01:00;00", "01:01:00;01"] {
                assert_eq!(from_there.find(tc).unwrap().frame, frame, "{tc} from {start_tc}");
                assert_eq!(from_there.shown(tc).unwrap().from_start, 0, "{tc} from {start_tc}");
            }
            assert_eq!(from_there.at(0.0), from_there.marker(0), "from {start_tc}");
            assert_eq!(from_there.marker(0).unwrap().tc, from_there.find(first).unwrap().tc);
        }
    }
}

#[test]
fn a_timecode_is_written_as_resolve_writes_the_first() {
    for (fps, start_tc, start_frame, first, tc) in [
        (29.97, "01:00:00:00", 107_892, "01:00:00:00", "01:01:00:02"),
        (119.88, "01:00:00;00", 431_568, "01:00:00;00", "01:01:00;08"),
        (120.0, "01:00:00:000 ", 432_000, "01:00:00:000", "01:01:00:000"),
        (24.0, " 1:00:00:0 ", 86_400, "01:00:00:00", "01:01:00:00"),
    ] {
        let drop_frame = drops_by_first_frame(fps, start_tc, start_frame).unwrap_or(false);
        let timeline = Timeline { drop_frame, ..timeline(fps, start_tc, start_frame, 100_000) };
        let ruler = Ruler::of(&timeline).unwrap();
        assert_eq!(ruler.at(0.0).unwrap().tc, first, "{fps} from {start_tc}");
        assert_eq!(ruler.at(60.0).unwrap().tc, tc, "{fps} from {start_tc}");
    }
    let fast = ruler(119.88, "01:00:00;00", 431_568, 100_000);
    assert_eq!(fast.at(0.99).unwrap().tc, "01:00:00;119");
}

#[test]
fn a_timecode_is_read_whichever_marks_it_has() {
    let ruler = ruler(29.97, "01:00:00;00", 107_892, 60_000);
    let there = ruler.at(930.0);
    let marks = ["01:15:30;00", "01:15:30:00", "01:15:30.00", "01:15:30,00", "01;15;30;00"];
    for tc in marks.into_iter().chain([" 1:15:30:0 "]) {
        assert_eq!(ruler.find(tc), there, "{tc:?}");
        assert_eq!(ruler.shown(tc), there, "{tc:?}");
    }
}

#[test]
fn what_is_no_timecode_says_what_one_is() {
    let film = ruler(23.976, "01:00:00:00", 86_400, 60_000);
    let not_timecodes = [
        "",
        "15:30",
        "01:15:30",
        "01:15:30:00:00",
        "01:15:30:0000",
        "01:15:3a:00",
        "-1:15:30:00",
        "+1:15:30:00",
        "01:15::00",
        "01:60:00:00",
        "01:00:60:00",
        "24:00:00:00",
        "٠١:١٥:٣٠:٠٠",
    ];
    for tc in not_timecodes {
        assert_eq!(film.find(tc), Err(NoPlace::Form), "{tc:?}");
        assert_eq!(film.shown(tc), Err(NoPlace::Form), "{tc:?}");
    }
    assert_eq!(film.find("01:15:30:24"), Err(NoPlace::Frame { last: 23 }));
}

#[test]
fn a_timeline_that_does_not_add_up_has_no_ruler() {
    for fps in [12.5, 23.5, 24.02, 0.0, -24.0, 1_002.0, f64::NAN, f64::INFINITY] {
        let ruler = Ruler::of(&timeline(fps, "01:00:00:00", 86_400, 60_000));
        assert!(matches!(ruler, Err(NoPlace::Rate(_))), "{fps}: {ruler:?}");
    }
    for (fps, start_tc, start_frame) in [
        (24.0, "", 86_400),
        (24.0, "one", 86_400),
        (24.0, "01:00:00:24", 86_400),
        (24.0, "25:00:00:00", 86_400),
        // Counted at another rate, or by a clock.
        (24.0, "01:00:00:00", 90_000),
        (23.976, "01:00:00:00", 86_314),
        (25.0, "01:00:00:00", u64::MAX),
    ] {
        let ruler = Ruler::of(&timeline(fps, start_tc, start_frame, 60_000));
        assert_eq!(ruler, Err(NoPlace::Unclear), "{fps} from {start_tc:?} at {start_frame}");
    }
    let backwards = Timeline { end_frame: 86_399, ..timeline(24.0, "01:00:00:00", 86_400, 0) };
    assert_eq!(Ruler::of(&backwards), Err(NoPlace::Unclear));
}

#[test]
fn each_rate_of_resolve_is_known() {
    for (fps, per_second, drops) in RATES {
        assert_eq!(Numbers::new(fps, false).unwrap().per_second, per_second);
        assert_eq!(can_drop(fps), drops, "{fps}");
        // The largest number that a time can have.
        assert_eq!(Numbers::new(fps, true).unwrap().kept(u32::MAX), u32::MAX, "{fps}");
    }
    // Other programs round further.
    assert_eq!(Numbers::new(23.98, false), Numbers::new(23.976, false));
    assert_eq!(Numbers::new(30_000.0 / 1_001.0, true), Numbers::new(29.97, true));
}

#[test]
fn the_first_frame_can_say_whether_numbers_are_left_out() {
    for (fps, start_tc, start_frame, drops) in [
        (29.97, "01:00:00:00", 107_892, Some(true)),
        (59.94, "00:01:00:04", 3_600, Some(true)),
        // Drop-frame timecode has no such number.
        (29.97, "00:01:00:00", 1_800, Some(false)),
        (59.94, "01:01:00:03", 219_603, Some(false)),
        // How Resolve counts the first frame of a timeline that has it was never measured.
        (29.97, "01:00:00:00", 108_000, None),
        // At zero both count alike, as they do at a rate that has only one kind.
        (29.97, "00:00:00:00", 0, None),
        (24.0, "01:00:00:00", 86_400, None),
        // Neither fits, or there is nothing to go by.
        (29.97, "01:00:00:00", 0, None),
        (29.97, "", 107_892, None),
        (23.5, "01:00:00:00", 107_892, None),
    ] {
        let by_first_frame = drops_by_first_frame(fps, start_tc, start_frame);
        assert_eq!(by_first_frame, drops, "{fps} from {start_tc} at {start_frame}");
    }
}

proptest! {
    /// Whatever Eileen says of a place, by its time or its timecode, leads back to it. Whatever
    /// is asked for, there is such a place on the timeline or none.
    #[test]
    fn each_way_to_say_a_place_leads_back_to_it(
        rate in prop::sample::select(RATES.to_vec()),
        drop_frame: bool,
        start in 0..86_400_u32,
        counted_from_start: bool,
        frames in prop_oneof![1..1_000_000_u64, Just(u64::MAX)],
        ahead in 0.0..1.0,
        asked: (f64, u64, i64),
    ) {
        let (fps, ..) = rate;
        let numbers = Numbers::new(fps, drop_frame).unwrap();
        let first = numbers.frames(numbers.kept(start * numbers.per_second));
        let start_frame = if counted_from_start { 0 } else { u64::from(first) };
        let (hours, minutes, seconds) = (start / 3_600, start / 60 % 60, start % 60);
        let start_tc = format!("{hours:02}:{minutes:02}:{seconds:02}:00");
        let timeline = Timeline { drop_frame, ..timeline(fps, &start_tc, start_frame, frames) };
        let ruler = Ruler::of(&timeline).unwrap();

        let from = ruler.marker(0).unwrap().offset_s;
        let end = ruler.marker(ruler.length.into()).unwrap().offset_s;
        let there = ruler.at(from + ahead * (end - from)).unwrap();
        prop_assert_eq!(ruler.shown(&there.tc), Ok(there.clone()));

        let (time, frame, marker) = asked;
        let meant = [time, time.abs() % 200_000.0, there.offset_s].map(|time| ruler.said(time));
        let meant = meant.into_iter().flatten().flat_map(|(place, other)| [Some(place), other]);
        let asked = ruler.at(time).into_iter().chain(meant.flatten()).collect::<Vec<_>>();
        prop_assert!(asked.iter().all(|place| place.from_start <= ruler.length), "{asked:?}");
        let given = [ruler.frame(frame), ruler.marker(marker)].into_iter().flatten();
        for place in given.chain(asked).chain([there.clone()]) {
            prop_assert_eq!(ruler.frame(place.frame), Ok(place.clone()));
            prop_assert_eq!(ruler.marker(place.from_start.into()), Ok(place.clone()));
            if place.from_start <= ruler.length {
                prop_assert_eq!(ruler.at(place.offset_s), Ok(place.clone()));
                prop_assert_eq!(ruler.find(&place.tc), Ok(place.clone()));
            }
        }

        // The next frame is a little later, by the numbers that are left out at most.
        if let Ok(next) = ruler.frame(there.frame + 1) {
            let numbers_on = (next.offset_s - there.offset_s) * f64::from(numbers.per_second);
            let most = f64::from(numbers.left_out + 1);
            prop_assert!((0.99..most + 0.01).contains(&numbers_on), "{there:?}, then {next:?}");
        }
    }
}
