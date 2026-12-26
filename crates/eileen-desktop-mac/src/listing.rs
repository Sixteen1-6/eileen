//! Which of the window server's windows are windows to the user, and which of them is in front.

use eileen_contracts::desktop::{Rect, WindowInfo};
use eileen_contracts::ids::Untrusted;

use crate::ffi::{Described, Frame};
use crate::names;

/// `kCGNormalWindowLevel`: an ordinary window.
const ORDINARY: i64 = 0;
/// `kCGFloatingWindowLevel`: a palette, or a small player that stays above the windows of other apps.
const FLOATING: i64 = 3;
/// `kCGModalPanelWindowLevel`: a dialog that its app waits for.
const DIALOG: i64 = 8;

/// The least width and height of a window that somebody uses, in points. Smaller ones are an app's
/// helpers, or the mark that macOS puts on a window whose picture another app takes.
const LEAST: f64 = 40.0;

/// The programs in which macOS asks for the user's finger or password, in windows of a level of
/// their own. `eileen-desktop`'s guard knows the same ones, and leaves the user alone while one asks.
const ASK_FOR_THE_PERSON: [&str; 3] = ["SecurityAgent", "coreautha", "loginwindow"];

/// The windows that are ones to the user, front to back. `front` is the process in front, and
/// `program` gives the path of the program that a process runs.
pub(crate) fn windows(
    all: Vec<Described>,
    front: Option<u32>,
    program: impl Fn(u32) -> Option<String>,
) -> Vec<WindowInfo> {
    let mut windows = Vec::new();
    for window in all.into_iter().filter(shows) {
        let program = program(window.pid).unwrap_or_else(|| window.owner.clone());
        let process = names::process(&program);
        let is_one = matches!(window.level, ORDINARY | FLOATING | DIALOG);
        if is_one || ASK_FOR_THE_PERSON.contains(&process) {
            let (process, is_eileen) = (process.to_owned(), names::is_eileens(&program));
            windows.push((window, process, is_eileen));
        }
    }
    let in_front = |level_counts: fn(i64) -> bool| {
        let is_it = |window: &Described| Some(window.pid) == front && level_counts(window.level);
        windows.iter().find(|(window, ..)| is_it(window)).map(|(window, ..)| window.number)
    };
    // What the user types goes to the document, though its palettes are above it.
    let foreground = in_front(|level| level != FLOATING).or_else(|| in_front(|_| true));
    let numbered = windows.into_iter().zip(0..);
    let listed = numbered.map(|((window, process, is_eileen), z_order)| WindowInfo {
        hwnd: window.number.into(),
        pid: window.pid,
        process,
        exe_version: None,
        title: Untrusted::new(String::new()),
        class: String::new(),
        monitor_ordinal: None,
        frame_rect: rect(window.frame),
        z_order,
        is_minimized: false,
        is_cloaked: false,
        is_foreground: foreground == Some(window.number),
        is_eileen,
        is_private: false,
        url_host: None,
    });
    listed.collect()
}

/// Whether there is something to see of it.
fn shows(window: &Described) -> bool {
    window.alpha > 0.0 && window.frame.w >= LEAST && window.frame.h >= LEAST
}

/// The place in whole points. Its edges are rounded and not its size, so that two windows side by side
/// stay so.
fn rect(Frame { x, y, w, h }: Frame) -> Rect {
    let (left, top, right, bottom) = (whole(x), whole(y), whole(x + w), whole(y + h));
    Rect { x: left, y: top, w: left.abs_diff(right), h: top.abs_diff(bottom) }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a cast from a float stops at the ends of the type"
)]
const fn whole(length: f64) -> i32 {
    length.round() as i32
}

#[cfg(test)]
mod tests {
    use eileen_contracts::desktop::Rect;

    use super::{DIALOG, FLOATING, ORDINARY, rect, windows};
    use crate::ffi::{Described, Frame};

    const FRAME: Frame = Frame { x: 100.0, y: 50.0, w: 800.0, h: 600.0 };

    fn window(number: u32, pid: u32, level: i64) -> Described {
        Described { number, pid, owner: format!("App {pid}"), level, alpha: 1.0, frame: FRAME }
    }

    /// The numbers of the listed windows, and of those that are in front.
    fn listed(all: &[Described], front: Option<u32>) -> (Vec<i64>, Vec<i64>) {
        let windows = windows(all.to_vec(), front, |_| None);
        let front = windows.iter().filter(|window| window.is_foreground);
        let front = front.map(|window| window.hwnd).collect();
        assert!(windows.iter().zip(0..).all(|(window, nth)| window.z_order == nth));
        (windows.iter().map(|window| window.hwnd).collect(), front)
    }

    #[test]
    fn helpers_menus_and_the_system_s_own_bars_are_no_windows() {
        let small = Frame { w: 66.0, h: 20.0, ..FRAME };
        let all = [
            window(1, 10, 24),
            window(2, 10, 20),
            window(3, 10, 101),
            window(4, 10, -1),
            Described { alpha: 0.0, ..window(5, 10, ORDINARY) },
            Described { frame: small, ..window(6, 10, ORDINARY) },
            Described { frame: Frame { w: 39.0, ..FRAME }, ..window(7, 10, DIALOG) },
            window(8, 10, DIALOG),
            window(9, 10, FLOATING),
            window(10, 10, ORDINARY),
            Described { alpha: 0.1, ..window(11, 10, ORDINARY) },
            Described { frame: Frame { w: 40.0, h: 40.0, ..FRAME }, ..window(12, 10, ORDINARY) },
        ];
        assert_eq!(listed(&all, None).0, [8, 9, 10, 11, 12]);
    }

    /// Their windows have levels far above every app's. A helper that shows nothing would otherwise
    /// keep Eileen from ever moving a window.
    #[test]
    fn a_question_for_the_person_is_listed_on_any_level() {
        let program = |pid| match pid {
            1 => Some("/System/Library/CoreServices/loginwindow.app/Contents/MacOS/loginwindow"),
            2 => Some(
                "/System/Library/Frameworks/X/SecurityAgent.bundle/Contents/MacOS/SecurityAgent",
            ),
            3 => Some("/System/Library/Frameworks/Y/coreautha.bundle/Contents/MacOS/coreautha"),
            _ => Some("/System/Library/CoreServices/Dock.app/Contents/MacOS/Dock"),
        };
        let all = [
            window(1, 1, 2_000),
            window(2, 2, 1_000),
            window(3, 3, 101),
            window(4, 4, 101),
            Described { alpha: 0.0, ..window(5, 1, 2_000) },
        ];
        let listed = windows(all.to_vec(), Some(2), |pid| program(pid).map(str::to_owned));
        let listed: Vec<_> = listed.iter().map(|w| (w.process.as_str(), w.is_foreground)).collect();
        assert_eq!(listed, [("loginwindow", false), ("SecurityAgent", true), ("coreautha", false)]);
    }

    #[test]
    fn the_first_window_of_the_app_in_front_is_in_front_and_not_its_palette() {
        let [palette, other, document, second] = [
            window(1, 10, FLOATING),
            window(2, 20, ORDINARY),
            window(3, 10, ORDINARY),
            window(4, 10, ORDINARY),
        ];
        let dialog = window(5, 10, DIALOG);
        let all = [palette.clone(), other.clone(), document.clone(), second];
        assert_eq!(listed(&all, Some(10)).1, [3]);
        assert_eq!(listed(&all, Some(20)).1, [2]);
        assert_eq!(listed(&[dialog, palette.clone(), document], Some(10)).1, [5]);
        // An app with nothing but a palette, one with no window, and the moment when an app has ended.
        assert_eq!(listed(&[other, palette], Some(10)).1, [1]);
        assert_eq!(listed(&all, Some(30)).1, [0_i64; 0]);
        assert_eq!(listed(&all, None).1, [0_i64; 0]);
    }

    #[test]
    fn a_window_goes_by_its_program_or_by_what_the_window_server_calls_it() {
        let program = |pid| (pid == 10).then(|| "/a/Eileen.app/Contents/MacOS/eileen".to_owned());
        let all = vec![window(1, 10, ORDINARY), window(2, 20, ORDINARY)];
        let listed = windows(all, None, program);
        let listed: Vec<_> = listed.iter().map(|w| (w.process.as_str(), w.is_eileen)).collect();
        assert_eq!(listed, [("Eileen", true), ("App 20", false)]);
    }

    #[test]
    fn windows_that_touch_still_do_in_whole_points() {
        let place = |x, w| rect(Frame { x, y: 0.0, w, h: 100.0 });
        let (left, right) = (place(0.0, 640.5), place(640.5, 640.5));
        assert_eq!((left.x, left.w, right.x, right.w), (0, 641, 641, 640));
        assert_eq!(place(-1_440.0, 1_440.0), Rect { x: -1_440, y: 0, w: 1_440, h: 100 });
        assert_eq!(place(1e300, 10.0).w, 0);
    }
}
