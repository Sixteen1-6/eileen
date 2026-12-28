//! What `desktop_window` does to a window, with no mouse and no keyboard (`eileen-desktop-win`,
//! `eileen-desktop-mac`, `eileen-desktop-linux`).

use eileen_contracts::desktop::Rect;
use eileen_contracts::tools::desktop::WindowState;

use crate::{Deadline, PlatformError};

/// Where a window is and how it stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowPlacement {
    /// How it stands.
    pub state: WindowState,
    /// The frame the user sees, or for a minimized window the one it comes back to.
    pub frame: Rect,
    /// Its frame when it is neither minimized nor maximized; `frame` when no other is known.
    pub normal_frame: Rect,
    /// Whether a minimized window comes back maximized.
    pub was_maximized: bool,
}

/// A window's frame, its state and its place in front of the others, on a thread of its own, so
/// that an app whose elements cannot be read keeps no other window from moving.
///
/// An app can refuse a change, so each method answers what came of it. An app that does not answer
/// is [`PlatformError::DeadlineExceeded`], a window that is gone [`PlatformError::NotFound`], and
/// one that the system shows but lets nobody reach [`PlatformError::Refused`].
///
/// Only [`Self::focus`] brings a window to the front: where the system does so with another change,
/// the implementation puts back the one that was there. On macOS a window that fills its display's
/// free area, or is in full-screen mode, counts as maximized.
pub trait WindowControl: Send + Sync {
    /// Where a window is and how it stands.
    fn placement(&self, hwnd: i64, deadline: Deadline) -> Result<WindowPlacement, PlatformError>;
    /// Brings a window to the front, out of being minimized first. `false` when the system keeps
    /// another one there; this one is then shown behind it. A call that goes on to send input takes
    /// the front through [`Input::take_foreground`](crate::Input::take_foreground) instead.
    fn focus(&self, hwnd: i64, deadline: Deadline) -> Result<bool, PlatformError>;
    /// Minimizes a window.
    fn minimize(&self, hwnd: i64, deadline: Deadline) -> Result<WindowPlacement, PlatformError>;
    /// Maximizes a window, out of being minimized first.
    fn maximize(&self, hwnd: i64, deadline: Deadline) -> Result<WindowPlacement, PlatformError>;
    /// Back from minimized to what it was before, or from maximized to its normal frame. A
    /// maximized window of which no other frame is known stays as it is.
    fn restore(&self, hwnd: i64, deadline: Deadline) -> Result<WindowPlacement, PlatformError>;
    /// Gives a window this frame, out of being minimized or maximized first. The answer has the
    /// frame it took, because an app can refuse a size.
    fn place(
        &self,
        hwnd: i64,
        frame: Rect,
        deadline: Deadline,
    ) -> Result<WindowPlacement, PlatformError>;
    /// Asks a window to close, as its own close button does. `false` when it is still there at the
    /// deadline though its app answers, as it does while it asks about unsaved work.
    fn close(&self, hwnd: i64, deadline: Deadline) -> Result<bool, PlatformError>;
}

#[cfg(any(test, feature = "fake"))]
pub use fake::{FakeWindow, FakeWindowControl};

#[cfg(any(test, feature = "fake"))]
mod fake {
    use std::collections::BTreeMap;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    use eileen_contracts::desktop::Rect;
    use eileen_contracts::tools::desktop::WindowState;

    use super::{WindowControl, WindowPlacement};
    use crate::fake_util::lock;
    use crate::{Deadline, PlatformError};

    /// A window of a [`FakeWindowControl`].
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct FakeWindow {
        /// Where it is and how it stands.
        pub placement: WindowPlacement,
        /// The smallest width and height its app gives it.
        pub smallest: (u32, u32),
        /// Whether its app asks something before it closes, and so keeps it open.
        pub asks_before_closing: bool,
        /// Why the system lets nobody reach it, when it does not.
        pub out_of_reach: Option<&'static str>,
    }

    impl FakeWindow {
        /// A window in its normal state that takes any size and closes when it is asked to.
        #[must_use]
        pub const fn new(frame: Rect) -> Self {
            Self {
                placement: WindowPlacement {
                    state: WindowState::Normal,
                    frame,
                    normal_frame: frame,
                    was_maximized: false,
                },
                smallest: (1, 1),
                asks_before_closing: false,
                out_of_reach: None,
            }
        }
    }

    /// Windows that a test describes and that move as a desktop's do. With `hang` set, every call
    /// answers [`PlatformError::DeadlineExceeded`].
    #[derive(Debug, Default)]
    pub struct FakeWindowControl {
        /// The windows, by handle.
        pub windows: Mutex<BTreeMap<i64, FakeWindow>>,
        /// What a maximized window fills.
        pub work_area: Mutex<Rect>,
        /// The window in front.
        pub front: Mutex<Option<i64>>,
        /// Keep the window that is in front there.
        pub refuse_focus: AtomicBool,
        /// Answer every call with a passed deadline.
        pub hang: AtomicBool,
    }

    impl FakeWindowControl {
        fn change<T>(
            &self,
            call: &'static str,
            hwnd: i64,
            change: impl FnOnce(&mut FakeWindow) -> T,
        ) -> Result<T, PlatformError> {
            if self.hang.load(Ordering::SeqCst) {
                return Err(PlatformError::DeadlineExceeded { call });
            }
            let mut windows = lock(&self.windows);
            let window =
                windows.get_mut(&hwnd).ok_or(PlatformError::NotFound { what: "window" })?;
            let changed = match window.out_of_reach {
                Some(reason) => Err(PlatformError::Refused { what: "window", reason }),
                None => Ok(change(window)),
            };
            drop(windows);
            changed
        }

        fn leaves_front(&self, hwnd: i64) {
            let mut front = lock(&self.front);
            if *front == Some(hwnd) {
                *front = None;
            }
        }
    }

    impl WindowPlacement {
        const fn maximize(&mut self, work_area: Rect) {
            self.state = WindowState::Maximized;
            self.frame = work_area;
            self.was_maximized = false;
        }

        fn restore(&mut self, work_area: Rect) {
            if self.state == WindowState::Minimized && self.was_maximized {
                self.maximize(work_area);
            } else if self.state != WindowState::Maximized || self.normal_frame != self.frame {
                self.state = WindowState::Normal;
                self.frame = self.normal_frame;
            }
        }
    }

    impl WindowControl for FakeWindowControl {
        fn placement(&self, hwnd: i64, _: Deadline) -> Result<WindowPlacement, PlatformError> {
            self.change("placement", hwnd, |window| window.placement)
        }

        fn focus(&self, hwnd: i64, _: Deadline) -> Result<bool, PlatformError> {
            let work_area = *lock(&self.work_area);
            self.change("focus", hwnd, |window| {
                if window.placement.state == WindowState::Minimized {
                    window.placement.restore(work_area);
                }
            })?;
            let taken = !self.refuse_focus.load(Ordering::SeqCst);
            if taken {
                *lock(&self.front) = Some(hwnd);
            }
            Ok(taken)
        }

        fn minimize(&self, hwnd: i64, _: Deadline) -> Result<WindowPlacement, PlatformError> {
            let placement = self.change("minimize", hwnd, |window| {
                let placement = &mut window.placement;
                if placement.state != WindowState::Minimized {
                    placement.was_maximized = placement.state == WindowState::Maximized;
                    placement.state = WindowState::Minimized;
                }
                *placement
            })?;
            self.leaves_front(hwnd);
            Ok(placement)
        }

        fn maximize(&self, hwnd: i64, _: Deadline) -> Result<WindowPlacement, PlatformError> {
            let work_area = *lock(&self.work_area);
            self.change("maximize", hwnd, |window| {
                window.placement.maximize(work_area);
                window.placement
            })
        }

        fn restore(&self, hwnd: i64, _: Deadline) -> Result<WindowPlacement, PlatformError> {
            let work_area = *lock(&self.work_area);
            self.change("restore", hwnd, |window| {
                window.placement.restore(work_area);
                window.placement
            })
        }

        fn place(
            &self,
            hwnd: i64,
            frame: Rect,
            _: Deadline,
        ) -> Result<WindowPlacement, PlatformError> {
            self.change("place", hwnd, |window| {
                let (w, h) = window.smallest;
                let frame = Rect { w: frame.w.max(w), h: frame.h.max(h), ..frame };
                window.placement = FakeWindow::new(frame).placement;
                window.placement
            })
        }

        fn close(&self, hwnd: i64, _: Deadline) -> Result<bool, PlatformError> {
            if self.change("close", hwnd, |window| window.asks_before_closing)? {
                return Ok(false);
            }
            lock(&self.windows).remove(&hwnd);
            self.leaves_front(hwnd);
            Ok(true)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use eileen_contracts::desktop::Rect;
    use eileen_contracts::tools::desktop::WindowState::{Maximized, Minimized, Normal};

    use super::{FakeWindow, FakeWindowControl, WindowControl};
    use crate::{Deadline, PlatformError};

    const FRAME: Rect = Rect { x: 100, y: 80, w: 640, h: 480 };
    const WORK: Rect = Rect { x: 0, y: 25, w: 1_440, h: 800 };
    const SOON: Deadline = Deadline::UIA;

    /// A desktop with window 7 on it.
    fn desktop(window: FakeWindow) -> FakeWindowControl {
        let desktop = FakeWindowControl::default();
        *desktop.work_area.lock().unwrap() = WORK;
        desktop.windows.lock().unwrap().insert(7, window);
        desktop
    }

    #[test]
    fn a_window_comes_back_as_it_was() {
        let desktop = desktop(FakeWindow::new(FRAME));
        let full = desktop.maximize(7, SOON).unwrap();
        assert_eq!((full.state, full.frame, full.normal_frame), (Maximized, WORK, FRAME));

        let away = desktop.minimize(7, SOON).unwrap();
        assert_eq!((away.state, away.was_maximized), (Minimized, true));
        assert_eq!(desktop.minimize(7, SOON).unwrap(), away, "minimized already");

        let back = desktop.restore(7, SOON).unwrap();
        assert_eq!(back, full, "from minimized to maximized");
        let normal = desktop.restore(7, SOON).unwrap();
        assert_eq!((normal.state, normal.frame), (Normal, FRAME), "then to its own frame");
        assert_eq!(desktop.restore(7, SOON).unwrap(), normal, "with nothing to come back from");
    }

    #[test]
    fn a_maximized_window_whose_other_frame_nobody_knows_stays_as_it_is() {
        let mut window = FakeWindow::new(WORK);
        window.placement.state = Maximized;
        let desktop = desktop(window);
        assert_eq!(desktop.restore(7, SOON).unwrap(), window.placement);
        desktop.minimize(7, SOON).unwrap();
        assert_eq!(desktop.restore(7, SOON).unwrap(), window.placement, "and comes back so");
    }

    #[test]
    fn a_window_says_which_frame_it_took() {
        let desktop = desktop(FakeWindow { smallest: (400, 300), ..FakeWindow::new(FRAME) });
        let asked = Rect { x: 0, y: 25, w: 200, h: 700 };
        for away in [FakeWindowControl::maximize, FakeWindowControl::minimize] {
            away(&desktop, 7, SOON).unwrap();
            let taken = desktop.place(7, asked, SOON).unwrap();
            assert_eq!((taken.state, taken.frame), (Normal, Rect { w: 400, ..asked }), "narrow");
            assert_eq!(desktop.placement(7, SOON).unwrap(), taken);
            assert_eq!(taken.normal_frame, taken.frame, "and it is the frame it comes back to");
        }
        desktop.minimize(7, SOON).unwrap();
        assert_eq!(desktop.maximize(7, SOON).unwrap().state, Maximized, "out of being minimized");
    }

    #[test]
    fn only_a_window_brought_to_the_front_is_there_unless_the_system_keeps_another() {
        let desktop = desktop(FakeWindow::new(FRAME));
        desktop.windows.lock().unwrap().insert(8, FakeWindow::new(WORK));
        assert!(desktop.focus(8, SOON).unwrap());
        let front = || *desktop.front.lock().unwrap();

        desktop.maximize(7, SOON).unwrap();
        desktop.restore(7, SOON).unwrap();
        desktop.place(7, WORK, SOON).unwrap();
        desktop.minimize(7, SOON).unwrap();
        assert_eq!(front(), Some(8), "no other change moves the front");

        desktop.refuse_focus.store(true, Ordering::SeqCst);
        assert!(!desktop.focus(7, SOON).unwrap(), "refused");
        let shown = desktop.placement(7, SOON).unwrap().state;
        assert_eq!((shown, front()), (Normal, Some(8)), "shown behind it");

        desktop.refuse_focus.store(false, Ordering::SeqCst);
        assert!(desktop.focus(7, SOON).unwrap());
        assert_eq!(front(), Some(7));
        desktop.minimize(7, SOON).unwrap();
        assert_eq!(front(), None, "minimized, so not in front");
    }

    #[test]
    fn a_window_stays_while_its_app_asks_and_is_gone_once_it_closed() {
        let asking = FakeWindow { asks_before_closing: true, ..FakeWindow::new(FRAME) };
        let desktop = desktop(asking);
        assert_eq!(desktop.close(7, SOON), Ok(false), "it asks first");
        desktop.windows.lock().unwrap().insert(7, FakeWindow::new(FRAME));
        assert_eq!(desktop.close(7, SOON), Ok(true));
        let gone = Err(PlatformError::NotFound { what: "window" });
        assert_eq!(desktop.close(7, SOON), gone.clone().map(|()| true), "closed once only");
        assert_eq!(desktop.focus(7, SOON), gone.map(|()| true));
    }

    #[test]
    fn a_window_that_hangs_or_is_out_of_reach_says_so_and_does_not_move() {
        let desktop = desktop(FakeWindow::new(FRAME));
        desktop.hang.store(true, Ordering::SeqCst);
        let hung = PlatformError::DeadlineExceeded { call: "place" };
        assert_eq!(desktop.place(7, WORK, SOON), Err(hung));
        desktop.hang.store(false, Ordering::SeqCst);
        assert_eq!(desktop.placement(7, SOON).unwrap().frame, FRAME, "nothing moved");

        let reason = "it is on another desktop";
        let away = FakeWindow { out_of_reach: Some(reason), ..FakeWindow::new(FRAME) };
        desktop.windows.lock().unwrap().insert(7, away);
        let refused = PlatformError::Refused { what: "window", reason };
        assert_eq!(desktop.place(7, WORK, SOON), Err(refused.clone()));
        assert_eq!(desktop.close(7, SOON), Err(refused));
        assert_eq!(desktop.windows.lock().unwrap().get(&7), Some(&away), "nothing moved");
    }
}
