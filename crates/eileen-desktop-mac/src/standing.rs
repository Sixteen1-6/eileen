//! How a window stands, by its own place and the displays.
//!
//! macOS has no maximized state. A window that fills what the menu bar and the Dock leave free of a
//! display counts as maximized, and so does one in full-screen mode. Nobody but its app knows where
//! such a window was before, so Eileen remembers that of those that she maximized.

use eileen_contracts::desktop::{Monitor, Rect};
use eileen_contracts::tools::desktop::WindowState;
use eileen_platform::WindowPlacement;

use crate::ffi::Stand;
use crate::listing::rect;

/// How far a side may be from another one and still count as the same, in points.
const ROUNDING: u32 = 2;

/// A window that Eileen maximized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Filled {
    /// Where it was before.
    pub(crate) from: Rect,
    /// The frame that it took, which can be smaller than the free area: a terminal grows by whole
    /// lines.
    pub(crate) took: Rect,
}

impl Filled {
    /// Whether the window has gone elsewhere since. Full-screen mode does not count: it comes back from
    /// there.
    pub(crate) fn is_over(self, now: Stand) -> bool {
        !now.is_full_screen && !is_near(rect(now.frame), self.took)
    }
}

/// Where a window is and how it stands. `filled` is what Eileen remembers of it.
pub(crate) fn placement(
    now: Stand,
    screens: &[Monitor],
    filled: Option<Filled>,
) -> WindowPlacement {
    let Stand { frame, is_minimized, is_full_screen } = now;
    let filled = filled.filter(|filled| !filled.is_over(now));
    let frame = rect(frame);
    let filled = filled.filter(|_| !is_full_screen);
    let fills = |screen: &Monitor| is_near(frame, screen.work_rect);
    let is_whole = is_full_screen || filled.is_some() || screens.iter().any(fills);
    let state = match (is_minimized, is_whole) {
        (true, _) => WindowState::Minimized,
        (false, true) => WindowState::Maximized,
        (false, false) => WindowState::Normal,
    };
    let normal_frame = filled.map_or(frame, |filled| filled.from);
    WindowPlacement { state, frame, normal_frame, was_maximized: is_minimized && is_whole }
}

/// What a window fills when it is maximized: the free area of the display that has the most of it, or
/// of the nearest one.
pub(crate) fn free_area(window: Rect, screens: &[Monitor]) -> Option<Rect> {
    let screen = screens.iter().max_by_key(|screen| shown(window, screen.rect));
    screen.map(|screen| screen.work_rect)
}

/// How much of a window a display shows, or below nothing how far away the window is.
fn shown(window: Rect, screen: Rect) -> i64 {
    let common = |(at, length): (i32, u32), (from, whole): (i32, u32)| {
        let end = (i64::from(at) + i64::from(length)).min(i64::from(from) + i64::from(whole));
        end - i64::from(at.max(from))
    };
    let w = common((window.x, window.w), (screen.x, screen.w));
    let h = common((window.y, window.h), (screen.y, screen.h));
    if w > 0 && h > 0 { w.saturating_mul(h) } else { w.min(0) + h.min(0) }
}

/// Whether nobody can tell the two frames apart.
pub(crate) const fn is_near(one: Rect, other: Rect) -> bool {
    has_place(one, other) && has_size(one, other)
}

/// Whether a window is where the other frame is, whatever its size.
pub(crate) const fn has_place(window: Rect, frame: Rect) -> bool {
    window.x.abs_diff(frame.x) <= ROUNDING && window.y.abs_diff(frame.y) <= ROUNDING
}

/// Whether a window is as large as the other frame, wherever it is.
pub(crate) const fn has_size(window: Rect, frame: Rect) -> bool {
    window.w.abs_diff(frame.w) <= ROUNDING && window.h.abs_diff(frame.h) <= ROUNDING
}

#[cfg(test)]
mod tests {
    use eileen_contracts::desktop::{Monitor, Rect};
    use eileen_contracts::tools::desktop::WindowState::{self, Maximized, Minimized, Normal};
    use eileen_platform::WindowPlacement;

    use super::{Filled, free_area, is_near, placement};
    use crate::ffi::{Frame, Stand};

    const fn at(x: i32, y: i32, w: u32, h: u32) -> Rect {
        Rect { x, y, w, h }
    }

    fn screen(rect: Rect, work_rect: Rect) -> Monitor {
        Monitor {
            ordinal: 0,
            device_path: String::new(),
            friendly_name: String::new(),
            rect,
            work_rect,
            dpi: 96,
            is_primary: false,
        }
    }

    /// A laptop, and a larger display to its right.
    fn screens() -> [Monitor; 2] {
        [
            screen(at(0, 0, 1512, 982), at(0, 33, 1512, 869)),
            screen(at(1512, -458, 2560, 1440), at(1512, -433, 2560, 1415)),
        ]
    }

    fn standing(rect: Rect) -> Stand {
        let Rect { x, y, w, h } = rect;
        let frame = Frame { x: x.into(), y: y.into(), w: w.into(), h: h.into() };
        Stand { frame, ..Stand::default() }
    }

    fn read(stand: Stand, filled: Option<Filled>) -> WindowPlacement {
        placement(stand, &screens(), filled)
    }

    fn state(rect: Rect) -> WindowState {
        read(standing(rect), None).state
    }

    #[test]
    fn a_window_that_fills_a_free_area_is_maximized() {
        for screen in screens() {
            let now = read(standing(screen.work_rect), None);
            assert!(now.state == Maximized && !now.was_maximized, "{now:?}");
        }
        assert_eq!(state(at(1, 31, 1510, 871)), Maximized, "rounded");
        let others = [at(0, 33, 1512, 800), at(0, 33, 756, 869), at(5, 33, 1512, 869)];
        assert_eq!(others.map(state), [Normal; 3]);
        // One without a title bar can cover the menu bar and the Dock.
        assert_eq!(state(at(0, 0, 1512, 982)), Normal);
        let covers = Stand { is_full_screen: true, ..standing(at(0, 0, 1512, 982)) };
        assert_eq!(read(covers, None).state, Maximized);
    }

    /// A terminal, which grows by whole lines, does not fill the area.
    #[test]
    fn a_window_that_eileen_maximized_comes_back_to_where_it_was() {
        let (from, took) = (at(200, 100, 800, 600), at(0, 33, 1509, 858));
        let filled = Some(Filled { from, took });
        let now = read(standing(took), filled);
        assert_eq!((now.state, now.frame, now.normal_frame), (Maximized, took, from));
        let away = read(Stand { is_minimized: true, ..standing(took) }, filled);
        assert_eq!((away.state, away.was_maximized), (Minimized, true));
        assert_eq!((away.frame, away.normal_frame), (took, from));
        // Once the user moved it, it is an ordinary window again.
        let moved = at(40, 33, 1509, 858);
        let now = read(standing(moved), filled);
        assert_eq!((now.state, now.normal_frame), (Normal, moved));
        let small = read(Stand { is_minimized: true, ..standing(moved) }, filled);
        assert!(small.state == Minimized && !small.was_maximized);
        // macOS knows where one in full-screen mode goes back to, and nobody else does.
        let whole = at(0, 0, 1512, 982);
        let full = Stand { is_full_screen: true, ..standing(whole) };
        assert_eq!(read(full, filled).normal_frame, whole);
        // Then it is where it was, and Eileen still knows the way back from there.
        let is_over = |now| Filled { from, took }.is_over(now);
        assert!(!is_over(full) && !is_over(standing(took)) && is_over(standing(moved)));
    }

    #[test]
    fn a_window_is_on_the_display_that_has_the_most_of_it() {
        let screens = screens();
        let [laptop, desk] = [screens[0].work_rect, screens[1].work_rect];
        let on = |rect| free_area(rect, &screens);
        assert_eq!(on(at(1200, 100, 500, 400)), Some(laptop));
        assert_eq!(on(at(1300, 100, 500, 400)), Some(desk));
        // Beside every display, it belongs to the nearest one.
        assert_eq!(on(at(-900, 100, 500, 400)), Some(laptop));
        assert_eq!(on(at(100, 1000, 500, 400)), Some(laptop));
        assert_eq!(on(at(4100, 100, 500, 400)), Some(desk));
        assert_eq!(on(at(1300, -450, 100, 400)), Some(laptop), "50 points above, 112 to the left");
        let whole = at(i32::MIN, i32::MIN, u32::MAX, u32::MAX);
        assert_eq!(on(whole), Some(desk), "the larger one");
        assert_eq!(free_area(laptop, &[]), None);
    }

    #[test]
    fn a_point_or_two_is_no_difference() {
        let one = at(-100, 33, 700, 500);
        assert!(is_near(one, at(-98, 31, 698, 502)));
        for other in [
            at(-97, 33, 700, 500),
            at(-100, 36, 700, 500),
            at(-100, 33, 703, 500),
            at(-100, 33, 700, 497),
        ] {
            assert!(!is_near(one, other), "{other:?}");
        }
    }
}
