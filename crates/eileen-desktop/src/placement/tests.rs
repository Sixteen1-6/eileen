//! Tests of monitor ordinals, a window's monitor and snap rectangles on one, two and three
//! monitor layouts.

use eileen_contracts::desktop::{Monitor, Rect};
use eileen_contracts::tools::desktop::SnapZone;
use proptest::prelude::*;

use super::{
    Ordinals, SnapError, align, monitor_of, sized, snap, with_ordinals, within_reach, zone_rect,
};

fn rect(x: i32, y: i32, w: u32, h: u32) -> Rect {
    Rect { x, y, w, h }
}

fn monitor(path: &str, x: i32, y: i32, w: u32, h: u32) -> Monitor {
    Monitor {
        ordinal: 0,
        device_path: path.to_owned(),
        friendly_name: path.to_owned(),
        rect: rect(x, y, w, h),
        work_rect: rect(x, y, w, h - 48),
        dpi: 96,
        is_primary: x == 0 && y == 0,
    }
}

/// The monitors as the system lists them: a laptop on the right of a landscape monitor, with
/// a portrait one above the laptop.
fn listed() -> Vec<Monitor> {
    vec![
        monitor("laptop", 0, 0, 1920, 1200),
        monitor("portrait", 0, -1920, 1080, 1920),
        monitor("landscape", -2560, 0, 2560, 1440),
    ]
}

/// Those monitors numbered for the first time.
fn three() -> Vec<Monitor> {
    with_ordinals(listed(), &Ordinals::new()).0
}

fn ordinals(monitors: &[Monitor]) -> Vec<(&str, u8)> {
    monitors.iter().map(|m| (m.device_path.as_str(), m.ordinal)).collect()
}

#[test]
fn ordinals_run_left_to_right_whatever_order_the_system_lists() {
    let (monitors, map) = with_ordinals(listed(), &Ordinals::new());
    let expected = [("landscape", 1), ("portrait", 2), ("laptop", 3)];
    assert_eq!(ordinals(&monitors), expected);
    let mut reversed = listed();
    reversed.reverse();
    assert_eq!(ordinals(&with_ordinals(reversed, &Ordinals::new()).0), expected);
    assert_eq!(map.get("laptop"), Some(&3), "the map to remember");
    let many: Vec<_> = (0..300).map(|n| monitor(&format!("{n:03}"), n * 10, 0, 10, 60)).collect();
    let (many, _) = with_ordinals(many, &Ordinals::new());
    assert_eq!(many.len(), 255, "an ordinal is a byte");
    assert_eq!(many.last().map(|m| m.ordinal), Some(255));
    for x in [-200, 0, 200] {
        let laptop = monitor("laptop", x, 0, 1920, 1200);
        let above = monitor("above", 0, -1440, 2560, 1440);
        let (stacked, _) = with_ordinals(vec![laptop, above], &Ordinals::new());
        assert_eq!(ordinals(&stacked), [("above", 1), ("laptop", 2)], "the laptop at {x}");
    }
    for x in [-60, 0, 60] {
        let mut corner = listed();
        corner[1].rect.x = x;
        let (corner, _) = with_ordinals(corner, &Ordinals::new());
        assert_eq!(ordinals(&corner), expected, "the portrait one at {x}, over a corner");
    }
    for x in [950, 960, 970] {
        let below = monitor("laptop", x, 1080, 1920, 1200);
        let pair = [monitor("right", 1920, 0, 1920, 1080), monitor("left", 0, 0, 1920, 1080)];
        let (desk, _) = with_ordinals([vec![below], pair.to_vec()].concat(), &Ordinals::new());
        assert_eq!(ordinals(&desk), [("left", 1), ("right", 2), ("laptop", 3)], "below, at {x}");
    }
    let panel = vec![monitor("wide", 0, 0, 5120, 1440), monitor("panel", 100, -300, 400, 300)];
    let (panel, _) = with_ordinals(panel, &Ordinals::new());
    assert_eq!(ordinals(&panel), [("panel", 1), ("wide", 2)], "a narrow one above a wide one");
    let ring = [
        monitor("a", 5700, 600, 1000, 600),
        monitor("b", 1000, 1200, 5000, 600),
        monitor("c", 5900, 0, 5000, 600),
    ];
    let (ring, _) = with_ordinals(ring.to_vec(), &Ordinals::new());
    assert_eq!(ordinals(&ring), [("b", 1), ("c", 2), ("a", 3)], "each before the next: the left");
    for y in [-300, 0, 300] {
        let left = monitor("left", -1920, y, 1920, 1080);
        let (beside, _) =
            with_ordinals(vec![monitor("right", 0, 0, 1920, 1080), left], &Ordinals::new());
        assert_eq!(ordinals(&beside), [("left", 1), ("right", 2)], "the left one at {y}");
    }
    let diagonal = vec![monitor("a", 1920, -1080, 1920, 1080), monitor("b", 0, 0, 1920, 1080)];
    let (diagonal, _) = with_ordinals(diagonal, &Ordinals::new());
    assert_eq!(ordinals(&diagonal), [("b", 1), ("a", 2)], "corner to corner: the left one");
    let same = vec![monitor("b", 0, 0, 1920, 1080), monitor("a", 0, 0, 1920, 1080)];
    let (same, _) = with_ordinals(same, &Ordinals::new());
    assert_eq!(ordinals(&same), [("a", 1), ("b", 2)], "one on top of the other");
    let twice = vec![monitor("a", 0, 0, 10, 60), monitor("a", 10, 0, 10, 60)];
    assert_eq!(with_ordinals(twice, &Ordinals::new()).0.len(), 1, "one entry a device path");
}

#[test]
fn ordinals_stay_with_their_monitors_until_the_user_rearranges_them() {
    let (_, remembered) = with_ordinals(listed(), &Ordinals::new());
    let asleep: Vec<_> = listed().into_iter().filter(|m| m.device_path != "portrait").collect();
    let (awake, map) = with_ordinals(asleep, &remembered);
    assert_eq!(ordinals(&awake), [("landscape", 1), ("laptop", 3)], "screen three stays three");
    assert_eq!(map, remembered, "the one that is away included");
    let (back, map) = with_ordinals(listed(), &map);
    assert_eq!(ordinals(&back), [("landscape", 1), ("portrait", 2), ("laptop", 3)]);
    let only = |paths: &[&str]| -> Vec<_> {
        listed().into_iter().filter(|m| paths.contains(&m.device_path.as_str())).collect()
    };
    let (_, map) = with_ordinals(only(&["portrait", "laptop"]), &map);
    let (_, map) = with_ordinals(only(&["laptop"]), &map);
    let (two, _) = with_ordinals(only(&["portrait", "laptop"]), &map);
    assert_eq!(ordinals(&two), [("portrait", 2), ("laptop", 3)], "one after the other asleep");
    let mut moved = listed();
    moved[0].rect.x = -5000;
    let (rearranged, _) = with_ordinals(moved, &remembered);
    assert_eq!(
        ordinals(&rearranged),
        [("laptop", 1), ("landscape", 2), ("portrait", 3)],
        "the laptop moved to the far left: numbered again"
    );
    let mut more = listed();
    more.push(monitor("tv", 5000, 0, 3840, 2160));
    let (added, _) = with_ordinals(more, &remembered);
    assert_eq!(ordinals(&added).last(), Some(&("tv", 4)), "a new monitor: numbered again");
}

#[test]
fn a_window_is_on_the_monitor_it_overlaps_most_or_the_nearest() {
    let monitors = three();
    assert_eq!(monitor_of(rect(100, 100, 800, 600), &monitors), Some(3), "inside the laptop");
    assert_eq!(monitor_of(rect(-300, 100, 800, 600), &monitors), Some(3), "mostly on the laptop");
    assert_eq!(monitor_of(rect(-500, 100, 800, 600), &monitors), Some(1), "mostly on the left");
    assert_eq!(monitor_of(rect(-400, 100, 800, 600), &monitors), Some(1), "a tie: the lower one");
    assert_eq!(monitor_of(rect(200, -900, 400, 300), &monitors), Some(2), "on the portrait one");
    assert_eq!(monitor_of(rect(2500, 300, 400, 300), &monitors), Some(3), "off the right edge");
    assert_eq!(monitor_of(rect(-4000, -4000, 10, 10), &monitors), Some(1), "far up and left");
    assert_eq!(monitor_of(rect(0, 0, 0, 0), &monitors), Some(3), "an empty frame at the origin");
    assert_eq!(monitor_of(rect(0, 0, 100, 100), &[]), None);
}

#[test]
fn every_zone_fills_its_part_of_the_work_area() {
    let work = rect(-1920, 40, 1920, 1152);
    for (zone, expected) in [
        (SnapZone::Left, rect(-1920, 40, 960, 1152)),
        (SnapZone::Right, rect(-960, 40, 960, 1152)),
        (SnapZone::Top, rect(-1920, 40, 1920, 576)),
        (SnapZone::Bottom, rect(-1920, 616, 1920, 576)),
        (SnapZone::TopLeft, rect(-1920, 40, 960, 576)),
        (SnapZone::TopRight, rect(-960, 40, 960, 576)),
        (SnapZone::BottomLeft, rect(-1920, 616, 960, 576)),
        (SnapZone::BottomRight, rect(-960, 616, 960, 576)),
        (SnapZone::Center, rect(-1440, 328, 960, 576)),
    ] {
        assert_eq!(zone_rect(work, zone, 50), Ok(expected), "{zone:?}");
    }
    let odd = rect(0, 0, 1366, 721);
    assert_eq!(zone_rect(odd, SnapZone::Left, 33), Ok(rect(0, 0, 451, 721)), "rounded half up");
    assert_eq!(zone_rect(odd, SnapZone::Right, 67), Ok(rect(451, 0, 915, 721)), "tiles with it");
    let wide = rect(0, 0, 1921, 1081);
    assert_eq!(zone_rect(wide, SnapZone::Left, 50), Ok(rect(0, 0, 961, 1081)));
    assert_eq!(zone_rect(wide, SnapZone::Right, 50), Ok(rect(961, 0, 960, 1081)), "no overlap");
    assert_eq!(zone_rect(odd, SnapZone::Center, 50), Ok(rect(341, 180, 683, 361)));
    assert_eq!(zone_rect(odd, SnapZone::Left, 100), Ok(odd), "the whole work area");
    for zone in [SnapZone::Center, SnapZone::TopLeft, SnapZone::BottomRight] {
        assert_eq!(zone_rect(rect(0, 0, 1, 1), zone, 1), Ok(rect(0, 0, 1, 1)), "at least a pixel");
    }
}

#[test]
fn a_snap_lands_on_the_named_monitor_or_the_windows_own() {
    let monitors = three();
    let frame = rect(-2000, 200, 800, 600);
    let own = snap(frame, &monitors, None, SnapZone::Right, None);
    assert_eq!(own, Ok(rect(-1280, 0, 1280, 1392)), "the left monitor's right half");
    let named = snap(frame, &monitors, Some(3), SnapZone::Left, Some(25));
    assert_eq!(named, Ok(rect(0, 0, 480, 1152)), "a quarter of screen three");
    let centred = snap(frame, &monitors, Some(3), SnapZone::Center, None);
    assert_eq!(centred, Ok(rect(560, 276, 800, 600)), "the centre keeps the window's size");
    let huge = rect(0, 0, 9000, 9000);
    let cut = snap(huge, &monitors, Some(3), SnapZone::Center, None);
    assert_eq!(cut, Ok(rect(0, 0, 1920, 1152)), "cut to the work area");
    let shared = snap(frame, &monitors, Some(3), SnapZone::Center, Some(50));
    assert_eq!(shared, Ok(rect(480, 288, 960, 576)), "a share sizes the centre");
    for (zone, share, expected) in [
        (SnapZone::Right, Some(1), rect(1720, 0, 200, 1152)),
        (SnapZone::Bottom, Some(1), rect(0, 1122, 1920, 30)),
        (SnapZone::Center, Some(1), rect(860, 561, 200, 30)),
        (SnapZone::TopLeft, Some(11), rect(0, 0, 211, 127)),
    ] {
        let sliver = snap(frame, &monitors, Some(3), zone, share);
        assert_eq!(sliver, Ok(expected), "{zone:?}: enough to take hold of");
    }
    let mut low = three();
    low[2].work_rect = rect(0, 0, 60, 20);
    let whole = snap(frame, &low, Some(3), SnapZone::Left, None);
    assert_eq!(whole, Ok(rect(0, 0, 60, 20)), "never more than there is");
    let mut fine = three();
    fine[0].dpi = 144;
    let centred = snap(rect(-2000, 200, 1201, 900), &fine, Some(3), SnapZone::Center, None);
    assert_eq!(centred, Ok(rect(559, 276, 801, 600)), "as large to the eye on a coarser screen");
    fine[2].dpi = 0;
    let centred = snap(frame, &fine, Some(3), SnapZone::Center, None);
    assert_eq!(centred, Ok(rect(560, 276, 800, 600)), "a DPI that is not known scales nothing");
    fine[0].dpi = 0;
    fine[2].dpi = 96;
    assert_eq!(snap(frame, &fine, Some(3), SnapZone::Center, None), centred);
    assert_eq!(snap(frame, &monitors, Some(4), SnapZone::Left, None), Err(SnapError::NoMonitor(4)));
    assert_eq!(snap(frame, &[], None, SnapZone::Left, None), Err(SnapError::NoWindowMonitor));
    assert_eq!(snap(frame, &monitors, None, SnapZone::Left, Some(0)), Err(SnapError::Fraction(0)));
    assert_eq!(zone_rect(rect(0, 0, 10, 10), SnapZone::Top, 101), Err(SnapError::Fraction(101)));
    for bad in [
        rect(0, 0, 0, 10),
        rect(0, 0, 10, 0),
        rect(i32::MAX - 10, 0, 100, 10),
        rect(0, i32::MAX - 10, 10, 100),
    ] {
        assert_eq!(zone_rect(bad, SnapZone::Top, 50), Err(SnapError::BadWorkArea), "{bad:?}");
        let screen = Monitor { ordinal: 1, work_rect: bad, ..monitor("a", 0, 0, 10, 60) };
        let centred = snap(frame, &[screen], None, SnapZone::Center, None);
        assert_eq!(centred, Err(SnapError::BadWorkArea), "{bad:?}");
    }
    let edge = rect(i32::MAX - 100, i32::MIN, 100, 100);
    let last = zone_rect(edge, SnapZone::BottomRight, 50).unwrap();
    assert_eq!(last, rect(i32::MAX - 50, i32::MIN + 50, 50, 50), "at the edge of the space");
}

/// Two screens side by side, and a third above the first with a menu bar of 25.
fn with_a_menu_bar() -> [Monitor; 3] {
    let bar = Monitor { work_rect: rect(0, -775, 1000, 775), ..monitor("c", 0, -800, 1000, 800) };
    let numbered = |ordinal, monitor| Monitor { ordinal, ..monitor };
    [
        numbered(1, monitor("a", 0, 0, 1000, 800)),
        numbered(2, monitor("b", 1000, 0, 1000, 800)),
        numbered(3, bar),
    ]
}

#[test]
fn a_window_goes_where_it_is_asked_to_or_to_the_nearest_place_where_the_user_can_take_hold_of_it() {
    let monitors = with_a_menu_bar();
    let work = monitors[0].work_rect;
    let bottom = work.y + i32::try_from(work.h).unwrap();
    let far = u32::try_from(i32::MAX).unwrap();
    for (frame, (x, y), case) in [
        (rect(0, 0, 640, 480), (0, 0), "a corner"),
        (rect(500, 100, 1000, 480), (500, 100), "half on each"),
        (rect(-440, 0, 640, 480), (-440, 0), "two hundred to take hold of"),
        (rect(-441, 0, 640, 480), (-440, 0), "one too few"),
        (rect(1800, 0, 640, 480), (1800, 0), "two hundred on the other side"),
        (rect(1801, 0, 640, 480), (1800, 0), "one too few on the other side"),
        (rect(960, 0, 40, 30), (960, 0), "a narrow one that is all there"),
        (rect(-1, -775, 40, 30), (0, -775), "a narrow one that is not all there"),
        (rect(0, bottom - 30, 640, 480), (0, bottom - 30), "thirty from the taskbar"),
        (rect(0, bottom - 29, 640, 480), (0, bottom - 30), "one too few"),
        (rect(0, bottom, 640, 480), (0, bottom - 30), "behind the taskbar"),
        (rect(0, bottom - 9, 640, 9), (0, bottom - 9), "a low one that is all there"),
        (rect(0, -800, 640, 480), (0, -775), "below the menu bar that would cover its top"),
        (rect(0, -776, 640, 480), (0, -775), "a part of it"),
        (rect(0, -775, 640, 480), (0, -775), "right below it"),
        (rect(0, -801, 640, 480), (0, -775), "above the highest screen"),
        (rect(1500, -400, 640, 480), (1500, 0), "down rather than far to the left"),
        (rect(1100, -400, 640, 480), (800, -400), "to the left rather than far down"),
        (rect(1650, -900, 640, 480), (800, -775), "the shorter way in a straight line"),
        (rect(5000, 5000, 640, 480), (1800, bottom - 30), "past everything"),
        (rect(i32::MAX, i32::MIN, 640, 480), (1800, 0), "as far as a place can be"),
        (rect(i32::MIN, 0, far, far), (i32::MIN + 201, 0), "as large as a frame can be"),
    ] {
        let there = within_reach(frame, &monitors);
        assert_eq!(there, Rect { x, y, ..frame }, "{case}");
        assert_eq!(within_reach(there, &monitors), there, "{case}: it stays there");
    }
    assert_eq!(within_reach(rect(-9, 0, 9, 9), &[]), rect(-9, 0, 9, 9), "no screen");
    let low = [Monitor { work_rect: rect(0, 0, 1000, 20), ..monitor("a", 0, 0, 1000, 800) }];
    let top = within_reach(rect(0, -50, 640, 480), &low);
    assert_eq!(top, rect(0, 0, 640, 480), "a free area that is too low for what shows");
    // The bar of one screen is no reason to go down on the one beside it.
    let beside = [
        Monitor { work_rect: rect(0, 25, 1000, 775), ..monitor("a", 0, 0, 1000, 800) },
        monitor("b", 1000, 0, 1000, 800),
    ];
    let both = rect(800, 0, 400, 300);
    assert_eq!(within_reach(both, &beside), both);
    // As much of it as on a screen with half as many pixels.
    let mut fine = with_a_menu_bar();
    fine[0].dpi = 192;
    let edge = within_reach(rect(-900, 799, 640, 480), &fine);
    assert_eq!(edge, rect(-240, bottom - 60, 640, 480));
}

#[test]
fn a_window_gets_a_size_that_the_user_can_take_hold_of() {
    let monitors = with_a_menu_bar();
    for (frame, (w, h), case) in [
        (rect(9, 9, 640, 480), (640, 480), "an ordinary one"),
        (rect(9, 9, 200, 30), (200, 30), "the least"),
        (rect(9, 9, 199, 480), (200, 480), "too narrow"),
        (rect(9, 9, 640, 29), (640, 30), "too low"),
        (rect(9, 9, 2000, 1600), (2000, 1600), "as large as all screens together"),
        (rect(9, 9, 2001, 480), (2000, 480), "wider"),
        (rect(9, 9, 640, 1601), (640, 1600), "higher"),
    ] {
        assert_eq!(sized(frame, &monitors), Rect { w, h, ..frame }, "{case}");
    }
    let mut fine = with_a_menu_bar();
    fine[1].dpi = 144;
    assert_eq!(sized(rect(1100, 0, 1, 1), &fine), rect(1100, 0, 300, 45), "on a finer screen");
    assert_eq!(sized(rect(0, 0, 1, 1), &fine), rect(0, 0, 200, 30), "beside it");
    assert_eq!(sized(rect(0, 0, 1, 1), &[]), rect(0, 0, 1, 1), "no screen");
}

#[test]
fn a_window_that_refuses_the_size_keeps_to_its_zones_edges() {
    let work = rect(-1920, 40, 1920, 1152);
    let cases = [
        (SnapZone::Right, (1280, 1152), rect(-1280, 40, 1280, 1152), "wider than its half"),
        (SnapZone::Left, (1280, 1152), rect(-1920, 40, 1280, 1152), "wider, on the left"),
        (SnapZone::Left, (400, 301), rect(-1920, 465, 400, 301), "a small one of fixed size"),
        (SnapZone::Right, (400, 300), rect(-400, 466, 400, 300), "the same on the right"),
        (SnapZone::Bottom, (1920, 800), rect(-1920, 392, 1920, 800), "taller than its half"),
        (SnapZone::TopRight, (1000, 700), rect(-1000, 40, 1000, 700), "a corner"),
        (SnapZone::BottomLeft, (900, 500), rect(-1920, 692, 900, 500), "another corner"),
        (SnapZone::Center, (1200, 800), rect(-1560, 216, 1200, 800), "the middle"),
        (SnapZone::Right, (2500, 1400), rect(-1920, 40, 2500, 1400), "larger than the screen"),
        (SnapZone::Right, (960, 1152), rect(-960, 40, 960, 1152), "the size it was given"),
    ];
    for (zone, (w, h), expected, case) in cases {
        let asked = zone_rect(work, zone, 50).unwrap();
        assert_eq!(align(asked, rect(asked.x, asked.y, w, h), work), expected, "{case}");
    }
    let beside_the_edge = rect(-200, 1000, 150, 150);
    let taken = rect(-200, 1000, 700, 500);
    let inside = rect(-700, 692, 700, 500);
    assert_eq!(align(beside_the_edge, taken, work), inside, "moved, not snapped");
    let past = rect(i32::MAX, i32::MAX, u32::MAX, u32::MAX);
    assert_eq!(align(past, past, past), past, "nothing overflows");
}

fn zone() -> impl Strategy<Value = SnapZone> {
    proptest::sample::select(vec![
        SnapZone::Left,
        SnapZone::Right,
        SnapZone::Top,
        SnapZone::Bottom,
        SnapZone::TopLeft,
        SnapZone::TopRight,
        SnapZone::BottomLeft,
        SnapZone::BottomRight,
        SnapZone::Center,
    ])
}

proptest! {
    #[test]
    fn a_zone_stays_inside_the_work_area_and_touches_its_edges(
        x in -20_000_i32..20_000,
        y in -20_000_i32..20_000,
        w in 1_u32..10_000,
        h in 1_u32..10_000,
        zone in zone(),
        fraction in 1_u8..=100,
    ) {
        let work = rect(x, y, w, h);
        let got = zone_rect(work, zone, fraction).unwrap();
        prop_assert!(got.w >= 1 && got.h >= 1);
        prop_assert!(got.x >= work.x && got.y >= work.y);
        let right = i64::from(got.x) + i64::from(got.w);
        let bottom = i64::from(got.y) + i64::from(got.h);
        let work_right = i64::from(work.x) + i64::from(work.w);
        let work_bottom = i64::from(work.y) + i64::from(work.h);
        prop_assert!(right <= work_right && bottom <= work_bottom);
        let touches_right =
            matches!(zone, SnapZone::Right | SnapZone::TopRight | SnapZone::BottomRight);
        if touches_right {
            prop_assert_eq!(right, work_right, "flush right");
        }
        let touches_bottom =
            matches!(zone, SnapZone::Bottom | SnapZone::BottomLeft | SnapZone::BottomRight);
        if touches_bottom {
            prop_assert_eq!(bottom, work_bottom, "flush with the bottom");
        }
        if matches!(zone, SnapZone::Left | SnapZone::TopLeft | SnapZone::BottomLeft) {
            prop_assert_eq!(got.x, work.x, "flush left");
        }
        if matches!(zone, SnapZone::Top | SnapZone::TopLeft | SnapZone::TopRight) {
            prop_assert_eq!(got.y, work.y, "flush with the top");
        }
        if fraction < 100 {
            let left = zone_rect(work, SnapZone::Left, fraction).unwrap();
            let right = zone_rect(work, SnapZone::Right, 100 - fraction).unwrap();
            if left.w + right.w == work.w {
                prop_assert_eq!(i64::from(right.x), i64::from(left.x) + i64::from(left.w));
            } else {
                let tiny = work.w < 2 || left.w == 1 || right.w == 1;
                prop_assert!(tiny, "a pixel over only where a share rounds to nothing");
            }
        }
    }

    #[test]
    fn a_window_that_fits_ends_inside_the_work_area(
        x in -20_000_i32..20_000,
        y in -20_000_i32..20_000,
        (w, h) in (1_u32..10_000, 1_u32..10_000),
        (taken_w, taken_h) in (1_u32..10_000, 1_u32..10_000),
        zone in zone(),
        fraction in 1_u8..=100,
    ) {
        let work = rect(x, y, w, h);
        let asked = zone_rect(work, zone, fraction).unwrap();
        let taken = rect(asked.x, asked.y, taken_w.min(w), taken_h.min(h));
        let got = align(asked, taken, work);
        prop_assert_eq!((got.w, got.h), (taken.w, taken.h), "keeps its size");
        prop_assert_eq!(super::overlap(got, work), super::overlap(got, got), "all of it");
        prop_assert_eq!(align(asked, asked, work), asked, "one that took the size stays");
    }

    #[test]
    fn a_window_is_on_a_listed_monitor_and_the_one_it_overlaps_most(
        x in -6_000_i32..6_000,
        y in -4_000_i32..4_000,
        w in 0_u32..4_000,
        h in 0_u32..4_000,
    ) {
        let monitors = three();
        let frame = rect(x, y, w, h);
        let ordinal = monitor_of(frame, &monitors).unwrap();
        let chosen = monitors.iter().find(|m| m.ordinal == ordinal).unwrap();
        let corner = rect(x, y, w.max(1), h.max(1));
        let best = monitors.iter().map(|m| super::overlap(corner, m.rect)).max().unwrap();
        prop_assert_eq!(super::overlap(corner, chosen.rect), best);
    }
}
