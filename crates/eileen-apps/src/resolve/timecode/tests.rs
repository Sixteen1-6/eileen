use proptest::prelude::*;

use super::{NoPlace, Numbers, Place, Ruler, can_drop, drops_by_first_frame};
use crate::resolve::bridge::methods::timeline::Timeline;

/// The rates that Resolve offers for a timeline, and whether each can have drop-frame timecode.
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

fn timeline(fps: f64, start_tc: &str, start_frame: u64) -> Timeline {
    Timeline {
        name: "Party".to_owned(),
        start_frame,
        start_tc: start_tc.to_owned(),
        fps,
        drop_frame: start_tc.contains(';'),
        page: None,
        playhead_tc: None,
    }
}

fn ruler(fps: f64, start_tc: &str, start_frame: u64) -> Ruler {
    Ruler::of(&timeline(fps, start_tc, start_frame)).unwrap()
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
        // A timeline that starts at zero, one with a leader, and one that counts from its start.
        (24.0, "00:00:00:00", 0, 22_320, "00:15:30:00"),
        (24.0, "00:59:50:00", 86_160, 108_480, "01:15:20:00"),
        (24.0, "01:00:00:00", 0, 22_320, "01:15:30:00"),
    ];
    for (fps, start_tc, start_frame, frame, tc) in cases {
        let ruler = ruler(fps, start_tc, start_frame);
        let from_start = u32::try_from(frame - start_frame).unwrap();
        let spoken = Place { frame, from_start, tc: tc.to_owned(), offset_s: 930.0 };
        assert_eq!(ruler.at(930.0).as_ref(), Ok(&spoken), "{fps} from {start_tc}");
        assert_eq!(ruler.find(tc).as_ref(), Ok(&spoken), "{fps} from {start_tc}");
        assert_eq!(ruler.marker(from_start.into()).as_ref(), Ok(&spoken), "{fps} from {start_tc}");
        assert_eq!(ruler.frame(frame), Ok(spoken), "{fps} from {start_tc}");
    }
}

#[test]
fn a_time_between_two_frames_is_the_nearer_one() {
    let ruler = ruler(25.0, "01:00:00:00", 90_000);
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
fn a_number_that_is_left_out_means_the_first_frame_after_it() {
    for (fps, start_tc, start_frame, frame, first) in [
        (29.97, "01:00:00;00", 107_892, 109_692, "01:01:00;02"),
        (59.94, "01:00:00;00", 215_784, 219_384, "01:01:00;04"),
        (119.88, "01:00:00;000", 431_568, 438_768, "01:01:00;008"),
    ] {
        let ruler = ruler(fps, start_tc, start_frame);
        let after = ruler.at(60.0).unwrap();
        assert_eq!((after.frame, after.tc.as_str()), (frame, first));
        assert_eq!(ruler.find("01:01:00;00").as_ref(), Ok(&after));
        assert_eq!(ruler.find("01:01:00:01").as_ref(), Ok(&after));
        let before = ruler.frame(frame - 1).unwrap().tc;
        assert!(before.starts_with("01:00:59;"), "{before} is one frame before {first}");
        // Every tenth minute has them all.
        assert_eq!(ruler.at(600.0).unwrap().tc, start_tc.replace("01:00", "01:10"));
    }
}

#[test]
fn a_timecode_is_written_as_resolve_writes_the_first() {
    for (fps, start_tc, start_frame, tc) in [
        (29.97, "01:00:00:00", 107_892, "01:01:00:02"),
        (119.88, "01:00:00;00", 431_568, "01:01:00;08"),
        (120.0, "01:00:00:000", 432_000, "01:01:00:000"),
    ] {
        let drop_frame = drops_by_first_frame(fps, start_tc, start_frame).unwrap();
        let timeline = Timeline { drop_frame, ..timeline(fps, start_tc, start_frame) };
        let ruler = Ruler::of(&timeline).unwrap();
        assert_eq!(ruler.at(60.0).unwrap().tc, tc, "{fps} from {start_tc}");
        assert_eq!(ruler.at(0.0).unwrap().tc, start_tc);
    }
    let fast = ruler(119.88, "01:00:00;00", 431_568);
    assert_eq!(fast.at(0.99).unwrap().tc, "01:00:00;119");
}

#[test]
fn a_timecode_is_read_whichever_marks_it_has() {
    let ruler = ruler(29.97, "01:00:00;00", 107_892);
    let there = ruler.at(930.0);
    for tc in [
        "01:15:30;00",
        "01:15:30:00",
        "01:15:30.00",
        "01;15;30;00",
        " 1:15:30:0 ",
        // Before the timeline's first one, so it is a time from the start.
        "00:15:30;00",
        "0:15:30:00",
    ] {
        assert_eq!(ruler.find(tc), there, "{tc:?}");
    }
}

#[test]
fn what_is_not_on_the_timeline_says_why() {
    let film = ruler(23.976, "01:00:00:00", 86_400);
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
        "٠١:١٥:٣٠:٠٠",
    ];
    for tc in not_timecodes {
        assert_eq!(film.find(tc), Err(NoPlace::Form), "{tc:?}");
    }
    assert_eq!(film.find("01:15:30:24"), Err(NoPlace::Frame { last: 23 }));
    assert_eq!(film.find("24:00:00:00"), Err(NoPlace::PastMidnight));

    for before in [-1.0, -0.001, f64::NEG_INFINITY] {
        assert_eq!(film.at(before), Err(NoPlace::BeforeStart), "{before}");
    }
    assert_eq!(film.at(82_799.0).unwrap().tc, "23:59:59:00");
    for past in [82_800.0, 1e9, 1e300, f64::INFINITY, f64::NAN] {
        assert_eq!(film.at(past), Err(NoPlace::PastMidnight), "{past}");
    }

    assert_eq!(film.frame(86_399), Err(NoPlace::BeforeStart));
    assert_eq!(film.marker(-1), Err(NoPlace::BeforeStart), "Resolve keeps such a marker");
    assert_eq!(film.frame(2_073_599).unwrap().tc, "23:59:59:23");
    for past in [2_073_600, u64::from(u32::MAX), u64::from(u32::MAX) + 86_400, u64::MAX] {
        assert_eq!(film.frame(past), Err(NoPlace::PastMidnight), "{past}");
    }
    assert_eq!(film.marker(i64::MAX), Err(NoPlace::PastMidnight));
    let high = ruler(24.0, "01:00:00:00", u64::MAX);
    assert_eq!(high.at(0.0).unwrap().frame, u64::MAX);
    assert_eq!(high.at(1.0), Err(NoPlace::PastMidnight));
}

#[test]
fn a_timeline_that_nothing_can_count_has_no_ruler() {
    for fps in [12.5, 23.5, 0.0, -24.0, 1_002.0, f64::NAN, f64::INFINITY] {
        let ruler = Ruler::of(&timeline(fps, "01:00:00:00", 86_400));
        assert!(matches!(ruler, Err(NoPlace::Rate(_))), "{fps}: {ruler:?}");
    }
    for start_tc in ["", "one", "01:00:00:24", "25:00:00:00"] {
        let ruler = Ruler::of(&timeline(24.0, start_tc, 86_400));
        assert_eq!(ruler, Err(NoPlace::Start), "{start_tc:?}");
    }
}

#[test]
fn each_rate_of_resolve_is_known() {
    for (fps, per_second, drops) in RATES {
        assert_eq!(Numbers::new(fps, false).unwrap().per_second, per_second);
        assert_eq!(can_drop(fps), drops, "{fps}");
    }
    // Other programs round further.
    assert_eq!(Numbers::new(23.98, false), Numbers::new(23.976, false));
    assert_eq!(Numbers::new(30_000.0 / 1_001.0, true), Numbers::new(29.97, true));
}

#[test]
fn the_first_frame_says_whether_numbers_are_left_out() {
    for (fps, start_tc, start_frame, drops) in [
        (29.97, "01:00:00:00", 107_892, Some(true)),
        (29.97, "01:00:00:00", 108_000, Some(false)),
        (59.94, "00:01:00:04", 3_600, Some(true)),
        // At zero both fit, as they do at a rate that has only one kind.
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
    /// Whatever Eileen says of a place, by its time or its timecode, leads back to it.
    #[test]
    fn each_way_to_say_a_place_leads_back_to_it(
        rate in prop::sample::select(RATES.to_vec()),
        drop_frame: bool,
        start in 0..86_400_u32,
        start_frame in prop_oneof![Just(None), (0..1_000_000_u64).prop_map(Some)],
        ahead in 0.0..1.0,
    ) {
        let (fps, ..) = rate;
        let numbers = Numbers::new(fps, drop_frame).unwrap();
        let first = numbers.kept(start * numbers.per_second);
        let start_frame = start_frame.unwrap_or_else(|| numbers.frames(first).into());
        let (hours, minutes, seconds) = (start / 3_600, start / 60 % 60, start % 60);
        let start_tc = format!("{hours:02}:{minutes:02}:{seconds:02}:00");
        let timeline = Timeline { drop_frame, ..timeline(fps, &start_tc, start_frame) };
        let ruler = Ruler::of(&timeline).unwrap();

        let last = numbers.in_a_day() - 1;
        let there = ruler.at(ahead * f64::from(last - first) / f64::from(numbers.per_second));
        let there = there.unwrap();
        prop_assert_eq!(ruler.at(there.offset_s), Ok(there.clone()));
        prop_assert_eq!(ruler.find(&there.tc), Ok(there.clone()));
        prop_assert_eq!(ruler.frame(there.frame), Ok(there.clone()));
        prop_assert_eq!(ruler.marker(there.from_start.into()), Ok(there.clone()));

        // The next frame is a little later, by the numbers that are left out at most.
        if let Ok(next) = ruler.frame(there.frame + 1) {
            let numbers_on = (next.offset_s - there.offset_s) * f64::from(numbers.per_second);
            let most = f64::from(numbers.left_out + 1);
            prop_assert!((0.99..most + 0.01).contains(&numbers_on), "{there:?}, then {next:?}");
        }
    }
}
