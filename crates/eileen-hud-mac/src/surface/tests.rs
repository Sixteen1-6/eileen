//! Where the windows go, and which pixel a click hits. The windows themselves need the first thread
//! of a process, which a test does not have, so `eileen-hud`'s tests show them.

use eileen_platform::hud::{Point, Rect, Screen};

use crate::ffi::{Area, Display};

/// A `MacBook Pro`'s display with the Dock on its left side, in points.
const LAPTOP: Display = Display {
    whole: Area { x: 0.0, y: 0.0, w: 1728.0, h: 1117.0 },
    free: Area { x: 61.0, y: 0.0, w: 1667.0, h: 1079.0 },
    scale: 2.0,
};

/// A display with one pixel for each point, and the Dock below.
const DESK: Display = Display {
    whole: Area { x: 0.0, y: 0.0, w: 1920.0, h: 1080.0 },
    free: Area { x: 0.0, y: 70.0, w: 1920.0, h: 985.0 },
    scale: 1.0,
};

const fn rect(x: i32, y: i32, w: u32, h: u32) -> Rect {
    Rect { x, y, w, h }
}

#[test]
fn the_work_area_is_what_the_menu_bar_and_the_dock_leave_in_pixels_from_the_top() {
    let laptop = Screen { work_area: rect(122, 76, 3334, 2158), dpi_pct: 200 };
    assert_eq!(LAPTOP.screen(), laptop);
    assert_eq!(DESK.screen(), Screen { work_area: rect(0, 25, 1920, 985), dpi_pct: 100 });
}

#[test]
fn a_window_goes_where_the_frame_has_it() {
    assert_eq!(DESK.area(&rect(10, 25, 300, 40)), Area { x: 10.0, y: 1015.0, w: 300.0, h: 40.0 });
    let area = LAPTOP.area(&rect(122, 76, 3334, 2158));
    assert_eq!(area, LAPTOP.free, "all of the work area");
}

#[test]
fn a_window_is_widened_to_whole_points() {
    assert_eq!(LAPTOP.whole_points(&rect(121, 77, 3, 4)), rect(120, 76, 4, 6));
    assert_eq!(LAPTOP.whole_points(&rect(-3, -4, 5, 4)), rect(-4, -4, 6, 4));
    for already in [rect(122, 76, 4, 2), rect(-6, -2, 2, 2)] {
        assert_eq!(LAPTOP.whole_points(&already), already);
    }
    assert_eq!(DESK.whole_points(&rect(121, 77, 3, 5)), rect(121, 77, 3, 5));
}

/// A click names the pixel that it is in, on a window that is wider than what it shows.
#[test]
fn a_click_hits_the_pixel_under_it() {
    let window = LAPTOP.whole_points(&rect(121, 77, 99, 39));
    assert_eq!(window, rect(120, 76, 100, 40));
    let cases = [
        ((0.0, 20.0), (120, 76), "the upper left corner"),
        ((0.25, 19.75), (120, 76), "inside the first pixel"),
        ((0.5, 19.5), (121, 77), "the next one"),
        ((49.75, 0.25), (219, 115), "the last one"),
        ((10.0, 5.0), (140, 106), "in the middle"),
    ];
    for (at, (x, y), which) in cases {
        assert_eq!(LAPTOP.pixel(&window, at), Point { x, y }, "{which}");
    }
}

/// What a window shows and what a click on it hits go by the same rectangle: the middle of each
/// pixel comes back as that pixel.
#[test]
fn every_pixel_of_a_window_comes_back() {
    for display in [LAPTOP, DESK] {
        let window = display.whole_points(&rect(33, 57, 21, 13));
        let area = display.area(&window);
        for (right, down) in (0..window.w).flat_map(|x| (0..window.h).map(move |y| (x, y))) {
            let x = (f64::from(right) + 0.5) / display.scale;
            let y = area.h - (f64::from(down) + 0.5) / display.scale;
            let pixel = display.pixel(&window, (x, y));
            let expected =
                (window.x.checked_add_unsigned(right), window.y.checked_add_unsigned(down));
            assert_eq!((Some(pixel.x), Some(pixel.y)), expected);
        }
    }
}
