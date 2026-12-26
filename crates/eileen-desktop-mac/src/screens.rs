//! The displays as Eileen knows monitors.

use eileen_contracts::desktop::Monitor;
use eileen_platform::PlatformError;

use crate::ffi::{self, Display, Frame};
use crate::listing::rect;

/// What stands for a display at its own size. A Mac gives every length in points, which are the same on
/// each of its displays, whatever their pixels.
const DPI: u16 = 96;

/// The monitors of the user that this process runs for, as they are now.
pub(crate) fn system() -> Result<Vec<Monitor>, PlatformError> {
    Ok(monitors(&ffi::displays()?))
}

/// The displays, the first of which has the menu bar, as monitors, without numbers.
pub(crate) fn monitors(displays: &[Display]) -> Vec<Monitor> {
    let height = displays.first().map_or(0.0, |first| first.whole.h);
    let on_screen = |Frame { x, y, w, h }| rect(Frame { x, y: height - y - h, w, h });
    let monitor = |(nth, display): (usize, &Display)| Monitor {
        ordinal: 0,
        device_path: path(display, displays),
        friendly_name: display.name.clone(),
        rect: on_screen(display.whole),
        work_rect: on_screen(display.free),
        dpi: DPI,
        is_primary: nth == 0,
    };
    displays.iter().enumerate().map(monitor).collect()
}

/// What tells a display from every other one, and is the same the next time that it is plugged in as far
/// as macOS knows it again.
fn path(display: &Display, displays: &[Display]) -> String {
    let named = |uuid: &&String| {
        displays.iter().filter(|other| other.uuid.as_ref() == Some(uuid)).count() == 1
    };
    let uuid = display.uuid.as_ref().filter(named);
    uuid.cloned().unwrap_or_else(|| format!("display {}", display.number))
}

#[cfg(test)]
mod tests {
    use eileen_contracts::desktop::Rect;

    use super::{Display, Frame, monitors};

    fn display(number: u32, whole: [f64; 4], free: [f64; 4]) -> Display {
        let frame = |[x, y, w, h]: [f64; 4]| Frame { x, y, w, h };
        let uuid = Some(format!("37D8832A-2D66-02CA-B9F7-8F30A301B2{number:02}"));
        let name = format!("Display {number}");
        Display { number, uuid, name, whole: frame(whole), free: frame(free) }
    }

    const fn rect(x: i32, y: i32, w: u32, h: u32) -> Rect {
        Rect { x, y, w, h }
    }

    /// A laptop with its menu bar and its Dock, a larger display to its right whose lower edge is
    /// higher, and one above that is turned.
    #[test]
    fn places_are_counted_from_the_upper_left_corner_of_the_first() {
        let displays = [
            display(1, [0.0, 0.0, 1512.0, 982.0], [0.0, 80.0, 1512.0, 869.0]),
            display(5, [1512.0, 200.0, 2560.0, 1440.0], [1512.0, 200.0, 2560.0, 1415.0]),
            display(9, [-300.0, 982.0, 1080.0, 1920.0], [-300.0, 982.0, 1080.0, 1895.0]),
        ];
        let monitors = monitors(&displays);
        let places: Vec<_> = monitors.iter().map(|one| (one.rect, one.work_rect)).collect();
        assert_eq!(
            places,
            [
                (rect(0, 0, 1512, 982), rect(0, 33, 1512, 869)),
                (rect(1512, -658, 2560, 1440), rect(1512, -633, 2560, 1415)),
                (rect(-300, -1920, 1080, 1920), rect(-300, -1895, 1080, 1895)),
            ]
        );
        let primary: Vec<_> = monitors.iter().map(|one| one.is_primary).collect();
        assert_eq!(primary, [true, false, false]);
        assert_eq!(monitors[1].friendly_name, "Display 5");
        assert_eq!(super::monitors(&[]), []);
    }

    /// Two monitors that count as one would be one screen to the user.
    #[test]
    fn no_two_displays_are_known_by_the_same_thing() {
        let whole = [0.0, 0.0, 1512.0, 982.0];
        let known = display(1, whole, whole);
        let nameless = |number| Display { uuid: None, ..display(number, whole, whole) };
        let twin = Display { number: 4, ..known.clone() };
        let paths = |displays: &[Display]| -> Vec<String> {
            monitors(displays).into_iter().map(|monitor| monitor.device_path).collect()
        };
        assert_eq!(
            paths(&[known.clone(), nameless(2), nameless(3)])[1..],
            ["display 2", "display 3"]
        );
        assert_eq!(paths(std::slice::from_ref(&known)), [known.uuid.clone().unwrap()]);
        assert_eq!(paths(&[known, twin]), ["display 1", "display 4"]);
    }
}
