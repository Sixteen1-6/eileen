//! Whether somebody else may be looking at the screen, or the user at one thing alone.
//!
//! macOS has no answer to "does the user present". So a film of the screen counts, whoever takes it, and
//! an app that fills a whole display. While one of them is so, nobody but the user changes a window or
//! the volume (`eileen-desktop`'s `show`).

use crate::ffi::{Described, Frame};

/// How far the edges of a window may be from those of the display that it covers, in points.
const NEAR: f64 = 1.0;

/// Whether an app's window covers a whole display, the menu bar too. That is so in full-screen mode, and
/// without it for the slides of an app that knows no such mode. It need not be the app in front: slides
/// stay on the projector while the user looks something up beside them.
///
/// Only an app with a place in the Dock counts. Tools that lie over the screen unseen have none.
pub(crate) fn fills_a_display(
    on_screen: &[Described],
    displays: &[Frame],
    is_app: impl Fn(u32) -> bool,
) -> bool {
    let covers = |window: &Described| displays.iter().any(|display| covers(window.frame, *display));
    let shows = |window: &&Described| window.level >= 0 && window.alpha > 0.0 && covers(window);
    on_screen.iter().filter(shows).any(|window| is_app(window.pid))
}

fn covers(window: Frame, display: Frame) -> bool {
    window.x <= display.x + NEAR
        && window.y <= display.y + NEAR
        && window.x + window.w >= display.x + display.w - NEAR
        && window.y + window.h >= display.y + display.h - NEAR
}

#[cfg(test)]
mod tests {
    use super::fills_a_display;
    use crate::ffi::{Described, Frame};

    const LAPTOP: Frame = Frame { x: 0.0, y: 0.0, w: 1512.0, h: 982.0 };
    const PROJECTOR: Frame = Frame { x: 1512.0, y: -98.0, w: 1920.0, h: 1080.0 };
    const APP: u32 = 7;

    fn window(frame: Frame) -> Described {
        Described {
            number: 1,
            pid: APP,
            owner: String::new(),
            level: 0,
            alpha: 1.0,
            frame,
            is_on_screen: true,
        }
    }

    fn fills(window: Described) -> bool {
        let small = Frame { x: 40.0, y: 60.0, w: 700.0, h: 500.0 };
        let others = [Described { pid: 3, ..self::window(small) }, window];
        fills_a_display(&others, &[LAPTOP, PROJECTOR], |pid| pid == APP)
    }

    #[test]
    fn a_window_over_a_whole_display_fills_it() {
        for display in [LAPTOP, PROJECTOR] {
            assert!(fills(window(display)));
            // Slides are above everything else, and can be larger than the display.
            assert!(fills(Described { level: 1_000, ..window(display) }));
            let (x, y, w, h) =
                (display.x - 9.0, display.y - 9.0, display.w + 18.0, display.h + 18.0);
            assert!(fills(window(Frame { x, y, w, h })));
            // Half a point on each side is a rounding.
            let (x, y, w, h) = (display.x + 0.5, display.y + 0.5, display.w - 1.0, display.h - 1.0);
            assert!(fills(window(Frame { x, y, w, h })));
        }
        let both = Frame { x: 0.0, y: -98.0, w: 3432.0, h: 1080.0 };
        assert!(fills(window(both)));
    }

    #[test]
    fn a_maximized_window_a_wallpaper_and_a_tool_that_nobody_sees_do_not() {
        let below_the_menu_bar = Frame { y: 33.0, h: 949.0, ..LAPTOP };
        let above_the_dock = Frame { h: 900.0, ..LAPTOP };
        let beside_the_dock = Frame { w: 1430.0, ..LAPTOP };
        let across = Frame { x: 756.0, ..LAPTOP };
        for frame in [below_the_menu_bar, above_the_dock, beside_the_dock, across] {
            assert!(!fills(window(frame)), "{frame:?}");
        }
        assert!(!fills(Described { level: -1, ..window(LAPTOP) }));
        assert!(!fills(Described { alpha: 0.0, ..window(LAPTOP) }));
        assert!(!fills(Described { pid: 3, ..window(LAPTOP) }));
        assert!(!fills_a_display(&[window(LAPTOP)], &[], |_| true));
    }
}
